//! A runner that moved: its launcher now installs it elsewhere, or its folder was moved by hand.
//! Palm takes the mods along. It copies what the old folder holds and never moves or deletes
//! anything there, then manages the same mods in the new folder. One step back undoes it.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    detect, foundation, fsx,
    library::{self, Record},
    runner::{self, Runner},
};

/// What Palm found: mods tracked in `from_dir`, and the same runner now in `to_dir` without any.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    /// The runner's exe as Palm has it; it may be gone.
    pub from: PathBuf,
    pub to: PathBuf,
    pub from_dir: PathBuf,
    pub to_dir: PathBuf,
    pub name: String,
    pub version: Option<String>,
    pub mods: usize,
    /// The old folder holds no runner any more: it was moved or removed, not installed a second time.
    pub gone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    /// VISE and ViceHook, with what they need to load.
    Loaders,
    Mods,
    /// Settings files of mods and loaders, and the runner's own key bindings.
    Settings,
    /// Files in the mod folders that no mod Palm tracks owns: a mod's data, textures, saved state.
    Other,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub from: PathBuf,
    pub to: PathBuf,
    pub part: Part,
    pub size: u64,
    /// The same file is already in the new folder.
    pub there: bool,
    /// Another file of that name is in the new folder. It is kept: Palm never overwrites there.
    pub differs: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartInfo {
    pub part: Part,
    pub files: usize,
    /// Mods by name, or files by their place in the folder; the first few.
    pub names: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub parts: Vec<PartInfo>,
    /// Files that are already in the new folder, as when the whole folder was moved by hand.
    pub there: usize,
    pub differs: usize,
    /// Files of tracked mods that are in neither folder.
    pub missing: usize,
    pub bytes: u64,
}

/// What the move changed, kept so it can be taken back.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Done {
    pub from: PathBuf,
    pub to: PathBuf,
    pub from_dir: PathBuf,
    pub to_dir: PathBuf,
    pub name: String,
    pub version: Option<String>,
    pub mods: usize,
    pub copied: usize,
    /// Files this move put into the new folder; undo removes exactly these.
    pub created: Vec<PathBuf>,
    /// The records as they were.
    pub before: Vec<Record>,
    pub runner_exe: Option<PathBuf>,
    pub mods_dir: Option<PathBuf>,
}

/// The Americas Launcher shares saves between runners and keeps each runner's save folder in a
/// list. When it moved the runner's data, the list may still name the old folder, and it then
/// refuses to start the game.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shared {
    /// The launcher's list.
    pub file: PathBuf,
    pub name: String,
    /// The save folder the list names; it is gone.
    pub old: PathBuf,
    /// The same folder beside the runner, where it is now.
    pub new: PathBuf,
}

const SHARING: &str = "shared-saves/sharing.json";

/// The entry for this runner in the launcher's list, when its folder is gone and the runner has it now.
pub fn shared(launcher: &Path, runner_dir: &Path, runner_name: &str) -> Option<Shared> {
    let file = launcher.join(SHARING);
    let list: serde_json::Value = serde_json::from_slice(&fs::read(&file).ok()?).ok()?;
    let runners = list["Runners"].as_array()?;
    let listed = |dir: &Path| runners.iter().any(|r| r["Folder"].as_str().is_some_and(|f| runner::same_path(Path::new(f), dir)));
    runners.iter().find_map(|r| {
        let old = PathBuf::from(r["Folder"].as_str()?);
        let name = r["Name"].as_str()?;
        // ...\data\<title>\saves: the title's folder is the same beside the runner
        let title = old.parent()?.file_name()?;
        let new = runner_dir.join("data").join(title).join("saves");
        // A drive that is not plugged in is not a folder that is gone.
        let gone = !old.exists() && old.ancestors().last().is_some_and(Path::exists);
        (name.eq_ignore_ascii_case(runner_name) && old.file_name()? == "saves" && gone && new.is_dir() && !listed(&new))
            .then(|| Shared { file: file.clone(), name: name.into(), old, new })
    })
}

/// Name the new folder in the launcher's list. Nothing else in it changes; the list as it was is kept beside it.
pub fn share(s: &Shared) -> Result<()> {
    let text = fs::read_to_string(&s.file)?;
    let (old, new) = (serde_json::to_string(&s.old)?, serde_json::to_string(&s.new)?);
    ensure!(text.matches(&old).count() == 1, "The launcher's list of save folders is not as expected");
    fs::copy(&s.file, s.file.with_extension("json.before-palm"))?;
    fsx::write_atomic(&s.file, text.replace(&old, &new).as_bytes())
}

/// The path below `base`, whatever the case of the letters.
pub fn under(path: &Path, base: &Path) -> Option<PathBuf> {
    let (p, b) = (path.to_string_lossy().replace('/', "\\"), base.to_string_lossy().replace('/', "\\"));
    let b = b.trim_end_matches('\\');
    // `get`: the cut may fall inside a letter such as é when the two paths have nothing in common.
    (p.get(..b.len())?.eq_ignore_ascii_case(b) && p.as_bytes().get(b.len()) == Some(&b'\\') && p.len() > b.len() + 1).then(|| PathBuf::from(&p[b.len() + 1..]))
}

