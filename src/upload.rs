//! Finding `steamcmd` and running an app build with it.

use std::path::{Path, PathBuf};

use engine_fs::virtual_fs;
use pulsar_platforms::{PublishRequest, Requirement, tool};
use smol::io::{AsyncBufReadExt as _, AsyncRead, BufReader};
use smol::process::Stdio;
use smol::stream::StreamExt as _;

use crate::script;
use crate::settings::SteamSettings;

/// The names `steamcmd` goes by.
const NAMES: &[&str] = if cfg!(windows) {
    &["steamcmd.exe"]
} else {
    &["steamcmd", "steamcmd.sh"]
};

const GET_IT: &str = "Download SteamCMD from the Steamworks SDK (tools/ContentBuilder), then \
                      set its path in the Steam settings or put it on PATH";

/// The configured `steamcmd`, else the one `STEAMCMD` names, else one on
/// `PATH`.
fn find(configured: &str, env: Option<PathBuf>, path: Vec<PathBuf>) -> Option<PathBuf> {
    if !configured.is_empty() {
        // A configured path that is wrong is not silently replaced.
        return Some(PathBuf::from(configured)).filter(|file| virtual_fs::is_file(file));
    }
    env.into_iter()
        .chain(
            path.iter()
                .flat_map(|folder| NAMES.iter().map(|name| folder.join(name))),
        )
        .find(|file| virtual_fs::is_file(file))
}

fn steamcmd(configured: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    find(
        configured,
        std::env::var_os("STEAMCMD").map(PathBuf::from),
        path,
    )
}

pub(crate) fn steamcmd_requirement(configured: &str) -> Requirement {
    match steamcmd(configured) {
        Some(found) => Requirement::met("steamcmd", found.display().to_string()),
        None => Requirement::missing("steamcmd", "not found", GET_IT),
    }
}

/// What a finished run of `steamcmd` came to, from what it printed.
#[derive(Default)]
struct Said {
    error: Option<String>,
    build_id: Option<String>,
    not_signed_in: bool,
}

impl Said {
    fn hear(&mut self, line: &str) {
        if line.contains("ERROR!") || line.starts_with("FAILED") {
            self.error.get_or_insert_with(|| line.trim().to_owned());
        }
        if line.contains("Cached credentials not found")
            || line.contains("Invalid Password")
            || line.contains("Account Logon Denied")
        {
            self.not_signed_in = true;
        }
        if let Some(rest) = line.split("BuildID ").nth(1) {
            let id: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if !id.is_empty() {
                self.build_id = Some(id);
            }
        }
    }

    fn outcome(self, succeeded: bool, account: &str) -> Result<Option<String>, String> {
        if self.not_signed_in {
            return Err(format!(
                "steamcmd is not signed in as {account}. Sign in once in a terminal with \
                 `steamcmd +login {account} +quit`, then publish again"
            ));
        }
        match self.error {
            Some(error) => Err(error),
            None if !succeeded => {
                Err("steamcmd failed; its output is in the publish log".to_owned())
            }
            None => Ok(self.build_id),
        }
    }
}

/// Pass every line of `output` to the log and to `said`.
async fn listen(
    output: Option<impl AsyncRead + Unpin>,
    log: &smol::channel::Sender<String>,
    said: &smol::lock::Mutex<Said>,
) {
    let Some(output) = output else { return };
    let mut lines = BufReader::new(output).lines();
    while let Some(line) = lines.next().await {
        let Ok(line) = line else { break };
        said.lock().await.hear(&line);
        // A reader that has gone does not stop the upload.
        let _ = log.send(line).await;
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    virtual_fs::write_file(path, text.as_bytes())
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Upload the request's builds as one app build.
pub(crate) async fn publish(
    request: PublishRequest,
    settings: SteamSettings,
) -> Result<String, String> {
    let program = steamcmd(&settings.steamcmd).ok_or_else(|| format!("steamcmd: {GET_IT}"))?;
    let app = settings.app().ok_or("the App ID is not set")?;

    let output = request.work_dir.join("output");
    virtual_fs::create_dir_all(&output)
        .map_err(|error| format!("{}: {error}", output.display()))?;
    let description = if settings.description.is_empty() {
        let systems: Vec<&str> = request
            .builds
            .iter()
            .map(|build| build.platform.family().label())
            .collect();
        format!("{} {}", request.profile.label(), systems.join(" + "))
    } else {
        settings.description.clone()
    };
    let text = script::app_build(&settings, &request.builds, &description, &output)?;
    let file = request.work_dir.join(format!("app_build_{app}.vdf"));
    write(&file, &text)?;

    let file = file.to_string_lossy().into_owned();
    let args = [
        "+@ShutdownOnFailedCommand",
        "1",
        // Fail instead of waiting for a password nobody can type.
        "+@NoPromptForPassword",
        "1",
        "+login",
        &settings.account,
        "+run_app_build",
        &file,
        "+quit",
    ];
    // Dropping the future kills it.
    let mut child = tool::command(&program, &args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not run {}: {error}", program.display()))?;

    let said = smol::lock::Mutex::new(Said::default());
    smol::future::zip(
        listen(child.stdout.take(), &request.log, &said),
        listen(child.stderr.take(), &request.log, &said),
    )
    .await;
    let status = child
        .status()
        .await
        .map_err(|error| format!("steamcmd: {error}"))?;

    let build_id = said
        .into_inner()
        .outcome(status.success(), &settings.account)?;
    Ok(if settings.preview {
        "Preview finished: nothing was uploaded".to_owned()
    } else {
        match build_id {
            Some(id) => format!("Uploaded build {id} to Steam app {app}"),
            None => format!("Uploaded to Steam app {app}"),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_configured_path_is_not_replaced_by_another_one() {
        let folder = tempfile::tempdir().unwrap();
        let found = folder.path().join(NAMES[0]);
        virtual_fs::write_file(&found, b"").unwrap();
        let on_path = vec![folder.path().to_path_buf()];
        assert_eq!(find("", None, on_path.clone()), Some(found.clone()));
        assert_eq!(find("", Some(found.clone()), Vec::new()), Some(found));
        assert_eq!(find("no/such/steamcmd", None, on_path), None);
    }

    fn after(lines: &[&str], succeeded: bool) -> Result<Option<String>, String> {
        let mut said = Said::default();
        for line in lines {
            said.hear(line);
        }
        said.outcome(succeeded, "builder")
    }

    #[test]
    fn the_output_decides_how_a_run_ended() {
        assert_eq!(
            after(
                &["Successfully finished appID 480 build (BuildID 912)."],
                true
            ),
            Ok(Some("912".to_owned()))
        );
        assert!(after(&["ERROR! Failed to commit build"], true).is_err());
        assert!(after(&["Loading Steam API...OK"], false).is_err());
        let error = after(&["Cached credentials not found."], false).unwrap_err();
        assert!(error.contains("+login builder +quit"), "{error}");
    }
}
