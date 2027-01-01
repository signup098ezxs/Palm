//! Installed-mod records, and the install / update / uninstall / undo built on `txn`.
//! Palm only ever removes a file whose record it holds and whose contents it recognises.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    compat::Report,
    fsx,
    plan::{Plan, Root},
    runner::{self, FoundMod, Runner, Slot},
    sources::ModInfo,
    txn::{BackupSet, Progress, Store},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    /// The change that last wrote this record; tells `recover` whether it was completed.
    pub change: String,
    pub info: ModInfo,
    pub version: Option<String>,
    pub asset: String,
    pub runner_dir: PathBuf,
    pub installed_at: String,
    pub updated_at: String,
    pub files: Vec<RecFile>,
    /// Folders this install created.
    pub dirs: Vec<PathBuf>,
    pub framework: Option<String>,
    pub manifest_id: Option<String>,
    pub needs: Vec<String>,
    /// Game versions the author names, with where that was read.
    pub builds: Option<(Vec<String>, String)>,
    /// The game version it was last known to be used with.
    pub seen_build: Option<String>,
    /// Was already in the folder; Palm only started keeping track of it.
    pub adopted: bool,
    pub report: Option<Report>,
    /// The user keeps this version: "Update all" leaves it out and an update asks first.
    #[serde(default)]
    pub keep: bool,
    /// Palm found its files changed since install, such as a translation or the user's own build.
    #[serde(default)]
    pub self_built: bool,
    /// Another repository updates come from, such as a fork.
    #[serde(default)]
    pub update_from: Option<ModInfo>,
    /// Folders of the mod the user left out. Updates leave them out too.
    #[serde(default)]
    pub left_out: Vec<String>,
    /// All folders there were to choose from then, to notice new ones. Empty when nothing was left out.
    #[serde(default)]
    pub parts: Vec<String>,
    /// A fix was put on top: the version the whole mod came in. `asset` is that version's file too.
    #[serde(default)]
    pub whole: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecFile {
    pub path: PathBuf,
    pub sha256: String,
    pub slot: Option<Slot>,
    /// Copy of a file that was there before any mod Palm installed.
    pub backup: Option<PathBuf>,
    /// One of the game's own archives. It may go back to the original but is never deleted.
    #[serde(default)]
    pub game: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    On,
    Off,
    Partly,
    /// Nothing in this mod can be switched; it is active while installed.
    Fixed,
    /// One or more of its files are gone.
    Damaged,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub remove: Vec<PathBuf>,
    pub restore: Vec<PathBuf>,
    /// Edited since install, for example by you or by the mod itself.
    pub changed: Vec<PathBuf>,
    pub missing: Vec<PathBuf>,
    /// Game archives changed since, usually by a game update. They stay as they are.
    pub kept: Vec<PathBuf>,
    pub dependents: Vec<String>,
}

fn key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

impl RecFile {
    fn original(&self) -> Option<PathBuf> {
        self.backup.clone().filter(|b| b.exists())
    }
    fn parked(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = runner::package_form(&self.path, false).into_iter().collect();
        if let Some(slot) = self.slot {
            out.extend(runner::toggled_path(&self.path, slot, false));
            // Where Palm parked a script in LMB before it used LMB's own folder.
            if slot == Slot::Script {
                out.extend(self.path.parent().zip(self.path.file_name()).map(|(d, n)| d.join(".disabled").join(n)));
            }
        }
        // VISE's own plugins, such as its menu, have no slot: they are switched one by one.
        let forms = if self.slot.is_none() { runner::plugin_forms(&self.path) } else { vec![] };
        let own = !forms.is_empty();
        out.extend(forms);
        if (own || self.slot.is_some_and(|s| s != Slot::Native))
            && let Some((dir, name)) = self.path.parent().zip(self.path.file_name()).filter(|(d, _)| d.parent().is_some_and(runner::is_suspect_dir))
        {
            out.push(dir.join("disabled").join(name));
        }
        if self.slot.is_some() || self.path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("xinput1_4.dll")) {
            for s in ["off", "disabled"] {
                out.push(PathBuf::from(format!("{}.{s}", self.path.display())));
            }
        }
        // VISE updated while switched off is recorded under its parked name.
        if self.path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("xinput1_4.dll.off")) {
            out.push(self.path.with_file_name("xinput1_4.dll"));
        }
        // So is a plugin of VISE, such as its menu, that was off during the update. On, it lies one folder up.
        if let Some((dir, name)) = self.path.parent().zip(self.path.file_name()).filter(|(d, _)| d.file_name().is_some_and(|n| n.eq_ignore_ascii_case(".disabled"))) {
            out.extend(dir.parent().map(|d| d.join(name)));
        }
        out
    }
    /// Where the file is now, and whether it is switched on.
    pub fn locate(&self) -> Option<(PathBuf, bool)> {
        if self.path.is_file() {
            return Some((self.path.clone(), true));
        }
        self.parked().into_iter().find(|p| p.is_file()).map(|p| (p, false))
    }
}

impl Record {
    pub fn state(&self) -> State {
        let at: Vec<_> = self.files.iter().map(|f| (f.slot, f.locate())).collect();
        if at.iter().any(|(_, l)| l.is_none()) {
            return State::Damaged;
        }
        let on: Vec<bool> = at.iter().filter(|(s, _)| s.is_some()).map(|(_, l)| l.as_ref().unwrap().1).collect();
        match (on.is_empty(), on.iter().all(|o| *o), on.iter().any(|o| *o)) {
            (true, ..) => State::Fixed,
            (_, true, _) => State::On,
            (_, _, true) => State::Partly,
            _ => State::Off,
        }
    }
    /// Whether the program these settings belong to is switched off while the rest of the mod may be
    /// on, as `ViceMenu.asi` beside its `ViceMenu.ini`.
    pub fn parked_with(&self, settings: &Path) -> bool {
        let stem = settings.file_stem();
        self.files.iter().any(|f| {
            stem.is_some() && f.path.file_stem().zip(stem).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)) && f.slot.is_some() && f.locate().is_some_and(|(_, on)| !on)
        })
    }
    /// Files it uses that another mod brought.
    pub fn shared(&self) -> impl Iterator<Item = PathBuf> {
        self.needs.iter().filter_map(|n| n.strip_prefix("file:")).map(|p| self.runner_dir.join(p))
    }
    /// Another mod names it as one it needs.
    pub fn is(&self, id: &str) -> bool {
        self.manifest_id.as_deref() == Some(id) || [format!("gta6mods:{id}"), format!("gta6modsfr:{id}")].contains(&self.info.uid)
    }
    pub fn owns(&self, path: &Path) -> bool {
        let k = key(path);
        let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let n = name(path);
        // Parked, a file keeps its name but for an ending. Looking for the parked places of all others takes long.
        let alike = |f: &RecFile| Some(name(&f.path)).is_some_and(|o| o.starts_with(&n) || n.starts_with(&o));
        self.files.iter().any(|f| key(&f.path) == k || (alike(f) && f.parked().iter().any(|p| key(p) == k)))
    }
    /// Files that differ from what Palm installed. Settings files and game archives change for other reasons.
    pub fn changed(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .filter(|f| !f.game && !is_settings(&f.path))
            .filter_map(|f| f.locate().map(|(at, _)| (at, f)))
            .filter(|(at, f)| fsx::sha256_file(at).is_ok_and(|h| h != f.sha256))
            .map(|(at, _)| at)
            .collect()
    }
    /// Whether any of its files is one a loader starts, as opposed to a program of its own.
    pub fn in_game(&self) -> bool {
        self.files.iter().any(|f| f.slot.is_some())
    }
    /// A mod no source lists: put there by hand or installed from a file on this PC.
    pub fn is_own(&self) -> bool {
        self.info.source == "file"
    }
    /// Where updates come from: the chosen repository, else the mod's own listing.
    pub fn source(&self) -> ModInfo {
        match &self.update_from {
            Some(f) => ModInfo {
                source: f.source.clone(),
                forge: f.forge.clone(),
                repo: f.repo.clone(),
                repo_url: f.repo_url.clone(),
                page: f.page.clone(),
                ..self.info.clone()
            },
            None => self.info.clone(),
        }
    }
}

