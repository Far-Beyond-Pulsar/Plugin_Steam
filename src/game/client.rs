//! The game's connection to Steam, from before its window opens until its last
//! save is written.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

use engine_backend::scene::game_process::{GameProcess, GameStart};
use engine_fs::virtual_fs;
use pulsar_events::EventHub;

use super::api::{Api, Loaded, News};
use super::cloud::CloudSaves;
use super::script::Steam;
use crate::library::{self, Library};
use crate::settings::GameSettings;

/// How often changed stats are sent at most: Valve asks for minutes between
/// calls. An unlocked achievement is sent at once.
const SEND_STATS_EVERY: Duration = Duration::from_secs(60);

/// How many different things that scripts asked in vain are logged.
const MOST_NOTED: usize = 64;

/// The connection, while there is one.
static STEAM: RwLock<Option<Client>> = RwLock::new(None);

/// Why a game that uses Steam is not connected to it.
static ABSENT: Mutex<Option<String>> = Mutex::new(None);

/// The saved games in the cloud, while they are kept there. Its own lock: a
/// save being written does not hold up the scripts.
static CLOUD: Mutex<Option<CloudSaves>> = Mutex::new(None);

pub(super) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why the game is not connected to Steam, when it tried.
pub(super) fn why_absent() -> Option<String> {
    locked(&ABSENT).clone()
}

pub(super) struct Client {
    api: Api,
    overlay_open: AtomicBool,
    stats: Mutex<Unsent>,
}

/// Stats that Steam does not have yet.
struct Unsent {
    changed: bool,
    sent: Instant,
}

/// Run `work` with Steam, or say what a game without it answers. `what` is what
/// was to happen, for the log; empty for a question.
pub(super) fn with_steam<R: Default>(what: &str, work: impl FnOnce(&Client) -> R) -> R {
    let steam = STEAM.read().unwrap_or_else(PoisonError::into_inner);
    match &*steam {
        Some(client) => work(client),
        None => {
            if !what.is_empty() && is_news(what) {
                tracing::info!("The game is not connected to Steam, which would now {what}");
            }
            R::default()
        }
    }
}

/// Whether the developer has not been told `what` yet: a script may ask for the
/// same in vain every tick.
fn is_news(what: &str) -> bool {
    static NOTED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let mut noted = locked(&NOTED);
    noted.len() < MOST_NOTED && noted.insert(what.to_owned())
}

/// [`GameProcessRegistration::start`](engine_backend::scene::game_process::GameProcessRegistration).
pub(super) fn start(game: &GameProcess<'_>) -> GameStart {
    let settings = GameSettings::from_project();
    let Some(app) = settings.app() else {
        return GameStart::Continue;
    };
    let Some(file) = find_library(&settings, game.packaged) else {
        tracing::info!("The game runs without Steam: Steam's library is not beside it");
        return GameStart::Continue;
    };
    start_with(&file, app, &settings, game)
}

/// Steam's library beside the program, or in the SDK for a game run from its
/// project.
fn find_library(settings: &GameSettings, packaged: bool) -> Option<PathBuf> {
    let library = Library::of(std::env::consts::OS, std::env::consts::ARCH)?;
    let beside = std::env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.join(library.file)))
        .filter(|file| virtual_fs::is_file(file));
    beside.or_else(|| {
        let sdk = library::sdk(&settings.sdk).filter(|_| !packaged)?;
        library.in_sdk(&sdk)
    })
}

pub(super) fn start_with(
    file: &Path,
    app: u32,
    settings: &GameSettings,
    game: &GameProcess<'_>,
) -> GameStart {
    let library = match Loaded::open(file) {
        Ok(library) => library,
        Err(error) => {
            tracing::warn!(
                "The game runs without Steam: {} was not loaded: {error}",
                file.display()
            );
            return GameStart::Continue;
        }
    };
    if settings.through_steam && game.packaged && library.restarts_through_steam(app) {
        return GameStart::Leave;
    }
    name_app(app);
    let api = match library.start() {
        Ok(api) => api,
        Err(error) => {
            tracing::info!("The game runs without Steam: {error}");
            *locked(&ABSENT) = Some(error);
            return GameStart::Continue;
        }
    };
    tracing::info!(app, "The game is connected to Steam");
    // A game run from its project does not mix its saves with the player's.
    if settings.cloud_saves && game.packaged {
        *locked(&CLOUD) = CloudSaves::open(&api, game.saves, &api.steam_id().to_string());
    }
    *locked(&ABSENT) = None;
    super::sessions::started(std::env::args());
    *STEAM.write().unwrap_or_else(PoisonError::into_inner) = Some(Client {
        api,
        overlay_open: AtomicBool::new(false),
        stats: Mutex::new(Unsent {
            changed: false,
            sent: Instant::now(),
        }),
    });
    GameStart::Continue
}

/// Tell Steam's library which app this is. Steam says so itself when it starts
/// the game; the other way is a `steam_appid.txt` in the working folder, which
/// must not be shipped.
fn name_app(app: u32) {
    for name in ["SteamAppId", "SteamGameId"] {
        if std::env::var_os(name).is_none() {
            // SAFETY: the game has started no thread of its own that reads the
            // environment: there is no tick loop, window or renderer yet.
            unsafe { std::env::set_var(name, app.to_string()) };
        }
    }
}

