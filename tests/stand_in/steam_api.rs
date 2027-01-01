//! A stand-in for Steam's library, for the tests: the same functions, written
//! for this repository from their public documentation, over a Steam that is a
//! few variables. The tests compile it with `rustc` and load it as the game
//! loads Steam's own (`src/game/tests.rs`).

#![crate_type = "cdylib"]
#![allow(non_snake_case)]

use std::collections::{BTreeMap, VecDeque};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::{LazyLock, Mutex};

type Interface = *mut c_void;
type Text = *const c_char;

#[derive(Default)]
struct Steam {
    /// What the game did, which the test reads.
    log: Vec<String>,
    achieved: bool,
    kills: i32,
    files: BTreeMap<String, Vec<u8>>,
    news: Vec<(c_int, Vec<u8>)>,
    /// The one lobby's texts and members, and what the calls are answered with.
    texts: BTreeMap<String, String>,
    members: Vec<u64>,
    answers: BTreeMap<u64, (c_int, Vec<u8>)>,
    /// Datagrams from other players.
    mail: VecDeque<(u64, Vec<u8>)>,
    /// What the message handed out last, and the text, point to.
    current: Vec<u8>,
    text: CString,
}

static STEAM: LazyLock<Mutex<Steam>> = LazyLock::new(Default::default);

fn with<R>(work: impl FnOnce(&mut Steam) -> R) -> R {
    work(&mut STEAM.lock().unwrap())
}

fn read(text: Text) -> String {
    unsafe { CStr::from_ptr(text) }.to_str().unwrap().to_owned()
}

/// The interfaces are told apart by these addresses.
const USER: usize = 0x10;
const FRIENDS: usize = 0x20;
const APPS: usize = 0x30;
const UTILS: usize = 0x40;
const STATS: usize = 0x50;
const STORAGE: usize = 0x60;
const LOBBIES: usize = 0x70;
const MESSAGES: usize = 0x80;
const NET_UTILS: usize = 0x90;

const PLAYER: u64 = 76_561_197_960_287_930;
const LOBBY: u64 = 109_775_240_000_000_001;

fn is(interface: Interface, expected: usize) {
    if interface as usize != expected {
        eprintln!("the wrong interface: {interface:?}, not {expected:#x}");
        std::process::abort();
    }
}

macro_rules! accessors {
    ($($name:ident = $interface:ident)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name() -> Interface { $interface as Interface }
    )*};
}
accessors! {
    SteamAPI_SteamUser_v023 = USER
    SteamAPI_SteamFriends_v018 = FRIENDS
    SteamAPI_SteamApps_v009 = APPS
    SteamAPI_SteamUtils_v011 = UTILS
    SteamAPI_SteamUserStats_v013 = STATS
    SteamAPI_SteamRemoteStorage_v016 = STORAGE
    SteamAPI_SteamMatchmaking_v009 = LOBBIES
    SteamAPI_SteamNetworkingMessages_SteamAPI_v002 = MESSAGES
    SteamAPI_SteamNetworkingUtils_SteamAPI_v004 = NET_UTILS
}

