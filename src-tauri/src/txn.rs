//! All-or-nothing file changes.
//!
//! A journal naming every file is on disk before anything is touched. Order of work:
//!   1. copy each existing target into the backup set and verify the copy
//!   2. copy each new file beside its target as `<name>.palm-new` and verify it
//!   3. mark the journal `applying`, then swap the files in
//!   4. run the caller's commit (saving the install record) and drop the journal
//! Any error undoes the work. After a crash or power cut, `recover` does the same from
//! the journal the next time Palm starts.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::fsx;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub target: PathBuf,
    /// The file to put there. `None` removes the target.
    pub put: Option<PathBuf>,
    pub put_sha: Option<String>,
    /// Verified copy of what was there before.
    pub undo: Option<PathBuf>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Journal {
    id: String,
    label: String,
    applying: bool,
    steps: Vec<Step>,
    made_dirs: Vec<PathBuf>,
}

/// Kept beside the backup copies so a set can be listed and restored later.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSet {
    pub id: String,
    pub label: String,
    pub at: String,
    pub files: Vec<BackupFile>,
    /// The install record these files belonged to, so an update or uninstall can be undone.
    #[serde(default)]
    pub record: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFile {
    pub target: PathBuf,
    pub copy: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Store {
    pub journal: PathBuf,
    pub backups: PathBuf,
}

pub type Progress<'a> = &'a dyn Fn(usize, usize, &str);

#[cfg(test)]
thread_local! {
    /// Stop dead after this many swaps, leaving the disk as a power cut would.
    pub static CRASH_AFTER: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

fn temp_name(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".palm-new");
    target.with_file_name(name)
}

/// Move a new file into its place. A virus scanner may hold a file just written for a moment, so a
/// refusal for being in use is tried again for a few seconds. A running game still stops it.
fn swap(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() {
        fsx::writable(to)?;
    }
    let mut left = 30;
    loop {
        match fs::rename(from, to) {
            Err(e) if left > 0 && matches!(e.raw_os_error(), Some(5 | 32)) => left -= 1,
            done => return done,
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// In a backup set once `Store::share` went through it: the checksum of each copy.
const SHARED: &str = "shared.json";

/// Code Windows can load, also while the mod is switched off.
fn is_code(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let name = name.trim_end_matches(".off").trim_end_matches(".disabled");
    crate::policy::is_program(name) || [".dll", ".asi", ".pyd", ".sys"].iter().any(|x| name.ends_with(x))
}

/// Replace `copy` with another name of `same`. Until the link is there, the copy stays.
fn link_over(same: &Path, copy: &Path) -> std::io::Result<()> {
    let tmp = temp_name(copy);
    let _ = fs::remove_file(&tmp);
    fs::hard_link(same, &tmp)?;
    fs::rename(&tmp, copy).inspect_err(|_| drop(fs::remove_file(&tmp)))
}

const HELD: &str = "Close this first, it uses the file: ";

/// Why a file could not be replaced or removed, as far as Windows can tell.
fn open(p: &Path) -> String {
    let by = fsx::users_of(p);
    if !by.is_empty() {
        return format!("{HELD}{}", by.join(", "));
    }
    if crate::policy::is_program(&p.to_string_lossy()) { "Is this program still open?" } else { "Is the game or its launcher still open?" }.into()
}

fn place(from: &Path, target: &Path) -> Result<()> {
    let tmp = temp_name(target);
    fsx::copy_verified(from, &tmp)?;
    swap(&tmp, target).with_context(|| format!("Replacing {}. {}", target.display(), open(target)))
}

impl Store {
    pub fn pending(&self) -> bool {
        self.journal.exists()
    }

    /// Carry out `changes` as one unit. `commit` gets the finished steps and must save the
    /// caller's own state; if it fails the files are put back.
    pub fn run(
        &self,
        id: &str,
        label: &str,
        changes: Vec<(PathBuf, Option<PathBuf>)>,
        progress: Progress,
        commit: impl FnOnce(&[Step]) -> Result<()>,
    ) -> Result<()> {
        ensure!(!self.pending(), "An earlier change was interrupted. Restart Palm so it can be undone first.");
        let set = self.backups.join(id);
        let size = |p: &Path| fs::metadata(p).map_or(0, |m| m.len());
        let space: Vec<_> = changes
            .iter()
            .flat_map(|(t, put)| [(set.clone(), size(t)), (t.clone(), put.as_deref().map_or(0, size))])
            .collect();
        fsx::ensure_space(&space)?;
        let mut journal = Journal { id: id.into(), label: label.into(), ..Default::default() };
        for (i, (target, put)) in changes.into_iter().enumerate() {
            // The name stays readable in the copy's, so a file the user allowed through Windows Security is allowed here too.
            let undo = target.exists().then(|| set.join(format!("{i:04}-{}", target.file_name().unwrap_or_default().to_string_lossy())));
            let put_sha = put.as_deref().map(fsx::sha256_file).transpose()?;
            journal.steps.push(Step { target, put, put_sha, undo });
        }
        fsx::write_json(&self.journal, &journal)?;
        match self.apply(&mut journal, &set, progress) {
            Ok(()) => {}
            #[cfg(test)]
            Err(e) if e.to_string() == "simulated crash" => return Err(e),
            Err(e) => return Err(self.fail(&journal, e)),
        }
        if let Err(e) = commit(&journal.steps) {
            return Err(self.fail(&journal, e));
        }
        fs::remove_file(&self.journal).context("Closing the change journal")
    }

    fn fail(&self, journal: &Journal, cause: anyhow::Error) -> anyhow::Error {
        match self.undo(journal) {
            // The program to close comes first. Behind a long path and an error number, people missed it.
            Ok(()) => match cause.downcast_ref::<String>().and_then(|t| t.split_once(HELD)) {
                Some((file, by)) => {
                    let file = file.trim_end_matches([' ', '.']).rsplit(['/', '\\']).next().unwrap_or_default();
                    anyhow::anyhow!("Close {by} completely, also in the Task Manager, and try again. It uses {file}. Nothing was changed.")
                }
                None => cause.context("Nothing was changed: every file was put back"),
            },
            Err(e) => cause.context(format!(
                "Putting files back also failed ({e:#}). Close the game and restart Palm to try again. Copies are in {}",
                self.backups.join(&journal.id).display()
            )),
        }
    }

    fn apply(&self, j: &mut Journal, set: &Path, progress: Progress) -> Result<()> {
        let total = j.steps.len();
        let mut kept = BackupSet {
            id: j.id.clone(),
            label: j.label.clone(),
            at: chrono::Utc::now().to_rfc3339(),
            files: vec![],
            record: None,
        };
        for (i, s) in j.steps.iter().enumerate() {
            if let Some(undo) = &s.undo {
                progress(i, total, "Backing up");
                fsx::copy_verified(&s.target, undo)?;
                kept.files.push(BackupFile { target: s.target.clone(), copy: undo.clone() });
            }
        }
        if !kept.files.is_empty() {
            fsx::write_json(&set.join("set.json"), &kept)?;
        }
        // A file that is already the one to put there stays, so one a program holds open is no obstacle.
        let same: Vec<bool> = j.steps.iter().map(|s| s.undo.is_some() && s.put.is_some() && fsx::sha256_file(&s.target).ok() == s.put_sha).collect();
        for i in 0..total {
            let Some(put) = j.steps[i].put.clone().filter(|_| !same[i]) else { continue };
            progress(i, total, "Copying");
            let target = j.steps[i].target.clone();
            let dir = target.parent().context("No parent folder")?;
            let missing: Vec<_> = dir.ancestors().take_while(|d| !d.exists()).map(Path::to_path_buf).collect();
            if !missing.is_empty() {
                // Journal first: undo tolerates a folder that was never made, not an unknown one.
                j.made_dirs.extend(missing.into_iter().rev());
                fsx::write_json(&self.journal, j)?;
                fs::create_dir_all(dir).with_context(|| format!("Creating {}", dir.display()))?;
            }
            let sha = fsx::copy_verified(&put, &temp_name(&target))?;
            ensure!(Some(&sha) == j.steps[i].put_sha.as_ref(), "{} changed while it was being installed", put.display());
        }
        j.applying = true;
        fsx::write_json(&self.journal, j)?;
        for (i, s) in j.steps.iter().enumerate() {
            #[cfg(test)]
            if CRASH_AFTER.get() == Some(i) {
                anyhow::bail!("simulated crash");
            }
            progress(i, total, if s.put.is_some() { "Installing" } else { "Removing" });
            if same[i] {
                continue;
            }
            if s.put.is_some() {
                swap(&temp_name(&s.target), &s.target)
                    .with_context(|| format!("Replacing {}. {}", s.target.display(), open(&s.target)))?;
            } else if s.target.exists() {
                fs::remove_file(&s.target)
                    .with_context(|| format!("Removing {}. {}", s.target.display(), open(&s.target)))?;
            }
        }
        Ok(())
    }

    fn undo(&self, j: &Journal) -> Result<()> {
        let mut first = None;
        for s in &j.steps {
            let _ = fs::remove_file(temp_name(&s.target));
            if !j.applying {
                continue;
            }
            let back = (|| match &s.undo {
                Some(copy) => {
                    // Skip files the swap never reached.
                    if s.target.exists() && fsx::sha256_file(&s.target)? == fsx::sha256_file(copy)? {
                        return Ok(());
                    }
                    place(copy, &s.target)
                }
                // Only remove what this change put there.
                None if s.target.exists() && Some(fsx::sha256_file(&s.target)?) == s.put_sha => {
                    fs::remove_file(&s.target).with_context(|| format!("Removing {}", s.target.display()))
                }
                None => Ok(()),
            })();
            if let Err(e) = back {
                first.get_or_insert(e);
            }
        }
        if let Some(e) = first {
            return Err(e); // journal and copies stay for the next attempt
        }
        for d in j.made_dirs.iter().rev() {
            let _ = fs::remove_dir(d);
        }
        let _ = fs::remove_dir_all(self.backups.join(&j.id));
        fs::remove_file(&self.journal).context("Closing the change journal")
    }

    /// Undo a change that was cut short. `committed` tells whether its record was saved,
    /// in which case only the journal is left over. Returns what was undone.
    pub fn recover(&self, committed: impl Fn(&str) -> bool) -> Result<Option<String>> {
        if !self.pending() {
            return Ok(None);
        }
        let j: Journal = fsx::read_json(&self.journal)?;
        if committed(&j.id) {
            fs::remove_file(&self.journal)?;
            return Ok(None);
        }
        self.undo(&j)?;
        Ok(Some(j.label))
    }

    pub fn sets(&self) -> Vec<BackupSet> {
        let mut sets: Vec<BackupSet> = fs::read_dir(&self.backups)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| fsx::read_json::<BackupSet>(&e.path().join("set.json")).ok())
            .filter(|s| !s.id.is_empty())
            .collect();
        sets.sort_by(|a, b| b.at.cmp(&a.at));
        sets
    }

    /// Keep content that several backup sets hold only once on the disk. An update backs up all of a mod's files,
    /// and most are the same each time. Every set keeps its files: the copies become hard links, and nothing
    /// writes into one. Mods' code stays as it is: Windows Security scans what is opened, and would warn about
    /// old copies nobody uses. Returns the bytes freed.
    pub fn share(&self) -> u64 {
        let mut known: HashMap<String, PathBuf> = HashMap::new();
        let (mut fresh, mut freed) = (vec![], 0);
        for set in self.sets() {
            let dir = self.backups.join(&set.id);
            // A missing file reads as an empty one.
            match fsx::read_json::<HashMap<String, String>>(&dir.join(SHARED)) {
                Ok(done) if dir.join(SHARED).exists() => known.extend(done.into_iter().map(|(name, sha)| (sha, dir.join(name)))),
                _ => fresh.push((dir, set)),
            }
        }
        for (dir, set) in fresh {
            // A change is under way, or was interrupted: next time.
            if self.pending() {
                break;
            }
            let mut done = HashMap::new();
            for copy in set.files.iter().map(|f| &f.copy).filter(|c| c.parent() == Some(&dir) && !is_code(c)) {
                let (Ok(sha), Some(name), Ok(size)) = (fsx::sha256_file(copy), copy.file_name(), fs::metadata(copy).map(|m| m.len())) else { continue };
                // Read once more: a damaged copy must not take the place of a good one.
                match known.get(&sha).filter(|k| *k != copy && fsx::sha256_file(k).is_ok_and(|s| s == sha)) {
                    // Too small to matter: the file system keeps these in its table.
                    _ if size < 1024 => continue,
                    Some(same) if link_over(same, copy).is_ok() => freed += size,
                    _ => drop(known.insert(sha.clone(), copy.clone())),
                }
                done.insert(name.to_string_lossy().into_owned(), sha);
            }
            let _ = fsx::write_json(&dir.join(SHARED), &done);
        }
        freed
    }

    pub fn drop_set(&self, id: &str) -> Result<()> {
        ensure!(fsx::safe_name(id), "Invalid backup name");
        let dir = self.backups.join(id);
        if dir.exists() {
            fs::remove_dir_all(&dir).with_context(|| format!("Deleting {}", dir.display()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fx {
        t: tempfile::TempDir,
        store: Store,
    }
    impl Fx {
        fn new() -> Self {
            let t = tempfile::tempdir().unwrap();
            let store = Store { journal: t.path().join("d/journal.json"), backups: t.path().join("d/backups") };
            for (f, b) in [("game/keep.ini", "original"), ("game/old.asi", "old"), ("new/a", "A"), ("new/b", "B")] {
                let p = t.path().join(f);
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(p, b).unwrap();
            }
            Fx { t, store }
        }
        fn p(&self, s: &str) -> PathBuf {
            self.t.path().join(s)
        }
        fn changes(&self) -> Vec<(PathBuf, Option<PathBuf>)> {
            vec![
                (self.p("game/keep.ini"), Some(self.p("new/a"))),
                (self.p("game/sub/deep/b.asi"), Some(self.p("new/b"))),
                (self.p("game/old.asi"), None),
            ]
        }
        fn untouched(&self) {
            assert_eq!(fsx::walk(&self.p("game")).unwrap(), ["keep.ini", "old.asi"]);
            assert_eq!(fs::read_to_string(self.p("game/keep.ini")).unwrap(), "original");
            assert_eq!(fs::read_to_string(self.p("game/old.asi")).unwrap(), "old");
            assert!(!self.p("game/sub").exists());
            assert!(!self.store.pending());
        }
    }

    #[test]
    fn the_same_content_is_kept_once_and_every_backup_still_works() {
        let f = Fx::new();
        let (game, big) = (f.p("game/big.rpf"), "x".repeat(5000));
        let put = |text: &str| {
            let p = f.p("new/big");
            fs::write(&p, text).unwrap();
            vec![(game.clone(), Some(p))]
        };
        fs::write(&game, &big).unwrap();
        for (id, next) in [("a", big.as_str()), ("b", big.as_str()), ("c", "other")] {
            f.store.run(id, "x", put(next), &|_, _, _| {}, |_| Ok(())).unwrap();
        }
        assert_eq!(f.store.share(), 10_000, "three copies of the same, one stays");
        assert_eq!(f.store.share(), 0, "done once");
        let copies: Vec<PathBuf> = ["a", "b", "c"].map(|id| f.store.backups.join(id).join("0000-big.rpf")).into();
        assert!(copies.iter().all(|c| fs::read_to_string(c).unwrap() == big));

        // A later set joins them, and going back to a backup writes to the game's file only.
        place(&copies[0], &game).unwrap();
        f.store.run("d", "x", put("new"), &|_, _, _| {}, |_| Ok(())).unwrap();
        assert_eq!((f.store.share(), fs::read_to_string(&game).unwrap().as_str()), (5000, "new"));
        place(&copies[1], &game).unwrap();
        fs::write(&game, "changed by the game").unwrap();
        for id in ["a", "b", "d"] {
            f.store.drop_set(id).unwrap();
        }
        assert_eq!(fs::read_to_string(&copies[2]).unwrap(), big, "the others may go");

        // A damaged copy is not taken for the others.
        fs::write(&copies[2], "damaged").unwrap();
        fs::write(&game, &big).unwrap();
        f.store.run("e", "x", put("new"), &|_, _, _| {}, |_| Ok(())).unwrap();
        assert_eq!(f.store.share(), 0);
        assert_eq!(fs::read_to_string(f.store.backups.join("e").join("0000-big.rpf")).unwrap(), big);
    }

    #[test]
    fn old_copies_of_a_mods_code_are_left_alone() {
        let f = Fx::new();
        for name in ["mod.asi", "Mod.DLL", "mod.asi.off", "mod.dll.disabled", "tool.exe"] {
            let game = f.p("game").join(name);
            fs::write(&game, "x".repeat(5000)).unwrap();
            for n in ["a", "b"] {
                let p = f.p("new/again");
                fs::write(&p, "x".repeat(5000)).unwrap();
                f.store.run(&format!("{n}-{name}"), "x", vec![(game.clone(), Some(p))], &|_, _, _| {}, |_| Ok(())).unwrap();
            }
        }
        assert_eq!(f.store.share(), 0);
        let noted: HashMap<String, String> = fsx::read_json(&f.store.backups.join("a-mod.asi").join(SHARED)).unwrap();
        assert!(noted.is_empty(), "not even read");
        assert!(!is_code(Path::new("textures.rpf")) && !is_code(Path::new("script.luau")));
    }

    #[test]
    fn applies_everything_and_keeps_verified_copies() {
        let f = Fx::new();
        f.store.run("t1", "x", f.changes(), &|_, _, _| {}, |_| Ok(())).unwrap();
        assert_eq!(fsx::walk(&f.p("game")).unwrap(), ["keep.ini", "sub/deep/b.asi"]);
        assert_eq!(f.store.sets()[0].files.len(), 2);
        assert!(!f.store.pending());
    }

    #[test]
    fn failed_commit_puts_everything_back() {
        let f = Fx::new();
        let e = f.store.run("t1", "x", f.changes(), &|_, _, _| {}, |_| anyhow::bail!("disk full")).unwrap_err();
        assert!(format!("{e:#}").contains("disk full"));
        f.untouched();
    }

    #[test]
    fn a_crash_at_any_point_is_undone_on_next_start() {
        for at in 0..3 {
            let f = Fx::new();
            CRASH_AFTER.set(Some(at));
            assert!(f.store.run("t1", "Installing X", f.changes(), &|_, _, _| {}, |_| Ok(())).is_err());
            CRASH_AFTER.set(None);
            assert!(f.store.pending());
            assert!(f.store.run("t2", "y", vec![], &|_, _, _| {}, |_| Ok(())).is_err(), "blocked until recovered");
            assert_eq!(f.store.recover(|_| false).unwrap().as_deref(), Some("Installing X"));
            f.untouched();
        }
    }

    #[test]
    fn a_saved_record_means_the_change_stands() {
        let f = Fx::new();
        f.store.run("t1", "x", f.changes(), &|_, _, _| {}, |_| Ok(())).unwrap();
        fsx::write_json(&f.store.journal, &Journal { id: "t1".into(), applying: true, ..Default::default() }).unwrap();
        assert_eq!(f.store.recover(|id| id == "t1").unwrap(), None);
        assert!(f.p("game/sub/deep/b.asi").exists() && !f.store.pending());
    }

    #[test]
    fn a_write_protected_file_is_replaced_removed_and_put_back() {
        let protect = |f: &Fx| {
            for p in ["game/keep.ini", "game/old.asi", "new/a"] {
                let mut now = fs::metadata(f.p(p)).unwrap().permissions();
                now.set_readonly(true);
                fs::set_permissions(f.p(p), now).unwrap();
            }
        };
        let f = Fx::new();
        protect(&f);
        f.store.run("t1", "x", f.changes(), &|_, _, _| {}, |_| Ok(())).unwrap();
        assert_eq!(fs::read_to_string(f.p("game/keep.ini")).unwrap(), "A");
        assert!(!f.p("game/old.asi").exists());
        let f = Fx::new();
        protect(&f);
        assert!(f.store.run("t1", "x", f.changes(), &|_, _, _| {}, |_| anyhow::bail!("disk full")).is_err());
        f.untouched();
    }

    #[test]
    fn a_locked_file_stops_the_change_and_rolls_back() {
        use std::os::windows::fs::OpenOptionsExt;
        let f = Fx::new();
        // Share reads only, as a running game does: the copy works, the removal fails.
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(f.p("game/old.asi")).unwrap();
        let e = f.store.run("t1", "x", f.changes(), &|_, _, _| {}, |_| Ok(())).unwrap_err();
        let said = format!("{e:#}");
        assert!(said.starts_with("Close ") && said.ends_with(" completely, also in the Task Manager, and try again. It uses old.asi. Nothing was changed."), "{said}");
        drop(held);
        f.untouched();
    }

    #[test]
    fn a_locked_file_that_is_already_right_does_not_stop_the_change() {
        use std::os::windows::fs::OpenOptionsExt;
        let f = Fx::new();
        fs::write(f.p("game/keep.ini"), "A").unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(f.p("game/keep.ini")).unwrap();
        f.store.run("t1", "x", f.changes(), &|_, _, _| {}, |_| Ok(())).unwrap();
        drop(held);
        assert_eq!(fsx::walk(&f.p("game")).unwrap(), ["keep.ini", "sub/deep/b.asi"]);
    }

    #[test]
    fn a_file_held_for_a_moment_is_replaced_once_it_is_free() {
        use std::os::windows::fs::OpenOptionsExt;
        let f = Fx::new();
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(f.p("game/keep.ini")).unwrap();
        let free = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(700));
            drop(held);
        });
        f.store.run("t1", "x", f.changes(), &|_, _, _| {}, |_| Ok(())).unwrap();
        free.join().unwrap();
        assert_eq!(fs::read_to_string(f.p("game/keep.ini")).unwrap(), "A");
    }
}
