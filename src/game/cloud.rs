//! The saved games in Steam Cloud.
//!
//! Steam brings the cloud's files to this computer before it starts the game
//! and takes them back when the game ends. So [`CloudSaves`] only compares the
//! folder of the saves with Steam's copy, when the game starts, and copies
//! each save there as it is written.
//!
//! **What both had last** ([`Known`], a file beside the saves) tells which
//! side changed. One side changed: the other takes it. Both did: the newer one
//! stays in the slot and the other gets a slot of its own, so that no save is
//! ever lost. A save deleted in the game leaves its hash in the cloud
//! ([`DELETED`]), and another computer deletes its copy when it is that very
//! save. A save that is merely gone from one side comes back from the other.
//!
//! **Each Steam account has its own saves.** When another account plays, the
//! saves of the last one go to a folder of their own until that account is
//! back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use engine_fs::virtual_fs;
use serde::{Deserialize, Serialize};

/// The files Steam keeps in its cloud for the app and the player.
pub(super) trait Storage {
    /// Whether the player and the app allow it.
    fn enabled(&self) -> bool;
    fn files(&self) -> Vec<String>;
    /// When it was written, in seconds since 1970.
    fn time(&self, name: &str) -> u64;
    fn read(&self, name: &str) -> Option<Vec<u8>>;
    fn write(&self, name: &str, bytes: &[u8]) -> bool;
    fn delete(&self, name: &str) -> bool;
}

const SAVE: &str = ".save";
/// The save before it, which the game keeps in case the newest is damaged.
const PREVIOUS: &str = ".save.old";
/// What both sides had last, beside the saves.
const KNOWN: &str = "steam-cloud.json";
/// In the cloud: the hashes of the saves deleted in the game, by slot.
const DELETED: &str = "deleted.json";
/// How many deleted saves are remembered.
const MOST_DELETED: usize = 256;
/// The most Steam takes in one file.
const MOST_BYTES: usize = 100 * 1024 * 1024;
/// The longest name Steam takes.
const MOST_NAME: usize = 259;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    /// Whose saves are in the folder.
    account: String,
    /// The hash of the save both sides had last, by slot.
    slots: BTreeMap<String, String>,
}

/// The saved games of one player, in their folder and in the cloud.
#[derive(Debug)]
pub(super) struct CloudSaves {
    folder: PathBuf,
    known: Known,
}

/// What a slot needs, seen from both sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    Upload,
    Download,
    DeleteHere,
    KeepBoth,
}

fn step(
    here: Option<&str>,
    cloud: Option<&str>,
    last: Option<&str>,
    deleted: Option<&str>,
) -> Step {
    match (here, cloud) {
        (None, None) => Step::Nothing,
        (Some(here), None) if deleted == Some(here) => Step::DeleteHere,
        (Some(_), None) => Step::Upload,
        (None, Some(_)) => Step::Download,
        (Some(here), Some(cloud)) if here == cloud => Step::Nothing,
        (here, _) if here == last => Step::Download,
        (_, cloud) if cloud == last => Step::Upload,
        _ => Step::KeepBoth,
    }
}

fn hash(bytes: &[u8]) -> String {
    format!("{:032x}", twox_hash::XxHash3_128::oneshot(bytes))
}

/// The cloud's name for the save in `slot`. Steam makes names lowercase, so
/// what is not a small letter, a digit, `-` or `_` is written as `.` and its
/// byte: a slot's name has no `.` itself. `None`: longer than Steam takes.
fn cloud_name(slot: &str) -> Option<String> {
    let mut name = String::new();
    for byte in slot.bytes() {
        match byte {
            b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => name.push(byte.into()),
            _ => name.push_str(&format!(".{byte:02x}")),
        }
    }
    name.push_str(SAVE);
    (name.len() <= MOST_NAME).then_some(name)
}

/// The slot whose save the cloud calls `name`; `None` for any other file.
fn slot_of(name: &str) -> Option<String> {
    let mut rest = name.strip_suffix(SAVE)?.bytes();
    let mut slot = Vec::new();
    while let Some(byte) = rest.next() {
        if byte != b'.' {
            slot.push(byte);
            continue;
        }
        let digits = [rest.next()?, rest.next()?];
        slot.push(u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?);
    }
    let slot = String::from_utf8(slot).ok()?;
    // It becomes a file's name here.
    let fine = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    (!slot.is_empty() && slot.chars().all(fine)).then_some(slot)
}

/// The slots saved in `folder`.
fn slots_in(folder: &Path) -> BTreeSet<String> {
    files_in(folder)
        .into_iter()
        .filter_map(|name| Some(name.strip_suffix(SAVE)?.to_owned()))
        .collect()
}

