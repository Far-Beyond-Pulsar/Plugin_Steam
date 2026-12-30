//! The project settings of Steam (`project.steam`): of a game that uses it and
//! of publishing to it.

use engine_state::settings::{
    ConfigManager, ConfigValue, FieldType, NamespaceSchema, SchemaEntry, global_config,
};
#[cfg(feature = "editor")]
use pulsar_platforms::{PlatformFamily, Requirement};
use pulsar_settings::project::TAG_NOT_SHIPPED;

#[cfg(feature = "editor")]
use crate::publish::SYSTEMS;

const NAMESPACE: &str = "project";
/// The settings' owner, and the publisher's id.
pub(crate) const OWNER: &str = "steam";

const APP_ID: &str = "app_id";
const ACCOUNT: &str = "account";
const STEAMCMD: &str = "steamcmd";
const BRANCH: &str = "branch";
const DESCRIPTION: &str = "description";
const PREVIEW: &str = "preview";
const DEPOTS: [&str; 3] = ["windows_depot", "linux_depot", "macos_depot"];
const IN_GAME: &str = "in_game";
const SDK: &str = "sdk";
const CLOUD_SAVES: &str = "cloud_saves";
const THROUGH_STEAM: &str = "start_through_steam";

/// The text saved under `key`, trimmed; empty when there is none.
fn text(config: &ConfigManager, key: &str) -> String {
    config
        .get(NAMESPACE, OWNER, key)
        .ok()
        .and_then(|value| value.as_str().ok().map(|value| value.trim().to_owned()))
        .unwrap_or_default()
}

fn flag(config: &ConfigManager, key: &str, default: bool) -> bool {
    config
        .get(NAMESPACE, OWNER, key)
        .ok()
        .and_then(|value| value.as_bool().ok())
        .unwrap_or(default)
}

/// What the project says of Steam in its game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GameSettings {
    pub app_id: String,
    /// The game uses Steam where it can.
    pub in_game: bool,
    /// The Steamworks SDK's folder; empty: `STEAMWORKS_SDK`.
    pub sdk: String,
    pub cloud_saves: bool,
    /// A game started by its program starts again from Steam.
    pub through_steam: bool,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            app_id: String::new(),
            in_game: true,
            sdk: String::new(),
            cloud_saves: true,
            through_steam: false,
        }
    }
}

impl GameSettings {
    pub(crate) fn from_project() -> Self {
        Self::from_config(global_config())
    }

    fn from_config(config: &ConfigManager) -> Self {
        let default = Self::default();
        Self {
            app_id: text(config, APP_ID),
            in_game: flag(config, IN_GAME, default.in_game),
            sdk: text(config, SDK),
            cloud_saves: flag(config, CLOUD_SAVES, default.cloud_saves),
            through_steam: flag(config, THROUGH_STEAM, default.through_steam),
        }
    }

    /// The app the game is on Steam, when it uses Steam at all.
    pub(crate) fn app(&self) -> Option<u32> {
        id(&self.app_id).filter(|_| self.in_game)
    }
}

/// The project's settings of publishing to Steam, as typed (trimmed).
#[cfg(feature = "editor")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SteamSettings {
    pub app_id: String,
    pub account: String,
    /// Empty: `STEAMCMD`, then `PATH`.
    pub steamcmd: String,
    /// The depot of each of [`SYSTEMS`]; empty: not published.
    pub depots: [String; 3],
    /// The branch the build is set live on; empty: none.
    pub branch: String,
    pub description: String,
    /// Check the build with Steam without uploading it.
    pub preview: bool,
}

/// A Steam app or depot id.
fn id(text: &str) -> Option<u32> {
    text.parse().ok().filter(|id| *id > 0)
}

#[cfg(feature = "editor")]
/// What an account or branch name may hold. Both reach `steamcmd`, where a
/// space or a leading `+` would be read as another command.
fn is_name(text: &str, also: &[char]) -> bool {
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || also.contains(&c))
        && !text.starts_with('-')
}

#[cfg(feature = "editor")]
impl SteamSettings {
    pub(crate) fn from_project() -> Self {
        Self::from_config(global_config())
    }

    fn from_config(config: &ConfigManager) -> Self {
        let text = |key: &str| text(config, key);
        Self {
            app_id: text(APP_ID),
            account: text(ACCOUNT),
            steamcmd: text(STEAMCMD),
            depots: DEPOTS.map(text),
            branch: text(BRANCH),
            description: text(DESCRIPTION),
            preview: flag(config, PREVIEW, false),
        }
    }

