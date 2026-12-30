//! A stand-in for Steam's library, for the tests: the same functions, written
//! for this repository from their public documentation, over a Steam that is a
//! few variables. The tests compile it with `rustc` and load it as the game
//! loads Steam's own (`src/game/tests.rs`).

#![crate_type = "cdylib"]
#![allow(non_snake_case)]

use std::collections::BTreeMap;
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
    76_561_197_960_287_930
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
