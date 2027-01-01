//! A game with Steam from its start to its end, over a stand-in for Steam's
//! library (`tests/stand_in/steam_api.rs`), and without Steam.

use std::ffi::{CStr, c_char, c_int};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use engine_backend::scene::game_process::{GameProcess, GameStart};
use engine_fs::virtual_fs;
use libloading::Library;
use pulsar_events::gamma::{DynValue, SubscribeOptions};
use pulsar_events::{EventHub, FlushPoint};

mod online;

use super::client::{self, with_steam};
use super::events::OVERLAY_CHANGED;
use super::script::Steam as _;
use crate::settings::GameSettings;

/// Compile the stand-in into `folder`.
fn stand_in(folder: &Path) -> PathBuf {
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand_in/steam_api.rs");
    let name = format!(
        "{}steam_stand_in{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    );
    let library = folder.join(name);
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let made = Command::new(rustc)
        .args(["--edition", "2024", source, "-o"])
        .arg(&library)
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    library
}

/// The test's own view of the stand-in the game has loaded.
struct Behind(Library);

impl Behind {
    fn log(&self) -> Vec<String> {
        // SAFETY: the stand-in declares it so.
        let text = unsafe {
            let log = self
                .0
                .get::<unsafe extern "C" fn() -> *const c_char>("stand_in_log")
                .unwrap();
            CStr::from_ptr(log())
        };
        let text = text.to_str().unwrap();
        text.lines().map(str::to_owned).collect()
    }

    fn member(&self, player: u64) {
        // SAFETY: the stand-in declares it so.
        unsafe {
            let member = self
                .0
                .get::<unsafe extern "C" fn(u64)>("stand_in_member")
                .unwrap();
            member(player);
        }
    }

    fn mail(&self, from: u64, data: &[u8]) {
        // SAFETY: the stand-in declares it so, and copies the data.
        unsafe {
            let mail = self
                .0
                .get::<unsafe extern "C" fn(u64, *const u8, usize)>("stand_in_mail")
                .unwrap();
            mail(from, data.as_ptr(), data.len());
        }
    }

    fn says(&self, callback: c_int, data: &[u8]) {
        // SAFETY: the stand-in declares it so, and copies the data.
        unsafe {
            let news = self
                .0
                .get::<unsafe extern "C" fn(c_int, *const u8, usize)>("stand_in_news")
                .unwrap();
            news(callback, data.as_ptr(), data.len());
        }
    }
}

/// One test, since the connection is the process's.
#[test]
fn a_game_has_steam_from_its_start_to_its_end() {
    let folder = tempfile::tempdir().unwrap();
    let saves = folder.path().join("saves");
    let library = stand_in(folder.path());
    let mut settings = GameSettings {
        app_id: "480".into(),
        ..GameSettings::default()
    };
    let game = GameProcess {
        saves: &saves,
        packaged: true,
    };

    // No library, a file that is none, and no Steam: the game goes on.
    let nothing = folder.path().join("missing.so");
    let text = folder.path().join("text.so");
    virtual_fs::write_file(&text, b"no library").unwrap();
    for file in [&nothing, &text] {
        let started = client::start_with(file, 480, &settings, &game);
        assert_eq!(started, GameStart::Continue);
    }
    assert!(!with_steam("", |_| true));
    assert!(!with_steam("unlock it", |steam| steam.unlock("WIN")));
    online::without_steam();

    // SAFETY: the file made above.
    let steam = Behind(unsafe { Library::new(&library) }.unwrap());

    // Started again by Steam: nothing else is started.
    settings.through_steam = true;
    let started = client::start_with(&library, 480, &settings, &game);
    assert_eq!(started, GameStart::Leave);
    assert_eq!(steam.log(), ["restart 480"]);
    settings.through_steam = false;

    virtual_fs::create_dir_all(&saves).unwrap();
    virtual_fs::write_file(&saves.join("Auto.save"), b"one").unwrap();
    let started = client::start_with(&library, 480, &settings, &game);
    assert_eq!(started, GameStart::Continue);
    assert_eq!(steam.log(), ["init"]);
    with_steam("", |steam| {
        assert_eq!(steam.player_name(), "Player");
        assert_eq!(steam.player_id(), "76561197960287930");
        assert_eq!(steam.language(), "english");
        assert!(steam.overlay_enabled());
        steam.open_overlay("Achievements");
        steam.open_web_page("https://x.test/");
    });
    assert_eq!(
        steam.log(),
        ["overlay Achievements", "page https://x.test/ 0"]
    );

    achievements_and_stats(&steam);
    the_overlay(&steam);
    online::a_hosted_game(&steam);
    online::a_joined_game(&steam);

    // A save is deleted with its copy, and one that is lost comes back.
    virtual_fs::write_file(&saves.join("Two.save"), b"two").unwrap();
    client::save_written(&saves, "Two.save");
    virtual_fs::delete_path(&saves.join("Auto.save")).unwrap();
    client::save_deleted(&saves, "Auto.save");
    virtual_fs::delete_path(&saves.join("Two.save")).unwrap();
    client::stop();
    assert_eq!(
        steam.log(),
        ["stored", "shutdown"],
        "a stat was not sent yet"
    );
    client::start_with(&library, 480, &settings, &game);
    assert!(!virtual_fs::is_file(&saves.join("Auto.save")));
    assert_eq!(
        virtual_fs::read_file(&saves.join("Two.save")).unwrap(),
        b"two"
    );
    client::stop();
    assert!(!with_steam("", |_| true));
}

fn achievements_and_stats(behind: &Behind) {
    with_steam("", |steam| {
        assert!(!steam.unlock("NONE"));
        assert!(!steam.is_unlocked("WIN"));
        assert!(steam.unlock("WIN") && steam.is_unlocked("WIN"));
        // Asked every tick, it is sent once.
        assert!(steam.unlock("WIN"));
        assert_eq!(behind.log(), ["achieved WIN", "stored"]);
        assert!(steam.lock("WIN") && !steam.is_unlocked("WIN"));
        assert_eq!(behind.log(), ["cleared WIN", "stored"]);

        assert!(steam.show_progress("WIN", 25, 100));
        assert!(!steam.show_progress("WIN", 100, 100));
        assert!(!steam.show_progress("WIN", -1, 100));
        assert_eq!(behind.log(), ["progress WIN 25/100"]);

        assert!(steam.set_int_stat("kills", 3));
        assert_eq!(steam.int_stat("kills"), 3);
        assert!(!steam.set_int_stat("kills", i64::MAX));
        assert!(!steam.set_int_stat("no\0ne", 1));
        assert!(!steam.set_float_stat("kills", 1.0));
        // Not sent at once.
        assert_eq!(behind.log(), Vec::<String>::new());
    });
}

fn the_overlay(behind: &Behind) {
    let hub = EventHub::default();
    pulsar_world_registry::register_component_events(&hub).unwrap();
    let id = hub.descriptor_by_name(OVERLAY_CHANGED).unwrap().id;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hears = Arc::clone(&heard);
    let _listening = hub
        .bus()
        .subscribe_dyn(id, SubscribeOptions::default(), move |event| {
            hears.lock().unwrap().push(event.fields.clone());
        });
    // `UserStatsStored_t` with a refused stat; one that is cut short; one that
    // the game does not know; the overlay opening.
    behind.says(1102, &[0, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0]);
    behind.says(331, &[]);
    behind.says(9999, &[1, 2, 3]);
    behind.says(331, &[1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    client::tick(&hub);
    assert!(with_steam("", |steam| steam.overlay_open()));
    behind.says(331, &[0; 12]);
    client::tick(&hub);
    assert!(!with_steam("", |steam| steam.overlay_open()));
    hub.flush(FlushPoint::AfterScripts);
    let heard = heard.lock().unwrap();
    assert_eq!(
        *heard,
        [vec![DynValue::Bool(true)], vec![DynValue::Bool(false)]]
    );
}