/// Settings people edit by hand or that mods rewrite. An update keeps the user's version.
pub fn is_settings(p: &Path) -> bool {
    p.extension().is_some_and(|e| ["ini", "toml", "json", "cfg", "conf", "txt", "xml", "yaml", "yml"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Text files with a mod's options: its own, or ones it made beside itself.
pub fn option_files(rec: &Record) -> Vec<PathBuf> {
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    // `native_input.dll` keeps its options in `native-input.ini`.
    let stem = |p: &Path| p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase().replace(['-', ' '], "_");
    let opts = |p: &Path| is_settings(p) && !name(p).ends_with(".txt") && name(p) != "mod.json" && !runner::is_package(p) && name(p) != "vise-bundle.json";
    let mut out: Vec<PathBuf> = rec.files.iter().filter(|f| !f.game && opts(&f.path) && f.path.is_file()).map(|f| f.path.clone()).collect();
    for f in rec.files.iter().filter(|f| f.slot.is_some()) {
        // Beside it, or in a folder next to it: plugins\ExtendedShops.asi writes plugins\ExtendedShops\ExtendedShops.ini,
        // mods\LeonidaNativeMap.asi writes mods\LeonidaMap\LeonidaNativeMap.ini, a script writes scripts\.data\name.json.
        // A mod's settings file carries the mod's name, so any folder beside it may hold it.
        let Some(parent) = f.path.parent() else { continue };
        let mut dirs = vec![parent.to_path_buf()];
        dirs.extend(fs::read_dir(parent).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).take(200));
        for e in dirs.into_iter().filter_map(|d| fs::read_dir(d).ok()).flatten().flatten() {
            let p = e.path();
            // The name first: asking the disk about every file here, for every mod, takes minutes with many mods.
            if stem(&p) == stem(&f.path) && opts(&p) && p.is_file() && !out.iter().any(|o| name(o) == name(&p)) {
                out.push(p);
            }
        }
    }
    out
}

/// Settings a mod keeps in the runner's data folder, away from its own files: `<data>\achievements\config.ini`
/// for `Achievements.dll`. The folder carries the mod's name; what the game changes there is read from there.
pub fn data_option_files(rec: &Record, roots: &[PathBuf]) -> Vec<PathBuf> {
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut out: Vec<PathBuf> = vec![];
    for f in rec.files.iter().filter(|f| f.slot.is_some()) {
        let Some(stem) = f.path.file_stem() else { continue };
        for dir in roots.iter().map(|r| r.join(stem)).filter(|d| d.is_dir()) {
            for p in fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
                let small = fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() <= 64 << 10);
                if small && is_settings(&p) && !name(&p).ends_with(".txt") && !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out.sort();
    out
}

/// Both of the above.
pub fn all_option_files(rec: &Record, roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = option_files(rec);
    for p in data_option_files(rec, roots) {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    format!("{}-{}", chrono::Utc::now().format("%Y%m%d-%H%M%S%3f"), N.fetch_add(1, Ordering::Relaxed))
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Absolute destination of each planned file.
pub fn targets(r: &Runner, plan: &Plan, game: Option<&Path>) -> Result<Vec<PathBuf>> {
    plan.files
        .iter()
        .map(|f| {
            let root = match f.root {
                Root::Runner => &r.dir,
                Root::Native => &r.native_dir,
                Root::Game => game.context("Set your game folder in Settings first")?,
            };
            fsx::join_checked(root, &f.rel)
        })
        .collect()
}

pub(crate) fn is_hook(p: &Path) -> bool {
    p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("vicehook.dll"))
}

/// Several mods bring ViceHook.dll to the same place. The first copy is kept and shared.
pub fn share_hook(plan: &mut Plan, stage: &Path, r: &Runner, records: &[Record], uid: &str) -> Result<()> {
    if plan.framework.is_some() {
        return Ok(());
    }
    share_same(plan, stage, r, records, uid)?;
    let at = plan.files.iter().position(|f| f.root == Root::Native && f.rel.eq_ignore_ascii_case("vicehook.dll"));
    let Some(i) = at else { return Ok(()) };
    let target = fsx::join_checked(&r.native_dir, &plan.files[i].rel)?;
    let own = records.iter().any(|o| o.info.uid == uid && o.owns(&target));
    if !target.is_file() || own {
        return Ok(());
    }
    let f = plan.files.remove(i);
    plan.shared_hook = Some(fsx::sha256_file(&stage.join(&f.src))? == fsx::sha256_file(&target)?);
    plan.needs.vicehook = true;
    Ok(())
}

/// Where a file of the native mods folder lies once its mod was moved to VISE's plugins folder.
fn in_plugins(r: &Runner, rel: &str) -> Option<String> {
    Some(format!("{}/{}", r.vise.as_ref()?.plugins, rel.replace('\\', "/")))
}

/// A mod the user moved to VISE's plugins folder gets its update there too. Put back in `mods`, it would be there twice.
pub fn keep_in_plugins(plan: &mut Plan, r: &Runner, records: &[Record], uid: &str) -> Result<()> {
    let Some(rec) = records.iter().find(|o| o.info.uid == uid && runner::same_path(&o.runner_dir, &r.dir)).filter(|_| plan.framework.is_none()) else { return Ok(()) };
    let mut moves = vec![];
    for (i, f) in plan.files.iter().enumerate().filter(|(_, f)| f.root == Root::Native) {
        let Some(rel) = in_plugins(r, &f.rel) else { return Ok(()) };
        let (old, new) = (fsx::join_checked(&r.native_dir, &f.rel)?, fsx::join_checked(&r.dir, &rel)?);
        // What stayed in `mods` when the rest was moved is updated where it is.
        if !rec.owns(&old) {
            moves.push((i, rel, f.slot.is_some() && has_asi(&new), rec.owns(&new)));
        }
    }
    if moves.iter().any(|(_, _, asi, there)| *asi && *there) {
        for (i, rel, asi, _) in moves {
            let f = &mut plan.files[i];
            (f.root, f.rel, f.slot) = (Root::Runner, rel, asi.then_some(Slot::Plugin));
        }
        plan.needs.vise = true;
    }
    Ok(())
}

fn has_asi(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("asi"))
}

/// Data files another mod already put there, byte for byte the same, are shared instead of fought over.
/// Loadable files are not: switching one mod off would switch the other off too. A mod whose files are
/// all there already is a second copy of that mod, which stays a conflict.
fn share_same(plan: &mut Plan, stage: &Path, r: &Runner, records: &[Record], uid: &str) -> Result<()> {
    let mut same = vec![];
    // Two mods may each bring a readme or notices to the same folder. The one that is there stays.
    let mut papers = vec![];
    for (i, f) in plan.files.iter().enumerate().filter(|(_, f)| f.root != Root::Game && f.slot.is_none() && !is_hook(Path::new(&f.rel))) {
        let to = fsx::join_checked(if f.root == Root::Native { &r.native_dir } else { &r.dir }, &f.rel)?;
        let owner = records.iter().find(|o| runner::same_path(&o.runner_dir, &r.dir) && o.owns(&to));
        if owner.is_some_and(|o| o.info.uid != uid) && to.is_file() && fsx::sha256_file(&stage.join(&f.src))? == fsx::sha256_file(&to)? {
            same.push((i, to));
        } else if owner.is_some_and(|o| o.info.uid != uid) && crate::plan::is_paper(&f.rel) {
            papers.push(f.src.clone());
        }
    }
    if same.len() < plan.files.len() {
        for (i, to) in same.into_iter().rev() {
            plan.files.remove(i);
            // Relative to the runner, so it still fits after the runner moves.
            plan.shared.push(to.strip_prefix(&r.dir).unwrap_or(&to).to_string_lossy().into_owned());
        }
    }
    if papers.len() < plan.files.len() {
        plan.files.retain(|f| !papers.contains(&f.src));
        plan.skipped.extend(papers.into_iter().map(|p| (p, "Another mod has a readme or notice in the same place. The mod works without it.".into())));
    }
    Ok(())
}

/// Settings lying where a mod's own would go are the user's, from when the mod was put there by hand.
/// They stay as they are, like settings on an update.
pub fn keep_own_settings(plan: &mut Plan, targets: &[PathBuf], records: &[Record]) {
    if plan.framework.is_some() {
        return;
    }
    let option = |p: &Path| p.extension().is_some_and(|e| ["ini", "toml", "cfg", "conf"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    for (f, to) in plan.files.iter_mut().zip(targets) {
        f.keep_existing |= f.root != Root::Game && option(to) && to.is_file() && !records.iter().any(|o| o.owns(to));
    }
}

/// The mod that takes over a shared file when the one that brought it goes.
fn heir(rec: &Record, path: &Path, others: &[Record]) -> Option<usize> {
    if rec.framework.is_some() {
        return None;
    }
    let shares = |o: &Record| if is_hook(path) { o.needs.iter().any(|n| n == "vicehook") } else { o.shared().any(|p| key(&p) == key(path)) };
    others.iter().position(|o| runner::same_path(&o.runner_dir, &rec.runner_dir) && shares(o))
}

pub struct Install<'a> {
    pub runner: &'a Runner,
    pub game: Option<&'a Path>,
    pub stage: &'a Path,
    pub plan: &'a Plan,
    pub info: &'a ModInfo,
    pub version: Option<String>,
    pub asset: String,
    pub report: Report,
    pub game_build: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Library {
    pub path: PathBuf,
    pub store: Store,
}

impl Library {
    pub fn new(data: &Path) -> Self {
        Self {
            path: data.join("installed.json"),
            store: Store { journal: data.join("change-in-progress.json"), backups: data.join("backups") },
        }
    }
    pub fn load(&self) -> Result<Vec<Record>> {
        fsx::read_json(&self.path)
    }
    fn save(&self, records: &[Record]) -> Result<()> {
        fsx::write_json(&self.path, &records)
    }
    pub fn recover(&self) -> Result<Option<String>> {
        let records = self.load()?;
        self.store.recover(|id| records.iter().any(|r| r.change == id) || self.gone_marker(id))
    }
    /// An uninstall leaves no record behind, so a finished one is noted in its backup set.
    fn gone_marker(&self, id: &str) -> bool {
        fsx::read_json::<BackupSet>(&self.store.backups.join(id).join("set.json")).is_ok_and(|s| s.record.is_some())
            && self.load().is_ok_and(|rs| {
                let set: BackupSet = fsx::read_json(&self.store.backups.join(id).join("set.json")).unwrap_or_default();
                let was = set.record.as_ref().and_then(|r| r["id"].as_str()).unwrap_or_default();
                !rs.iter().any(|r| r.id == was)
            })
    }
    fn tag_set(&self, id: &str, record: &Record) -> Result<()> {
        let path = self.store.backups.join(id).join("set.json");
        if !path.exists() {
            return Ok(());
        }
        let mut set: BackupSet = fsx::read_json(&path)?;
        set.record = Some(serde_json::to_value(record)?);
        fsx::write_json(&path, &set)
    }

    pub fn install(&self, job: Install, progress: Progress) -> Result<Record> {
        let mut records = self.load()?;
        let r = job.runner;
        let paths = targets(r, job.plan, job.game)?;
        ensure!(!paths.is_empty(), "There is nothing to install");
        let old = records.iter().position(|x| x.info.uid == job.info.uid && runner::same_path(&x.runner_dir, &r.dir));
        let old = old.map(|i| records.remove(i));
        let mut seen = HashSet::new();
        for p in &paths {
            ensure!(seen.insert(key(p)), "Two files in this mod want the same place: {}", p.display());
            if let Some(o) = records.iter().find(|o| o.owns(p)) {
                bail!("{} belongs to {}. Uninstall that first.", p.display(), o.info.name);
            }
        }
        let was_off = old.as_ref().is_some_and(|o| o.state() == State::Off);
        let prev: HashMap<String, &RecFile> =
            old.iter().flat_map(|o| &o.files).map(|f| (key(&f.path), f)).collect();
        let (mut changes, mut files, mut dirs) = (Vec::new(), Vec::new(), Vec::new());
        for (f, path) in job.plan.files.iter().zip(&paths) {
            let src = job.stage.join(&f.src);
            let before = prev.get(&key(path)).copied();
            if f.keep_existing && path.exists() && before.is_none() {
                continue; // the user's own file: neither replaced nor claimed
            }
            let sha256 = fsx::sha256_file(&src)?;
            let here = before.and_then(RecFile::locate);
            let game = f.root == Root::Game;
            ensure!(!game || path.is_file(), "{} is no longer in your game folder", path.display());
            let mut backup = before.and_then(|b| b.backup.clone());
            if game
                && let (Some(b), Some((at, _))) = (before, &here)
                && fsx::sha256_file(at)? != b.sha256
            {
                backup = None; // a game update replaced it, so that newer file is the original now
            }
            let mut rec = RecFile { path: path.clone(), sha256, slot: f.slot, backup, game };
            if let (Some(b), Some((at, _))) = (before, &here)
                && (f.keep_existing || is_settings(path))
                && fsx::sha256_file(at)? != b.sha256
            {
                rec.sha256 = b.sha256.clone(); // still counts as changed by the user
                files.push(rec);
                continue;
            }
            // Updating a mod that is switched off leaves it off.
            let to = match &here {
                Some((at, false)) => at.clone(),
                // Also when the new version's file has another name.
                None if was_off && !path.exists() => match f.slot {
                    Some(s) => runner::toggled_path(path, s, false)?,
                    None => runner::package_form(path, false).unwrap_or_else(|| path.clone()),
                },
                _ => path.clone(),
            };
            for d in to.ancestors().skip(1).take_while(|d| !d.exists()) {
                if !dirs.iter().any(|x: &PathBuf| x == d) {
                    dirs.push(d.to_path_buf());
                }
            }
            changes.push((to, Some(src)));
            files.push(rec);
        }
        // A fix goes on top: the rest of the mod stays, and stays part of it.
        let base = old.as_ref().filter(|_| job.plan.add == Some(true));
        files.extend(base.iter().flat_map(|o| &o.files).filter(|f| !seen.contains(&key(&f.path))).cloned());
        // Files the new version no longer ships.
        for b in prev.values().filter(|b| base.is_none() && !seen.contains(&key(&b.path))) {
            if let Some(h) = old.as_ref().and_then(|o| heir(o, &b.path, &records)) {
                if !records[h].owns(&b.path) {
                    records[h].files.push((*b).clone());
                }
                continue;
            }
            if let Some((at, _)) = b.locate()
                // Switched since, it lies where the new version puts its own.
                && !seen.contains(&key(&at))
                && fsx::sha256_file(&at)? == b.sha256
                && (!b.game || b.original().is_some())
            {
                changes.push((at, b.backup.clone()));
            }
        }
        dirs.extend(old.iter().flat_map(|o| o.dirs.clone()));
        let change = new_id();
        let label = format!("{} {}", if old.is_some() { "Update" } else { "Install" }, job.info.name);
        let mut info = job.info.clone();
        // Fetched from the chosen repository, but still the same mod with its own listing.
        if let Some(o) = old.as_ref().filter(|o| o.update_from.is_some()) {
            (info.source, info.forge, info.repo, info.repo_url, info.page) =
                (o.info.source.clone(), o.info.forge.clone(), o.info.repo.clone(), o.info.repo_url.clone(), o.info.page.clone());
        }
        let mut record = Record {
            id: old.as_ref().map_or_else(|| change.clone(), |o| o.id.clone()),
            change: change.clone(),
            info,
            version: job.version,
            asset: job.asset,
            runner_dir: r.dir.clone(),
            installed_at: old.as_ref().map_or_else(now, |o| o.installed_at.clone()),
            updated_at: now(),
            files,
            dirs,
            framework: job.plan.framework.clone(),
            manifest_id: job.plan.manifest_id.clone(),
            needs: need_names(job.plan),
            builds: job.plan.needs.builds.clone(),
            seen_build: job.game_build,
            adopted: false,
            report: Some(job.report),
            // A choice the user made stays; one Palm made because files had changed is settled by the update.
            keep: old.as_ref().is_some_and(|o| o.keep && !o.self_built),
            self_built: false,
            update_from: old.as_ref().and_then(|o| o.update_from.clone()),
            left_out: job.plan.left_out.clone(),
            parts: job.plan.parts.iter().filter(|_| !job.plan.left_out.is_empty()).map(|p| p.dir.clone()).collect(),
            whole: None,
        };
        if let Some(o) = base {
            record.whole = o.whole.clone().or(o.version.clone());
            record.version = record.version.or(o.version.clone());
            record.asset = o.asset.clone();
            record.manifest_id = record.manifest_id.or(o.manifest_id.clone());
            record.builds = record.builds.or(o.builds.clone());
            let more: Vec<String> = o.needs.iter().filter(|n| !record.needs.contains(n)).cloned().collect();
            record.needs.extend(more);
            (record.keep, record.self_built, record.left_out, record.parts) = (o.keep, o.self_built, o.left_out.clone(), o.parts.clone());
        }
        self.store.run(&change, &label, changes, progress, |steps| {
            for s in steps {
                if let Some(f) = record.files.iter_mut().find(|f| f.path == s.target)
                    && (!prev.contains_key(&key(&f.path)) || (f.game && f.backup.is_none()))
                {
                    f.backup = s.undo.clone();
                }
            }
            if let Some(o) = &old {
                self.tag_set(&change, o)?;
            }
            records.push(record.clone());
            self.save(&records)
        })?;
        // Folders only the old version had files in.
        if old.is_some() {
            prune(&record.dirs);
        }
        Ok(record)
    }

    pub fn preview_uninstall(&self, id: &str) -> Result<Preview> {
        let records = self.load()?;
        let rec = records.iter().find(|r| r.id == id).context("This mod is no longer installed")?;
        let mut p = Preview::default();
        let others: Vec<Record> = records.iter().filter(|o| o.id != id).cloned().collect();
        for f in rec.files.iter().filter(|f| heir(rec, &f.path, &others).is_none()) {
            match f.locate() {
                None => p.missing.push(f.path.clone()),
                Some((at, _)) if f.game && (f.original().is_none() || fsx::sha256_file(&at)? != f.sha256) => p.kept.push(at),
                Some((at, _)) if fsx::sha256_file(&at)? != f.sha256 => p.changed.push(at),
                Some((at, _)) => {
                    if f.backup.as_ref().is_some_and(|b| b.exists()) {
                        p.restore.push(f.path.clone());
                    }
                    p.remove.push(at);
                }
            }
        }
        if let Some(fw) = &rec.framework {
            p.dependents = records
                .iter()
                .filter(|o| o.id != id && o.runner_dir == rec.runner_dir && o.needs.contains(fw))
                .map(|o| o.info.name.clone())
                .collect();
        }
        Ok(p)
    }

    /// Returns the files left in place because they changed since install.
    pub fn uninstall(&self, id: &str, remove_changed: bool, progress: Progress) -> Result<Vec<PathBuf>> {
        let mut records = self.load()?;
        let i = records.iter().position(|r| r.id == id).context("This mod is no longer installed")?;
        let rec = records.remove(i);
        let (mut changes, mut kept) = (Vec::new(), Vec::new());
        for f in &rec.files {
            if let Some(h) = heir(&rec, &f.path, &records) {
                records[h].files.push(f.clone());
                continue;
            }
            let Some((at, on)) = f.locate() else { continue };
            if (f.game && f.original().is_none()) || ((!remove_changed || f.game) && fsx::sha256_file(&at)? != f.sha256) {
                kept.push(at);
                continue;
            }
            let original = f.original();
            if on || original.is_none() {
                changes.push((at, original));
            } else {
                changes.push((at, None));
                changes.push((f.path.clone(), original));
            }
        }
        // A folder another mod still uses passes to that mod, which removes it later.
        for d in &rec.dirs {
            if let Some(o) = records.iter_mut().find(|o| o.files.iter().any(|f| f.path.starts_with(d)) && !o.dirs.contains(d)) {
                o.dirs.push(d.clone());
            }
        }
        // The folders of a package that is off.
        let parked: Vec<PathBuf> = rec.files.iter().filter_map(|f| f.locate().filter(|(_, on)| !on).and_then(|_| runner::package_form(&f.path, false))).flat_map(|p| p.ancestors().skip(1).take_while(|d| !d.ends_with("packages")).map(Path::to_path_buf).collect::<Vec<_>>()).collect::<HashSet<_>>().into_iter().collect();
        let change = new_id();
        self.store.run(&change, &format!("Uninstall {}", rec.info.name), changes, progress, |_| {
            self.tag_set(&change, &rec)?;
            self.save(&records)
        })?;
        prune(&parked);
        prune(&rec.dirs);
        Ok(kept)
    }

    pub fn set_enabled(&self, id: &str, on: bool) -> Result<()> {
        let records = self.load()?;
        let rec = records.iter().find(|r| r.id == id).context("This mod is no longer installed")?;
        let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
        let files: Vec<_> = rec.files.iter().filter_map(|f| f.slot.map(|s| (f, s))).collect();
        ensure!(!files.is_empty(), "This mod has no part that can be switched off. Uninstall it instead.");
        for (f, slot) in files {
            let Some((at, is_on)) = f.locate() else { continue };
            if is_on == on {
                continue;
            }
            match runner::toggle(&at, slot, on) {
                Ok(to) => done.push((at, to)),
                Err(e) => {
                    for (from, to) in done.iter().rev() {
                        let _ = runner::toggle_back(from, to);
                    }
                    return Err(e.context("Nothing was changed"));
                }
            }
        }
        Ok(())
    }

    /// Start tracking files that were already in the mod folders, as one mod. `version` is known when
    /// their checksums match a release; `keep` is set for a changed or self-built copy.
    pub fn adopt(&self, r: &Runner, found: &[FoundMod], info: ModInfo, version: Option<String>, keep: bool) -> Result<Record> {
        ensure!(!found.is_empty(), "Choose a file first");
        let mut files = Vec::new();
        for f in found {
            let file = |path: &Path, slot| Ok::<_, anyhow::Error>(RecFile { path: runner::toggled_path(path, f.slot, true)?, sha256: fsx::sha256_file(path)?, slot, backup: None, game: false });
            files.push(file(&f.path, Some(f.slot))?);
            // The rest of a package goes along with its manifest.
            if let Some(dir) = f.path.parent().filter(|_| runner::is_package(&f.path)) {
                for p in fsx::walk(dir)?.into_iter().map(|rel| dir.join(rel)).filter(|p| *p != f.path) {
                    files.push(file(&p, None)?);
                }
            }
        }
        let needs: Vec<String> = if found.iter().all(|f| f.slot == Slot::Native) { vec![] } else { vec!["vise".into()] };
        // More files of a mod that is in the list already join it: refused, they would be offered again for ever.
        let mut records = self.load()?;
        for f in &files {
            ensure!(!records.iter().any(|x| x.owns(&f.path)), "Palm already tracks {}", f.path.display());
        }
        // Files no loader reads by itself, such as a script's library: known when Palm installed the same mod in another runner.
        for (x, f) in records.iter().filter(|x| x.info.uid == info.uid && x.runner_dir != r.dir).flat_map(|x| x.files.iter().map(move |f| (x, f))) {
            let Ok(rel) = f.path.strip_prefix(&x.runner_dir) else { continue };
            let path = r.dir.join(rel);
            if f.slot.is_some() || f.game || !path.is_file() || files.iter().any(|o| o.path == path) || records.iter().any(|o| o.owns(&path)) {
                continue;
            }
            if fsx::sha256_file(&path)? == f.sha256 {
                files.push(RecFile { path, backup: None, ..f.clone() });
            }
        }
        if let Some(rec) = records.iter_mut().find(|x| x.info.uid == info.uid && x.runner_dir == r.dir) {
            rec.files.extend(files);
            rec.needs.extend(needs.into_iter().filter(|n| !rec.needs.contains(n)).collect::<Vec<_>>());
            rec.keep |= keep;
            rec.self_built |= keep;
            rec.updated_at = now();
            let out = rec.clone();
            self.save(&records)?;
            return Ok(out);
        }
        self.adopt_files(r, files, found[0].name.clone(), info, version, keep, None, needs)
    }

    /// Files that were already there become a record. `framework` marks VISE or ViceHook itself.
    #[allow(clippy::too_many_arguments)]
    pub fn adopt_files(&self, r: &Runner, files: Vec<RecFile>, asset: String, info: ModInfo, version: Option<String>, keep: bool, framework: Option<String>, needs: Vec<String>) -> Result<Record> {
        let mut records = self.load()?;
        ensure!(!files.is_empty(), "Choose a file first");
        for f in &files {
            ensure!(!records.iter().any(|x| x.owns(&f.path)), "Palm already tracks {}", f.path.display());
        }
        ensure!(
            !records.iter().any(|x| x.info.uid == info.uid && x.runner_dir == r.dir),
            "{} is already in your installed list",
            info.name
        );
        let id = new_id();
        let rec = Record {
            change: id.clone(),
            id,
            info,
            version,
            asset,
            runner_dir: r.dir.clone(),
            installed_at: now(),
            updated_at: now(),
            files,
            dirs: vec![],
            framework,
            manifest_id: None,
            needs,
            builds: None,
            seen_build: None,
            adopted: true,
            report: None,
            keep,
            self_built: keep,
            update_from: None,
            left_out: vec![],
            parts: vec![],
            whole: None,
        };
        records.push(rec.clone());
        self.save(&records)?;
        Ok(rec)
    }

    /// Change one record and save it.
    fn edit(&self, id: &str, f: impl FnOnce(&mut Record) -> Result<()>) -> Result<Record> {
        let mut records = self.load()?;
        let rec = records.iter_mut().find(|r| r.id == id).context("This mod is no longer installed")?;
        f(rec)?;
        let out = rec.clone();
        self.save(&records)?;
        Ok(out)
    }

    /// Replace records by their id: after a runner moved, and to take that back.
    pub fn put(&self, new: &[Record]) -> Result<()> {
        let mut all = self.load()?;
        for n in new {
            if let Some(r) = all.iter_mut().find(|r| r.id == n.id) {
                *r = n.clone();
            }
        }
        self.save(&all)
    }

    /// "Keep this version". Turning it off also forgets that Palm found the files changed.
    pub fn set_keep(&self, id: &str, keep: bool) -> Result<Record> {
        self.edit(id, |r| {
            r.keep = keep;
            r.self_built &= keep;
            Ok(())
        })
    }

    /// Take updates from another repository, or from the mod's own listing again.
    pub fn set_source(&self, id: &str, from: Option<ModInfo>) -> Result<Record> {
        self.edit(id, |r| {
            r.update_from = from;
            Ok(())
        })
    }

    /// Give an own mod, one Palm did not get from a source, a name of the user's choice.
    pub fn rename(&self, id: &str, name: &str) -> Result<Record> {
        let name = name.trim();
        ensure!(!name.is_empty() && name.chars().count() <= 80, "Give it a name of up to 80 letters");
        self.edit(id, |r| {
            ensure!(r.is_own(), "Only your own mods can be renamed. This one keeps the name from its source.");
            r.info.name = name.into();
            Ok(())
        })
    }

    /// An own mod turns out to be a listed one: it takes that listing, so it gets its page, its
    /// checks and its updates. Its files stay as they are and its version stays unknown. So does "Keep this
    /// version": the own build of a mod its author also publishes must not go with the next Update all.
    pub fn relink(&self, id: &str, info: ModInfo) -> Result<Record> {
        let records = self.load()?;
        let me = records.iter().find(|r| r.id == id).context("This mod is no longer installed")?;
        ensure!(me.is_own(), "Only your own mods can be linked to a listing");
        ensure!(!records.iter().any(|r| r.id != id && r.info.uid == info.uid && r.runner_dir == me.runner_dir), "{} is already in your installed list", info.name);
        self.edit(id, |r| {
            r.info = info;
            (r.version, r.update_from) = (None, None);
            Ok(())
        })
    }

    /// Put the files of other own mods into this one, so several files become one mod.
    pub fn merge(&self, into: &str, from: &[String]) -> Result<Record> {
        let mut records = self.load()?;
        let target = records.iter().position(|r| r.id == into).context("This mod is no longer installed")?;
        ensure!(records[target].is_own(), "Only your own mods can take in other files");
        let dir = records[target].runner_dir.clone();
        let mut taken = vec![];
        for id in from.iter().filter(|id| *id != into) {
            let r = records.iter().find(|r| &r.id == id).context("That mod is no longer installed")?;
            ensure!(r.is_own() && runner::same_path(&r.runner_dir, &dir), "{} is not one of your own mods in this runner", r.info.name);
            taken.push(r.clone());
        }
        ensure!(!taken.is_empty(), "Choose another of your own mods to add");
        records.retain(|r| !taken.iter().any(|t| t.id == r.id));
        let rec = records.iter_mut().find(|r| r.id == into).expect("still there");
        for t in taken {
            rec.files.extend(t.files);
            for d in t.dirs {
                if !rec.dirs.contains(&d) {
                    rec.dirs.push(d);
                }
            }
            for n in t.needs {
                if !rec.needs.contains(&n) {
                    rec.needs.push(n);
                }
            }
        }
        rec.updated_at = now();
        let out = rec.clone();
        self.save(&records)?;
        Ok(out)
    }

    /// Mods whose files changed since install are kept from now on, so no update replaces them unasked.
    /// Returns their names.
    pub fn note_changes(&self) -> Result<Vec<String>> {
        let mut records = self.load()?;
        let mut names = vec![];
        for r in records.iter_mut().filter(|r| !r.self_built) {
            if !r.changed().is_empty() {
                (r.keep, r.self_built) = (true, true);
                names.push(r.info.name.clone());
            }
        }
        if !names.is_empty() {
            self.save(&records)?;
        }
        Ok(names)
    }

    /// VISE wants `.asi` mods in its plugins folder, so people move them there from `mods`. Their records go along,
    /// with whatever was moved beside them. Returns the names of those mods.
    pub fn follow_plugins(&self, r: &Runner) -> Result<Vec<String>> {
        let mut records = self.load()?;
        let mut names = vec![];
        for i in 0..records.len() {
            let rec = &records[i];
            if !runner::same_path(&rec.runner_dir, &r.dir) {
                continue;
            }
            let mut moved = vec![];
            // A file with an original to give back belongs to its old place.
            for (n, f) in rec.files.iter().enumerate().filter(|(_, f)| !f.game && f.backup.is_none() && f.locate().is_none()) {
                let Some(rel) = r.native_dirs.iter().chain([&r.native_dir]).find_map(|d| f.path.strip_prefix(d).ok()) else { continue };
                let Some(rel) = in_plugins(r, &rel.to_string_lossy()) else { return Ok(vec![]) };
                let path = fsx::join_checked(&r.dir, &rel)?;
                let slot = (f.slot == Some(Slot::Native) && has_asi(&path)).then_some(Slot::Plugin);
                let to = RecFile { path, slot, ..f.clone() };
                if to.locate().is_some() && !records.iter().any(|o| o.owns(&to.path)) {
                    moved.push((n, to));
                }
            }
            if !moved.iter().any(|(_, f)| f.slot.is_some()) {
                continue;
            }
            let rec = &mut records[i];
            for (n, f) in moved {
                rec.files[n] = f;
            }
            if !rec.needs.iter().any(|n| n == "vise") {
                rec.needs.push("vise".into());
            }
            names.push(rec.info.name.clone());
        }
        if !names.is_empty() {
            self.save(&records)?;
        }
        Ok(names)
    }

    /// Note the game version mods are used with: for these mods, or for all that have none yet.
    pub fn note_build(&self, build: &str, ids: Option<&[String]>) -> Result<()> {
        let mut records = self.load()?;
        let mut changed = false;
        for r in &mut records {
            if ids.map_or(r.seen_build.is_none(), |ids| ids.contains(&r.id)) {
                r.seen_build = Some(build.into());
                changed = true;
            }
        }
        if changed { self.save(&records) } else { Ok(()) }
    }

    /// Undo an update or an uninstall from its backup set.
    pub fn restore(&self, set_id: &str, progress: Progress) -> Result<()> {
        let mut records = self.load()?;
        let set = self.store.sets().into_iter().find(|s| s.id == set_id).context("This backup no longer exists")?;
        let old: Record = serde_json::from_value(
            set.record.clone().context("These files belong to an installed mod. Uninstall it to put them back.")?,
        )?;
        let cur = records.iter().position(|r| r.id == old.id).map(|i| records.remove(i));
        let mut changes: Vec<(PathBuf, Option<PathBuf>)> =
            set.files.iter().map(|f| (f.target.clone(), Some(f.copy.clone()))).collect();
        let coming: HashSet<String> = set.files.iter().map(|f| key(&f.target)).collect();
        for (t, _) in &changes {
            if let Some(o) = records.iter().find(|r| r.owns(t)) {
                bail!("{} now belongs to {}. Uninstall that first.", t.display(), o.info.name);
            }
        }
        for f in old.files.iter().filter(|f| f.game && coming.contains(&key(&f.path)) && f.path.is_file()) {
            let now = fsx::sha256_file(&f.path)?;
            let ours = cur.iter().flat_map(|c| &c.files).any(|c| key(&c.path) == key(&f.path) && c.sha256 == now);
            let original = f.original().map(|b| fsx::sha256_file(&b)).transpose()?;
            ensure!(
                ours || original.as_ref() == Some(&now),
                "{} changed since then, probably through a game update. Install the mod again instead.",
                f.path.display()
            );
        }
        for f in cur.iter().flat_map(|c| &c.files) {
            if old.files.iter().any(|o| key(&o.path) == key(&f.path)) {
                continue;
            }
            if let Some((at, _)) = f.locate()
                && !coming.contains(&key(&at))
                && fsx::sha256_file(&at)? == f.sha256
                && (!f.game || f.original().is_some())
            {
                changes.push((at, f.backup.clone()));
            }
        }
        let change = new_id();
        self.store.run(&change, &format!("Restore {}", old.info.name), changes, progress, |_| {
            if let Some(c) = &cur {
                self.tag_set(&change, c)?;
            }
            let mut back = old.clone();
            // A shared file may have passed to another mod meanwhile.
            back.files.retain(|f| !records.iter().any(|r| r.owns(&f.path)));
            back.change = change.clone();
            records.push(back);
            self.save(&records)
        })
    }

    /// See `Store::share`.
    pub fn share_backups(&self) -> u64 {
        self.store.share()
    }

    /// Delete backup sets older than `days`, except ones an installed mod still needs.
    pub fn purge(&self, days: i64) -> Result<usize> {
        let cutoff = (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339();
        let sets = self.store.sets();
        let mut holders: Vec<Record> = self.load()?;
        holders.extend(
            sets.iter().filter(|s| s.at > cutoff).filter_map(|s| serde_json::from_value(s.record.clone()?).ok()),
        );
        let mut n = 0;
        for s in sets.iter().filter(|s| s.at <= cutoff) {
            let dir = self.store.backups.join(&s.id);
            let held = holders.iter().flat_map(|r| &r.files).any(|f| f.backup.as_ref().is_some_and(|b| b.starts_with(&dir)));
            if !held {
                self.store.drop_set(&s.id)?;
                n += 1;
            }
        }
        Ok(n)
    }
}

pub fn need_names(plan: &Plan) -> Vec<String> {
    [(plan.needs.vise, "vise"), (plan.needs.vicehook, "vicehook"), (plan.needs.scripthook, "scripthook-vi")]
        .into_iter()
        .filter(|(on, n)| *on && plan.framework.as_deref() != Some(n))
        .map(|(_, n)| n.to_string())
        .chain(plan.needs.other_mods.iter().map(|m| format!("mod:{m}")))
        .chain(plan.programs.iter().map(|p| format!("program:{p}")))
        .chain(plan.shared.iter().map(|p| format!("file:{p}")))
        .collect()
}

/// Remove folders an install created, deepest first, only while they are empty.
fn prune(dirs: &[PathBuf]) {
    let mut dirs = dirs.to_vec();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in dirs {
        let _ = fs::remove_dir(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        plan::{self, Place},
        runner::tests::fixture,
        txn::CRASH_AFTER,
    };

    struct Fx {
        t: tempfile::TempDir,
        exe: PathBuf,
        lib: Library,
        n: usize,
    }
    impl Fx {
        fn new() -> Self {
            let (t, exe) = fixture();
            let lib = Library::new(&t.path().join("data"));
            Fx { t, exe, lib, n: 0 }
        }
        fn runner(&self) -> Runner {
            runner::inspect(&self.exe, None, None).unwrap()
        }
        fn p(&self, rel: &str) -> PathBuf {
            self.exe.parent().unwrap().join(rel)
        }
        fn read(&self, rel: &str) -> String {
            fs::read_to_string(self.p(rel)).unwrap()
        }
        fn install(&mut self, uid: &str, files: &[(&str, &str)]) -> Result<Record> {
            self.put(uid, files, None)
        }
        fn put(&mut self, uid: &str, files: &[(&str, &str)], add: Option<bool>) -> Result<Record> {
            self.n += 1;
            let stage = self.t.path().join(format!("stage{}", self.n));
            for (f, b) in files {
                fs::create_dir_all(stage.join(f).parent().unwrap()).unwrap();
                fs::write(stage.join(f), b).unwrap();
            }
            let r = self.runner();
            let mut plan = plan::build(&stage, &r, None, Place::Auto, None)?;
            let game = self.t.path().join("game");
            fs::create_dir_all(&game)?;
            plan::game_archives(&mut plan, &stage, Some(&game), None, Some(true))?;
            keep_in_plugins(&mut plan, &r, &self.lib.load()?, uid)?;
            share_hook(&mut plan, &stage, &r, &self.lib.load()?, uid)?;
            plan.add = add;
            let info = ModInfo { uid: uid.into(), name: uid.into(), ..Default::default() };
            self.lib.install(
                Install { runner: &r, game: Some(&game), stage: &stage, plan: &plan, info: &info, version: None, asset: "a.zip".into(), report: Report::default(), game_build: Some("1.0.2.1".into()) },
                &|_, _, _| {},
            )
        }
        fn snapshot(&self) -> Vec<(String, String)> {
            let d = self.exe.parent().unwrap();
            fsx::walk(d).unwrap().into_iter().map(|f| (f.clone(), fsx::sha256_file(&d.join(f)).unwrap())).collect()
        }
    }

    #[test]
    fn a_fix_goes_on_top_and_undo_and_uninstall_still_cover_the_whole_mod() {
        let tell = |_: usize, _: usize, _: &str| {};
        let mut f = Fx::new();
        fs::write(f.p("mods/new.ini"), "mine").unwrap();
        let before = f.snapshot();
        let whole = f.install("a", &[("mods/a.asi", "MZ1"), ("mods/A/x.png", "p"), ("mods/A/y.png", "q")]).unwrap();
        let had = f.snapshot();
        let fixed = f.put("a", &[("mods/a.asi", "MZ2"), ("mods/new.ini", "fix")], Some(true)).unwrap();
        assert_eq!((f.read("mods/a.asi"), f.read("mods/A/x.png"), f.read("mods/new.ini")), ("MZ2".into(), "p".into(), "fix".into()));
        assert_eq!((fixed.id.as_str(), fixed.files.len(), fixed.state()), (whole.id.as_str(), 4, State::On));
        // A second fix, for a file of the first.
        f.put("a", &[("mods/a.asi", "MZ3"), ("mods/new.ini", "fix 2")], Some(true)).unwrap();
        assert_eq!(f.lib.load().unwrap()[0].files.len(), 4);
        // Undone: the mod as it was, still known with all its files.
        f.lib.restore(&f.lib.load().unwrap()[0].change.clone(), &tell).unwrap();
        f.lib.restore(&fixed.change, &tell).unwrap();
        assert_eq!(f.snapshot(), had);
        assert_eq!(f.lib.load().unwrap()[0].files.len(), 3);
        // Uninstalled with the fix in: nothing of it stays, and the user's own file is back.
        let fixed = f.put("a", &[("mods/a.asi", "MZ2"), ("mods/new.ini", "fix")], Some(true)).unwrap();
        assert!(f.lib.uninstall(&fixed.id, false, &tell).unwrap().is_empty());
        assert_eq!(f.snapshot(), before);
        // Switched off, it stays off, also where the fix brings a new part.
        let a = f.install("a", &[("mods/a.asi", "MZ1"), ("mods/A/x.png", "p")]).unwrap();
        f.lib.set_enabled(&a.id, false).unwrap();
        assert_eq!(f.put("a", &[("mods/a.asi", "MZ2"), ("mods/b.asi", "MZ2")], Some(true)).unwrap().state(), State::Off);
        // The next whole version clears what it does not hold.
        assert_eq!(f.install("a", &[("mods/a.asi", "MZ3")]).unwrap().files.len(), 1);
        assert!(!f.p("mods/A/x.png").exists());
    }

    #[test]
    fn uninstall_returns_the_folder_to_exactly_what_it_was() {
        let mut f = Fx::new();
        fs::write(f.p("mods/shared.toml"), "mine").unwrap();
        fs::write(f.p("mods/vi_radio.asi"), "not palm's").unwrap();
        let before = f.snapshot();
        let r = f.install("a", &[("mods/a.asi", "MZ"), ("mods/A/x.png", "p"), ("mods/shared.toml", "theirs")]).unwrap();
        assert_eq!(f.read("mods/shared.toml"), "theirs");
        assert_eq!(f.lib.preview_uninstall(&r.id).unwrap().restore.len(), 1);
        assert!(f.lib.uninstall(&r.id, false, &|_, _, _| {}).unwrap().is_empty());
        assert_eq!(f.snapshot(), before);
        assert!(!f.p("mods/A").exists());
        assert!(f.lib.load().unwrap().is_empty());
    }

    #[test]
    fn uninstall_keeps_edited_files_unless_told_otherwise() {
        let mut f = Fx::new();
        let r = f.install("a", &[("mods/a.asi", "MZ"), ("mods/a.ini", "v=1")]).unwrap();
        fs::write(f.p("mods/a.ini"), "v=2").unwrap();
        fs::write(f.p("mods/a.log"), "made by the mod").unwrap();
        assert_eq!(f.lib.uninstall(&r.id, false, &|_, _, _| {}).unwrap(), [f.p("mods/a.ini")]);
        assert_eq!(f.read("mods/a.ini"), "v=2");
        assert!(f.p("mods/a.log").exists() && !f.p("mods/a.asi").exists());
    }

    #[test]
    fn one_mod_cannot_take_anothers_file_even_when_that_one_is_off() {
        let mut f = Fx::new();
        let a = f.install("a", &[("mods/same.asi", "MZ1")]).unwrap();
        f.lib.set_enabled(&a.id, false).unwrap();
        let e = f.install("b", &[("mods/SAME.asi", "MZ2")]).unwrap_err();
        assert!(e.to_string().contains("belongs to a"), "{e}");
    }

    #[test]
    fn update_keeps_settings_and_off_state_and_can_be_undone() {
        let mut f = Fx::new();
        let a = f.install("a", &[("mods/a.asi", "MZ1"), ("mods/a.ini", "d"), ("mods/old.dll", "MZo")]).unwrap();
        fs::write(f.p("mods/a.ini"), "mine").unwrap();
        f.lib.set_enabled(&a.id, false).unwrap();
        let before = f.snapshot();
        let b = f.install("a", &[("mods/a.asi", "MZ2"), ("mods/a.ini", "d2"), ("mods/new.dll", "MZn")]).unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(f.read("mods/a.asi.disabled"), "MZ2");
        assert!(!f.p("mods/a.asi").exists() && !f.p("mods/old.dll.disabled").exists());
        assert_eq!(f.read("mods/a.ini"), "mine");
        let set = f.lib.store.sets().into_iter().find(|s| s.label.starts_with("Update")).unwrap();
        f.lib.restore(&set.id, &|_, _, _| {}).unwrap();
        assert_eq!(f.snapshot(), before);
        assert_eq!(f.lib.load().unwrap().len(), 1);
    }

    #[test]
    fn installing_again_after_the_runner_replaced_a_folder_brings_only_the_gone_files_back() {
        let mut f = Fx::new();
        let files = [("mods/a.asi", "one"), ("mods/a.ini", "key=F1"), ("mods/data/a.txt", "two")];
        let rec = f.install("a", &files).unwrap();
        fs::write(f.p("mods/a.ini"), "key=F9").unwrap();
        fs::remove_file(f.p("mods/a.asi")).unwrap();
        fs::remove_dir_all(f.p("mods/data")).unwrap();
        assert_eq!(f.lib.load().unwrap()[0].state(), State::Damaged);
        let again = f.install("a", &files).unwrap();
        assert_eq!((again.id.as_str(), again.state()), (rec.id.as_str(), State::On));
        assert_eq!((f.read("mods/a.asi"), f.read("mods/a.ini"), f.read("mods/data/a.txt")), ("one".into(), "key=F9".into(), "two".into()));
    }

    #[test]
    fn a_mod_moved_to_vises_plugins_is_followed_and_updated_there() {
        let mut f = Fx::new();
        f.install("a", &[("mods/a.asi", "MZ 1"), ("mods/a/data.bin", "d1"), ("mods/a/left.bin", "l1")]).unwrap();
        f.install("b", &[("mods/b.asi", "MZ b"), ("plugins/c.asi", "MZ c")]).unwrap();
        assert!(f.lib.follow_plugins(&f.runner()).unwrap().is_empty(), "nothing moved yet");
        fs::create_dir_all(f.p("plugins/a")).unwrap();
        for n in ["a.asi", "a/data.bin"] {
            fs::rename(f.p("mods").join(n), f.p("plugins").join(n)).unwrap();
        }
        // Gone for good, with nothing of that name in plugins.
        fs::remove_file(f.p("mods/b.asi")).unwrap();
        assert_eq!(f.lib.follow_plugins(&f.runner()).unwrap(), ["a"]);
        assert!(f.lib.follow_plugins(&f.runner()).unwrap().is_empty());
        let all = f.lib.load().unwrap();
        assert_eq!((all[0].state(), all[1].state()), (State::On, State::Damaged));
        assert!(all[0].changed().is_empty() && all[0].needs.contains(&"vise".to_string()));

        f.lib.set_enabled(&all[0].id, false).unwrap();
        assert!(f.p("plugins/.disabled/a.asi").is_file());
        f.lib.set_enabled(&all[0].id, true).unwrap();

        let a = f.install("a", &[("mods/a.asi", "MZ 2"), ("mods/a/data.bin", "d2"), ("mods/a/left.bin", "l2"), ("mods/a/new.bin", "n2")]).unwrap();
        assert_eq!((f.read("plugins/a.asi"), f.read("plugins/a/data.bin"), f.read("mods/a/left.bin"), f.read("plugins/a/new.bin")), ("MZ 2".into(), "d2".into(), "l2".into(), "n2".into()));
        assert!(!f.p("mods/a.asi").exists() && !f.p("mods/a/data.bin").exists() && a.state() == State::On);
        f.lib.uninstall(&a.id, false, &|_, _, _| {}).unwrap();
        assert!(["plugins/a.asi", "plugins/a/data.bin", "plugins/a/new.bin", "mods/a/left.bin"].iter().all(|n| !f.p(n).exists()));
    }

    #[test]
    fn a_plugin_of_another_mod_is_not_taken_for_a_moved_one() {
        let mut f = Fx::new();
        f.install("a", &[("mods/same.asi", "MZ a")]).unwrap();
        f.install("b", &[("plugins/same.asi", "MZ b")]).unwrap();
        fs::remove_file(f.p("mods/same.asi")).unwrap();
        assert!(f.lib.follow_plugins(&f.runner()).unwrap().is_empty());
        assert_eq!(f.lib.load().unwrap()[0].state(), State::Damaged);
    }

    #[test]
    fn an_uninstall_can_be_undone() {
        let mut f = Fx::new();
        let a = f.install("a", &[("plugins/a.asi", "MZ"), ("scripts/a.luau", "x")]).unwrap();
        let before = f.snapshot();
        f.lib.uninstall(&a.id, false, &|_, _, _| {}).unwrap();
        let set = f.lib.store.sets().into_iter().find(|s| s.label.starts_with("Uninstall")).unwrap();
        f.lib.restore(&set.id, &|_, _, _| {}).unwrap();
        assert_eq!(f.snapshot(), before);
        assert_eq!(f.lib.load().unwrap()[0].state(), State::On);
    }

    #[test]
    fn what_changed_since_the_game_last_ran_well_can_be_undone() {
        use crate::good::{self, Kind};
        let mut f = Fx::new();
        let data = f.t.path().join("data");
        fs::create_dir_all(&data).unwrap();
        let later = crate::net::unix() + 60;
        f.install("same", &[("mods/same.asi", "MZ")]).unwrap();
        f.install("updated", &[("mods/up.asi", "MZ1")]).unwrap();
        let off = f.install("off", &[("mods/off.asi", "MZ")]).unwrap();
        f.lib.set_enabled(&off.id, false).unwrap();
        let dir = f.runner().dir;
        let since = |f: &Fx, crash| good::since(&data, &f.lib, &dir, &f.lib.load().unwrap(), crash);
        assert!(since(&f, later).is_none(), "nothing is known yet");
        good::note(&data, &dir, &f.lib.load().unwrap(), 100).unwrap();
        assert!(since(&f, later).unwrap().mods.is_empty());

        let before = f.snapshot();
        f.install("updated", &[("mods/up.asi", "MZ2")]).unwrap();
        f.install("updated", &[("mods/up.asi", "MZ3")]).unwrap();
        f.install("new", &[("mods/new.asi", "MZ")]).unwrap();
        f.lib.set_enabled(&off.id, true).unwrap();
        assert!(since(&f, 99).is_none(), "it ran well after that crash");
        let s = since(&f, later).unwrap();
        let mut got: Vec<_> = s.mods.iter().map(|c| (c.name.as_str(), c.kind, c.undo)).collect();
        got.sort_by_key(|c| c.0);
        assert_eq!(got, [("new", Kind::New, true), ("off", Kind::On, true), ("updated", Kind::Updated, true)]);

        good::undo(&f.lib, &s.mods, &|_, _, _| {}).unwrap();
        assert_eq!(f.read("mods/up.asi"), "MZ1", "the version from then, not the one before the last");
        let all = f.lib.load().unwrap();
        let of = |uid: &str| all.iter().find(|r| r.info.uid == uid).unwrap();
        assert_eq!((of("new").state(), of("off").state(), of("same").state()), (State::Off, State::Off, State::On));
        assert!(of("updated").keep && !of("same").keep);
        assert!(since(&f, later).unwrap().mods.is_empty());
        f.lib.uninstall(&of("new").id, false, &|_, _, _| {}).unwrap();
        assert_eq!(f.snapshot(), before);
    }

    #[test]
    fn a_power_cut_during_update_leaves_the_old_version_working() {
        let mut f = Fx::new();
        f.install("a", &[("mods/a.asi", "MZ1"), ("mods/b.dll", "MZ1")]).unwrap();
        let before = f.snapshot();
        CRASH_AFTER.set(Some(1));
        assert!(f.install("a", &[("mods/a.asi", "MZ2"), ("mods/b.dll", "MZ2")]).is_err());
        CRASH_AFTER.set(None);
        assert_ne!(f.snapshot(), before);
        assert!(f.lib.recover().unwrap().is_some());
        assert_eq!(f.snapshot(), before);
    }

    #[test]
    fn toggling_covers_every_loader_and_reports_damage() {
        let mut f = Fx::new();
        let a = f.install("a", &[("mods/a.asi", "MZ"), ("plugins/p.asi", "MZ"), ("scripts/s.luau", "")]).unwrap();
        f.lib.set_enabled(&a.id, false).unwrap();
        assert!(f.p("plugins/.disabled/p.asi").exists() && f.p("mods/a.asi.disabled").exists());
        assert_eq!(f.lib.load().unwrap()[0].state(), State::Off);
        f.lib.set_enabled(&a.id, true).unwrap();
        assert_eq!(f.lib.load().unwrap()[0].state(), State::On);
        fs::remove_file(f.p("mods/a.asi")).unwrap();
        assert_eq!(f.lib.load().unwrap()[0].state(), State::Damaged);
    }

    #[test]
    fn adopting_then_uninstalling_keeps_a_copy() {
        let f = Fx::new();
        fs::write(f.p("mods/radio.asi"), "MZ radio").unwrap();
        let r = f.runner();
        let found = runner::scan(&r).into_iter().find(|m| m.name == "radio.asi").unwrap();
        let info = ModInfo { uid: "local:radio.asi".into(), name: "radio".into(), ..Default::default() };
        let rec = f.lib.adopt(&r, &[found], info, None, false).unwrap();
        f.lib.uninstall(&rec.id, false, &|_, _, _| {}).unwrap();
        assert!(!f.p("mods/radio.asi").exists());
        let set = f.lib.store.sets().remove(0);
        assert_eq!(fs::read_to_string(&set.files[0].copy).unwrap(), "MZ radio");
    }

    #[test]
    fn a_mod_by_hand_brings_the_helper_files_palm_knows_from_another_runner() {
        let f = Fx::new();
        let r = f.runner();
        let info = ModInfo { uid: "github:a/c".into(), name: "C".into(), ..Default::default() };
        fs::create_dir_all(f.p("scripts/lib")).unwrap();
        for (name, text) in [("scripts/c.luau", "x"), ("scripts/lib/c_help.luau", "y"), ("scripts/lib/c_changed.luau", "mine")] {
            fs::write(f.p(name), text).unwrap();
        }
        let find = || runner::scan(&r).into_iter().filter(|m| m.name == "c.luau").collect::<Vec<_>>();
        let mut other = f.lib.adopt(&r, &find(), info.clone(), None, false).unwrap();
        let old = f.p("elsewhere");
        for name in ["c_help.luau", "c_changed.luau"] {
            let sha256 = fsx::sha256_file(&f.p("scripts/lib/c_help.luau")).unwrap();
            other.files.push(RecFile { path: f.p("scripts/lib").join(name), sha256, slot: None, backup: None, game: false });
        }
        for x in &mut other.files {
            x.path = old.join(x.path.strip_prefix(&r.dir).unwrap());
        }
        other.runner_dir = old;
        f.lib.save(&[other]).unwrap();

        let rec = f.lib.adopt(&r, &find(), info, None, false).unwrap();
        assert_eq!(rec.files.len(), 2, "the script and its unchanged helper");
        f.lib.uninstall(&rec.id, false, &|_, _, _| {}).unwrap();
        assert!(!f.p("scripts/c.luau").exists() && !f.p("scripts/lib/c_help.luau").exists());
        assert!(f.p("scripts/lib/c_changed.luau").exists(), "a file with other contents is not the mod's");
        assert_eq!(f.lib.load().unwrap().len(), 1, "the other runner keeps its mod");
    }

    #[test]
    fn several_files_by_hand_become_one_mod_kept_at_its_version_when_changed() {
        let f = Fx::new();
        fs::write(f.p("scripts/c.luau"), "x").unwrap();
        fs::write(f.p("scripts/c_import.luau"), "y").unwrap();
        let r = f.runner();
        let found: Vec<FoundMod> = runner::scan(&r).into_iter().filter(|m| m.name.starts_with("c")).collect();
        let info = ModInfo { uid: "github:a/c".into(), name: "C".into(), ..Default::default() };
        let rec = f.lib.adopt(&r, &found, info.clone(), None, true).unwrap();
        assert_eq!((rec.files.len(), rec.keep, rec.self_built, rec.needs.as_slice()), (2, true, true, ["vise".to_string()].as_slice()));
        assert!(f.lib.adopt(&r, &found, info.clone(), None, false).is_err(), "already managed");
        // Another file of it, found later, joins the mod. It used to be refused and offered again for ever.
        fs::write(f.p("mods/c.asi"), "MZ").unwrap();
        let more: Vec<FoundMod> = runner::scan(&r).into_iter().filter(|m| m.name == "c.asi").collect();
        let all = f.lib.adopt(&r, &more, info, None, false).unwrap();
        assert_eq!((all.id == rec.id, all.files.len(), all.keep, f.lib.load().unwrap().len()), (true, 3, true, 1));
    }

    #[test]
    fn settings_are_found_in_a_folder_beside_the_mod_and_in_the_runners_data_folder() {
        let mut f = Fx::new();
        let rec = f.install("map", &[("mods/NativeMap.asi", "MZ"), ("mods/Other.asi", "MZ")]).unwrap();
        fs::create_dir_all(f.p("mods/MapData")).unwrap();
        fs::write(f.p("mods/MapData/NativeMap.ini"), "[keys]\nmenu_key=N\n").unwrap();
        fs::write(f.p("mods/MapData/progress.json"), "{}").unwrap();
        let found = option_files(&rec);
        assert_eq!(found, [f.p("mods/MapData/NativeMap.ini")], "the file with the mod's name, not its other data");
        let data = f.t.path().join("data");
        fs::create_dir_all(data.join("nativemap")).unwrap();
        fs::create_dir_all(data.join("someone-else")).unwrap();
        fs::write(data.join("nativemap/config.ini"), "key = F11\n").unwrap();
        fs::write(data.join("nativemap/progress.txt"), "1").unwrap();
        fs::write(data.join("someone-else/config.ini"), "key = F1\n").unwrap();
        // The folder is found whatever its case; the path is spelled after the mod's file.
        assert_eq!(data_option_files(&rec, &[data.clone()]), [data.join("NativeMap").join("config.ini")]);
        assert!(data_option_files(&rec, &[]).is_empty());
    }

    #[test]
    fn a_loader_put_there_by_hand_becomes_a_record_with_its_own_files() {
        let f = Fx::new();
        fs::write(f.p("mods/ViceHook.dll"), "MZ hook").unwrap();
        let r = f.runner();
        let path = f.p("mods/ViceHook.dll");
        let files = vec![RecFile { sha256: fsx::sha256_file(&path).unwrap(), path, slot: Some(Slot::Native), backup: None, game: false }];
        let info = ModInfo { uid: "github:0x000null/vicehook".into(), name: "ViceHook".into(), ..Default::default() };
        let rec = f.lib.adopt_files(&r, files.clone(), "ViceHook".into(), info.clone(), Some("0.19.0".into()), false, Some("vicehook".into()), vec![]).unwrap();
        assert_eq!((rec.framework.as_deref(), rec.version.as_deref(), rec.adopted, rec.keep), (Some("vicehook"), Some("0.19.0"), true, false));
        assert_eq!(fs::read_to_string(f.p("mods/ViceHook.dll")).unwrap(), "MZ hook", "no file is changed");
        assert!(f.lib.adopt_files(&r, files, "ViceHook".into(), info, None, false, None, vec![]).is_err(), "already managed");
    }

    #[test]
    fn own_mods_can_be_renamed_and_merged_into_one() {
        let mut f = Fx::new();
        fs::write(f.p("mods/a.asi"), "MZ a").unwrap();
        fs::write(f.p("plugins/b.asi"), "MZ b").unwrap();
        let r = f.runner();
        let own = |n: &str| ModInfo { uid: format!("file:{n}"), source: "file".into(), name: n.into(), ..Default::default() };
        let found = runner::scan(&r);
        let pick = |n: &str| found.iter().find(|m| m.name == n).unwrap().clone();
        let a = f.lib.adopt(&r, &[pick("a.asi")], own("a"), None, false).unwrap();
        let b = f.lib.adopt(&r, &[pick("b.asi")], own("b"), None, false).unwrap();
        assert_eq!(f.lib.rename(&a.id, "  My radio ").unwrap().info.name, "My radio");
        assert!(f.lib.rename(&a.id, " ").is_err());
        let m = f.lib.merge(&a.id, &[b.id.clone()]).unwrap();
        assert_eq!((m.files.len(), m.needs.as_slice()), (2, ["vise".to_string()].as_slice()));
        assert_eq!(f.lib.load().unwrap().len(), 1);
        f.lib.set_enabled(&a.id, false).unwrap();
        assert_eq!(f.lib.load().unwrap()[0].state(), State::Off);
        let listed = f.install("listed", &[("mods/l.asi", "MZ")]).unwrap();
        assert!(f.lib.rename(&listed.id, "x").is_err() && f.lib.merge(&a.id, &[listed.id]).is_err());
        f.lib.set_keep(&a.id, true).unwrap();
        let l = f.lib.relink(&a.id, ModInfo { uid: "github:me/radio".into(), source: "link".into(), name: "Radio".into(), ..Default::default() }).unwrap();
        assert!(l.keep && !l.is_own() && l.files.len() == 2, "linking does not open an own build to Update all");
    }

    #[test]
    fn a_shared_vicehook_stays_until_the_last_mod_that_needs_it_goes() {
        let mut f = Fx::new();
        let before = f.snapshot();
        let a = f.install("kerosene", &[("mods/K.asi", "MZ"), ("mods/ViceHook.dll", "MZ hook")]).unwrap();
        let b = f.install("riptide", &[("mods/R.asi", "MZ"), ("mods/ViceHook.dll", "MZ newer")]).unwrap();
        assert_eq!((a.files.len(), b.files.len()), (2, 1));
        assert_eq!(f.lib.preview_uninstall(&a.id).unwrap().remove.len(), 1);
        f.lib.uninstall(&a.id, false, &|_, _, _| {}).unwrap();
        assert_eq!(f.read("mods/ViceHook.dll"), "MZ hook");
        f.lib.uninstall(&b.id, false, &|_, _, _| {}).unwrap();
        assert_eq!(f.snapshot(), before);
    }

    #[test]
    fn a_readme_in_another_mods_place_does_not_stop_the_install() {
        let mut f = Fx::new();
        f.install("a", &[("scripts/a.luau", "a"), ("scripts/lib/notices.txt", "of a")]).unwrap();
        let b = f.install("b", &[("scripts/b.luau", "b"), ("scripts/lib/notices.txt", "of b")]).unwrap();
        assert_eq!((b.files.len(), f.read("scripts/lib/notices.txt")), (1, "of a".into()));
        assert!(f.install("c", &[("scripts/c.luau", "c"), ("scripts/lib/a.txt", "")]).is_ok());
        assert!(f.install("d", &[("scripts/d.luau", "d"), ("scripts/lib/a.txt", "data")]).is_err(), "other text may be data");
    }

    #[test]
    fn a_package_is_installed_switched_updated_and_removed_as_one() {
        let mut f = Fx::new();
        let before = f.snapshot();
        let json = r#"{"schema": "vise.mod.v1", "id": "shop"}"#;
        let v1 = [("packages/shop/vise.mod.json", json), ("packages/shop/scripts/main.luau", "1"), ("packages/shop/scripts/old.luau", "1")];
        // Palm used to take packages apart. The update puts that right.
        let flat = f.install("shop", &[("scripts/main.luau", "1"), ("scripts/old.luau", "1")]).unwrap();
        assert_eq!(flat.files.len(), 2);
        let a = f.install("shop", &v1).unwrap();
        assert!(!f.p("scripts/main.luau").exists() && f.p("packages/shop/scripts/main.luau").exists());
        // Another package has a main.luau of its own.
        let other = f.install("atm", &[("packages/atm/vise.mod.json", &json.replace("shop", "atm")), ("packages/atm/scripts/main.luau", "2")]).unwrap();
        f.lib.uninstall(&other.id, false, &|_, _, _| {}).unwrap();

        f.lib.set_enabled(&a.id, false).unwrap();
        assert!(!f.p("packages/shop").exists() && f.p("packages/.disabled/shop/scripts/main.luau").exists());
        assert_eq!(f.lib.load().unwrap()[0].state(), State::Off);
        // Updated while off it stays off, also its new files.
        let b = f.install("shop", &[("packages/shop/vise.mod.json", json), ("packages/shop/scripts/main.luau", "2"), ("packages/shop/scripts/lib/new.luau", "2")]).unwrap();
        assert!(!f.p("packages/shop/vise.mod.json").exists() && !f.p("packages/shop/scripts/lib/new.luau").exists());
        assert_eq!(f.read("packages/.disabled/shop/scripts/lib/new.luau"), "2");
        assert!(!f.p("packages/.disabled/shop/scripts/old.luau").exists());
        f.lib.set_enabled(&b.id, true).unwrap();
        assert_eq!((f.read("packages/shop/scripts/main.luau"), f.lib.load().unwrap()[0].state()), ("2".into(), State::On));
        f.lib.set_enabled(&b.id, false).unwrap();
        f.lib.uninstall(&b.id, false, &|_, _, _| {}).unwrap();
        assert_eq!(f.snapshot(), before);
        assert!(!f.p("packages/.disabled/shop").exists());

        // One put there by hand is managed with all its files.
        fs::create_dir_all(f.p("packages/hand/scripts")).unwrap();
        fs::write(f.p("packages/hand/vise.mod.json"), json).unwrap();
        fs::write(f.p("packages/hand/scripts/main.luau"), "h").unwrap();
        let r = f.runner();
        let found = runner::scan(&r).into_iter().find(|m| m.name == "hand").unwrap();
        let rec = f.lib.adopt(&r, &[found], ModInfo { uid: "local:hand".into(), name: "hand".into(), ..Default::default() }, None, false).unwrap();
        assert_eq!((rec.files.len(), rec.needs), (2, vec!["vise".to_string()]));
    }

    #[test]
    fn the_same_data_file_in_two_mods_is_shared_and_a_different_one_is_a_conflict() {
        let mut f = Fx::new();
        let before = f.snapshot();
        let a = f.install("a", &[("mods/A.asi", "MZ"), ("mods/lib/font.ttf", "font")]).unwrap();
        let b = f.install("b", &[("mods/B.asi", "MZ"), ("mods/lib/font.ttf", "font")]).unwrap();
        assert_eq!((b.files.len(), b.shared().count()), (1, 1));
        assert!(f.install("c", &[("mods/C.asi", "MZ"), ("mods/lib/font.ttf", "other")]).unwrap_err().to_string().contains("belongs to a"));
        assert!(f.install("d", &[("mods/A.asi", "MZ")]).is_err(), "the same mod again is still a conflict");
        // An update of the first mod without the file leaves it to the second.
        f.install("a", &[("mods/A.asi", "MZ 2")]).unwrap();
        assert_eq!(f.read("mods/lib/font.ttf"), "font");
        f.install("a", &[("mods/A.asi", "MZ 3"), ("mods/lib/font.ttf", "font")]).unwrap();
        f.lib.uninstall(&b.id, false, &|_, _, _| {}).unwrap();
        assert_eq!(f.read("mods/lib/font.ttf"), "font");
        f.lib.uninstall(&a.id, false, &|_, _, _| {}).unwrap();
        assert_eq!(f.snapshot(), before);
    }

    #[test]
    fn an_update_under_another_name_replaces_the_old_file_and_stays_off() {
        let mut f = Fx::new();
        fs::write(f.p("mods/radio.asi"), "MZ by hand").unwrap();
        f.install("radio", &[("mods/radio (2).asi", "MZ 1")]).unwrap();
        f.install("radio", &[("mods/radio.asi", "MZ 2")]).unwrap();
        assert!(!f.p("mods/radio (2).asi").exists() && f.read("mods/radio.asi") == "MZ 2");

        let b = f.install("b", &[("mods/b (2).asi", "MZ 1")]).unwrap();
        f.lib.set_enabled(&b.id, false).unwrap();
        let b = f.install("b", &[("mods/b.asi", "MZ 2")]).unwrap();
        assert_eq!(b.state(), State::Off);
        assert!(!f.p("mods/b.asi").exists() && f.p("mods/b.asi.disabled").exists() && !f.p("mods/b (2).asi.disabled").exists());
    }

    #[test]
    fn a_plugin_recorded_while_off_is_found_once_it_is_on() {
        let mut f = Fx::new();
        let mut a = f.install("menu", &[("mods/menu.asi", "MZ menu")]).unwrap();
        // As an update writes it down while the menu is off.
        a.files[0].path = f.p("mods/.disabled/menu.asi");
        a.files[0].slot = None;
        assert_eq!(a.state(), State::Fixed);
        assert!(a.owns(&f.p("mods/menu.asi")));
        fs::remove_file(f.p("mods/menu.asi")).unwrap();
        assert_eq!(a.state(), State::Damaged);
    }

    #[test]
    fn an_update_takes_the_folders_it_empties_with_it_and_undo_brings_them_back() {
        let mut f = Fx::new();
        f.install("a", &[("mods/a.asi", "MZ1"), ("mods/web/js/x.txt", "1"), ("mods/keep/y.txt", "1")]).unwrap();
        fs::write(f.p("mods/keep/mine.txt"), "mine").unwrap();
        let before = f.snapshot();
        f.install("a", &[("mods/a.asi", "MZ2")]).unwrap();
        assert!(!f.p("mods/web").exists() && f.p("mods/keep/mine.txt").exists());
        let set = f.lib.store.sets().into_iter().find(|s| s.label.starts_with("Update")).unwrap();
        f.lib.restore(&set.id, &|_, _, _| {}).unwrap();
        assert_eq!(f.snapshot(), before);
    }

    #[test]
    fn an_update_keeps_a_plugin_that_was_switched_since_it_was_recorded() {
        let mut f = Fx::new();
        let mut a = f.install("menu", &[("mods/menu.asi", "MZ 1")]).unwrap();
        a.files[0].path = f.p("mods/.disabled/menu.asi");
        a.files[0].slot = None;
        f.lib.save(&[a]).unwrap();
        f.install("menu", &[("mods/menu.asi", "MZ 2")]).unwrap();
        assert_eq!(f.read("mods/menu.asi"), "MZ 2");
    }

    #[test]
    fn a_plugin_of_vise_that_is_switched_off_is_not_missing() {
        let mut f = Fx::new();
        let mut a = f.install("vise", &[("plugins/menu.asi", "MZ menu"), ("plugins/luau.asi", "MZ")]).unwrap();
        a.files.iter_mut().for_each(|x| x.slot = None);
        runner::toggle(&f.p("plugins/menu.asi"), Slot::Plugin, false).unwrap();
        assert_eq!(a.state(), State::Fixed);
        assert!(a.owns(&f.p("plugins/.disabled/menu.asi")));
        // Really gone is still said.
        fs::remove_file(f.p("plugins/.disabled/menu.asi")).unwrap();
        assert_eq!(a.state(), State::Damaged);
    }

    #[test]
    fn a_vise_update_in_lmb_switches_its_keyboard_support_off_once_and_then_leaves_it() {
        let (t, exe) = runner::tests::lmb_fixture();
        let lib = Library::new(&t.path().join("data"));
        let mut f = Fx { t, exe, lib, n: 0 };
        let vise = |v: &str| {
            let bundle = r#"{"schema":"vise.bundle_manifest.v1","platform":"windows-x64","entry_proxy":"xinput1_4.dll"}"#.to_string();
            let mut files = vec![("vise-bundle.json", bundle), ("vise_core.dll", format!("MZ core {v}")), ("xinput1_4.dll", "MZ".into()), ("plugins/vise-mnk.asi", format!("MZ mnk {v}"))];
            let hash = |b: &str| {
                let at = std::env::temp_dir().join(format!("palm-sum-{}", new_id()));
                fs::write(&at, b).unwrap();
                let h = fsx::sha256_file(&at).unwrap();
                fs::remove_file(at).unwrap();
                h
            };
            let sums = files.iter().map(|(n, b)| format!("{}  {n}\n", hash(b))).collect::<String>();
            files.push(("SHA256SUMS.txt", sums));
            files
        };
        let put = |f: &mut Fx, v: &str| {
            let files = vise(v);
            f.install("vise", &files.iter().map(|(n, b)| (*n, b.as_str())).collect::<Vec<_>>()).unwrap()
        };
        let (on, off) = ("plugins/vise-mnk.asi", "plugins/vise-mnk.asi.disabled");
        // As an earlier Palm left it: on, beside the copy LMB had switched off.
        let mut old = put(&mut f, "1");
        let mnk = old.files.iter_mut().find(|x| x.path == f.p(off)).unwrap();
        mnk.path = f.p(on);
        f.lib.save(&[old]).unwrap();
        fs::rename(f.p(off), f.p(on)).unwrap();
        fs::write(f.p(off), "MZ mnk 0").unwrap();
        let before = f.snapshot();
        let new = put(&mut f, "2");
        assert!(!f.p(on).exists() && f.read(off) == "MZ mnk 2" && new.state() != State::Damaged);
        let set = f.lib.store.sets().into_iter().find(|s| s.label.starts_with("Update")).unwrap();
        f.lib.restore(&set.id, &|_, _, _| {}).unwrap();
        assert_eq!(f.snapshot(), before);
        // Switched on by the user after that, it stays on.
        put(&mut f, "2");
        fs::rename(f.p(off), f.p(on)).unwrap();
        let new = put(&mut f, "3");
        assert!(!f.p(off).exists() && f.read(on) == "MZ mnk 3" && new.state() != State::Damaged);
        f.lib.uninstall(&new.id, false, &|_, _, _| {}).unwrap();
        assert!(!f.p(on).exists(), "what was there before Palm comes back, still off");
        assert_eq!(f.read(off), "MZ mnk 0");
    }

    #[test]
    fn a_plugin_of_vise_that_lmb_switched_off_is_known_under_either_name() {
        let mut f = Fx::new();
        let mut a = f.install("vise", &[("plugins/mnk.asi", "MZ mnk")]).unwrap();
        a.files[0].slot = None;
        fs::rename(f.p("plugins/mnk.asi"), f.p("plugins/mnk.asi.disabled")).unwrap();
        assert_eq!(a.state(), State::Fixed);
        assert!(a.owns(&f.p("plugins/mnk.asi.disabled")));
        // Recorded while off, switched on since.
        a.files[0].path = f.p("plugins/mnk.asi.disabled");
        fs::rename(f.p("plugins/mnk.asi.disabled"), f.p("plugins/mnk.asi")).unwrap();
        assert_eq!(a.state(), State::Fixed);
        fs::remove_file(f.p("plugins/mnk.asi")).unwrap();
        assert_eq!(a.state(), State::Damaged);
    }

    #[test]
    fn settings_from_a_hand_installed_copy_stay() {
        let f = Fx::new();
        let r = f.runner();
        fs::write(f.p("mods/a.ini"), "mine").unwrap();
        let stage = f.t.path().join("s");
        fs::create_dir_all(stage.join("mods")).unwrap();
        fs::write(stage.join("mods/a.asi"), "MZ").unwrap();
        fs::write(stage.join("mods/a.ini"), "theirs").unwrap();
        let mut plan = plan::build(&stage, &r, None, Place::Auto, None).unwrap();
        let to = targets(&r, &plan, None).unwrap();
        keep_own_settings(&mut plan, &to, &[]);
        let kept: Vec<_> = plan.files.iter().filter(|f| f.keep_existing).map(|f| f.rel.as_str()).collect();
        assert!(kept.len() == 1 && kept[0].ends_with("a.ini"), "{kept:?}");
    }

    #[test]
    fn a_shared_folder_goes_with_the_last_mod_in_it() {
        let mut f = Fx::new();
        let before = f.snapshot();
        let a = f.install("a", &[("mods/A.asi", "MZ"), ("mods/shared/a.txt", "")]).unwrap();
        let b = f.install("b", &[("mods/B.asi", "MZ"), ("mods/shared/b.txt", "")]).unwrap();
        let dir = a.files.iter().find(|f| f.path.ends_with("a.txt")).unwrap().path.parent().unwrap().to_path_buf();
        f.lib.uninstall(&a.id, false, &|_, _, _| {}).unwrap();
        assert!(dir.exists());
        f.lib.uninstall(&b.id, false, &|_, _, _| {}).unwrap();
        assert!(!dir.exists());
        assert_eq!(f.snapshot(), before);
    }

    #[test]
    fn a_replaced_game_archive_comes_back_and_is_never_deleted() {
        let mut f = Fx::new();
        let rpf = f.t.path().join("game/data.rpf");
        fs::create_dir_all(rpf.parent().unwrap()).unwrap();
        let now = || fs::read_to_string(&rpf).unwrap();
        fs::write(&rpf, "game 1").unwrap();

        let a = f.install("a", &[("data.rpf", "mod 1")]).unwrap();
        assert_eq!(now(), "mod 1");
        f.install("a", &[("data.rpf", "mod 2")]).unwrap();
        assert!(f.install("b", &[("data.rpf", "other")]).is_err());
        f.lib.uninstall(&a.id, false, &|_, _, _| {}).unwrap();
        assert_eq!(now(), "game 1");
        let set = f.lib.store.sets().into_iter().find(|s| s.label.starts_with("Uninstall")).unwrap();
        f.lib.restore(&set.id, &|_, _, _| {}).unwrap();
        assert_eq!(now(), "mod 2");

        // A game update writes a new archive: no stale original may overwrite it.
        fs::write(&rpf, "game 2").unwrap();
        assert_eq!(f.lib.preview_uninstall(&a.id).unwrap().kept.len(), 1);
        f.install("a", &[("data.rpf", "mod 3")]).unwrap();
        f.lib.uninstall(&a.id, false, &|_, _, _| {}).unwrap();
        assert_eq!(now(), "game 2");
        let b = f.install("a", &[("data.rpf", "mod 4")]).unwrap();
        fs::write(&rpf, "game 3").unwrap();
        assert_eq!(f.lib.uninstall(&b.id, true, &|_, _, _| {}).unwrap().len(), 1);
        assert_eq!(now(), "game 3");
        assert!(f.lib.restore(&set.id, &|_, _, _| {}).is_err());

        // Without the original there is nothing to put back, so the file stays.
        let c = f.install("a", &[("data.rpf", "mod 5")]).unwrap();
        fs::remove_file(c.files[0].backup.as_ref().unwrap()).unwrap();
        f.lib.uninstall(&c.id, true, &|_, _, _| {}).unwrap();
        assert_eq!(now(), "mod 5");
    }

    #[test]
    fn a_changed_mod_is_kept_until_an_update_settles_it() {
        let mut f = Fx::new();
        let a = f.install("a", &[("mods/a.asi", "MZ1"), ("mods/a.ini", "d")]).unwrap();
        fs::write(f.p("mods/a.ini"), "my settings").unwrap();
        assert!(f.lib.note_changes().unwrap().is_empty(), "settings files are the user's anyway");
        fs::write(f.p("mods/a.asi"), "MZ my own build").unwrap();
        assert_eq!(f.lib.note_changes().unwrap(), ["a"]);
        let r = &f.lib.load().unwrap()[0];
        assert!(r.keep && r.self_built && r.changed() == [f.p("mods/a.asi")]);
        let fork = ModInfo { source: "link".into(), forge: "github".into(), repo: "me/a".into(), ..Default::default() };
        f.lib.set_source(&a.id, Some(fork)).unwrap();
        let b = f.install("a", &[("mods/a.asi", "MZ2"), ("mods/a.ini", "d2")]).unwrap();
        assert!(!b.keep && !b.self_built && b.changed().is_empty());
        assert_eq!((b.update_from.as_ref().unwrap().repo.as_str(), b.source().repo.as_str(), b.info.repo.as_str()), ("me/a", "me/a", ""));
        // A choice the user made outlives the update.
        f.lib.set_keep(&a.id, true).unwrap();
        assert!(f.install("a", &[("mods/a.asi", "MZ3")]).unwrap().keep);
        assert!(!f.lib.set_keep(&a.id, false).unwrap().keep);
    }

    #[test]
    fn records_from_an_earlier_palm_still_load() {
        let old = r#"[{"id":"1","change":"1","info":{"uid":"a"},"version":"v1","asset":"a.zip","runnerDir":"C:\\r","installedAt":"","updatedAt":"",
            "files":[{"path":"C:\\r\\mods\\a.asi","sha256":"x","slot":"native","backup":null}],"dirs":[],"framework":null,"manifestId":null,
            "needs":[],"builds":null,"seenBuild":null,"adopted":false,"report":null}]"#;
        let r: Vec<Record> = serde_json::from_str(old).unwrap();
        assert!(!r[0].keep && !r[0].self_built && r[0].update_from.is_none());
    }

    #[test]
    fn purge_never_drops_originals_in_use() {
        let mut f = Fx::new();
        fs::write(f.p("mods/x.ini"), "mine").unwrap();
        let a = f.install("a", &[("mods/x.ini", "t"), ("mods/a.asi", "MZ")]).unwrap();
        assert_eq!(f.lib.purge(-1).unwrap(), 0);
        f.lib.uninstall(&a.id, false, &|_, _, _| {}).unwrap();
        assert_eq!(f.read("mods/x.ini"), "mine");
        assert_eq!(f.lib.purge(-1).unwrap(), 2);
    }
}