/// The log so far, a line each; it starts over.
#[unsafe(no_mangle)]
extern "C" fn stand_in_log() -> Text {
    with(|steam| {
        steam.text = CString::new(std::mem::take(&mut steam.log).join("\n")).unwrap();
        steam.text.as_ptr()
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn stand_in_news(callback: c_int, data: *const u8, len: usize) {
    let data = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();
    with(|steam| steam.news.push((callback, data)));
}

/// Steam runs when the environment names app 480.
#[unsafe(no_mangle)]
unsafe extern "C" fn SteamAPI_InitFlat(message: *mut [c_char; 1024]) -> c_int {
    if std::env::var("SteamAppId").as_deref() == Ok("480") {
        with(|steam| steam.log.push("init".into()));
        return 0;
    }
    for (index, byte) in b"no such app\0".iter().enumerate() {
        unsafe { (*message)[index] = *byte as c_char };
    }
    1
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_Shutdown() {
    with(|steam| steam.log.push("shutdown".into()));
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_RestartAppIfNecessary(app: u32) -> bool {
    with(|steam| steam.log.push(format!("restart {app}")));
    true
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_GetHSteamPipe() -> i32 {
    7
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ManualDispatch_Init() {}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ManualDispatch_RunFrame(pipe: i32) {
    assert_eq!(pipe, 7);
}

#[repr(C)]
struct CallbackMessage {
    user: i32,
    callback: c_int,
    data: *const u8,
    len: c_int,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn SteamAPI_ManualDispatch_GetNextCallback(
    _pipe: i32,
    message: *mut CallbackMessage,
) -> bool {
    with(|steam| {
        // As Steam: none is given before the last was freed.
        assert!(steam.current.is_empty());
        if steam.news.is_empty() {
            return false;
        }
        let (callback, data) = steam.news.remove(0);
        steam.current = data;
        unsafe {
            (*message).callback = callback;
            (*message).data = steam.current.as_ptr();
            (*message).len = steam.current.len() as c_int;
        }
        true
    })
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ManualDispatch_FreeLastCallback(_pipe: i32) {
    with(|steam| steam.current.clear());
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamUser_GetSteamID(this: Interface) -> u64 {
    is(this, USER);
    PLAYER
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamFriends_GetPersonaName(this: Interface) -> Text {
    is(this, FRIENDS);
    c"Player".as_ptr()
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamFriends_ActivateGameOverlay(this: Interface, page: Text) {
    is(this, FRIENDS);
    with(|steam| steam.log.push(format!("overlay {}", read(page))));
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamFriends_ActivateGameOverlayToWebPage(
    this: Interface,
    address: Text,
    mode: c_int,
) {
    is(this, FRIENDS);
    with(|steam| steam.log.push(format!("page {} {mode}", read(address))));
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamApps_GetCurrentGameLanguage(this: Interface) -> Text {
    is(this, APPS);
    c"english".as_ptr()
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamUtils_IsOverlayEnabled(this: Interface) -> bool {
    is(this, UTILS);
    true
}

/// The app has the achievement `WIN`.
#[unsafe(no_mangle)]
unsafe extern "C" fn SteamAPI_ISteamUserStats_GetAchievement(
    this: Interface,
    name: Text,
    has: *mut bool,
) -> bool {
    is(this, STATS);
    unsafe { *has = with(|steam| steam.achieved) };
    read(name) == "WIN"
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamUserStats_SetAchievement(this: Interface, name: Text) -> bool {
    is(this, STATS);
    with(|steam| {
        steam.achieved = true;
        steam.log.push(format!("achieved {}", read(name)));
    });
    true
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamUserStats_ClearAchievement(this: Interface, name: Text) -> bool {
    is(this, STATS);
    with(|steam| {
        steam.achieved = false;
        steam.log.push(format!("cleared {}", read(name)));
    });
    true
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamUserStats_IndicateAchievementProgress(
    this: Interface,
    name: Text,
    current: u32,
    goal: u32,
) -> bool {
    is(this, STATS);
    with(|steam| {
        steam
            .log
            .push(format!("progress {} {current}/{goal}", read(name)));
    });
    true
}

/// The app has the whole-number stat `kills` and no decimal one.
#[unsafe(no_mangle)]
unsafe extern "C" fn SteamAPI_ISteamUserStats_GetStatInt32(
    this: Interface,
    name: Text,
    value: *mut i32,
) -> bool {
    is(this, STATS);
    unsafe { *value = with(|steam| steam.kills) };
    read(name) == "kills"
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamUserStats_GetStatFloat(
    this: Interface,
    _name: Text,
    _value: *mut f32,
) -> bool {
    is(this, STATS);
    false
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamUserStats_SetStatInt32(
    this: Interface,
    name: Text,
    value: i32,
) -> bool {
    is(this, STATS);
    with(|steam| steam.kills = value);
    read(name) == "kills"
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamUserStats_SetStatFloat(
    this: Interface,
    _name: Text,
    _value: f32,
) -> bool {
    is(this, STATS);
    false
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamUserStats_StoreStats(this: Interface) -> bool {
    is(this, STATS);
    with(|steam| steam.log.push("stored".into()));
    true
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamRemoteStorage_IsCloudEnabledForAccount(this: Interface) -> bool {
    is(this, STORAGE);
    true
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamRemoteStorage_IsCloudEnabledForApp(this: Interface) -> bool {
    is(this, STORAGE);
    true
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamRemoteStorage_GetFileCount(this: Interface) -> i32 {
    is(this, STORAGE);
    with(|steam| steam.files.len() as i32)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn SteamAPI_ISteamRemoteStorage_GetFileNameAndSize(
    this: Interface,
    index: c_int,
    size: *mut i32,
) -> Text {
    is(this, STORAGE);
    with(|steam| {
        let (name, bytes) = steam.files.iter().nth(index as usize).unwrap();
        unsafe { *size = bytes.len() as i32 };
        steam.text = CString::new(name.as_str()).unwrap();
        steam.text.as_ptr()
    })
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamRemoteStorage_GetFileSize(this: Interface, name: Text) -> i32 {
    is(this, STORAGE);
    with(|steam| steam.files.get(&read(name)).map_or(0, Vec::len) as i32)
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamRemoteStorage_GetFileTimestamp(this: Interface, _name: Text) -> i64 {
    is(this, STORAGE);
    1
}

#[unsafe(no_mangle)]
unsafe extern "C" fn SteamAPI_ISteamRemoteStorage_FileRead(
    this: Interface,
    name: Text,
    data: *mut u8,
    len: i32,
) -> i32 {
    is(this, STORAGE);
    with(|steam| {
        let bytes = &steam.files[&read(name)];
        let len = bytes.len().min(len as usize);
        unsafe { data.copy_from_nonoverlapping(bytes.as_ptr(), len) };
        len as i32
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn SteamAPI_ISteamRemoteStorage_FileWrite(
    this: Interface,
    name: Text,
    data: *const u8,
    len: i32,
) -> bool {
    is(this, STORAGE);
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) }.to_vec();
    with(|steam| steam.files.insert(read(name).to_lowercase(), bytes));
    true
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamRemoteStorage_FileDelete(this: Interface, name: Text) -> bool {
    is(this, STORAGE);
    with(|steam| steam.files.remove(&read(name)).is_some())
}

/// Another player is in the lobby, or the owner of the one to be joined.
#[unsafe(no_mangle)]
extern "C" fn stand_in_member(player: u64) {
    with(|steam| steam.members.push(player));
}

#[unsafe(no_mangle)]
unsafe extern "C" fn stand_in_mail(from: u64, data: *const u8, len: usize) {
    let data = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();
    with(|steam| steam.mail.push_back((from, data)));
}

/// Answer a new call with `data`, of the kind `callback`, as Steam does.
fn ask(callback: c_int, data: Vec<u8>) -> u64 {
    with(|steam| {
        let call = steam.answers.len() as u64 + 1;
        let mut completed = call.to_ne_bytes().to_vec();
        completed.extend(callback.to_ne_bytes());
        completed.extend((data.len() as u32).to_ne_bytes());
        steam.news.push((703, completed));
        steam.answers.insert(call, (callback, data));
        call
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn SteamAPI_ManualDispatch_GetAPICallResult(
    _pipe: i32,
    call: u64,
    to: *mut c_void,
    len: c_int,
    expected: c_int,
    failed: *mut bool,
) -> bool {
    with(|steam| {
        let (callback, data) = &steam.answers[&call];
        assert_eq!((*callback, data.len() as c_int), (expected, len));
        unsafe {
            to.cast::<u8>()
                .copy_from_nonoverlapping(data.as_ptr(), data.len());
            *failed = false;
        }
        true
    })
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_CreateLobby(
    this: Interface,
    kind: c_int,
    members: c_int,
) -> u64 {
    is(this, LOBBIES);
    with(|steam| {
        steam.log.push(format!("lobby {kind} for {members}"));
        steam.members = vec![PLAYER];
        steam.texts.clear();
    });
    let mut data = 1i32.to_ne_bytes().to_vec();
    if cfg!(windows) {
        data.extend([0; 4]);
    }
    data.extend(LOBBY.to_ne_bytes());
    ask(513, data)
}

/// Any lobby but the one there is, is gone.
#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_JoinLobby(this: Interface, lobby: u64) -> u64 {
    is(this, LOBBIES);
    with(|steam| steam.members.push(PLAYER));
    let mut data = lobby.to_ne_bytes().to_vec();
    data.extend([0; 8]);
    data.extend(if lobby == LOBBY { 1i32 } else { 2 }.to_ne_bytes());
    if cfg!(windows) {
        data.extend([0; 4]);
    }
    ask(504, data)
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_LeaveLobby(this: Interface, lobby: u64) {
    is(this, LOBBIES);
    assert_eq!(lobby, LOBBY);
    with(|steam| {
        steam.log.push("left".into());
        steam.members.clear();
    });
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_RequestLobbyList(this: Interface) -> u64 {
    is(this, LOBBIES);
    ask(510, 1u32.to_ne_bytes().to_vec())
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_AddRequestLobbyListStringFilter(
    this: Interface,
    key: Text,
    value: Text,
    how: c_int,
) {
    is(this, LOBBIES);
    with(|steam| {
        steam
            .log
            .push(format!("where {} {how} {}", read(key), read(value)));
    });
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_AddRequestLobbyListResultCountFilter(
    this: Interface,
    most: c_int,
) {
    is(this, LOBBIES);
    with(|steam| steam.log.push(format!("most {most}")));
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_AddRequestLobbyListDistanceFilter(
    this: Interface,
    distance: c_int,
) {
    is(this, LOBBIES);
    assert_eq!(distance, 3);
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_GetLobbyByIndex(this: Interface, index: c_int) -> u64 {
    is(this, LOBBIES);
    if index == 0 { LOBBY } else { 0 }
}

/// Whoever came first.
#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_GetLobbyOwner(this: Interface, _lobby: u64) -> u64 {
    is(this, LOBBIES);
    with(|steam| steam.members.first().copied().unwrap_or(0))
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_GetNumLobbyMembers(this: Interface, _lobby: u64) -> c_int {
    is(this, LOBBIES);
    with(|steam| steam.members.len() as c_int)
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_GetLobbyMemberByIndex(
    this: Interface,
    _lobby: u64,
    index: c_int,
) -> u64 {
    is(this, LOBBIES);
    with(|steam| steam.members[index as usize])
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_GetLobbyData(
    this: Interface,
    _lobby: u64,
    key: Text,
) -> Text {
    is(this, LOBBIES);
    with(|steam| {
        let value = steam.texts.get(&read(key)).cloned().unwrap_or_default();
        steam.text = CString::new(value).unwrap();
        steam.text.as_ptr()
    })
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamMatchmaking_SetLobbyData(
    this: Interface,
    lobby: u64,
    key: Text,
    value: Text,
) -> bool {
    is(this, LOBBIES);
    assert_eq!(lobby, LOBBY);
    with(|steam| steam.texts.insert(read(key), read(value)));
    true
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamFriends_ActivateGameOverlayInviteDialog(this: Interface, lobby: u64) {
    is(this, FRIENDS);
    assert_eq!(lobby, LOBBY);
    with(|steam| steam.log.push("invite".into()));
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamNetworkingUtils_InitRelayNetworkAccess(this: Interface) {
    is(this, NET_UTILS);
}

/// The kind, the length and the number of an account, in 136 bytes.
type Identity = [u8; 136];

fn account(identity: *const Identity) -> u64 {
    let identity = unsafe { *identity };
    assert_eq!(identity[..8], [16, 0, 0, 0, 8, 0, 0, 0]);
    u64::from_ne_bytes(identity[8..16].try_into().unwrap())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn SteamAPI_ISteamNetworkingMessages_SendMessageToUser(
    this: Interface,
    to: *const Identity,
    data: *const u8,
    len: u32,
    flags: c_int,
    channel: c_int,
) -> c_int {
    is(this, MESSAGES);
    assert_eq!((flags, channel), (33, 0));
    let data = unsafe { std::slice::from_raw_parts(data, len as usize) };
    let line = format!("to {}: {}", account(to), String::from_utf8_lossy(data));
    with(|steam| steam.log.push(line));
    1
}

#[repr(C)]
struct Message {
    data: *mut u8,
    len: c_int,
    connection: u32,
    from: Identity,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn SteamAPI_ISteamNetworkingMessages_ReceiveMessagesOnChannel(
    this: Interface,
    _channel: c_int,
    messages: *mut *mut Message,
    most: c_int,
) -> c_int {
    is(this, MESSAGES);
    assert_eq!(most, 1);
    let Some((player, data)) = with(|steam| steam.mail.pop_front()) else {
        return 0;
    };
    let mut from = [0; 136];
    from[0] = 16;
    from[4] = 8;
    from[8..16].copy_from_slice(&player.to_ne_bytes());
    let message = Message {
        len: data.len() as c_int,
        data: Box::into_raw(data.into_boxed_slice()).cast(),
        connection: 0,
        from,
    };
    unsafe { *messages = Box::into_raw(Box::new(message)) };
    1
}

#[unsafe(no_mangle)]
unsafe extern "C" fn SteamAPI_SteamNetworkingMessage_t_Release(message: *mut Message) {
    unsafe {
        let message = Box::from_raw(message);
        let data = std::ptr::slice_from_raw_parts_mut(message.data, message.len as usize);
        drop(Box::from_raw(data));
    }
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamNetworkingMessages_AcceptSessionWithUser(
    this: Interface,
    player: *const Identity,
) -> bool {
    is(this, MESSAGES);
    let line = format!("accept {}", account(player));
    with(|steam| steam.log.push(line));
    true
}

#[unsafe(no_mangle)]
extern "C" fn SteamAPI_ISteamNetworkingMessages_CloseSessionWithUser(
    this: Interface,
    player: *const Identity,
) -> bool {
    is(this, MESSAGES);
    let line = format!("hang up {}", account(player));
    with(|steam| steam.log.push(line));
    true
}
