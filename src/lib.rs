//! The `pulsar.publisher_steam` plugin: Steam in a game, and publishing
//! builds to Steam.
//!
//! - [`game`] is Steam in the running game: achievements and stats, the
//!   overlay and cloud saves, for scripts under `steam::`. A game without
//!   Steam's library, or on a computer where Steam does not run, plays on
//!   without them.
//! - `publish` (feature `editor`) is the store in the editor's publish button,
//!   and puts Steam's library into packaged games.
//! - [`settings`] is the project's Steam page, which both read.
//!
//! **No file of Valve's is in this repository, and none may be added.** The
//! Steamworks SDK is under Valve's own agreement, which lets a game's
//! developer ship its `redistributable_bin` libraries with their game and
//! nobody pass the kit on. So the library is loaded while the game runs, and
//! packaging takes it from the SDK the developer has.

// A dedicated server has only the script functions and the settings page.
#![cfg_attr(not(any(feature = "client", feature = "editor")), allow(dead_code))]

// The settings' text, in the Interface Language (`locales/`).
#[cfg(feature = "editor")]
rust_i18n::i18n!("locales", fallback = "en");

mod game;
mod library;
#[cfg(feature = "editor")]
mod publish;
mod settings;

pulsar_plugins::installed!("pulsar-plugin.toml", build);

pub fn build(p: &mut pulsar_plugins::PluginBuilder) {
    p.add(pulsar_settings::project::ProjectSettingsRegistration {
        origin: p.origin(),
        name: "steam.settings",
        register: settings::register,
    });
    game::build(p);
    #[cfg(feature = "editor")]
    publish::build(p);
}

#[cfg(feature = "dll")]
plugin_editor_api::export_library_plugin!();

#[cfg(test)]
mod tests {
    use engine_backend::scene::game_process::{GameProcessRegistration, SaveFilesRegistration};
    use pulsar_world_registry::ScriptFunctionsRegistration;

    fn ours<T: pulsar_plugins::Registration>() -> usize {
        pulsar_plugins::registered::<T>()
            .filter(|registration| registration.origin() == pulsar_plugins::origin!())
            .count()
    }

    #[test]
    fn every_registration_resolves_to_the_plugin() {
        assert_eq!(ours::<ScriptFunctionsRegistration>(), 1);
        let client = usize::from(cfg!(feature = "client"));
        assert_eq!(ours::<GameProcessRegistration>(), client);
        assert_eq!(ours::<SaveFilesRegistration>(), client);
        for summary in pulsar_plugins::contributions()
            .into_iter()
            .filter(|summary| summary.origin == pulsar_plugins::origin!())
        {
            assert_eq!(
                pulsar_plugins::plugin_of(summary.origin).map(|plugin| plugin.id.as_str()),
                Some("pulsar.publisher_steam"),
                "{summary:?}"
            );
        }
    }
}
