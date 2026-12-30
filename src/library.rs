//! Where Steam's library is: `steam_api64.dll` and its siblings, from the
//! `redistributable_bin` folder of the Steamworks SDK.

use std::path::{Path, PathBuf};

use engine_fs::virtual_fs;

/// Steam's library for one operating system and processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Library {
    /// Its folder in the SDK's `redistributable_bin`.
    folder: &'static str,
    /// Its file name, there and beside a game's program.
    pub file: &'static str,
}

const WINDOWS: Library = Library {
    folder: "win64",
    file: "steam_api64.dll",
};
const LINUX: Library = Library {
    folder: "linux64",
    file: "libsteam_api.so",
};
const LINUX_ARM: Library = Library {
    folder: "linuxarm64",
    file: "libsteam_api.so",
};
/// One file for both kinds of Mac.
const MACOS: Library = Library {
    folder: "osx",
    file: "libsteam_api.dylib",
};

impl Library {
    /// The one for a system and processor, as `std::env::consts` names them.
    /// `None`: Steam has no games there.
    pub(crate) fn of(os: &str, arch: &str) -> Option<Self> {
        match (os, arch) {
            ("windows", "x86_64") => Some(WINDOWS),
            ("linux", "x86_64") => Some(LINUX),
            ("linux", "aarch64") => Some(LINUX_ARM),
            ("macos", _) => Some(MACOS),
            _ => None,
        }
    }

    /// Where it is in the Steamworks SDK at `sdk`, which may also be the folder
    /// that the SDK's archive was unpacked to.
    pub(crate) fn in_sdk(self, sdk: &Path) -> Option<PathBuf> {
        [sdk.to_path_buf(), sdk.join("sdk")]
            .into_iter()
            .map(|root| {
                root.join("redistributable_bin")
                    .join(self.folder)
                    .join(self.file)
            })
            .find(|file| virtual_fs::is_file(file))
    }
}

/// The SDK's folder: the one in the settings, else `STEAMWORKS_SDK`.
pub(crate) fn sdk(configured: &str) -> Option<PathBuf> {
    if !configured.is_empty() {
        return Some(PathBuf::from(configured));
    }
    std::env::var_os("STEAMWORKS_SDK")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_is_found_in_the_sdk_and_in_what_it_was_unpacked_to() {
        let unpacked = tempfile::tempdir().unwrap();
        let sdk = unpacked.path().join("sdk");
        let file = sdk.join("redistributable_bin/linux64/libsteam_api.so");
        virtual_fs::create_dir_all(file.parent().unwrap()).unwrap();
        virtual_fs::write_file(&file, b"x").unwrap();
        let linux = Library::of("linux", "x86_64").unwrap();
        assert_eq!(linux.in_sdk(&sdk), Some(file.clone()));
        assert_eq!(linux.in_sdk(unpacked.path()), Some(file));
        let windows = Library::of("windows", "x86_64").unwrap();
        assert_eq!(windows.in_sdk(&sdk), None);
        assert_eq!(Library::of("android", "aarch64"), None);
    }
}
