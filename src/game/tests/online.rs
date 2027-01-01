//! Playing online through Steam's lobbies.

use std::net::{SocketAddr, UdpSocket};

use pulsar_events::EventHub;
use pulsar_sessions::{
    Datagrams, End, Found, GameId, Hosting, News, Readiness, Search, SessionService as _,
    Visibility, peer_address,
};

use super::super::client;
use super::super::sessions::Sessions;
use super::Behind;

const LOBBY: &str = "steam:109775240000000001";
const FRIEND: u64 = PERSON | 77;
const STRANGER: u64 = PERSON | 78;
const PERSON: u64 = 0x0110_0001 << 32;

fn game() -> Hosting {
    Hosting {
        id: GameId {
            game: "Test".into(),
            version: "1".into(),
        },
        bound: "0.0.0.0:7000".parse().unwrap(),
        level: "arena.level".into(),
        max_players: 3,
        password: true,
        dedicated: false,
        visibility: Visibility::Friends,
    }
}

fn socket() -> UdpSocket {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    socket
}

fn next(way: &mut Box<dyn Datagrams>) -> Option<(String, SocketAddr)> {
    let mut buf = [0; 1200];
    let (len, from) = way.recv_from(&mut buf).ok()?;
    Some((String::from_utf8(buf[..len].to_vec()).unwrap(), from))
}

/// Steam's `SteamNetworkingMessagesSessionRequest_t`.
fn knocks(behind: &Behind, player: u64) {
    let mut identity = [0; 136];
    identity[0] = 16;
    identity[4] = 8;
    identity[8..16].copy_from_slice(&player.to_ne_bytes());
    behind.says(1251, &identity);
}

pub(super) fn without_steam() {
    assert_eq!(Sessions.readiness(), Readiness::Off);
    let own = socket();
    let at = own.local_addr().unwrap();
    let Err(refused) = Sessions.host(own, &game()) else {
        panic!("there is no Steam");
    };
    assert_eq!(refused.socket.local_addr().unwrap(), at);
    assert!(Sessions.join(LOBBY).is_err());
    assert!(Sessions.find(&Search::default()).is_err());
}

pub(super) fn a_hosted_game(behind: &Behind) {
    let hub = EventHub::default();
    assert_eq!(Sessions.readiness(), Readiness::Ready);
    let dedicated = Hosting {
        dedicated: true,
        ..game()
    };
    assert!(Sessions.host(socket(), &dedicated).is_err());

    let own = socket();
    let at = own.local_addr().unwrap();
    let End {
        mut way,
        mut session,
    } = Sessions.host(own, &game()).unwrap();
    assert_eq!(session.news(), News::Asking);
    assert!(session.invite().is_err(), "there is no lobby yet");
    session.describe("cave.level", 1);
    client::tick(&hub);
    assert_eq!(session.news(), News::Ready(LOBBY.into()));
    session.invite().unwrap();
    assert_eq!(behind.log(), ["lobby 1 for 4", "invite"]);

    // A player who comes to the lobby is let in, and one who does not is not.
    knocks(behind, FRIEND);
    knocks(behind, STRANGER);
    client::tick(&hub);
    assert_eq!(behind.log(), Vec::<String>::new());
    behind.member(FRIEND);
    client::tick(&hub);
    assert_eq!(behind.log(), [format!("accept {FRIEND}")]);
    behind.mail(STRANGER, b"let me in");
    behind.mail(FRIEND, &[0; 2000]);
    behind.mail(FRIEND, b"hello");
    let friend = peer_address(77);
    assert_eq!(next(&mut way), Some(("hello".into(), friend)));
    assert_eq!(next(&mut way), None);
    way.another().unwrap().send_to(b"welcome", friend).unwrap();
    assert_eq!(behind.log(), [format!("to {FRIEND}: welcome")]);

    // Who knows the address needs no Steam.
    let player = socket();
    player.send_to(b"by address", at).unwrap();
    let heard = (0..200).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(5));
        next(&mut way)
    });
    let theirs = player.local_addr().unwrap();
    assert_eq!(heard, Some(("by address".into(), theirs)));

    // Others find it, with what was said last.
    let search = Search {
        id: game().id,
        most: 20,
    };
    let found = Sessions.find(&search).unwrap();
    client::tick(&hub);
    assert_eq!(found.try_recv(), Ok(Ok(Vec::new())), "not their own game");
    let filters = [
        "where pulsar_game 0 Test",
        "where pulsar_version 0 1",
        "most 20",
    ];
    assert_eq!(behind.log(), filters);

    drop(session);
    assert_eq!(behind.log(), [format!("hang up {FRIEND}"), "left".into()]);
    way.send_to(b"too late", friend).unwrap();
    assert_eq!(behind.log(), Vec::<String>::new());
}

pub(super) fn a_joined_game(behind: &Behind) {
    let hub = EventHub::default();
    behind.member(FRIEND);
    let found = Sessions.find(&Search::default()).unwrap();
    client::tick(&hub);
    // The texts are those of the game hosted above.
    let expected = Found {
        address: LOBBY.into(),
        name: "Player".into(),
        level: "cave.level".into(),
        players: 1,
        max_players: 3,
        password: true,
        ping_ms: None,
    };
    assert_eq!(found.try_recv(), Ok(Ok(vec![expected])));

    // Steam's `GameLobbyJoinRequested_t`: a friend's invitation was accepted.
    let mut invitation = 109_775_240_000_000_001_u64.to_ne_bytes().to_vec();
    invitation.extend(FRIEND.to_ne_bytes());
    behind.says(333, &invitation);
    client::tick(&hub);
    assert_eq!(Sessions.invitation().as_deref(), Some(LOBBY));
    assert_eq!(Sessions.invitation(), None, "each once");
    behind.log();

    assert!(Sessions.takes(LOBBY) && !Sessions.takes("127.0.0.1:7000"));
    let (mut end, host) = Sessions.join(LOBBY).unwrap();
    end.way.send_to(b"lost", host).unwrap();
    client::tick(&hub);
    assert_eq!(end.session.news(), News::Ready(LOBBY.into()));
    end.way.send_to(b"hello", host).unwrap();
    assert_eq!(behind.log(), [format!("to {FRIEND}: hello")]);
    behind.mail(STRANGER, b"I am the host");
    behind.mail(FRIEND, b"welcome");
    assert_eq!(next(&mut end.way), Some(("welcome".into(), host)));
    assert_eq!(next(&mut end.way), None);
    drop(end);
    assert_eq!(behind.log(), [format!("hang up {FRIEND}"), "left".into()]);

    // A game that is over, and one the player does not wait for.
    let (mut end, _) = Sessions.join("steam:5").unwrap();
    client::tick(&hub);
    assert_eq!(end.session.news(), News::Failed("The game is over".into()));
    drop(end);
    drop(Sessions.join(LOBBY).unwrap());
    client::tick(&hub);
    assert_eq!(behind.log(), ["left"]);
}
