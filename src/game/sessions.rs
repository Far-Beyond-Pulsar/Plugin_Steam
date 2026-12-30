//! Online games through Steam: the service `steam` of the engine's
//! [`pulsar_sessions`].
//!
//! A hosted game is a lobby, whose texts say which game it is and what a list
//! shows. A player joins by the lobby's number, from a list, an address
//! (`steam:<number>`) or an invitation. The datagrams then go from player to
//! player as Steam's messages: over Valve's relays or directly, as Steam sees
//! fit, so no router needs a setting and nobody has to give out an address.
//!
//! The lobby's members are who may connect; the game's own password and
//! encryption come on top. Whoever stands behind a [`peer_address`] is told by
//! the number of their account, so there is no table of who is who.
//!
//! Steam answers in the [`tick`](super::client::tick). The network thread only
//! sends and receives.

use std::collections::BTreeSet;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use pulsar_sessions::{
    Datagrams, End, Found, HostError, Hosting, News, Readiness, Search, Session, SessionService,
    Visibility, peer_address,
};

use super::api::{Answer, Api, Call, LobbyKind};
use super::client::{locked, why_absent, with_steam};

/// What an address of Steam's begins with.
const PREFIX: &str = "steam:";
/// What Steam starts the game with when the player accepts an invitation.
const INVITED: &str = "+connect_lobby";

/// The texts of a lobby.
const GAME: &str = "pulsar_game";
const VERSION: &str = "pulsar_version";
const NAME: &str = "name";
const LEVEL: &str = "level";
const PLAYERS: &str = "players";
const MOST: &str = "most";
const PASSWORD: &str = "password";

/// How long a player who sends something may take to be seen in the lobby.
const KNOCKING: Duration = Duration::from_secs(10);

/// What a player calls the host.
fn host_address() -> SocketAddr {
    peer_address(0)
}

/// What every account of a person has above its 32 bits: the public Steam, a
/// person, their one account.
const PERSON: u64 = 0x0110_0001;

fn address_of(player: u64) -> Option<SocketAddr> {
    let account = player & u64::from(u32::MAX);
    (player >> 32 == PERSON && account != 0).then(|| peer_address(account))
}

fn player_at(address: SocketAddr) -> Option<u64> {
    let SocketAddr::V6(address_v6) = address else {
        return None;
    };
    let account = (address_v6.ip().to_bits() >> 64) & u128::from(u32::MAX);
    let account = u64::try_from(account)
        .ok()
        .filter(|account| *account != 0)?;
    (peer_address(account) == address).then_some(PERSON << 32 | account)
}

fn lobby_in(address: &str) -> Option<u64> {
    let number = address.trim().strip_prefix(PREFIX)?;
    number.parse().ok().filter(|lobby| *lobby != 0)
}

/// What Steam was asked, and what it said unasked.
struct Desk {
    lobbies: Vec<(Call, Weak<Part>)>,
    searches: Vec<(Call, Sender<Result<Vec<Found>, String>>)>,
    /// The lobby the player was invited to.
    invitation: Option<u64>,
    /// The game hosted here.
    hosted: Weak<Part>,
    /// Players who sent something before they were seen in the lobby.
    knocking: Vec<(u64, Instant)>,
}

/// Locked after Steam, and never while waiting for Steam.
static DESK: Mutex<Desk> = Mutex::new(Desk {
    lobbies: Vec::new(),
    searches: Vec::new(),
    invitation: None,
    hosted: Weak::new(),
    knocking: Vec::new(),
});

/// A session, as the game's thread and the network's share it.
struct Part {
    /// The game hosted; `None` for a player.
    hosting: Option<Hosting>,
    shown: Mutex<Shown>,
    news: Mutex<News>,
    /// 0 until it is known.
    lobby: AtomicU64,
    /// The host's account, for a player; 0 until it is known.
    host: AtomicU64,
    /// Whose datagrams a host takes.
    players: Mutex<BTreeSet<u64>>,
    ended: AtomicBool,
}

/// What a list shows of the game that changes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shown {
    level: String,
    players: usize,
}

impl Part {
    fn new(hosting: Option<Hosting>) -> Arc<Self> {
        Arc::new(Self {
            shown: Mutex::new(Shown {
                level: hosting
                    .as_ref()
                    .map(|game| game.level.clone())
                    .unwrap_or_default(),
                players: 0,
            }),
            hosting,
            news: Mutex::default(),
            lobby: AtomicU64::new(0),
            host: AtomicU64::new(0),
            players: Mutex::default(),
            ended: AtomicBool::new(false),
        })
    }