    pub(crate) fn app(&self) -> Option<u32> {
        id(&self.app_id)
    }

    /// The depot builds for `family` go to.
    pub(crate) fn depot(&self, family: PlatformFamily) -> Option<u32> {
        let index = SYSTEMS.iter().position(|system| *system == family)?;
        id(&self.depots[index])
    }

    /// What the settings still lack; `steamcmd` is checked beside these.
    pub(crate) fn requirements(&self) -> Vec<Requirement> {
        let mut found = vec![match self.app() {
            Some(app) => Requirement::met("App ID", app.to_string()),
            None => Requirement::missing(
                "App ID",
                "not set",
                "Enter the app's number from the Steamworks partner site",
            ),
        }];

        let bad_depot = self.depots.iter().any(|d| !d.is_empty() && id(d).is_none());
        let any_depot = self.depots.iter().any(|d| id(d).is_some());
        found.push(if bad_depot {
            Requirement::missing(
                "Depots",
                "a depot is not a number",
                "Enter depot ids as numbers",
            )
        } else if !any_depot {
            Requirement::missing(
                "Depots",
                "no depot is set",
                "Enter the depot id for at least one operating system",
            )
        } else {
            Requirement::met("Depots", "set")
        });

        found.push(if self.account.is_empty() {
            Requirement::missing(
                "Account",
                "not set",
                "Enter the Steam account that uploads builds",
            )
        } else if !is_name(&self.account, &['_']) {
            Requirement::missing(
                "Account",
                "not an account name",
                "Use the sign-in name: letters, digits and underscores",
            )
        } else {
            Requirement::met("Account", self.account.clone())
        });

        if self.branch.eq_ignore_ascii_case("default") {
            found.push(Requirement::missing(
                "Branch",
                "a build script cannot set the default branch live",
                "Leave it empty and set the build live on the partner site",
            ));
        } else if !is_name(&self.branch, &['_', '-', '.']) {
            found.push(Requirement::missing(
                "Branch",
                "not a branch name",
                "Use letters, digits, '.', '-' and '_'",
            ));
        }
        found
    }

    /// Where a publish goes, for the confirmation and the list.
    pub(crate) fn destination(&self) -> String {
        let app = match self.app() {
            Some(app) => format!("Steam app {app}"),
            None => "Steam".to_owned(),
        };
        if self.preview {
            format!("{app} (preview: nothing is uploaded)")
        } else if self.branch.is_empty() {
            format!("{app} (not set live)")
        } else {
            format!("{app}, live on branch {}", self.branch)
        }
    }
}

pub(crate) fn register(config: &'static ConfigManager) {
    let text = |label: &str, page: &str, placeholder: &str, description: &str| {
        SchemaEntry::new(description.to_owned(), ConfigValue::String(String::new()))
            .label(label)
            .page(page)
            .field_type(FieldType::TextInput {
                placeholder: Some(placeholder.to_owned()),
                multiline: false,
            })
    };
    let checkbox = |label: &str, page: &str, on: bool, description: &str| {
        SchemaEntry::new(description.to_owned(), ConfigValue::Bool(on))
            .label(label)
            .page(page)
            .field_type(FieldType::Checkbox)
    };
    let depot = |system: &str| {
        text(
            &format!("{system} Depot"),
            "Depots",
            "depot id",
            &format!("The depot {system} builds are uploaded to. Empty: {system} is not published"),
        )
    };
    let schema = NamespaceSchema::new(
        "Steam",
        "Steam in the game, and publishing builds to Steam",
    )
    .setting(
        APP_ID,
        text(
            "App ID",
            "App",
            "480",
            "The game's app id on the Steamworks partner site",
        ),
    )
    .setting(
        IN_GAME,
        checkbox(
            "Use Steam In The Game",
            "Game",
            true,
            "Achievements, stats, the overlay and cloud saves for players who have Steam. Without Steam the game runs as usual. Needs the App ID",
        ),
    )
    .setting(
        CLOUD_SAVES,
        checkbox(
            "Cloud Saves",
            "Game",
            true,
            "Keep a copy of a packaged game's saves in Steam Cloud, for the player's other computers. Set the app's cloud quota on the Steamworks partner site first",
        ),
    )
    .setting(
        THROUGH_STEAM,
        checkbox(
            "Always Start Through Steam",
            "Game",
            false,
            "A packaged game that is not started by Steam closes and starts again from Steam. Players without Steam cannot play it",
        ),
    )
    .setting(
        SDK,
        SchemaEntry::new(
            "The folder of the Steamworks SDK on this machine. Packaging takes Steam's library from it. Empty: the STEAMWORKS_SDK environment variable",
            ConfigValue::String(String::new()),
        )
        .label("Steamworks SDK")
        .page("Game")
        .field_type(FieldType::PathSelector { directory: true })
        .tag(TAG_NOT_SHIPPED),
    )
    .setting(
        ACCOUNT,
        text(
            "Upload Account",
            "App",
            "sign-in name",
            "The Steam account that uploads. Sign it in once on this machine with `steamcmd +login <name> +quit`; no password is stored in the project",
        )
        .tag(TAG_NOT_SHIPPED),
    )
    .setting(
        STEAMCMD,
        text(
            "steamcmd",
            "App",
            "found automatically",
            "Where steamcmd is. Empty: the STEAMCMD environment variable, then PATH",
        )
        .tag(TAG_NOT_SHIPPED),
    )
    .setting(DEPOTS[0], depot("Windows"))
    .setting(DEPOTS[1], depot("Linux"))
    .setting(DEPOTS[2], depot("macOS"))
    .setting(
        BRANCH,
        text(
            "Set Live On Branch",
            "Upload",
            "none",
            "The beta branch an uploaded build is set live on. Empty: the build is uploaded and not set live",
        ),
    )
    .setting(
        DESCRIPTION,
        text(
            "Build Description",
            "Upload",
            "shown in the build list",
            "What the build is called on the partner site. Empty: its profile and platforms",
        ),
    )
    .setting(
        PREVIEW,
        checkbox(
            "Preview Only",
            "Upload",
            false,
            "Have steamcmd go through the build without uploading anything",
        ),
    );
    let _ = config.register(NAMESPACE, OWNER, schema);
}