fn files_in(folder: &Path) -> Vec<String> {
    if !virtual_fs::is_dir(folder) {
        return Vec::new();
    }
    let entries = virtual_fs::list_dir(folder).unwrap_or_else(|error| {
        tracing::warn!("{} was not listed: {error:#}", folder.display());
        Vec::new()
    });
    entries
        .into_iter()
        .filter(|entry| !entry.is_dir)
        .map(|entry| entry.name)
        .collect()
}

/// Move every save in `from` to `to`. What `to` has already stays.
fn move_saves(from: &Path, to: &Path) -> Result<(), String> {
    virtual_fs::create_dir_all(to).map_err(|error| format!("{error:#}"))?;
    let taken = files_in(to);
    for name in files_in(from) {
        let save = name.ends_with(SAVE) || name.ends_with(PREVIOUS);
        if save && !taken.contains(&name) {
            virtual_fs::rename(&from.join(&name), &to.join(&name))
                .map_err(|error| format!("{name}: {error:#}"))?;
        }
    }
    Ok(())
}

fn read_known(folder: &Path) -> Known {
    let file = folder.join(KNOWN);
    if !virtual_fs::is_file(&file) {
        return Known::default();
    }
    virtual_fs::read_file(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_known(folder: &Path, known: &Known) -> Result<(), String> {
    let bytes = serde_json::to_vec(known).map_err(|error| error.to_string())?;
    virtual_fs::create_dir_all(folder)
        .and_then(|()| virtual_fs::write_file_atomically(&folder.join(KNOWN), &bytes))
        .map_err(|error| format!("{error:#}"))
}

/// Make the saves in `folder` those of `account`.
///
/// Ended halfway, it goes on at the next start: the last account's name leaves
/// the folder after its saves did, and the new one's is there before its saves.
fn change_account(folder: &Path, account: &str) -> Result<Known, String> {
    let own = |account: &str| folder.join(format!("steam-{account}"));
    let mut known = read_known(folder);
    let is_id = |id: &str| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
    if is_id(&known.account) && known.account != account {
        let last = own(&known.account);
        move_saves(folder, &last)?;
        write_known(&last, &known)?;
        known = read_known(&own(account));
        known.account = account.to_owned();
        write_known(folder, &known)?;
    }
    // Saves from before the game knew Steam are the first account's.
    known.account = account.to_owned();
    if virtual_fs::is_dir(&own(account)) {
        move_saves(&own(account), folder)?;
    }
    Ok(known)
}

impl CloudSaves {
    /// Bring `folder` and the cloud of `account` to the same saves. `None`: the
    /// saves are not kept in the cloud.
    pub(super) fn open(storage: &impl Storage, folder: &Path, account: &str) -> Option<Self> {
        let known = match change_account(folder, account) {
            Ok(known) => known,
            Err(error) => {
                tracing::warn!("The saves stay out of Steam Cloud: {error}");
                return None;
            }
        };
        let mut saves = Self {
            folder: folder.to_path_buf(),
            known,
        };
        if !storage.enabled() {
            tracing::info!("Steam Cloud is off for this game or this player");
            // Whose saves they are holds without the cloud too.
            saves.remember();
            return None;
        }
        saves.compare(storage);
        saves.remember();
        Some(saves)
    }

    fn file(&self, slot: &str) -> PathBuf {
        self.folder.join(format!("{slot}{SAVE}"))
    }

    fn remember(&self) {
        if let Err(error) = write_known(&self.folder, &self.known) {
            tracing::warn!("{KNOWN} was not written: {error}");
        }
    }

    fn read_here(&self, slot: &str) -> Option<Vec<u8>> {
        virtual_fs::read_file(&self.file(slot))
            .inspect_err(|error| tracing::warn!(slot, "The save was not read: {error:#}"))
            .ok()
    }

    fn compare(&mut self, storage: &impl Storage) {
        let deleted = read_deleted(storage);
        let here = slots_in(&self.folder);
        let cloud: BTreeSet<String> = storage.files().iter().filter_map(|f| slot_of(f)).collect();
        for slot in here.union(&cloud) {
            let ours = here.contains(slot).then(|| self.read_here(slot));
            let theirs = cloud
                .contains(slot)
                .then(|| storage.read(&cloud_name(slot)?));
            // One that cannot be read is not one that is gone.
            if matches!(ours, Some(None)) || matches!(theirs, Some(None)) {
                tracing::warn!(
                    slot,
                    "The save and its copy in Steam Cloud were not compared"
                );
                continue;
            }
            self.settle(
                storage,
                slot,
                ours.flatten(),
                theirs.flatten(),
                deleted.get(slot).map(String::as_str),
            );
        }
    }

    fn settle(
        &mut self,
        storage: &impl Storage,
        slot: &str,
        ours: Option<Vec<u8>>,
        theirs: Option<Vec<u8>>,
        deleted: Option<&str>,
    ) {
        let (our_hash, their_hash) = (ours.as_deref().map(hash), theirs.as_deref().map(hash));
        let next = step(
            our_hash.as_deref(),
            their_hash.as_deref(),
            self.known.slots.get(slot).map(String::as_str),
            deleted,
        );
        match (next, ours, theirs) {
            (Step::Upload, Some(ours), _) => self.upload(storage, slot, &ours),
            (Step::Download, _, Some(theirs)) => self.download(slot, &theirs),
            (Step::DeleteHere, ..) => self.delete_here(slot),
            (Step::KeepBoth, Some(ours), Some(theirs)) => {
                let time = virtual_fs::metadata(&self.file(slot)).ok();
                let ours_at = time.and_then(|file| file.modified).unwrap_or_default();
                let cloud_newer =
                    cloud_name(slot).is_some_and(|name| storage.time(&name) > ours_at);
                let other = self.free_slot(slot);
                tracing::info!(
                    slot,
                    other,
                    "The save changed here and on another computer: the newer one stays, and the \
                     other gets a slot of its own"
                );
                let (newer, older) = match cloud_newer {
                    true => (theirs, ours),
                    false => (ours, theirs),
                };
                // The older one first: until it is safe, nothing is replaced.
                if self.put_here(&other, &older) {
                    self.upload(storage, &other, &older);
                    if cloud_newer {
                        self.download(slot, &newer);
                    } else {
                        self.upload(storage, slot, &newer);
                    }
                }
            }
            _ => {
                if let Some(hash) = our_hash {
                    self.known.slots.insert(slot.to_owned(), hash);
                }
            }
        }
    }

    /// `slot` with the first number that no save here has.
    fn free_slot(&self, slot: &str) -> String {
        /// So that the number fits in a slot's name.
        const KEPT: usize = 56;
        let short: String = slot.chars().take(KEPT).collect();
        let short = short.trim_end();
        (2u32..)
            .map(|number| format!("{short}-{number}"))
            .find(|name| {
                !virtual_fs::is_file(&self.file(name)) && !self.known.slots.contains_key(name)
            })
            .unwrap_or_else(|| short.to_owned())
    }

    fn put_here(&self, slot: &str, bytes: &[u8]) -> bool {
        virtual_fs::create_dir_all(&self.folder)
            .and_then(|()| virtual_fs::write_file_atomically(&self.file(slot), bytes))
            .inspect_err(|error| tracing::warn!(slot, "The save was not written: {error:#}"))
            .is_ok()
    }

    fn download(&mut self, slot: &str, bytes: &[u8]) {
        let file = self.file(slot);
        if virtual_fs::is_file(&file) {
            // As the game does when it saves.
            let previous = self.folder.join(format!("{slot}{PREVIOUS}"));
            if let Err(error) = virtual_fs::rename(&file, &previous) {
                tracing::warn!(slot, "The save was not replaced: {error:#}");
                return;
            }
        }
        if self.put_here(slot, bytes) {
            tracing::info!(slot, "The save came from Steam Cloud");
            self.known.slots.insert(slot.to_owned(), hash(bytes));
        }
    }

    fn upload(&mut self, storage: &impl Storage, slot: &str, bytes: &[u8]) {
        let refused = |why: &str| {
            tracing::warn!(slot, "The save is only on this computer: {why}");
        };
        if bytes.len() > MOST_BYTES {
            return refused("it is larger than the 100 MB that Steam Cloud takes");
        }
        let Some(name) = cloud_name(slot) else {
            return refused("its name is too long for Steam Cloud");
        };
        if storage.write(&name, bytes) {
            self.known.slots.insert(slot.to_owned(), hash(bytes));
        } else {
            refused("Steam Cloud did not take it (is the app's quota set, and not used up?)");
        }
    }

    fn delete_here(&mut self, slot: &str) {
        tracing::info!(slot, "The save was deleted on another computer");
        for file in [
            self.file(slot),
            self.folder.join(format!("{slot}{PREVIOUS}")),
        ] {
            if virtual_fs::is_file(&file)
                && let Err(error) = virtual_fs::delete_path(&file)
            {
                tracing::warn!(slot, "The save was not deleted: {error:#}");
            }
        }
        self.known.slots.remove(slot);
    }

    /// The slot in `name` when that is one of the saves kept here.
    fn slot<'a>(&self, saves: &Path, name: &'a str) -> Option<&'a str> {
        (saves == self.folder).then(|| name.strip_suffix(SAVE))?
    }

    /// The game wrote the save in the file `name`.
    pub(super) fn written(&mut self, storage: &impl Storage, saves: &Path, name: &str) {
        let Some(slot) = self.slot(saves, name) else {
            return;
        };
        if let Some(bytes) = self.read_here(slot) {
            self.upload(storage, slot, &bytes);
            self.remember();
        }
    }

    /// The player deleted the save in the file `name`.
    pub(super) fn deleted(&mut self, storage: &impl Storage, saves: &Path, name: &str) {
        let (Some(slot), Some(cloud)) = (self.slot(saves, name), name_in_cloud(name)) else {
            return;
        };
        if let Some(last) = self.known.slots.remove(slot) {
            let mut deleted = read_deleted(storage);
            while deleted.len() >= MOST_DELETED {
                deleted.pop_first();
            }
            deleted.insert(slot.to_owned(), last);
            let bytes = serde_json::to_vec(&deleted).unwrap_or_default();
            // Without it the save comes back from another computer, no worse.
            if !storage.write(DELETED, &bytes) {
                tracing::warn!(
                    slot,
                    "Other computers are not told that the save is deleted"
                );
            }
        }
        storage.delete(&cloud);
        self.remember();
    }
}

