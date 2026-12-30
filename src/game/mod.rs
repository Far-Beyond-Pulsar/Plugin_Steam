//! Steam in the running game.
//!
//! [`client`] holds the connection: it starts before the game has a window, so
//! that the overlay finds the renderer being made, and stops when every save
//! is written. [`api`] is Steam's library, loaded by hand; [`cloud`] keeps the
//! saved games in Steam Cloud, and [`sessions`] plays online through lobbies. [`script`] is what scripts call and [`events`]
//! what they hear.
//!
//! Only a game in a process of its own with a window has Steam. In Play in the
//! editor, a headless run and a dedicated server the functions are there and
//! answer as on a computer without Steam.
//!
//! How others do it: another engine's online subsystem links the SDK into the
//! game and asks for its features by interface; Unity's Steamworks.NET binds
//! the same flat functions as here. Both leave cloud saves to the game or to
//! Auto-Cloud, which the developer sets up path by path on the partner site.

#[cfg(feature = "client")]
mod api;
#[cfg(feature = "client")]
mod client;
#[cfg(feature = "client")]
mod cloud;
mod events;
mod script;
#[cfg(feature = "client")]
mod sessions;
#[cfg(all(test, feature = "client"))]
mod tests;

pub(crate) fn build(p: &mut pulsar_plugins::PluginBuilder) {
    p.add(pulsar_world_registry::ScriptFunctionsRegistration {
        origin: p.origin(),
        namespace: "steam",
        functions: script::all,
    });
    #[cfg(feature = "client")]
    {
        use engine_backend::scene::{game_hooks, game_process};
        p.add(game_process::GameProcessRegistration {
            origin: p.origin(),
            name: "steam.client",
            start: client::start,
            stop: client::stop,
        });
        p.add(game_process::SaveFilesRegistration {
            origin: p.origin(),
            name: "steam.cloud",
            written: client::save_written,
            deleted: client::save_deleted,
        });
        p.add(pulsar_sessions::SessionServiceRegistration {
            origin: p.origin(),
            name: "steam",
            label: "Steam",
            service: &sessions::Sessions,
        });
        p.add(game_hooks::TickPhaseRegistration {
            origin: p.origin(),
            name: "steam.news",
            before_systems: None,
            after_scripts: Some(|_, hub, _| client::tick(hub)),
        });
    }
}