/// Where a file of the runner in `from` belongs for the one in `to`. LMB also keeps mods and
/// settings in the folder above its `bin`, so between two LMBs those go along.
pub fn shift(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    under(path, from).map(|rel| to.join(rel)).or_else(|| Some(runner::lmb_home(to)?.join(under(path, &runner::lmb_home(from)?)?)))
}

/// A build the launcher made from source. From launcher 3.5.4 on it installs a release instead.
fn is_build(exe: &Path) -> bool {
    exe.to_string_lossy().replace('/', "\\").to_lowercase().contains("\\americaslauncher\\sources\\")
}

fn tracked(records: &[Record], dir: &Path) -> usize {
    records.iter().filter(|r| runner::same_path(&r.runner_dir, dir)).count()
}

/// Worth looking for a moved runner at all? Cheap, so every start can ask.
pub fn maybe(current: Option<&Path>, records: &[Record]) -> bool {
    // A custom folder has no exe that could move.
    let Some(exe) = current.filter(|e| !e.is_dir()) else { return false };
    if runner::kind(exe) == Some(runner::SUSPECT) {
        return updated(exe).is_some();
    }
    let dir = exe.parent().unwrap_or(exe);
    let mine = tracked(records, dir);
    (mine > 0 && (!exe.is_file() || is_build(exe))) || (mine == 0 && records.iter().any(|r| !has_runner(&r.runner_dir)))
}

/// The engine Suspect starts now, when an update or the user's choice made it another one than this.
pub fn updated(exe: &Path) -> Option<PathBuf> {
    let now = runner::suspect_engine(&runner::suspect_home(exe.parent()?))?;
    (runner::kind(exe) == Some(runner::SUSPECT) && !runner::same_path(&now, exe)).then_some(now)
}

