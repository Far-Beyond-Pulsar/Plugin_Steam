//! Steam's lobbies, and its messages from player to player.

use std::ffi::{c_int, c_void};

use super::{Api, News, RESULT_OK, owned, text};

/// `SteamAPICall_t`: something asked of Steam that is answered later.
pub(in crate::game) type Call = u64;

/// `SteamNetworkingIdentity`, of a Steam account: 16 (`SteamID`), the length
/// of what follows, and the account's number in 128 bytes.
#[repr(C, align(8))]
pub(super) struct Identity {
    kind: c_int,
    len: c_int,
    player: u64,
    rest: [u8; 120],
}

const STEAM_ID: c_int = 16;

impl Identity {
    fn of(player: u64) -> Self {
        Self {
            kind: STEAM_ID,
            len: 8,
            player,
            rest: [0; 120],
        }
    }
}

/// The account in the bytes of an [`Identity`].
pub(super) fn player(identity: &[u8]) -> Option<u64> {
    let kind = i32::from_ne_bytes(identity.get(..4)?.try_into().ok()?);
    let player = u64::from_ne_bytes(identity.get(8..16)?.try_into().ok()?);
    (kind == STEAM_ID).then_some(player)
}

/// The part of `SteamNetworkingMessage_t` that is read. Steam makes and frees
/// it, so what follows does not matter.
#[repr(C)]
pub(super) struct Message {
    data: *const u8,
    len: c_int,
    connection: u32,
    from: [u8; 136],
}

/// All of a game's datagrams go over one channel.
const CHANNEL: c_int = 0;
/// Unreliable, sent at once (`NoNagle`), and over a new connection when the
/// last one broke (`AutoRestartBrokenSession`).
const DATAGRAM: c_int = 1 | 32;

/// `LobbyCreated_t`, `LobbyEnter_t` and `LobbyMatchList_t`.
const CREATED: c_int = 513;
const ENTERED: c_int = 504;
const LISTED: c_int = 510;
/// The most that a lobby holds.
const MOST_MEMBERS: usize = 250;

/// Who may find and enter a lobby (`ELobbyType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::game) enum LobbyKind {
    Private = 0,
    Friends = 1,
    Public = 2,
}

/// What Steam answered to a [`Call`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::game) enum Answer {
    Created(Result<u64, String>),
    Entered {
        lobby: u64,
        result: Result<(), String>,
    },
    /// This many lobbies were found.
    Listed(i32),
}

/// What came from another player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::game) struct Received {
    pub from: u64,
    /// `None`: it did not fit.
    pub len: Option<usize>,
}