    fn say(&self, news: News) {
        *locked(&self.news) = news;
    }

    fn lobby(&self) -> Option<u64> {
        Some(self.lobby.load(Ordering::Acquire)).filter(|lobby| *lobby != 0)
    }

    fn show(&self, steam: &Api, lobby: u64) {
        let shown = locked(&self.shown).clone();
        steam.set_lobby_text(lobby, LEVEL, &shown.level);
        steam.set_lobby_text(lobby, PLAYERS, &shown.players.to_string());
    }

    /// The lobby is there.
    fn entered(&self, steam: &Api, lobby: u64) {
        if self.ended.load(Ordering::Acquire) {
            steam.leave_lobby(lobby);
            return;
        }
        match &self.hosting {
            Some(game) => {
                let password = if game.password { "1" } else { "0" };
                for (key, value) in [
                    (GAME, game.id.game.as_str()),
                    (VERSION, &game.id.version),
                    (NAME, &steam.player_name()),
                    (MOST, &game.max_players.to_string()),
                    (PASSWORD, password),
                ] {
                    steam.set_lobby_text(lobby, key, value);
                }
                self.show(steam, lobby);
            }
            None => self.host.store(steam.lobby_owner(lobby), Ordering::Release),
        }
        self.lobby.store(lobby, Ordering::Release);
        self.say(News::Ready(format!("{PREFIX}{lobby}")));
    }

    /// The host takes what `player` sends, if they are in the lobby.
    fn let_in(&self, steam: &Api, player: u64) -> bool {
        let known = self
            .lobby()
            .is_some_and(|lobby| steam.is_in_lobby(lobby, player));
        if known {
            locked(&self.players).insert(player);
            steam.accept(player);
        }
        known
    }

    fn end(&self) {
        self.ended.store(true, Ordering::Release);
        with_steam("", |steam| {
            let host = self.host.load(Ordering::Acquire);
            let players = std::mem::take(&mut *locked(&self.players));
            for player in players.into_iter().chain((host != 0).then_some(host)) {
                steam.api().hang_up(player);
            }
            if let Some(lobby) = self.lobby() {
                steam.api().leave_lobby(lobby);
            }
        });
    }
}

/// The game's hold on a session.
struct Held(Arc<Part>);

impl Session for Held {
    fn news(&mut self) -> News {
        locked(&self.0.news).clone()
    }

    fn describe(&mut self, level: &str, players: usize) {
        let shown = Shown {
            level: level.to_owned(),
            players,
        };
        *locked(&self.0.shown) = shown;
        if let Some(lobby) = self.0.lobby() {
            with_steam("", |steam| self.0.show(steam.api(), lobby));
        }
    }