fn name_in_cloud(file: &str) -> Option<String> {
    cloud_name(file.strip_suffix(SAVE)?)
}

fn read_deleted(storage: &impl Storage) -> BTreeMap<String, String> {
    storage
        .files()
        .iter()
        .any(|name| name == DELETED)
        .then(|| storage.read(DELETED))
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// A cloud that several computers share.
    #[derive(Default)]
    struct Shared(RefCell<BTreeMap<String, (Vec<u8>, u64)>>);

    impl Storage for Shared {
        fn enabled(&self) -> bool {
            true
        }
        fn files(&self) -> Vec<String> {
            self.0.borrow().keys().cloned().collect()
        }
        fn time(&self, name: &str) -> u64 {
            self.0.borrow().get(name).map_or(0, |file| file.1)
        }
        fn read(&self, name: &str) -> Option<Vec<u8>> {
            self.0.borrow().get(name).map(|file| file.0.clone())
        }
        fn write(&self, name: &str, bytes: &[u8]) -> bool {
            // As Steam does.
            let name = name.to_lowercase();
            self.0.borrow_mut().insert(name, (bytes.to_vec(), 1));
            true
        }
        fn delete(&self, name: &str) -> bool {
            self.0.borrow_mut().remove(name).is_some()
        }
    }

    /// One computer: its folder of saves.
    struct Computer(tempfile::TempDir);

    impl Computer {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }
        fn folder(&self) -> PathBuf {
            self.0.path().join("saves")
        }
        fn play(&self, cloud: &Shared, account: &str) -> CloudSaves {
            CloudSaves::open(cloud, &self.folder(), account).unwrap()
        }
        fn put(&self, slot: &str, text: &str) {
            virtual_fs::create_dir_all(&self.folder()).unwrap();
            let file = self.folder().join(format!("{slot}.save"));
            virtual_fs::write_file(&file, text.as_bytes()).unwrap();
        }
        fn save(&self, saves: &mut CloudSaves, cloud: &Shared, slot: &str, text: &str) {
            self.put(slot, text);
            saves.written(cloud, &self.folder(), &format!("{slot}.save"));
        }
        fn get(&self, slot: &str) -> Option<String> {
            virtual_fs::read_to_string(&self.folder().join(format!("{slot}.save"))).ok()
        }
    }

    #[test]
    fn a_save_goes_to_the_other_computer_and_back() {
        let (cloud, one, two) = (Shared::default(), Computer::new(), Computer::new());
        // From before the game knew Steam, too.
        one.put("Old Säve", "0");
        let mut on_one = one.play(&cloud, "1");
        one.save(&mut on_one, &cloud, "Auto", "a");

        let mut on_two = two.play(&cloud, "1");
        assert_eq!(two.get("Auto").as_deref(), Some("a"));
        assert_eq!(two.get("Old Säve").as_deref(), Some("0"));
        two.save(&mut on_two, &cloud, "Auto", "b");

        one.play(&cloud, "1");
        assert_eq!(one.get("Auto").as_deref(), Some("b"));
        let old = one.folder().join("Auto.save.old");
        assert_eq!(virtual_fs::read_to_string(&old).unwrap(), "a");
        assert_eq!(slots_in(&one.folder()).len(), 2, "no slot was added");
    }

    #[test]
    fn a_save_changed_on_both_computers_is_kept_twice() {
        for (cloud_time, stays, moved) in [(0, "here", "there"), (u64::MAX, "there", "here")] {
            let (cloud, one, two) = (Shared::default(), Computer::new(), Computer::new());
            let mut on_one = one.play(&cloud, "1");
            one.save(&mut on_one, &cloud, "Auto", "a");
            two.play(&cloud, "1");
            // Saved without Steam.
            two.put("Auto", "here");
            one.save(&mut on_one, &cloud, "Auto", "there");
            let name = cloud_name("Auto").unwrap();
            cloud.0.borrow_mut().get_mut(&name).unwrap().1 = cloud_time;

            two.play(&cloud, "1");
            assert_eq!(two.get("Auto").as_deref(), Some(stays));
            assert_eq!(two.get("Auto-2").as_deref(), Some(moved));
            one.play(&cloud, "1");
            assert_eq!(one.get("Auto").as_deref(), Some(stays));
            assert_eq!(one.get("Auto-2").as_deref(), Some(moved));
        }
    }

    #[test]
    fn a_deleted_save_goes_everywhere_and_a_lost_one_comes_back() {
        let (cloud, one, two) = (Shared::default(), Computer::new(), Computer::new());
        let mut on_one = one.play(&cloud, "1");
        for slot in ["gone", "played on", "lost"] {
            one.save(&mut on_one, &cloud, slot, "a");
        }
        two.play(&cloud, "1");
        two.put("played on", "b");
        virtual_fs::delete_path(&two.folder().join("lost.save")).unwrap();
        for slot in ["gone", "played on"] {
            let name = format!("{slot}.save");
            virtual_fs::delete_path(&one.folder().join(&name)).unwrap();
            on_one.deleted(&cloud, &one.folder(), &name);
        }

        two.play(&cloud, "1");
        assert_eq!(two.get("gone"), None);
        assert_eq!(two.get("lost").as_deref(), Some("a"));
        // Not the save that was deleted.
        assert_eq!(two.get("played on").as_deref(), Some("b"));
    }

    #[test]
    fn each_account_has_its_own_saves_on_one_computer() {
        let (first, second, pc) = (Shared::default(), Shared::default(), Computer::new());
        let mut saves = pc.play(&first, "1");
        pc.save(&mut saves, &first, "Auto", "first");
        let mut saves = pc.play(&second, "2");
        assert_eq!(pc.get("Auto"), None);
        pc.save(&mut saves, &second, "Auto", "second");

        pc.play(&first, "1");
        assert_eq!(pc.get("Auto").as_deref(), Some("first"));
        pc.play(&second, "2");
        assert_eq!(pc.get("Auto").as_deref(), Some("second"));
        assert_eq!(first.read("auto.save"), None);
        assert_eq!(first.read(".41uto.save").unwrap(), b"first");
        assert_eq!(second.read(".41uto.save").unwrap(), b"second");
    }

    #[test]
    fn a_change_of_account_that_was_cut_short_goes_on() {
        let (first, second, pc) = (Shared::default(), Shared::default(), Computer::new());
        let mut saves = pc.play(&first, "1");
        pc.save(&mut saves, &first, "a", "first");
        pc.save(&mut saves, &first, "b", "first");
        // It moved one of two, and ended.
        let own = pc.folder().join("steam-1");
        virtual_fs::create_dir_all(&own).unwrap();
        virtual_fs::rename(&pc.folder().join("a.save"), &own.join("a.save")).unwrap();

        pc.play(&second, "2");
        assert!(slots_in(&pc.folder()).is_empty());
        assert!(second.files().is_empty());
        pc.play(&first, "1");
        assert_eq!(slots_in(&pc.folder()).len(), 2);
    }

    #[test]
    fn a_slots_name_survives_the_cloud_and_no_other_file_is_a_save() {
        for slot in ["auto", "Auto Save 1", "Säve_-", "セーブ"] {
            let name = cloud_name(slot).unwrap();
            assert_eq!(name, name.to_lowercase());
            assert_eq!(slot_of(&name).as_deref(), Some(slot), "{name}");
        }
        assert_eq!(cloud_name(&"セ".repeat(64)), None);
        for name in [
            DELETED,
            "x.sav",
            ".save",
            ".2e.2e.2f.save",
            ".zz.save",
            ".4.save",
        ] {
            assert_eq!(slot_of(name), None, "{name}");
        }
    }
}
