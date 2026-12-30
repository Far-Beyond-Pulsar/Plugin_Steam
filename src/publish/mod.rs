//! Steam in the editor: the store in the publish button, and Steam's library
//! in packaged games.
//!
//! Until the settings are complete the publish button keeps Steam greyed.
//! [`script`] writes the SteamPipe build script and [`upload`] runs `steamcmd`
//! on it. No password is stored or asked for: `steamcmd` keeps the sign-in of
//! an account that has signed in once on this machine.

mod script;
mod upload;

use std::path::{Path, PathBuf};

use pulsar_platforms::{
    PlatformFamily, Publisher, Requirement, ShippedFilesRegistration, TargetPlatform,
};

use crate::library::{self, Library};
use crate::settings::{self, GameSettings, SteamSettings};

/// The operating systems Steam has depots for.
pub(crate) const SYSTEMS: [PlatformFamily; 3] = [
    PlatformFamily::Windows,
    PlatformFamily::Linux,
    PlatformFamily::MacOs,
];

pub(crate) fn build(p: &mut pulsar_plugins::PluginBuilder) {
    // Text registered in English, translated where shown (`locales/`).
    pulsar_plugins::translations!(p);
    p.add(pulsar_plugins::PluginIcon {
        origin: p.origin(),
        format: pulsar_plugins::IconFormat::Png,
        bytes: include_bytes!("../../icon.png"),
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
    p.add(ShippedFilesRegistration {
        origin: p.origin(),
        name: "steam.library",
        files: |_, platform| shipped(&GameSettings::from_project(), platform),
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

/// Steam's library for a packaged game on `platform`, when the game uses Steam.
fn shipped(game: &GameSettings, platform: TargetPlatform) -> Vec<(PathBuf, String)> {
    let arch = platform
        .triple()
        .and_then(|triple| triple.split('-').next())
        .unwrap_or(std::env::consts::ARCH);
    let (Some(_), Some(library)) = (game.app(), Library::of(platform.family().os(), arch)) else {
        return Vec::new();
    };
    let label = platform.label();
    let Some(sdk) = library::sdk(&game.sdk) else {
        tracing::warn!(
            target: "package",
            "The {label} game is packaged without Steam's library, so it has no achievements, \
             overlay or cloud saves. Set the Steamworks SDK folder in Project Settings > Plugins > \
             Steam, or turn off Use Steam In The Game"
        );
        return Vec::new();
    };
    match library.in_sdk(&sdk) {
        Some(file) => vec![(file, library.file.to_owned())],
        None => {
            tracing::warn!(
                target: "package",
                "The {label} game is packaged without Steam's library: there is no {} in the \
                 Steamworks SDK at {}",
                library.file,
                sdk.display()
            );
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_that_uses_steam_is_packaged_with_the_library_of_its_system() {
        let sdk = tempfile::tempdir().unwrap();
        let file = sdk.path().join("redistributable_bin/win64/steam_api64.dll");
        engine_fs::virtual_fs::create_dir_all(file.parent().unwrap()).unwrap();
        engine_fs::virtual_fs::write_file(&file, b"x").unwrap();
        let mut game = GameSettings {
            app_id: "480".into(),
            sdk: sdk.path().to_string_lossy().into_owned(),
            ..GameSettings::default()
        };
        assert_eq!(
            shipped(&game, TargetPlatform::WindowsX86_64Msvc),
            [(file, "steam_api64.dll".to_owned())]
        );
        // Not in this SDK, and not a system of Steam's.
        assert!(shipped(&game, TargetPlatform::LinuxX86_64Gnu).is_empty());
        assert!(shipped(&game, TargetPlatform::AndroidAarch64).is_empty());
        game.in_game = false;
        assert!(shipped(&game, TargetPlatform::WindowsX86_64Msvc).is_empty());
    }
}