/// Mods in this engine's own folder that the engine in `to_dir` lacks, tracked or put there by hand.
/// Suspect gives every version a folder of its own; only the `mods` folder in its home is for all.
pub fn left_behind(exe: &Path, to_dir: &Path, records: &[Record]) -> usize {
    let dir = exe.parent().unwrap_or(exe);
    let old = runner::inspect(exe, None, None).ok();
    let (items, _) = plan(dir, to_dir, old.as_ref(), records, None);
    let todo: Vec<&Item> = items.iter().filter(|i| !i.there).collect();
    let of = |r: &&Record| r.files.iter().filter_map(|f| f.locate()).any(|(at, _)| todo.iter().any(|i| runner::same_path(&i.from, &at)));
    let loads = |i: &&&Item| i.part == Part::Other && i.from.file_name().is_some_and(|n| n != crate::keylist::SCRIPT) && i.from.extension().is_some_and(|e| ["asi", "dll", "luau"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    records.iter().filter(|r| runner::same_path(&r.runner_dir, dir)).filter(of).count() + todo.iter().filter(loads).count()
}

/// Whether a record has nothing in its runner's own folder, as mods in the folder Suspect's versions share.
pub fn stays(r: &Record) -> bool {
    r.files.iter().all(|f| under(&f.path, &r.runner_dir).is_none())
}

/// A VISE of the user's own stays with its engine when Suspect's launcher has put its VISE into the new one:
/// files of both in one folder would be neither. Palm offers to manage it there again.
pub fn vise_stays(r: &Record, new_dir: &Path) -> bool {
    r.framework.as_deref() == Some("vise") && runner::is_suspect_dir(new_dir) && new_dir.join("vise_core.dll").is_file() && !crate::suspect::ours(new_dir)
}

/// What Suspect's launcher puts into an engine's folder by itself. An older version's copy in a
/// newer engine would keep the launcher from installing its own.
fn suspect_brings(rel: &Path) -> bool {
    let n = rel.to_string_lossy().replace('\\', "/").to_lowercase();
    ["scripts/lib/", "plugins/locales/", "plugins/disabled/", "plugins/kerosene", "profiles/", "tools/"].iter().any(|d| n.starts_with(d))
        || (n.starts_with("plugins/vise-") && n.ends_with(".asi"))
        || ["plugins/spotifyradiovise.asi", "plugins/vi-emotes-pose.asi"].contains(&n.as_str())
}

fn has_runner(dir: &Path) -> bool {
    fs::read_dir(dir).into_iter().flatten().flatten().any(|e| runner::kind(&e.path()).is_some() && e.path().is_file())
}

/// The move Palm suggests, if any. `found` are the runners the launchers know; `known` the ones
/// the user set up beside the current one, which are theirs on purpose; `skipped` the one they said "later" to.
pub fn offer(current: &Path, records: &[Record], found: &[detect::Candidate], known: &[PathBuf], skipped: Option<&Path>) -> Option<Offer> {
    let dir = current.parent().unwrap_or(current);
    let mine = tracked(records, dir);
    let make = |from: &Path, from_dir: &Path, to: &Path, mods: usize, gone: bool| {
        let r = runner::inspect(to, None, None).ok()?;
        (!skipped.is_some_and(|s| runner::same_path(s, to))).then(|| Offer {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            from_dir: from_dir.to_path_buf(),
            to_dir: r.dir.clone(),
            name: r.name,
            version: r.version,
            mods,
            gone,
        })
    };
    if runner::kind(current) == Some(runner::SUSPECT) {
        let to = updated(current)?;
        let left = left_behind(current, to.parent()?, records);
        return (left > 0).then(|| make(current, dir, &to, left, !current.is_file())).flatten();
    }
    if mine > 0 {
        // The launcher now runs another copy of this runner, or this one is gone.
        let gone = !current.is_file();
        return found
            .iter()
            .filter(|c| !runner::same_path(&c.path, current) && runner::kind(&c.path) == runner::kind(current))
            .filter(|c| !known.iter().any(|k| runner::same_path(k, &c.path)))
            .filter(|c| tracked(records, c.path.parent().unwrap_or(&c.path)) == 0)
            .find(|c| gone || (is_build(current) && c.found_by == detect::RELEASE))
            .and_then(|c| make(current, dir, &c.path, mine, gone));
    }
    // The user pointed Palm at the runner's new place; its mods are still tracked in a folder without a runner.
    // A custom folder, or another kind of runner in the list, holds its mods on purpose.
    let other = |d: &Path| known.iter().any(|k| (k.is_dir() && runner::same_path(k, d)) || (runner::kind(k) != runner::kind(current) && k.parent().is_some_and(|p| runner::same_path(p, d))));
    let orphan = records.iter().map(|r| r.runner_dir.clone()).find(|d| !runner::same_path(d, dir) && !has_runner(d) && !other(d))?;
    make(&orphan.join(current.file_name()?), &orphan, current, tracked(records, &orphan), true)
}

fn loader_file(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("vise") || n.starts_with("vicehook") || n.starts_with("xinput1_4.dll") || n == ".vise-install-manifest.json"
}

/// Logs and crash reports say what happened in the old folder; they are not carried over.
fn leftover(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".log") || n.ends_with(".pdb") || (n.contains("crash") && n.ends_with(".txt"))
}

pub fn is_loader(rec: &Record) -> bool {
    foundation::info(&rec.info.uid).is_some()
}

/// Every file to take from `old_dir` to `new_dir`, and how many files of tracked mods are in neither.
/// `old` is the runner there while it still exists; `controls` its own key bindings file.
pub fn plan(old_dir: &Path, new_dir: &Path, old: Option<&Runner>, records: &[Record], controls: Option<&Path>) -> (Vec<Item>, usize) {
    let mine: Vec<&Record> = records.iter().filter(|r| runner::same_path(&r.runner_dir, old_dir)).collect();
    let mut files: BTreeMap<String, (PathBuf, Part)> = BTreeMap::new();
    let key = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    let mut missing = 0;
    let staying: std::collections::HashSet<String> = mine.iter().filter(|r| vise_stays(r, new_dir)).flat_map(|r| &r.files).filter_map(|f| f.locate()).map(|(at, _)| key(&at)).collect();
    let suspect = new_dir.join("victory-suspect.exe").is_file();
    // What the tracked mods own, wherever it is parked.
    for r in mine.iter().filter(|r| !vise_stays(r, new_dir)) {
        let part = if is_loader(r) { Part::Loaders } else { Part::Mods };
        for f in r.files.iter().filter(|f| !f.game && shift(&f.path, old_dir, new_dir).is_some()) {
            match f.locate() {
                Some((at, _)) => drop(files.insert(key(&at), (at, part))),
                None if shift(&f.path, old_dir, new_dir).is_some_and(|to| !to.exists()) => missing += 1,
                None => {}
            }
        }
        for p in library::option_files(r).into_iter().filter(|p| shift(p, old_dir, new_dir).is_some()) {
            files.entry(key(&p)).or_insert((p, Part::Settings));
        }
    }
    // The folders mods live in: whatever else is there belongs to some mod, or to the user.
    // `profiles` and `tools` are VISE's own: without its profile it does not load.
    let mut dirs: Vec<PathBuf> = ["mods", "plugins", "scripts", "profiles", "tools"].iter().map(|d| old_dir.join(d)).collect();
    if let Some(r) = old {
        dirs.extend(r.native_dirs.iter().cloned());
        dirs.extend(r.vise.iter().flat_map(|v| [r.dir.join(&v.plugins), r.dir.join(&v.scripts)]));
    }
    for d in dirs.iter().filter(|d| shift(d, old_dir, new_dir).is_some() && d.is_dir()) {
        let loaders = d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("profiles") || n.eq_ignore_ascii_case("tools"));
        for rel in fsx::walk(d).unwrap_or_default() {
            let p = d.join(rel.replace('/', "\\"));
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            // LMB's launcher keeps rollback copies of its own in its mods folder.
            if (suspect && under(&p, old_dir).is_some_and(|r| suspect_brings(&r))) || leftover(&name) || rel.starts_with(".clean-session-stash") || rel.starts_with(".versions") {
                continue;
            }
            let part = if loaders { Part::Loaders } else if library::is_settings(&p) { Part::Settings } else { Part::Other };
            files.entry(key(&p)).or_insert((p, part));
        }
    }
    // Beside the exe: what VISE and ViceHook need to load, and the runner's key bindings.
    for e in fs::read_dir(old_dir).into_iter().flatten().flatten() {
        let (p, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
        // Of a VISE of the user's own in Suspect the record names every file but its settings.
        let mine = !suspect || (name.eq_ignore_ascii_case("vise.ini") && crate::suspect::ours(old_dir));
        if mine && p.is_file() && loader_file(&name) && !leftover(&name) {
            let part = if library::is_settings(&p) { Part::Settings } else { Part::Loaders };
            files.entry(key(&p)).or_insert((p, part));
        }
    }
    if let Some(c) = controls.filter(|c| c.is_file() && shift(c, old_dir, new_dir).is_some()) {
        files.entry(key(c)).or_insert((c.to_path_buf(), Part::Settings));
    }
    let items = files
        .into_iter()
        .filter(|(k, _)| !staying.contains(k))
        .filter_map(|(_, (from, part))| {
            let to = shift(&from, old_dir, new_dir)?;
            let size = fs::metadata(&from).map_or(0, |m| m.len());
            let same = to.is_file() && fs::metadata(&to).is_ok_and(|m| m.len() == size) && fsx::sha256_file(&from).ok() == fsx::sha256_file(&to).ok();
            Some(Item { there: same, differs: to.exists() && !same, from, to, part, size })
        })
        .collect();
    (items, missing)
}

pub fn preview(items: &[Item], missing: usize, records: &[Record], old_dir: &Path) -> Preview {
    let parts = [Part::Loaders, Part::Mods, Part::Settings, Part::Other]
        .into_iter()
        .map(|part| {
            let of: Vec<&Item> = items.iter().filter(|i| i.part == part).collect();
            let names: Vec<String> = match part {
                Part::Loaders | Part::Mods => records
                    .iter()
                    .filter(|r| runner::same_path(&r.runner_dir, old_dir) && is_loader(r) == (part == Part::Loaders))
                    .map(|r| foundation::info(&r.info.uid).map_or(r.info.name.clone(), |m| m.name))
                    .collect(),
                _ => of.iter().filter_map(|i| under(&i.from, old_dir).or_else(|| under(&i.from, &runner::lmb_home(old_dir)?))).map(|p| p.to_string_lossy().into_owned()).take(40).collect(),
            };
            PartInfo { part, files: of.len(), names }
        })
        .collect();
    let todo = || items.iter().filter(|i| !i.there && !i.differs);
    Preview { parts, there: items.iter().filter(|i| i.there).count(), differs: items.iter().filter(|i| i.differs).count(), missing, bytes: todo().map(|i| i.size).sum() }
}

/// Copy the chosen parts. Returns the files it created; on a failure it removes them again.
pub fn copy(items: &[Item], parts: &[Part], new_dir: &Path, progress: &dyn Fn(usize, usize, &str)) -> Result<Vec<PathBuf>> {
    let todo: Vec<&Item> = items.iter().filter(|i| parts.contains(&i.part) && !i.there && !i.differs).collect();
    fsx::ensure_space(&[(new_dir.to_path_buf(), todo.iter().map(|i| i.size).sum())])?;
    let mut created = vec![];
    for (n, i) in todo.iter().enumerate() {
        progress(n, todo.len(), &i.to.file_name().unwrap_or_default().to_string_lossy());
        if i.to.exists() {
            remove(&created, new_dir);
            bail!("{} appeared in the new folder meanwhile", i.to.display());
        }
        if let Err(e) = fsx::copy_verified(&i.from, &i.to) {
            let _ = fs::remove_file(&i.to);
            remove(&created, new_dir);
            return Err(e);
        }
        created.push(i.to.clone());
    }
    Ok(created)
}

/// Take back what a move put into the new folder.
pub fn remove(created: &[PathBuf], new_dir: &Path) {
    for p in created.iter().rev() {
        let _ = fs::remove_file(p);
        if let Some(d) = p.parent() {
            fsx::prune_empty(d, runner::lmb_home(new_dir).as_deref().unwrap_or(new_dir));
        }
    }
}

/// Undo: remove what the move copied, but only where the old folder still has the very same file.
/// A file changed since, or one that is the only copy left, stays.
pub fn take_back(done: &Done) {
    let same = |p: &PathBuf| {
        let old = shift(p, &done.to_dir, &done.from_dir);
        old.is_some_and(|o| o.is_file() && fsx::sha256_file(&o).ok() == fsx::sha256_file(p).ok())
    };
    let gone: Vec<PathBuf> = done.created.iter().filter(|p| same(p)).cloned().collect();
    remove(&gone, &done.to_dir);
}

/// The record as it reads in the new folder.
pub fn rehomed(rec: &Record, old_dir: &Path, new_dir: &Path) -> Record {
    let to = |p: &Path| shift(p, old_dir, new_dir).unwrap_or_else(|| p.to_path_buf());
    let mut r = rec.clone();
    r.runner_dir = new_dir.to_path_buf();
    r.files.iter_mut().for_each(|f| f.path = to(&f.path));
    r.dirs.iter_mut().for_each(|d| *d = to(d));
    // What it replaced in Suspect was the VISE of that engine. Each engine gets its own from the launcher.
    if r.framework.as_deref() == Some("vise") && runner::is_suspect_dir(new_dir) {
        r.files.iter_mut().for_each(|f| f.backup = None);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_two_lmbs_the_mods_beside_the_launcher_go_along() {
        let ((_a, exe), (_b, exe2)) = (runner::tests::lmb_fixture(), runner::tests::lmb_fixture());
        let (old, new) = (exe.parent().unwrap(), exe2.parent().unwrap());
        let (home, home2) = (old.parent().unwrap(), new.parent().unwrap());
        for f in ["mods/Hand.asi", "mods/.versions/vise/previous/x.dll", "mods/Tracked.asi", "bin/mods/In.asi", "bindings.ini"] {
            fs::create_dir_all(home.join(f).parent().unwrap()).unwrap();
            fs::write(home.join(f), f).unwrap();
        }
        let mut r = rec("1", "t", old, &[]);
        r.files = vec![RecFile { path: home.join("mods").join("Tracked.asi"), sha256: String::new(), slot: Some(Slot::Native), backup: None, game: false }];
        let from = runner::inspect(&exe, None, None).unwrap();
        let (items, missing) = plan(old, new, Some(&from), std::slice::from_ref(&r), Some(&home.join("bindings.ini")));
        assert_eq!(missing, 0);
        let created = copy(&items, &[Part::Mods, Part::Settings, Part::Other], new, &|_, _, _| {}).unwrap();
        for f in ["mods/Hand.asi", "mods/Tracked.asi", "bin/mods/In.asi", "bindings.ini"] {
            assert!(home2.join(f).is_file(), "{f}");
        }
        assert!(!home2.join("mods/.versions").exists());
        assert_eq!(rehomed(&r, old, new).files[0].path, home2.join("mods").join("Tracked.asi"));
        take_back(&Done { from_dir: old.into(), to_dir: new.into(), created, ..Default::default() });
        assert!(!home2.join("mods/Hand.asi").exists() && !home2.join("bindings.ini").exists() && exe2.is_file());
    }

    #[test]
    fn a_suspect_update_takes_only_the_mods_of_the_old_version_along() {
        let (_t, exe, _) = runner::tests::suspect_fixture();
        let old = exe.parent().unwrap();
        let home = runner::suspect_home(old);
        let recs = [rec("plugin", "github:a/p", old, &["plugins/P.asi", "plugins/P.ini"]), {
            let mut n = rec("native", "github:a/n", &home, &["mods/N.asi"]);
            n.runner_dir = old.into();
            n
        }];
        // What the launcher brings, and a script put there by hand
        for f in ["vise_core.dll", "xinput1_4.dll", "vise-bundle.json", "plugins/vise-menu.asi", "scripts/lib/ui_kit.luau", "profiles/1.0.2.1.json", "scripts/hand.luau"] {
            fs::create_dir_all(old.join(f).parent().unwrap()).unwrap();
            fs::write(old.join(f), f).unwrap();
        }
        assert!(!maybe(Some(&exe), &recs) && offer(&exe, &recs, &[], &[], None).is_none(), "nothing newer yet");
        let now = runner::tests::suspect_install(&home, "v2.3.0", "suspect.toml", 200);
        let new = now.parent().unwrap();
        let o = offer(&exe, &recs, &[], &[], None).unwrap();
        assert_eq!((o.mods, &o.to, o.version.as_deref(), o.gone), (2, &now, Some("2.3.0"), false));
        assert!(offer(&exe, &recs, &[], &[], Some(&now)).is_none(), "not again after a no");
        let from = runner::inspect(&exe, None, None).unwrap();
        let (items, missing) = plan(old, new, Some(&from), &recs, None);
        let created = copy(&items, &[Part::Loaders, Part::Mods, Part::Settings, Part::Other], new, &|_, _, _| {}).unwrap();
        let mut names: Vec<_> = created.iter().map(|p| under(p, new).unwrap().to_string_lossy().replace('\\', "/")).collect();
        names.sort();
        assert_eq!((names, missing), (vec!["plugins/P.asi".to_string(), "plugins/P.ini".into(), "scripts/hand.luau".into()], 0));
        assert!(stays(&recs[1]) && !stays(&recs[0]));
        let moved = rehomed(&recs[1], old, new);
        assert_eq!((moved.runner_dir.as_path(), &moved.files[0].path), (new, &recs[1].files[0].path), "a mod for every version stays where it is");
        assert_eq!(left_behind(&exe, new, &recs), 0);
    }

    #[test]
    fn a_vise_of_the_users_own_goes_along_to_suspects_new_engine() {
        let (_t, exe, _) = runner::tests::suspect_fixture();
        let old = exe.parent().unwrap();
        let home = runner::suspect_home(old);
        let mut vise = rec("vise", foundation::VISE, old, &["vise_core.dll", "xinput1_4.dll", "plugins/vise-menu.asi", "scripts/lib/ui_kit.luau", "profiles/1.0.2.1.json"]);
        vise.framework = Some("vise".into());
        vise.files[0].backup = Some("old".into());
        fs::write(old.join("vise.ini"), "[vise]").unwrap();
        crate::suspect::settle(&home, &|d| d == old).unwrap_err();
        let new = runner::tests::suspect_install(&home, "v2.3.0", "suspect.toml", 200).parent().unwrap().to_path_buf();
        let recs = [vise];
        assert_eq!(left_behind(&exe, &new, &recs), 1);
        let (items, missing) = plan(old, &new, None, &recs, None);
        copy(&items, &[Part::Loaders, Part::Settings], &new, &|_, _, _| {}).unwrap();
        assert!(missing == 0 && recs[0].files.iter().all(|f| shift(&f.path, old, &new).unwrap().is_file()) && new.join("vise.ini").is_file());
        assert!(rehomed(&recs[0], old, &new).files.iter().all(|f| f.backup.is_none()), "the new engine has another VISE to go back to");

        // The launcher was quicker: its VISE is in the newer engine already, and nothing of the other joins it.
        let newer = runner::tests::suspect_install(&home, "v2.4.0", "suspect.toml", 300).parent().unwrap().to_path_buf();
        fs::write(newer.join("vise_core.dll"), "MZ theirs").unwrap();
        fs::remove_file(old.join("vise.ini")).unwrap();
        assert!(plan(old, &newer, None, &recs, None).0.is_empty() && vise_stays(&recs[0], &newer) && !vise_stays(&recs[0], &new.join("none")));
        assert_eq!(left_behind(&exe, &newer, &recs), 0);
    }
    use crate::library::RecFile;
    use crate::runner::Slot;
    use crate::sources::ModInfo;

    fn rec(id: &str, uid: &str, dir: &Path, files: &[&str]) -> Record {
        let files = files
            .iter()
            .map(|f| {
                let p = dir.join(f);
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(&p, f.as_bytes()).unwrap();
                RecFile { path: p.clone(), sha256: fsx::sha256_file(&p).unwrap(), slot: f.ends_with(".asi").then_some(Slot::Native), backup: None, game: false }
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "id": id, "change": id, "info": ModInfo { uid: uid.into(), name: id.into(), ..Default::default() }, "version": "1", "asset": "a.zip",
            "runnerDir": dir, "installedAt": "", "updatedAt": "", "files": Vec::<RecFile>::new(), "dirs": [dir.join("mods").join("Data")],
            "framework": null, "manifestId": null, "needs": [], "builds": null, "seenBuild": null, "adopted": false, "report": null
        }))
        .map(|mut r: Record| {
            r.files = files;
            r
        })
        .unwrap()
    }

    fn two() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join("AmericasLauncher").join("sources").join("vodka").join("target").join("release");
        let new = t.path().join("vodka");
        for d in [&old, &new] {
            fs::create_dir_all(d).unwrap();
            fs::write(d.join("vodka.exe"), "MZ").unwrap();
        }
        (t, old, new)
    }

    #[test]
    fn the_launchers_list_of_save_folders_follows_the_runner() {
        let (t, _old, new) = two();
        let al = t.path().join("AmericasLauncher");
        let gone = t.path().join("larp").join("data").join("7952987A").join("saves");
        let other = t.path().join("CNF").join("data").join("7952987A").join("saves");
        fs::create_dir_all(&other).unwrap();
        fs::create_dir_all(al.join("shared-saves")).unwrap();
        let list = serde_json::json!({"Title": "7952987A", "Runners": [{"Id": "cnf", "Name": "Larpcity", "Folder": other}, {"Id": "vodka", "Name": "Vodka", "Folder": gone}], "Origins": {"a|B": {"Id": "vodka", "Name": "Vodka"}}});
        fs::write(al.join(SHARING), list.to_string()).unwrap();
        assert_eq!(shared(&al, &new, "Vodka"), None, "the runner has no such folder: nothing to point at");
        let now = new.join("data").join("7952987A").join("saves");
        fs::create_dir_all(&now).unwrap();
        assert_eq!(shared(&al, &new, "Larpcity"), None, "another runner's folder is there");
        let mut twice = list.clone();
        twice["Runners"][0]["Folder"] = serde_json::json!(now);
        fs::write(al.join(SHARING), twice.to_string()).unwrap();
        assert_eq!(shared(&al, &new, "Vodka"), None, "another runner in the list uses that folder already");
        fs::write(al.join(SHARING), list.to_string()).unwrap();
        let s = shared(&al, &new, "vodka").expect("the folder the list names is gone and the runner has it");
        assert_eq!((&s.old, &s.new), (&gone, &now));
        share(&s).unwrap();
        let after: serde_json::Value = serde_json::from_slice(&fs::read(al.join(SHARING)).unwrap()).unwrap();
        assert_eq!(after["Runners"][1]["Folder"], serde_json::json!(now));
        assert_eq!((&after["Runners"][0], &after["Origins"]), (&list["Runners"][0], &list["Origins"]), "the rest is untouched");
        assert!(al.join("shared-saves/sharing.json.before-palm").is_file());
        assert_eq!(shared(&al, &new, "Vodka"), None, "nothing left to do");
    }

    #[test]
    fn a_release_beside_a_launcher_build_with_mods_is_offered_once() {
        let (_t, old, new) = two();
        let recs = [rec("map", "github:a/map", &old, &["mods/Map.asi"])];
        let found = [detect::Candidate { path: new.join("vodka.exe"), found_by: detect::RELEASE.into(), version: None, test: false }];
        let exe = old.join("vodka.exe");
        assert!(maybe(Some(&exe), &recs));
        let o = offer(&exe, &recs, &found, &[], None).expect("the launcher's release is where the mods should go");
        assert_eq!((o.mods, o.gone), (1, false));
        assert!(runner::same_path(&o.to_dir, &new) && runner::same_path(&o.from_dir, &old));
        assert!(offer(&exe, &recs, &found, &[], Some(&new.join("vodka.exe"))).is_none(), "\"later\" is remembered");
        assert!(offer(&exe, &recs, &found, &[new.join("vodka.exe")], None).is_none(), "a runner set up on purpose is left alone");
        let other = [detect::Candidate { path: new.join("vodka.exe"), found_by: "Vodka's launcher".into(), version: None, test: false }];
        assert!(offer(&exe, &recs, &other, &[], None).is_none(), "a second install is not a move while the first one is there");
        fs::remove_file(&exe).unwrap();
        assert!(offer(&exe, &recs, &other, &[], None).is_some_and(|o| o.gone), "it is one once the old exe is gone");
        // Nothing tracked, nothing to move
        assert!(!maybe(Some(&new.join("vodka.exe")), &[]));
    }

    #[test]
    fn a_folder_moved_by_hand_is_followed_from_the_runner_the_user_chose() {
        let (t, old, new) = two();
        let recs = [rec("map", "github:a/map", &old, &["mods/Map.asi"])];
        // The whole folder went to the new place: the files are there, the old folder is gone.
        fs::create_dir_all(new.join("mods")).unwrap();
        fs::copy(old.join("mods/Map.asi"), new.join("mods/Map.asi")).unwrap();
        fs::remove_dir_all(t.path().join("AmericasLauncher")).unwrap();
        let exe = new.join("vodka.exe");
        assert!(maybe(Some(&exe), &recs));
        let o = offer(&exe, &recs, &[], &[], None).expect("the mods are tracked in a folder without a runner");
        assert!(o.gone && runner::same_path(&o.from_dir, &old) && o.mods == 1);
        let (items, missing) = plan(&old, &new, None, &recs, None);
        assert_eq!((items.len(), missing), (0, 0), "nothing to copy and nothing lost: the files moved with the folder");
        let r = rehomed(&recs[0], &old, &new);
        assert_eq!(r.files[0].path, new.join("mods").join("Map.asi"));
        assert_eq!(r.dirs[0], new.join("mods").join("Data"));
        assert!(r.files[0].locate().is_some());
    }

    #[test]
    fn undo_keeps_changed_files_and_the_only_copy() {
        let (_t, old, new) = two();
        fs::create_dir_all(old.join("mods")).unwrap();
        fs::create_dir_all(new.join("mods")).unwrap();
        let put = |d: &Path, f: &str, text: &str| fs::write(d.join("mods").join(f), text).unwrap();
        for (f, was, now) in [("same.asi", "a", "a"), ("edited.ini", "k=1", "k=2")] {
            put(&old, f, was);
            put(&new, f, now);
        }
        put(&new, "only.asi", "x");
        let created = ["same.asi", "edited.ini", "only.asi"].map(|f| new.join("mods").join(f)).to_vec();
        take_back(&Done { from_dir: old.clone(), to_dir: new.clone(), created, ..Default::default() });
        assert!(!new.join("mods/same.asi").exists());
        assert!(new.join("mods/edited.ini").is_file() && new.join("mods/only.asi").is_file());
    }

    #[test]
    fn a_custom_folder_or_another_runner_is_no_moved_runner() {
        let (t, _old, new) = two();
        let custom = t.path().join("my mods");
        let recs = [rec("map", "github:a/map", &custom, &["Map.asi"])];
        let exe = new.join("vodka.exe");
        assert!(!maybe(Some(&custom), &recs), "a custom folder does not move");
        assert!(offer(&exe, &recs, &[], &[custom.clone()], None).is_none(), "its mods are there on purpose");
        let shadder = t.path().join("engine");
        let recs = [rec("map", "github:a/map", &shadder, &["mods/Map.asi"])];
        assert!(offer(&exe, &recs, &[], &[shadder.join("shadder-v11-engine.exe")], None).is_none());
        assert_eq!(under(Path::new("C:\\Gamés\\x"), Path::new("C:\\Game1")), None, "a cut inside a letter is no crash");
    }

    #[test]
    fn mods_loaders_settings_and_their_data_go_along_and_nothing_is_overwritten() {
        let (_t, old, new) = two();
        let recs = [
            rec("vise", foundation::VISE, &old, &["vise_core.dll", "xinput1_4.dll", "plugins/vise-luau.asi"]),
            rec("map", "github:a/map", &old, &["mods/Map.asi"]),
            rec("off", "github:a/off", &old, &["mods/Off.asi"]),
        ];
        for (f, text) in [
            ("vise.ini", "[vise]\n"), ("profiles/1.json", "{}"), ("tools/vise-manage.ps1", "x"), ("mods/Map.ini", "[keys]\nmenu=N\n"), ("mods/MapData/progress.json", "{}"),
            ("mods/textures/a.dds", "DDS"), ("mods/ViceHook.log", "log"), ("bindings.ini", "Enabled = 0\n"), ("vodka.pdb", "x"), ("settings.ini", "[runner]\n"),
        ] {
            fs::create_dir_all(old.join(f).parent().unwrap()).unwrap();
            fs::write(old.join(f), text).unwrap();
        }
        // A mod switched off lies under its parked name; the new folder already has a bindings.ini of its own.
        fs::rename(old.join("mods/Off.asi"), old.join("mods/Off.asi.off")).unwrap();
        fs::write(new.join("bindings.ini"), "Enabled = 1\n").unwrap();
        let (items, missing) = plan(&old, &new, runner::inspect(&old.join("vodka.exe"), None, None).ok().as_ref(), &recs, Some(&old.join("bindings.ini")));
        let part = |f: &str| items.iter().find(|i| i.from == old.join(f)).map(|i| i.part);
        assert_eq!(missing, 0);
        assert_eq!(part("vise_core.dll"), Some(Part::Loaders));
        assert_eq!(part("profiles/1.json"), Some(Part::Loaders));
        assert_eq!(part("tools/vise-manage.ps1"), Some(Part::Loaders));
        assert_eq!(part("mods/Map.asi"), Some(Part::Mods));
        assert_eq!(part("mods/Off.asi.off"), Some(Part::Mods), "a parked file goes along as it is");
        assert_eq!(part("vise.ini"), Some(Part::Settings));
        assert_eq!(part("mods/Map.ini"), Some(Part::Settings));
        assert_eq!(part("mods/textures/a.dds"), Some(Part::Other));
        assert_eq!(part("mods/ViceHook.log"), None, "logs stay behind");
        assert_eq!(part("vodka.pdb"), None);
        assert_eq!(part("settings.ini"), None, "the runner's own settings are the launcher's business");
        assert!(items.iter().any(|i| i.from == old.join("bindings.ini") && i.differs));

        let p = preview(&items, missing, &recs, &old);
        assert_eq!(p.parts[0].names, ["VISE"]);
        assert_eq!(p.parts[1].names, ["map", "off"]);
        assert_eq!(p.differs, 1);

        let created = copy(&items, &[Part::Loaders, Part::Mods, Part::Settings], &new, &|_, _, _| {}).unwrap();
        assert!(new.join("mods/Map.asi").is_file() && new.join("vise.ini").is_file() && new.join("mods/Off.asi.off").is_file());
        assert!(!new.join("mods/textures/a.dds").exists(), "a part that was not chosen stays");
        assert_eq!(fs::read_to_string(new.join("bindings.ini")).unwrap(), "Enabled = 1\n", "a file already there is kept");
        assert!(old.join("mods/Map.asi").is_file(), "the old folder is untouched");
        let r = rehomed(&recs[2], &old, &new);
        assert_eq!(r.state(), library::State::Off, "switched off stays switched off");
        // A second look finds everything in place
        let (again, _) = plan(&old, &new, None, &recs, None);
        assert!(again.iter().filter(|i| i.part != Part::Other).all(|i| i.there || i.differs));

        remove(&created, &new);
        assert!(!new.join("mods").exists() && !new.join("vise.ini").exists(), "undo leaves the new folder as it was");
        assert!(new.join("bindings.ini").is_file() && new.join("vodka.exe").is_file());
    }
}
