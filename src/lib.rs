//! The `pulsar.publisher_steam` plugin: publishing builds to Steam.
//!
//! [`settings`] is the project's Steam page: the app, a depot per operating
//! system, the account that uploads and where `steamcmd` is. Until those are
//! complete the publish button keeps Steam greyed. [`script`] writes the
//! SteamPipe build script and [`upload`] runs `steamcmd` on it.
//!
//! No password is stored or asked for: `steamcmd` keeps the sign-in of an
//! account that has signed in once on this machine.

// The settings' text, in the Interface Language (`locales/`).
rust_i18n::i18n!("locales", fallback = "en");

mod script;
mod settings;
mod upload;

use std::path::Path;

use pulsar_platforms::{PlatformFamily, Publisher, Requirement, TargetPlatform};
use settings::SteamSettings;

pulsar_plugins::installed!("pulsar-plugin.toml", build);

pub fn build(p: &mut pulsar_plugins::PluginBuilder) {
    // Text registered in English, translated where shown (`locales/`).
    pulsar_plugins::translations!(p);
    p.add(pulsar_plugins::PluginIcon {
        origin: p.origin(),
        format: pulsar_plugins::IconFormat::Png,
        bytes: include_bytes!("../icon.png"),
    });
    p.add(pulsar_settings::project::ProjectSettingsRegistration {
        origin: p.origin(),
        name: "steam.settings",
        register: settings::register,
    });
    p.add(Publisher {
        origin: p.origin(),
        id: settings::OWNER,
        label: "Steam",
        handles,
        requirements,
        destination: |_| SteamSettings::from_project().destination(),
        publish: |request| Box::pin(upload::publish(request, SteamSettings::from_project())),
    });
}

/// A platform is taken once its operating system has a depot.
fn handles(platform: TargetPlatform) -> bool {
    SteamSettings::from_project()
        .depot(platform.family())
        .is_some()
}

fn requirements(_project: &Path) -> Vec<Requirement> {
    let settings = SteamSettings::from_project();
    let mut requirements = settings.requirements();
    requirements.push(upload::steamcmd_requirement(&settings.steamcmd));
    requirements
}

/// The operating systems Steam has depots for.
const SYSTEMS: [PlatformFamily; 3] = [
    PlatformFamily::Windows,
    PlatformFamily::Linux,
    PlatformFamily::MacOs,
];

#[cfg(feature = "dll")]
plugin_editor_api::export_library_plugin!();
