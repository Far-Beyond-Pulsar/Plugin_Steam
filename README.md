# Steam

The `pulsar.publisher_steam` plugin gives a game Steam's features and uploads its builds to Steam.

- **In the game**: achievements and stats, the overlay, and cloud saves, for players who have Steam. Without Steam
  the game runs as usual.
- **In the editor**: **Steam** in the publish button, which uploads a build through SteamCMD.

The settings are in **Project Settings > Plugins > Steam**. A guide for game makers is on
[pulsarnative.com/docs](https://pulsarnative.com/docs/guides/game-dev/steam).

## Getting started

For Steam's features in your game, follow [Steam in the game](#steam-in-the-game). To upload builds, follow [Publishing builds](#publishing-builds).

## What you need

- [Pulsar-Native](https://github.com/Far-Beyond-Pulsar/Pulsar-Native). The plugin comes with its source (`plugins/vendor/publisher_steam`), so there is nothing else to download. It is on by default. To turn it off for a project, add `"pulsar.publisher_steam" = false` under `[plugins]` in the project's `Pulsar.toml`.
- A Steamworks partner account and an App ID.
- For the game features, the Steamworks SDK 1.61 or newer. To publish, SteamCMD.

## Steam in the game

1. Get the [Steamworks SDK](https://partner.steamgames.com/downloads/list) (1.61 or newer) from Valve, with a Steamworks partner account,
   and unpack it.
2. Enter the **App ID**, and the folder of the SDK in **Steamworks SDK** (or in the `STEAMWORKS_SDK` environment
   variable).
3. Package the game. Steam's library for each platform (`steam_api64.dll`, `libsteam_api.so` or
   `libsteam_api.dylib`) goes beside its program.

Scripts and Blueprints call the `steam::` functions (category **Steam**), which do nothing without Steam.
Saved games are kept in Steam Cloud on their own, once the app has a cloud quota on the partner site.

**No file of Valve's is in this repository**, and none may be added. The Steamworks SDK Access Agreement lets a developer
ship the library with a game, but not hand out the SDK or its headers. `src/game/api.rs` declares the few functions it calls
from Valve's public documentation and loads the library while the game runs.

## Publishing builds

1. Get SteamCMD (in the Steamworks SDK under `tools/ContentBuilder`) and either put it on `PATH`, set the
   `STEAMCMD` environment variable, or enter its path in the settings.
2. Sign the upload account in once on this machine, answering Steam Guard:

   ```
   steamcmd +login <account> +quit
   ```

3. In **Project Settings > Plugins > Steam**, enter the App ID, the upload account and a depot id for each
   operating system you ship.

Steam stays greyed in the publish list until those are complete. No password is stored in the project.

Publishing builds the selected build configuration (which must build and pack content), then uploads each packaged
platform to its depot with a generated SteamPipe script, kept with steamcmd's output in
`.pulsar/publish/steam/`. `*.pdb` files are left out. A build is set live only when **Set Live On Branch**
names a beta branch; the default branch is set live on the partner site. **Preview Only** goes through the
build without uploading.

The icon shows Valve's Steam logo; see ICON-NOTICE.md. Steam is a trademark of Valve Corporation.

## For developers

Pulsar-Native vendors this repository as a git submodule at `plugins/vendor/publisher_steam`. It builds only inside a Pulsar-Native checkout.

| Code | What it does |
|---|---|
| `src/game/client.rs` | The connection, from the start of the game to its end |
| `src/game/api.rs` | Steam's library, loaded by hand |
| `src/game/cloud.rs` | Saved games in Steam Cloud |
| `src/game/script.rs`, `events.rs` | What scripts call and hear |
| `src/publish/` | The upload, and Steam's library in a packaged game |

The tests run the game's side over a stand-in for Steam's library (`tests/stand_in/steam_api.rs`), so they need
neither Steam nor the SDK.
