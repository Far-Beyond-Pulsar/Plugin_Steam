//! Steam's library, loaded while the game runs.
//!
//! The declarations are written by hand from Valve's public documentation of
//! the flat interface (<https://partner.steamgames.com/doc/api>); nothing is
//! copied from the SDK. Every function is `extern "C"`. A library of SDK 1.61
//! or newer is needed: an older one lacks a function, and is refused by name.

mod net;

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::mem::ManuallyDrop;
use std::path::Path;

use libloading::Library;
use net::{Identity, Message};

/// One of Steam's interfaces.
type Interface = *mut c_void;
type Text = *const c_char;

/// `SteamErrMsg`.
type ErrorText = [c_char; 1024];

/// `CallbackMsg_t`. Steam packs it to 4 bytes on Linux and macOS and to 8 on
/// Windows; the fields are at the same places, and this is the larger.
#[repr(C)]
struct CallbackMessage {
    user: i32,
    callback: c_int,
    data: *const u8,
    len: c_int,
}

/// `GameOverlayActivated_t`: its first byte says whether it is open.
const OVERLAY_ACTIVATED: c_int = 331;
/// `UserStatsStored_t`: the game's id, then an `EResult`.
const STATS_STORED: c_int = 1102;
/// `SteamAPICallCompleted_t`: the call, the kind of its result and its length.
const CALL_COMPLETED: c_int = 703;
/// `GameLobbyJoinRequested_t`: the lobby, and the friend who invited.
const JOIN_REQUESTED: c_int = 333;
/// `SteamNetworkingMessagesSessionRequest_t`: the identity of who sends.
const PEER_KNOCKED: c_int = 1251;
/// `EResult`: it worked, and a stat broke a rule of the partner site.
const RESULT_OK: i32 = 1;
const RESULT_INVALID: i32 = 8;

/// What Steam says happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum News {
    Overlay {
        open: bool,
    },
    /// The stats sent were not taken, and why.
    StatsRefused(String),
    /// What was asked of Steam is answered.
    Answer {
        call: Call,
        /// `None`: Steam could not do it.
        answer: Option<Answer>,
    },
    /// The player accepted an invitation to a lobby.
    Invited {
        lobby: u64,
    },
    /// A player who has no connection to this game sends something.
    Knocked {
        player: u64,
    },
}

pub(super) use net::{Answer, Call, LobbyKind};

