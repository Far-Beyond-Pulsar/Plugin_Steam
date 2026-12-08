//! The project settings of publishing to Steam (`project.steam`).

use engine_state::settings::{
    ConfigManager, ConfigValue, FieldType, NamespaceSchema, SchemaEntry, global_config,
};
use pulsar_platforms::{PlatformFamily, Requirement};

use crate::SYSTEMS;

const NAMESPACE: &str = "project";
/// The settings owner, and the publisher's id.
pub(crate) const OWNER: &str = "steam";

const APP_ID: &str = "app_id";
const ACCOUNT: &str = "account";
const STEAMCMD: &str = "steamcmd";
const BRANCH: &str = "branch";
const DESCRIPTION: &str = "description";
const PREVIEW: &str = "preview";
const DEPOTS: [&str; 3] = ["windows_depot", "linux_depot", "macos_depot"];

/// The project's Steam settings, as typed (trimmed).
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

/// What an account or branch name may hold. Both reach `steamcmd`, where a
/// space or a leading `+` would be read as another command.
fn is_name(text: &str, also: &[char]) -> bool {
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || also.contains(&c))
        && !text.starts_with('-')
}

impl SteamSettings {
    pub(crate) fn from_project() -> Self {
        Self::from_config(global_config())
    }

    fn from_config(config: &ConfigManager) -> Self {
        let text = |key: &str| {
            config
                .get(NAMESPACE, OWNER, key)
                .ok()
                .and_then(|value| value.as_str().ok().map(|value| value.trim().to_owned()))
                .unwrap_or_default()
        };
        Self {
            app_id: text(APP_ID),
            account: text(ACCOUNT),
            steamcmd: text(STEAMCMD),
            depots: DEPOTS.map(text),
            branch: text(BRANCH),
            description: text(DESCRIPTION),
            preview: config
                .get(NAMESPACE, OWNER, PREVIEW)
                .ok()
                .is_some_and(|value| value.as_bool().unwrap_or(false)),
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
            Requirement::missing("Depots", "a depot is not a number", "Enter depot ids as numbers")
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
    let depot = |system: &str| {
        text(
            &format!("{system} Depot"),
            "Depots",
            "depot id",
            &format!("The depot {system} builds are uploaded to. Empty: {system} is not published"),
        )
    };
    let schema = NamespaceSchema::new("Steam", "Publishing builds to Steam")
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
            ACCOUNT,
            text(
                "Upload Account",
                "App",
                "sign-in name",
                "The Steam account that uploads. Sign it in once on this machine with \
                 `steamcmd +login <name> +quit`; no password is stored in the project",
            ),
        )
        .setting(
            STEAMCMD,
            text(
                "steamcmd",
                "App",
                "found automatically",
                "Where steamcmd is. Empty: the STEAMCMD environment variable, then PATH",
            ),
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
                "The beta branch an uploaded build is set live on. Empty: the build is uploaded \
                 and not set live",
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
            SchemaEntry::new(
                "Have steamcmd go through the build without uploading anything",
                ConfigValue::Bool(false),
            )
            .label("Preview Only")
            .page("Upload")
            .field_type(FieldType::Checkbox),
        );
    let _ = config.register(NAMESPACE, OWNER, schema);
}

#[cfg(test)]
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
    }
}
