# Steam publisher

The `pulsar.publisher_steam` plugin adds **Steam** to the editor's publish button.

## Set up

1. Get SteamCMD (in the Steamworks SDK under `tools/ContentBuilder`) and either put it on `PATH`, set the
   `STEAMCMD` environment variable, or enter its path in the settings.
2. Sign the upload account in once on this machine, answering Steam Guard:

   ```
   steamcmd +login <account> +quit
   ```

3. In **Project Settings > Plugins > Steam**, enter the App ID, the upload account and a depot id for each
   operating system you ship.

Steam stays greyed in the publish list until those are complete. No password is stored in the project.

## What publishing does

It builds the selected build configuration (which must build and pack content), then uploads each packaged
platform to its depot with a generated SteamPipe script, kept with steamcmd's output in
`.pulsar/publish/steam/`. `*.pdb` files are left out. A build is set live only when **Set Live On Branch**
names a beta branch; the default branch is set live on the partner site. **Preview Only** goes through the
build without uploading.

The icon shows Valve's Steam logo; see ICON-NOTICE.md. Steam is a trademark of Valve Corporation.