fn read_answer(kind: c_int, data: &[u8]) -> Option<Answer> {
    let number = |at: usize| Some(i32::from_ne_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let id = |at: usize| Some(u64::from_ne_bytes(data.get(at..at + 8)?.try_into().ok()?));
    match kind {
        // The lobby is the last 8 bytes: Windows leaves a gap before it.
        CREATED => Some(Answer::Created(match number(0)? {
            RESULT_OK => Ok(id(data.len().checked_sub(8)?)?),
            // `NoConnection`, `Timeout`, `LimitExceeded`
            3 | 16 => Err("Steam cannot be reached".to_owned()),
            25 => Err("Steam allows no more lobbies now".to_owned()),
            result => Err(format!("Steam made no lobby (result {result})")),
        })),
        ENTERED => Some(Answer::Entered {
            lobby: id(0)?,
            result: match number(16)? {
                1 => Ok(()),
                2 => Err("The game is over".to_owned()),
                4 => Err("The game is full".to_owned()),
                3 | 6 | 10 | 11 => Err("The host does not let you in".to_owned()),
                15 => Err("Too many tries to join. Wait a moment and try again".to_owned()),
                why => Err(format!("Steam did not let you in (reason {why})")),
            },
        }),
        LISTED => Some(Answer::Listed(number(0)?)),
        _ => None,
    }
}

// SAFETY, for every call below: as said at the first `impl Api`.
#[expect(clippy::undocumented_unsafe_blocks, reason = "said once above")]
impl Api {
    /// What a `SteamAPICallCompleted_t` is about.
    pub(super) fn answer(&self, completed: &[u8]) -> Option<News> {
        let call = u64::from_ne_bytes(completed.get(..8)?.try_into().ok()?);
        let kind = i32::from_ne_bytes(completed.get(8..12)?.try_into().ok()?);
        let len = u32::from_ne_bytes(completed.get(12..16)?.try_into().ok()?);
        if ![CREATED, ENTERED, LISTED].contains(&kind) {
            return None;
        }
        // 8 bytes at a time, which is how the result is aligned.
        let mut data = vec![0u64; usize::try_from(len).ok()?.div_ceil(8)];
        let mut failed = false;
        let there = unsafe {
            let to = data.as_mut_ptr().cast::<c_void>();
            (self.call.answer)(self.pipe, call, to, len.cast_signed(), kind, &mut failed)
        };
        let bytes: Vec<u8> = data.iter().flat_map(|part| part.to_ne_bytes()).collect();
        Some(News::Answer {
            call,
            answer: (there && !failed)
                .then(|| read_answer(kind, bytes.get(..len as usize)?))
                .flatten(),
        })
    }

    /// Get ready to reach other players, which takes a moment.
    pub(in crate::game) fn warm_up_relays(&self) {
        unsafe { (self.call.warm_up_relays)(self.interfaces.net_utils) }
    }

    /// Make a lobby for `members`, the host among them.
    pub(in crate::game) fn create_lobby(&self, kind: LobbyKind, members: usize) -> Call {
        let members = members.clamp(1, MOST_MEMBERS) as c_int;
        unsafe { (self.call.create_lobby)(self.interfaces.lobbies, kind as c_int, members) }
    }

    pub(in crate::game) fn join_lobby(&self, lobby: u64) -> Call {
        unsafe { (self.call.join_lobby)(self.interfaces.lobbies, lobby) }
    }

    pub(in crate::game) fn leave_lobby(&self, lobby: u64) {
        unsafe { (self.call.leave_lobby)(self.interfaces.lobbies, lobby) }
    }

    /// Look anywhere for at most `most` lobbies whose texts are `texts`.
    pub(in crate::game) fn find_lobbies(&self, texts: &[(&str, &str)], most: usize) -> Call {
        /// `k_ELobbyComparisonEqual` and `k_ELobbyDistanceFilterWorldwide`
        const EQUAL: c_int = 0;
        const WORLDWIDE: c_int = 3;
        let lobbies = self.interfaces.lobbies;
        for (key, value) in texts {
            if let (Some(key), Some(value)) = (text(key), text(value)) {
                unsafe { (self.call.find_where)(lobbies, key.as_ptr(), value.as_ptr(), EQUAL) }
            }
        }
        let most = c_int::try_from(most).unwrap_or(c_int::MAX);
        unsafe {
            (self.call.find_within)(lobbies, WORLDWIDE);
            (self.call.find_most)(lobbies, most);
            (self.call.find_lobbies)(lobbies)
        }
    }

    /// The lobby at `index` of those just found.
    pub(in crate::game) fn found_lobby(&self, index: i32) -> u64 {
        unsafe { (self.call.found_lobby)(self.interfaces.lobbies, index) }
    }

    pub(in crate::game) fn lobby_owner(&self, lobby: u64) -> u64 {
        unsafe { (self.call.lobby_owner)(self.interfaces.lobbies, lobby) }
    }

    pub(in crate::game) fn is_in_lobby(&self, lobby: u64, player: u64) -> bool {
        let lobbies = self.interfaces.lobbies;
        let size = unsafe { (self.call.lobby_size)(lobbies, lobby) };
        (0..size).any(|at| unsafe { (self.call.lobby_member)(lobbies, lobby, at) } == player)
    }

    /// The text `key` of a lobby; empty when it has none.
    pub(in crate::game) fn lobby_text(&self, lobby: u64, key: &str) -> String {
        let lobbies = self.interfaces.lobbies;
        text(key)
            .map(|key| unsafe { owned((self.call.lobby_text)(lobbies, lobby, key.as_ptr())) })
            .unwrap_or_default()
    }

    pub(in crate::game) fn set_lobby_text(&self, lobby: u64, key: &str, value: &str) {
        if let (Some(key), Some(value)) = (text(key), text(value)) {
            let lobbies = self.interfaces.lobbies;
            unsafe { (self.call.set_lobby_text)(lobbies, lobby, key.as_ptr(), value.as_ptr()) };
        }
    }

    /// Let the player choose friends to invite, in the overlay.
    pub(in crate::game) fn invite_to_lobby(&self, lobby: u64) {
        unsafe { (self.call.invite_to_lobby)(self.interfaces.friends, lobby) }
    }

    /// Send `datagram` to `player`. It may be lost, as any datagram.
    pub(in crate::game) fn send(&self, player: u64, datagram: &[u8]) {
        let to = Identity::of(player);
        let Ok(len) = u32::try_from(datagram.len()) else {
            return;
        };
        let data = datagram.as_ptr().cast();
        let messages = self.interfaces.messages;
        unsafe { (self.call.send)(messages, &to, data, len, DATAGRAM, CHANNEL) };
    }

    /// The next datagram of any player.
    pub(in crate::game) fn receive(&self, buf: &mut [u8]) -> Option<Received> {
        let mut message = std::ptr::null_mut::<Message>();
        let messages = self.interfaces.messages;
        let count = unsafe { (self.call.receive)(messages, CHANNEL, &mut message, 1) };
        if count < 1 || message.is_null() {
            return None;
        }
        // It is this function's until it is released.
        let (from, len) = unsafe {
            let from = player(&(*message).from).unwrap_or_default();
            let len = usize::try_from((*message).len).unwrap_or_default();
            let fits = len <= buf.len() && !(*message).data.is_null();
            if fits {
                buf.as_mut_ptr()
                    .copy_from_nonoverlapping((*message).data, len);
            }
            (self.call.release)(message);
            (from, fits.then_some(len))
        };
        Some(Received { from, len })
    }

    /// Take what `player` sends from now on.
    pub(in crate::game) fn accept(&self, player: u64) {
        unsafe { (self.call.accept)(self.interfaces.messages, &Identity::of(player)) };
    }

    /// End the connection to `player`.
    pub(in crate::game) fn hang_up(&self, player: u64) {
        unsafe { (self.call.hang_up)(self.interfaces.messages, &Identity::of(player)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_as_each_system_packs_them() {
        let lobby = 0x0186_0000_0000_0001_u64;
        // Windows aligns the lobby to 8 bytes; Linux and macOS do not.
        let mut windows = 1i32.to_ne_bytes().to_vec();
        windows.extend([0; 4]);
        windows.extend(lobby.to_ne_bytes());
        let mut linux = 1i32.to_ne_bytes().to_vec();
        linux.extend(lobby.to_ne_bytes());
        for data in [windows, linux] {
            assert_eq!(
                read_answer(CREATED, &data),
                Some(Answer::Created(Ok(lobby)))
            );
        }
        let mut full = lobby.to_ne_bytes().to_vec();
        full.extend([0; 8]);
        full.extend(4i32.to_ne_bytes());
        let result = Err("The game is full".to_owned());
        let expected = Answer::Entered { lobby, result };
        assert_eq!(read_answer(ENTERED, &full), Some(expected));
        assert_eq!(read_answer(ENTERED, &full[..12]), None, "cut short");
    }

    #[test]
    fn an_identity_is_as_long_as_steams() {
        assert_eq!(size_of::<Identity>(), 136);
        assert_eq!(std::mem::offset_of!(Identity, player), 8);
        assert_eq!(std::mem::offset_of!(Message, from), 16);
    }
}
