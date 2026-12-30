//! The SteamPipe build script: one app build with a depot per operating
//! system built.

use std::path::{Path, PathBuf};

use pulsar_platforms::PublishBuild;

use crate::settings::SteamSettings;

/// A quoted value. The format has no escape every `steamcmd` honours, so what
/// would end the string early is dropped.
fn quoted(text: &str) -> String {
    let clean: String = text
        .chars()
        .filter(|c| *c != '"' && !c.is_control())
        .collect();
    format!("\"{clean}\"")
}

/// Where a depot's files are and what of them it takes. A macOS bundle is
/// uploaded as a folder of its own, so it arrives as an `.app`.
fn content(artifact: &Path) -> Result<(PathBuf, String, String), String> {
    let bundle = artifact
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"));
    if !bundle {
        return Ok((artifact.to_path_buf(), "*".into(), ".".into()));
    }
    match (artifact.parent(), artifact.file_name()) {
        (Some(parent), Some(name)) => {
            let name = name.to_string_lossy();
            Ok((parent.to_path_buf(), format!("{name}/*"), name.into_owned()))
        }
        _ => Err(format!("{} is not an app bundle", artifact.display())),
    }
}

/// The script uploading `builds`, writing what `steamcmd` keeps to `output`.
pub(crate) fn app_build(
    settings: &SteamSettings,
    builds: &[PublishBuild],
    description: &str,
    output: &Path,
) -> Result<String, String> {
    let app = settings.app().ok_or("the App ID is not set")?;
    let mut depots = String::new();
    let mut used = Vec::new();
    for build in builds {
        let family = build.platform.family();
        let depot = settings
            .depot(family)
            .ok_or_else(|| format!("{} has no depot", family.label()))?;
        if used.contains(&depot) {
            return Err(format!(
                "Two builds would go to depot {depot}: build one architecture per operating \
                 system, or give each system its own depot"
            ));
        }
        used.push(depot);
        let (root, local, remote) = content(&build.artifact)?;
        depots.push_str(&format!(
            "\t\t{}\n\t\t{{\n\t\t\t\"ContentRoot\" {}\n\t\t\t\"FileMapping\"\n\t\t\t{{\n\
             \t\t\t\t\"LocalPath\" {}\n\t\t\t\t\"DepotPath\" {}\n\t\t\t\t\"Recursive\" \"1\"\n\
             \t\t\t}}\n\t\t\t\"FileExclusion\" \"*.pdb\"\n\t\t}}\n",
            quoted(&depot.to_string()),
            quoted(&root.to_string_lossy()),
            quoted(&local),
            quoted(&remote),
        ));
    }
    Ok(format!(
        "\"AppBuild\"\n{{\n\t\"AppID\" {}\n\t\"Desc\" {}\n\t\"Preview\" \"{}\"\n\
         \t\"SetLive\" {}\n\t\"BuildOutput\" {}\n\t\"Depots\"\n\t{{\n{depots}\t}}\n}}\n",
        quoted(&app.to_string()),
        quoted(description),
        u8::from(settings.preview),
        quoted(&settings.branch),
        quoted(&output.to_string_lossy()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pulsar_platforms::TargetPlatform;

    fn settings() -> SteamSettings {
        SteamSettings {
            app_id: "480".into(),
            depots: ["481".into(), "482".into(), "483".into()],
            ..SteamSettings::default()
        }
    }

    fn build(platform: TargetPlatform, artifact: &str) -> PublishBuild {
        PublishBuild {
            platform,
            artifact: artifact.into(),
        }
    }

    #[test]
    fn each_system_goes_to_its_depot() {
        let builds = [
            build(TargetPlatform::WindowsX86_64Msvc, "out/windows"),
            build(TargetPlatform::LinuxX86_64Gnu, "out/linux"),
        ];
        let script = app_build(&settings(), &builds, "release", Path::new("work")).unwrap();
        assert!(script.contains("\"AppID\" \"480\""), "{script}");
        assert!(script.contains("\"481\""), "{script}");
        assert!(script.contains("\"482\""), "{script}");
        assert!(!script.contains("\"483\""), "{script}");
        assert!(script.contains("\"Preview\" \"0\""), "{script}");
        assert!(script.contains("\"SetLive\" \"\""), "{script}");
        assert_eq!(script.matches('{').count(), script.matches('}').count());
    }

    #[test]
    fn text_cannot_end_its_own_string() {
        let builds = [build(TargetPlatform::WindowsX86_64Msvc, "out")];
        let script = app_build(
            &settings(),
            &builds,
            "a \"SetLive\" \"beta\"\n",
            Path::new("work"),
        )
        .unwrap();
        assert!(script.contains("\"Desc\" \"a SetLive beta\""), "{script}");
    }

    #[test]
    fn a_bundle_arrives_as_a_bundle_and_two_builds_do_not_share_a_depot() {
        let (root, local, remote) = content(Path::new("out/Game.app")).unwrap();
        assert_eq!(root, PathBuf::from("out"));
        assert_eq!(
            (local.as_str(), remote.as_str()),
            ("Game.app/*", "Game.app")
        );
        let builds = [
            build(TargetPlatform::WindowsX86_64Msvc, "a"),
            build(TargetPlatform::WindowsX86_64Gnu, "b"),
        ];
        assert!(app_build(&settings(), &builds, "", Path::new("w")).is_err());
    }
}