macro_rules! functions {
    ($($field:ident: $symbol:literal, fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        struct Functions { $($field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* }

        impl Functions {
            /// # Safety
            /// `library` is Steam's, whose functions have these signatures.
            unsafe fn load(library: &Library) -> Result<Self, String> {
                Ok(Self { $($field: *unsafe { library.get($symbol) }
                    .map_err(|_| too_old($symbol))?,)* })
            }
        }
    };
}

functions! {
    init: "SteamAPI_InitFlat", fn(*mut ErrorText) -> c_int;
    shutdown: "SteamAPI_Shutdown", fn();
    restart: "SteamAPI_RestartAppIfNecessary", fn(u32) -> bool;
    pipe: "SteamAPI_GetHSteamPipe", fn() -> i32;
    dispatch_init: "SteamAPI_ManualDispatch_Init", fn();
    dispatch_run: "SteamAPI_ManualDispatch_RunFrame", fn(i32);
    dispatch_next: "SteamAPI_ManualDispatch_GetNextCallback", fn(i32, *mut CallbackMessage) -> bool;
    dispatch_free: "SteamAPI_ManualDispatch_FreeLastCallback", fn(i32);
    steam_id: "SteamAPI_ISteamUser_GetSteamID", fn(Interface) -> u64;
    persona_name: "SteamAPI_ISteamFriends_GetPersonaName", fn(Interface) -> Text;
    open_overlay: "SteamAPI_ISteamFriends_ActivateGameOverlay", fn(Interface, Text);
    open_web_page: "SteamAPI_ISteamFriends_ActivateGameOverlayToWebPage", fn(Interface, Text, c_int);
    language: "SteamAPI_ISteamApps_GetCurrentGameLanguage", fn(Interface) -> Text;
    overlay_enabled: "SteamAPI_ISteamUtils_IsOverlayEnabled", fn(Interface) -> bool;
    get_achievement: "SteamAPI_ISteamUserStats_GetAchievement", fn(Interface, Text, *mut bool) -> bool;
    set_achievement: "SteamAPI_ISteamUserStats_SetAchievement", fn(Interface, Text) -> bool;
    clear_achievement: "SteamAPI_ISteamUserStats_ClearAchievement", fn(Interface, Text) -> bool;
    show_progress: "SteamAPI_ISteamUserStats_IndicateAchievementProgress", fn(Interface, Text, u32, u32) -> bool;
    get_int: "SteamAPI_ISteamUserStats_GetStatInt32", fn(Interface, Text, *mut i32) -> bool;
    get_float: "SteamAPI_ISteamUserStats_GetStatFloat", fn(Interface, Text, *mut f32) -> bool;
    set_int: "SteamAPI_ISteamUserStats_SetStatInt32", fn(Interface, Text, i32) -> bool;
    set_float: "SteamAPI_ISteamUserStats_SetStatFloat", fn(Interface, Text, f32) -> bool;
    store_stats: "SteamAPI_ISteamUserStats_StoreStats", fn(Interface) -> bool;
    cloud_for_account: "SteamAPI_ISteamRemoteStorage_IsCloudEnabledForAccount", fn(Interface) -> bool;
    cloud_for_app: "SteamAPI_ISteamRemoteStorage_IsCloudEnabledForApp", fn(Interface) -> bool;
    file_count: "SteamAPI_ISteamRemoteStorage_GetFileCount", fn(Interface) -> i32;
    file_name: "SteamAPI_ISteamRemoteStorage_GetFileNameAndSize", fn(Interface, c_int, *mut i32) -> Text;
    file_size: "SteamAPI_ISteamRemoteStorage_GetFileSize", fn(Interface, Text) -> i32;
    file_time: "SteamAPI_ISteamRemoteStorage_GetFileTimestamp", fn(Interface, Text) -> i64;
    file_read: "SteamAPI_ISteamRemoteStorage_FileRead", fn(Interface, Text, *mut c_void, i32) -> i32;
    file_write: "SteamAPI_ISteamRemoteStorage_FileWrite", fn(Interface, Text, *const c_void, i32) -> bool;
    file_delete: "SteamAPI_ISteamRemoteStorage_FileDelete", fn(Interface, Text) -> bool;
    answer: "SteamAPI_ManualDispatch_GetAPICallResult", fn(i32, Call, *mut c_void, c_int, c_int, *mut bool) -> bool;
    create_lobby: "SteamAPI_ISteamMatchmaking_CreateLobby", fn(Interface, c_int, c_int) -> Call;
    join_lobby: "SteamAPI_ISteamMatchmaking_JoinLobby", fn(Interface, u64) -> Call;
    leave_lobby: "SteamAPI_ISteamMatchmaking_LeaveLobby", fn(Interface, u64);
    find_lobbies: "SteamAPI_ISteamMatchmaking_RequestLobbyList", fn(Interface) -> Call;
    find_where: "SteamAPI_ISteamMatchmaking_AddRequestLobbyListStringFilter", fn(Interface, Text, Text, c_int);
    find_most: "SteamAPI_ISteamMatchmaking_AddRequestLobbyListResultCountFilter", fn(Interface, c_int);
    find_within: "SteamAPI_ISteamMatchmaking_AddRequestLobbyListDistanceFilter", fn(Interface, c_int);
    found_lobby: "SteamAPI_ISteamMatchmaking_GetLobbyByIndex", fn(Interface, c_int) -> u64;
    lobby_owner: "SteamAPI_ISteamMatchmaking_GetLobbyOwner", fn(Interface, u64) -> u64;
    lobby_size: "SteamAPI_ISteamMatchmaking_GetNumLobbyMembers", fn(Interface, u64) -> c_int;
    lobby_member: "SteamAPI_ISteamMatchmaking_GetLobbyMemberByIndex", fn(Interface, u64, c_int) -> u64;
    lobby_text: "SteamAPI_ISteamMatchmaking_GetLobbyData", fn(Interface, u64, Text) -> Text;
    set_lobby_text: "SteamAPI_ISteamMatchmaking_SetLobbyData", fn(Interface, u64, Text, Text) -> bool;
    invite_to_lobby: "SteamAPI_ISteamFriends_ActivateGameOverlayInviteDialog", fn(Interface, u64);
    warm_up_relays: "SteamAPI_ISteamNetworkingUtils_InitRelayNetworkAccess", fn(Interface);
    send: "SteamAPI_ISteamNetworkingMessages_SendMessageToUser", fn(Interface, *const Identity, *const c_void, u32, c_int, c_int) -> c_int;
    receive: "SteamAPI_ISteamNetworkingMessages_ReceiveMessagesOnChannel", fn(Interface, c_int, *mut *mut Message, c_int) -> c_int;
    release: "SteamAPI_SteamNetworkingMessage_t_Release", fn(*mut Message);
    accept: "SteamAPI_ISteamNetworkingMessages_AcceptSessionWithUser", fn(Interface, *const Identity) -> bool;
    hang_up: "SteamAPI_ISteamNetworkingMessages_CloseSessionWithUser", fn(Interface, *const Identity) -> bool;
}

fn too_old(function: &str) -> String {
    format!("it has no {function}: it is older than Steamworks SDK 1.61, or damaged")
}

/// The interface `name`. Its function carries the version of the interface that
/// the library was built with, the one its other functions are for.
///
/// # Safety
/// `library` is Steam's, and Steam is started.
unsafe fn interface(library: &Library, name: &str, oldest: u32) -> Result<Interface, String> {
    /// How many versions newer than the oldest known one are looked for.
    const NEWER: u32 = 12;
    for version in (oldest..=oldest + NEWER).rev() {
        let symbol = format!("SteamAPI_Steam{name}_v{version:03}");
        // SAFETY: every accessor takes nothing and returns the interface.
        let found = unsafe { library.get::<unsafe extern "C" fn() -> Interface>(symbol.as_str()) };
        if let Ok(accessor) = found {
            // SAFETY: as above; Steam is started.
            let interface = unsafe { accessor() };
            return match interface.is_null() {
                true => Err(format!("Steam gave no {name}")),
                false => Ok(interface),
            };
        }
    }
    Err(too_old(&format!("SteamAPI_Steam{name}_v{oldest:03}")))
}

/// Steam's library before Steam is started.
pub(super) struct Loaded {
    call: Functions,
    /// Never unloaded: Steam's own threads run in it until the process ends.
    library: ManuallyDrop<Library>,
}

impl Loaded {
    pub(super) fn open(path: &Path) -> Result<Self, String> {
        // SAFETY: the file has the name of Steam's library, and is beside the
        // game's program or in the SDK its developer names. Loading it runs its
        // initialisers, as linking it would.
        let library = unsafe { Library::new(path) }.map_err(|error| error.to_string())?;
        // SAFETY: the signatures are those Valve documents for it.
        let call = unsafe { Functions::load(&library) }?;
        Ok(Self {
            call,
            library: ManuallyDrop::new(library),
        })
    }

    /// Whether Steam starts the game in place of this process.
    pub(super) fn restarts_through_steam(&self, app: u32) -> bool {
        // SAFETY: may be called before Steam is started.
        unsafe { (self.call.restart)(app) }
    }

    /// Connect to the Steam that runs on this computer.
    pub(super) fn start(self) -> Result<Api, String> {
        let mut message: ErrorText = [0; 1024];
        // SAFETY: `message` is as long as `SteamErrMsg`.
        let result = unsafe { (self.call.init)(&mut message) };
        if result != 0 {
            message[message.len() - 1] = 0;
            // SAFETY: it ends in a zero, made sure of above.
            let said = unsafe { CStr::from_ptr(message.as_ptr()) }.to_string_lossy();
            return Err(match (result, said.is_empty()) {
                // `k_ESteamAPIInitResult_NoSteamClient`
                (2, _) => "Steam is not running".to_owned(),
                (_, false) => said.into_owned(),
                (_, true) => format!("Steam did not start (result {result})"),
            });
        }
        // SAFETY: Steam is started; the manual dispatch is chosen before
        // anything is dispatched.
        let started = unsafe {
            (self.call.dispatch_init)();
            Interfaces::of(&self.library)
        };
        match started {
            Ok(interfaces) => Ok(Api {
                // SAFETY: Steam is started.
                pipe: unsafe { (self.call.pipe)() },
                call: self.call,
                _library: self.library,
                interfaces,
            }),
            Err(error) => {
                // SAFETY: it was started, and nothing holds an interface.
                unsafe { (self.call.shutdown)() };
                Err(error)
            }
        }
    }
}

struct Interfaces {
    user: Interface,
    friends: Interface,
    apps: Interface,
    utils: Interface,
    stats: Interface,
    storage: Interface,
    lobbies: Interface,
    messages: Interface,
    net_utils: Interface,
}

impl Interfaces {
    /// # Safety
    /// `library` is Steam's, and Steam is started.
    unsafe fn of(library: &Library) -> Result<Self, String> {
        // SAFETY: the caller's.
        let interface = |name, oldest| unsafe { interface(library, name, oldest) };
        Ok(Self {
            user: interface("User", 23)?,
            friends: interface("Friends", 17)?,
            apps: interface("Apps", 8)?,
            utils: interface("Utils", 10)?,
            stats: interface("UserStats", 13)?,
            storage: interface("RemoteStorage", 16)?,
            lobbies: interface("Matchmaking", 9)?,
            messages: interface("NetworkingMessages_SteamAPI", 2)?,
            net_utils: interface("NetworkingUtils_SteamAPI", 4)?,
        })
    }
}

/// Steam, started. Dropped, it is shut down.
pub(super) struct Api {
    call: Functions,
    _library: ManuallyDrop<Library>,
    interfaces: Interfaces,
    pipe: i32,
}

// SAFETY: Steam's interfaces belong to the process and Valve documents its
// functions as callable from any thread. The one exception, the dispatch of
// callbacks, is only reached through `news`, which its one caller serialises.
unsafe impl Send for Api {}
// SAFETY: as above.
unsafe impl Sync for Api {}

impl Drop for Api {
    fn drop(&mut self) {
        // SAFETY: it was started, and this is the only owner of the interfaces.
        unsafe { (self.call.shutdown)() };
    }
}

/// `text` as Steam takes it. A name with a zero in it names nothing.
fn text(text: &str) -> Option<CString> {
    CString::new(text).ok()
}

/// # Safety
/// `text` is null or ends in a zero, and stays while this copies it.
unsafe fn owned(text: Text) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: the caller's.
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

// SAFETY, for every call below: Steam is started for as long as `self` lives,
// each interface goes to its own functions, texts end in a zero, and what a
// function writes to is a local of the type it documents.
#[expect(clippy::undocumented_unsafe_blocks, reason = "said once above")]
impl Api {
    pub(super) fn steam_id(&self) -> u64 {
        unsafe { (self.call.steam_id)(self.interfaces.user) }
    }

    pub(super) fn player_name(&self) -> String {
        unsafe { owned((self.call.persona_name)(self.interfaces.friends)) }
    }

    pub(super) fn language(&self) -> String {
        unsafe { owned((self.call.language)(self.interfaces.apps)) }
    }

    pub(super) fn overlay_enabled(&self) -> bool {
        unsafe { (self.call.overlay_enabled)(self.interfaces.utils) }
    }

    pub(super) fn open_overlay(&self, page: &str) {
        if let Some(page) = text(page) {
            unsafe { (self.call.open_overlay)(self.interfaces.friends, page.as_ptr()) }
        }
    }

    pub(super) fn open_web_page(&self, address: &str) {
        if let Some(address) = text(address) {
            // 0: in a tab among the others.
            unsafe { (self.call.open_web_page)(self.interfaces.friends, address.as_ptr(), 0) }
        }
    }

    /// Whether the player has `name`; `None` when the app has no such
    /// achievement.
    pub(super) fn achievement(&self, name: &str) -> Option<bool> {
        let name = text(name)?;
        let mut has = false;
        unsafe { (self.call.get_achievement)(self.interfaces.stats, name.as_ptr(), &mut has) }
            .then_some(has)
    }

    pub(super) fn set_achievement(&self, name: &str, has: bool) -> bool {
        let set = match has {
            true => self.call.set_achievement,
            false => self.call.clear_achievement,
        };
        text(name).is_some_and(|name| unsafe { set(self.interfaces.stats, name.as_ptr()) })
    }

    pub(super) fn show_progress(&self, name: &str, current: u32, goal: u32) -> bool {
        text(name).is_some_and(|name| unsafe {
            (self.call.show_progress)(self.interfaces.stats, name.as_ptr(), current, goal)
        })
    }

    pub(super) fn int_stat(&self, name: &str) -> Option<i32> {
        let name = text(name)?;
        let mut value = 0;
        unsafe { (self.call.get_int)(self.interfaces.stats, name.as_ptr(), &mut value) }
            .then_some(value)
    }

    pub(super) fn set_int_stat(&self, name: &str, value: i32) -> bool {
        text(name).is_some_and(|name| unsafe {
            (self.call.set_int)(self.interfaces.stats, name.as_ptr(), value)
        })
    }

    pub(super) fn float_stat(&self, name: &str) -> Option<f32> {
        let name = text(name)?;
        let mut value = 0.0;
        unsafe { (self.call.get_float)(self.interfaces.stats, name.as_ptr(), &mut value) }
            .then_some(value)
    }

    pub(super) fn set_float_stat(&self, name: &str, value: f32) -> bool {
        text(name).is_some_and(|name| unsafe {
            (self.call.set_float)(self.interfaces.stats, name.as_ptr(), value)
        })
    }

    /// Send the achievements and stats that changed.
    pub(super) fn store_stats(&self) -> bool {
        unsafe { (self.call.store_stats)(self.interfaces.stats) }
    }

    /// What happened since the last call. One thread at a time.
    pub(super) fn news(&self) -> Vec<News> {
        let mut news = Vec::new();
        unsafe { (self.call.dispatch_run)(self.pipe) };
        loop {
            let mut message = CallbackMessage {
                user: 0,
                callback: 0,
                data: std::ptr::null(),
                len: 0,
            };
            if !unsafe { (self.call.dispatch_next)(self.pipe, &mut message) } {
                return news;
            }
            let data = match (message.data.is_null(), usize::try_from(message.len)) {
                // The data is Steam's until the message is freed below.
                (false, Ok(len)) => unsafe { std::slice::from_raw_parts(message.data, len) },
                _ => &[],
            };
            news.extend(match message.callback {
                CALL_COMPLETED => self.answer(data),
                callback => read_news(callback, data),
            });
            unsafe { (self.call.dispatch_free)(self.pipe) };
        }
    }
}

fn read_news(callback: c_int, data: &[u8]) -> Option<News> {
    match callback {
        OVERLAY_ACTIVATED => Some(News::Overlay {
            open: *data.first()? != 0,
        }),
        STATS_STORED => match i32::from_ne_bytes(data.get(8..12)?.try_into().ok()?) {
            RESULT_OK => None,
            RESULT_INVALID => Some(News::StatsRefused(
                "a value breaks a rule set for the stat on the partner site, and Steam put back \
                 the old one"
                    .to_owned(),
            )),
            result => Some(News::StatsRefused(format!("Steam's result {result}"))),
        },
        JOIN_REQUESTED => Some(News::Invited {
            lobby: u64::from_ne_bytes(data.get(..8)?.try_into().ok()?),
        }),
        PEER_KNOCKED => Some(News::Knocked {
            player: net::player(data)?,
        }),
        _ => None,
    }
}

#[expect(clippy::undocumented_unsafe_blocks, reason = "as for the calls above")]
impl super::cloud::Storage for Api {
    fn enabled(&self) -> bool {
        unsafe {
            (self.call.cloud_for_account)(self.interfaces.storage)
                && (self.call.cloud_for_app)(self.interfaces.storage)
        }
    }

    fn files(&self) -> Vec<String> {
        let count = unsafe { (self.call.file_count)(self.interfaces.storage) };
        (0..count)
            .map(|index| {
                let mut size = 0;
                unsafe {
                    owned((self.call.file_name)(
                        self.interfaces.storage,
                        index,
                        &mut size,
                    ))
                }
            })
            .collect()
    }

    fn time(&self, name: &str) -> u64 {
        text(name)
            .map(|name| unsafe { (self.call.file_time)(self.interfaces.storage, name.as_ptr()) })
            .and_then(|time| u64::try_from(time).ok())
            .unwrap_or_default()
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let name = text(name)?;
        let size = unsafe { (self.call.file_size)(self.interfaces.storage, name.as_ptr()) };
        let mut bytes = vec![0; usize::try_from(size).ok().filter(|size| *size > 0)?];
        let read = unsafe {
            (self.call.file_read)(
                self.interfaces.storage,
                name.as_ptr(),
                bytes.as_mut_ptr().cast(),
                size,
            )
        };
        (read == size).then_some(bytes)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> bool {
        let (Some(name), Ok(size)) = (text(name), i32::try_from(bytes.len())) else {
            return false;
        };
        unsafe {
            (self.call.file_write)(
                self.interfaces.storage,
                name.as_ptr(),
                bytes.as_ptr().cast(),
                size,
            )
        }
    }

    fn delete(&self, name: &str) -> bool {
        text(name).is_some_and(|name| unsafe {
            (self.call.file_delete)(self.interfaces.storage, name.as_ptr())
        })
    }
}