#[cfg(all(test, feature = "editor"))]
mod tests {
    use super::*;

    fn complete() -> SteamSettings {
        SteamSettings {
            app_id: "480".into(),
            account: "builder_1".into(),
            depots: ["481".into(), String::new(), String::new()],
            ..SteamSettings::default()
        }
    }

    fn missing(settings: &SteamSettings) -> Vec<String> {
        settings
            .requirements()
            .into_iter()
            .filter(Requirement::is_missing)
            .map(|r| r.name)
            .collect()
    }

    #[test]
    fn nothing_filled_in_is_not_configured() {
        assert_eq!(
            missing(&SteamSettings::default()),
            ["App ID", "Depots", "Account"]
        );
        assert!(missing(&complete()).is_empty());
    }

    #[test]
    fn what_steamcmd_would_read_as_a_command_is_refused() {
        let mut settings = complete();
        settings.account = "name +quit".into();
        assert_eq!(missing(&settings), ["Account"]);
        let mut settings = complete();
        settings.branch = "default".into();
        assert_eq!(missing(&settings), ["Branch"]);
        settings.branch = "beta-2".into();
        assert!(missing(&settings).is_empty());
    }

    #[test]
    fn only_operating_systems_with_a_depot_are_published() {
        let settings = complete();
        assert_eq!(settings.depot(PlatformFamily::Windows), Some(481));
        assert_eq!(settings.depot(PlatformFamily::Linux), None);
        assert_eq!(settings.depot(PlatformFamily::Android), None);
    }

    #[test]
    fn the_registered_page_reads_back_as_unconfigured() {
        let config: &'static ConfigManager = Box::leak(Box::new(ConfigManager::new()));
        register(config);
        assert_eq!(SteamSettings::from_config(config), SteamSettings::default());
        assert_eq!(GameSettings::from_config(config), GameSettings::default());
    }

    #[test]
    fn every_setting_of_the_game_is_read() {
        let config: &'static ConfigManager = Box::leak(Box::new(ConfigManager::new()));
        register(config);
        let page = config.owner_handle(NAMESPACE, OWNER).unwrap();
        let set = |key: &str, value: ConfigValue| page.set(key, value).unwrap();
        set(APP_ID, ConfigValue::String(" 480 ".into()));
        set(SDK, ConfigValue::String("sdk".into()));
        set(CLOUD_SAVES, ConfigValue::Bool(false));
        set(THROUGH_STEAM, ConfigValue::Bool(true));
        let read = GameSettings::from_config(config);
        assert_eq!(read.app(), Some(480));
        assert_eq!(
            (read.sdk.as_str(), read.cloud_saves, read.through_steam),
            ("sdk", false, true)
        );
        set(IN_GAME, ConfigValue::Bool(false));
        assert_eq!(GameSettings::from_config(config).app(), None);
    }
}