/// [`GameProcessRegistration::stop`](engine_backend::scene::game_process::GameProcessRegistration).
pub(super) fn stop() {
    *locked(&CLOUD) = None;
    let client = STEAM.write().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(client) = client {
        let changed = locked(&client.stats).changed;
        if changed {
            client.api.store_stats();
        }
        // Dropping it shuts Steam down.
    }
}

/// After the scripts of each tick: tell the game what Steam says, and Steam
/// what the scripts changed.
pub(super) fn tick(hub: &EventHub) {
    with_steam("", |client| {
        for news in client.api.news() {
            match news {
                News::Overlay { open } => {
                    client.overlay_open.store(open, Ordering::Relaxed);
                    super::events::overlay_changed(hub, open);
                }
                News::StatsRefused(why) => {
                    tracing::warn!("Steam did not take the player's stats: {why}");
                }
                News::Answer { call, answer } => {
                    super::sessions::answered(&client.api, call, answer);
                }
                News::Invited { lobby } => super::sessions::invited(lobby),
                News::Knocked { player } => super::sessions::knocked(player),
            }
        }
        super::sessions::tick(&client.api);
        client.send_stats(SEND_STATS_EVERY);
    });
}

impl Client {
    pub(super) fn api(&self) -> &Api {
        &self.api
    }

    /// Send the changed stats, unless some were sent less than `every` ago.
    pub(super) fn send_stats(&self, every: Duration) {
        let mut stats = locked(&self.stats);
        if stats.changed && stats.sent.elapsed() >= every {
            // One that fails is sent again with the next.
            stats.changed = !self.api.store_stats();
            stats.sent = Instant::now();
        }
    }

    fn stat_set(&self, stat: &str, done: bool) -> bool {
        if done {
            locked(&self.stats).changed = true;
        } else if is_news(stat) {
            tracing::warn!(
                "Steam did not take the stat `{stat}`: is it one of the app, of this type?"
            );
        }
        done
    }

    fn set_achievement(&self, name: &str, has: bool) -> bool {
        match self.api.achievement(name) {
            None => {
                if is_news(name) {
                    tracing::warn!("The app has no achievement `{name}` on Steam");
                }
                false
            }
            // A script may ask every tick.
            Some(now) if now == has => true,
            Some(_) => {
                let done = self.api.set_achievement(name, has);
                if done {
                    locked(&self.stats).changed = true;
                    self.send_stats(Duration::ZERO);
                }
                done
            }
        }
    }
}

impl Steam for Client {
    fn player_name(&self) -> String {
        self.api.player_name()
    }

    fn player_id(&self) -> String {
        self.api.steam_id().to_string()
    }

    fn language(&self) -> String {
        self.api.language()
    }

    fn unlock(&self, achievement: &str) -> bool {
        self.set_achievement(achievement, true)
    }

    fn is_unlocked(&self, achievement: &str) -> bool {
        self.api.achievement(achievement).unwrap_or_default()
    }

    fn lock(&self, achievement: &str) -> bool {
        self.set_achievement(achievement, false)
    }

    fn show_progress(&self, achievement: &str, current: i64, goal: i64) -> bool {
        // Steam shows a full count as an unlocked achievement, which it is not.
        match (u32::try_from(current), u32::try_from(goal)) {
            (Ok(current), Ok(goal)) if current < goal => {
                self.api.show_progress(achievement, current, goal)
            }
            _ => false,
        }
    }

    fn int_stat(&self, stat: &str) -> i64 {
        self.api.int_stat(stat).unwrap_or_default().into()
    }

    fn set_int_stat(&self, stat: &str, value: i64) -> bool {
        let done = i32::try_from(value).is_ok_and(|value| self.api.set_int_stat(stat, value));
        self.stat_set(stat, done)
    }

    fn float_stat(&self, stat: &str) -> f64 {
        self.api.float_stat(stat).unwrap_or_default().into()
    }

    fn set_float_stat(&self, stat: &str, value: f64) -> bool {
        self.stat_set(stat, self.api.set_float_stat(stat, value as f32))
    }

    fn overlay_enabled(&self) -> bool {
        self.api.overlay_enabled()
    }

    fn overlay_open(&self) -> bool {
        self.overlay_open.load(Ordering::Relaxed)
    }

    fn open_overlay(&self, page: &str) {
        self.api.open_overlay(page);
    }

    fn open_web_page(&self, address: &str) {
        self.api.open_web_page(address);
    }
}

/// [`SaveFilesRegistration::written`](engine_backend::scene::game_process::SaveFilesRegistration).
pub(super) fn save_written(saves: &Path, name: &str) {
    if let Some(cloud) = &mut *locked(&CLOUD) {
        with_steam("", |client| cloud.written(&client.api, saves, name));
    }
}

/// [`SaveFilesRegistration::deleted`](engine_backend::scene::game_process::SaveFilesRegistration).
pub(super) fn save_deleted(saves: &Path, name: &str) {
    if let Some(cloud) = &mut *locked(&CLOUD) {
        with_steam("", |client| cloud.deleted(&client.api, saves, name));
    }
}