    fn invite(&mut self) -> Result<(), String> {
        let lobby = self.0.lobby().ok_or("Steam has not opened the game yet")?;
        with_steam("", |steam| {
            let enabled = super::script::Steam::overlay_enabled(steam);
            if enabled {
                steam.api().invite_to_lobby(lobby);
            }
            Some(enabled)
        })
        .ok_or("The game is not connected to Steam")?
        .then_some(())
        .ok_or_else(|| "The Steam overlay is off, and invitations are sent there".to_owned())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// How the game's datagrams travel.
struct Way {
    part: Arc<Part>,
    /// The host's socket, for players who know its address.
    socket: Option<UdpSocket>,
    /// Whether the socket is asked first: neither side starves the other.
    socket_first: bool,
}

impl Way {
    /// The next datagram through Steam.
    fn from_steam(&self, buf: &mut [u8]) -> Option<(usize, SocketAddr)> {
        if self.part.ended.load(Ordering::Acquire) {
            return None;
        }
        with_steam("", |steam| {
            loop {
                let received = steam.api().receive(buf)?;
                let Some(len) = received.len else {
                    continue;
                };
                if self.part.hosting.is_none() {
                    if received.from == self.part.host.load(Ordering::Acquire) {
                        return Some((len, host_address()));
                    }
                } else if locked(&self.part.players).contains(&received.from)
                    && let Some(address) = address_of(received.from)
                {
                    return Some((len, address));
                }
            }
        })
    }

    fn from_socket(&self, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        match &self.socket {
            Some(socket) => socket.recv_from(buf),
            None => Err(io::ErrorKind::WouldBlock.into()),
        }
    }
}

impl Datagrams for Way {
    fn send_to(&mut self, buf: &[u8], to: SocketAddr) -> io::Result<usize> {
        let player = match self.part.hosting {
            Some(_) => match player_at(to) {
                Some(player) => player,
                None => {
                    let socket = self.socket.as_ref();
                    return socket.map_or(Ok(buf.len()), |socket| socket.send_to(buf, to));
                }
            },
            None => self.part.host.load(Ordering::Acquire),
        };
        // What goes nowhere is lost, as on any network.
        if player != 0 && !self.part.ended.load(Ordering::Acquire) {
            with_steam("", |steam| steam.api().send(player, buf));
        }
        Ok(buf.len())
    }

    fn recv_from(&mut self, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        self.socket_first = !self.socket_first;
        if self.socket_first
            && let Ok(received) = self.from_socket(buf)
        {
            return Ok(received);
        }
        match self.from_steam(buf) {
            Some(received) => Ok(received),
            None => self.from_socket(buf),
        }
    }

    fn another(&self) -> Option<Box<dyn Datagrams>> {
        let socket = match &self.socket {
            Some(socket) => Some(socket.try_clone().ok()?),
            None => None,
        };
        Some(Box::new(Self {
            part: Arc::clone(&self.part),
            socket,
            socket_first: false,
        }))
    }
}

/// `part` and its way, once Steam was asked for its lobby in `call`.
fn begin(call: Call, part: Arc<Part>, socket: Option<UdpSocket>) -> End {
    let mut desk = locked(&DESK);
    desk.lobbies.push((call, Arc::downgrade(&part)));
    if part.hosting.is_some() {
        desk.hosted = Arc::downgrade(&part);
        desk.knocking.clear();
    }
    End {
        way: Box::new(Way {
            part: Arc::clone(&part),
            socket,
            socket_first: false,
        }),
        session: Box::new(Held(part)),
    }
}

/// The session service `steam`.
pub(super) struct Sessions;

impl SessionService for Sessions {
    fn readiness(&self) -> Readiness {
        match (with_steam("", |_| true), why_absent()) {
            (true, _) => Readiness::Ready,
            (false, Some(why)) => Readiness::Failed(why),
            // No App ID, Play in the editor or a run without a window.
            (false, None) => Readiness::Off,
        }
    }

    fn host(&self, socket: UdpSocket, game: &Hosting) -> Result<End, HostError> {
        let refused = |why: &str, socket| {
            let why = why.to_owned();
            Err(HostError { why, socket })
        };
        if game.dedicated {
            return refused(
                "a dedicated server has no Steam player to open a lobby",
                socket,
            );
        }
        let kind = match game.visibility {
            Visibility::Public => LobbyKind::Public,
            Visibility::Friends => LobbyKind::Friends,
            Visibility::InviteOnly => LobbyKind::Private,
        };
        let call = with_steam("", |steam| {
            steam.api().warm_up_relays();
            Some(
                steam
                    .api()
                    .create_lobby(kind, game.max_players.saturating_add(1)),
            )
        });
        match call {
            Some(call) => Ok(begin(call, Part::new(Some(game.clone())), Some(socket))),
            None => refused("the game is not connected to Steam", socket),
        }
    }

    fn takes(&self, address: &str) -> bool {
        lobby_in(address).is_some()
    }

    fn join(&self, address: &str) -> Result<(End, SocketAddr), String> {
        let lobby = lobby_in(address).ok_or("This is no game on Steam")?;
        let call = with_steam("", |steam| {
            steam.api().warm_up_relays();
            Some(steam.api().join_lobby(lobby))
        })
        .ok_or_else(|| {
            why_absent().unwrap_or_else(|| "The game is not connected to Steam".into())
        })?;
        Ok((begin(call, Part::new(None), None), host_address()))
    }

    fn find(&self, search: &Search) -> Result<Receiver<Result<Vec<Found>, String>>, String> {
        let texts = [
            (GAME, search.id.game.as_str()),
            (VERSION, search.id.version.as_str()),
        ];
        let call = with_steam("", |steam| {
            Some(steam.api().find_lobbies(&texts, search.most))
        })
        .ok_or("The game is not connected to Steam")?;
        let (tell, told) = channel();
        locked(&DESK).searches.push((call, tell));
        Ok(told)
    }

    fn invitation(&self) -> Option<String> {
        let lobby = locked(&DESK).invitation.take()?;
        Some(format!("{PREFIX}{lobby}"))
    }
}

/// The lobby in the command line that Steam starts an invited player's game
/// with.
fn invited_by(mut arguments: impl Iterator<Item = String>) -> Option<u64> {
    arguments.find(|argument| argument == INVITED)?;
    arguments.next()?.parse().ok().filter(|lobby| *lobby != 0)
}

/// The game is connected to Steam, and was started with `arguments`.
pub(super) fn started(arguments: impl Iterator<Item = String>) {
    locked(&DESK).invitation = invited_by(arguments);
}

/// The player accepted an invitation while the game runs.
pub(super) fn invited(lobby: u64) {
    locked(&DESK).invitation = Some(lobby);
}

/// `player` sends something, and has no connection to this game.
pub(super) fn knocked(player: u64) {
    let mut desk = locked(&DESK);
    if !desk.knocking.iter().any(|(who, _)| *who == player) {
        desk.knocking.push((player, Instant::now()));
    }
}

/// Let in who has come to the lobby meanwhile.
pub(super) fn tick(steam: &Api) {
    let mut desk = locked(&DESK);
    let hosted = desk.hosted.upgrade();
    desk.knocking.retain(|(player, since)| {
        let waits = since.elapsed() < KNOCKING;
        let came = |part: Arc<Part>| part.let_in(steam, *player);
        hosted.clone().is_some_and(|part| !came(part) && waits)
    });
}

/// Steam answered `call`.
pub(super) fn answered(steam: &Api, call: Call, answer: Option<Answer>) {
    let mut desk = locked(&DESK);
    if let Some(at) = desk.searches.iter().position(|(asked, _)| *asked == call) {
        let (_, tell) = desk.searches.swap_remove(at);
        drop(desk);
        // Nobody may listen any more.
        let _ = tell.send(match answer {
            Some(Answer::Listed(count)) => Ok(listed(steam, count)),
            _ => Err("Steam cannot be reached".to_owned()),
        });
        return;
    }
    let part = desk.lobbies.iter().position(|(asked, _)| *asked == call);
    let part = part.map(|at| desk.lobbies.swap_remove(at).1);
    drop(desk);
    let Some(part) = part else {
        return;
    };
    let entered = match answer {
        Some(Answer::Created(result)) => result,
        Some(Answer::Entered { lobby, result }) => result.map(|()| lobby),
        _ => Err("Steam cannot be reached".to_owned()),
    };
    match (part.upgrade(), entered) {
        (Some(part), Ok(lobby)) => part.entered(steam, lobby),
        (Some(part), Err(why)) => part.say(News::Failed(why)),
        // The player did not wait for it.
        (None, Ok(lobby)) => steam.leave_lobby(lobby),
        (None, Err(_)) => {}
    }
}

fn listed(steam: &Api, count: i32) -> Vec<Found> {
    let me = steam.steam_id();
    (0..count)
        .map(|index| steam.found_lobby(index))
        .filter(|lobby| *lobby != 0 && steam.lobby_owner(*lobby) != me)
        .map(|lobby| {
            let text = |key| steam.lobby_text(lobby, key);
            let number = |key| text(key).parse().unwrap_or_default();
            Found {
                address: format!("{PREFIX}{lobby}"),
                name: text(NAME),
                level: text(LEVEL),
                players: number(PLAYERS),
                max_players: number(MOST),
                password: text(PASSWORD) == "1",
                ping_ms: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_has_one_address_and_nothing_else_does() {
        let player = 76_561_197_960_287_930;
        let address = address_of(player).unwrap();
        assert_eq!(player_at(address), Some(player));
        assert_eq!(player_at(host_address()), None);
        assert_eq!(player_at("192.168.0.2:7000".parse().unwrap()), None);
        assert_eq!(player_at("[fe80::1]:1".parse().unwrap()), None);
        // A game server's account, which is no person's.
        assert_eq!(address_of(90_071_996_842_377_216), None);
    }

    #[test]
    fn only_a_lobbys_number_is_an_address() {
        assert_eq!(
            lobby_in(" steam:109775240000000001 "),
            Some(109_775_240_000_000_001)
        );
        for not in [
            "steam:",
            "steam:0",
            "steam:x",
            "7KQ2-M9XD",
            "127.0.0.1:7000",
        ] {
            assert_eq!(lobby_in(not), None, "{not}");
        }
    }

    #[test]
    fn steam_names_the_lobby_in_the_command_line() {
        let with = |line: &str| invited_by(line.split(' ').map(str::to_owned));
        assert_eq!(with("game.exe +connect_lobby 12 --x"), Some(12));
        assert_eq!(with("game.exe +connect_lobby"), None);
        assert_eq!(with("game.exe 12"), None);
    }
}
