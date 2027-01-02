//! Compatibility report: does this mod work here. Whether a download is safe is `security`'s question.
//! Every finding says how Palm knows it, and "nothing found" is never turned into "works": unknowns
//! are listed beside the checks that passed.
//!
//! `Warn` and `Block` stop an install and ask, so they are for what Palm established on this PC or the
//! author states in a manifest. A guess, a tester's word or a file Palm can put back is `Unknown`: a note.

use std::{
    cell::OnceCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use serde::{Deserialize, Serialize};

use crate::{
    fsx, keys,
    library::{self, Record, State},
    pe,
    plan::{Plan, Root, cmp_version},
    policy,
    runner::{self, FoundMod, Runner, Slot, same_path},
    security,
    sources::{ModInfo, said::RUNNERS},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Checked and fine.
    Pass,
    /// Not certain, or nothing to decide: a note that never stops an install.
    Unknown,
    /// Asks before going on.
    Warn,
    /// Cannot go on, or only once the user settles it.
    Block,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Basis {
    /// Palm looked at the files on this PC.
    Checked,
    /// People who ran it said so.
    Testers,
    /// The mod's author wrote it.
    Author,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub level: Level,
    pub title: String,
    pub detail: String,
    /// What could happen if ignored.
    pub risk: String,
    pub advice: String,
    pub files: Vec<String>,
    pub mods: Vec<String>,
    pub basis: Basis,
    /// `vise` when installing VISE would settle it, `seen` when the user can confirm it works.
    pub fix: Option<String>,
    /// About safety (`security`), not about whether the mod works.
    #[serde(default)]
    pub security: bool,
    /// Someone else who says so. Not a `Basis` of its own, since an older Palm could not read its records then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    #[default]
    Green,
    Yellow,
    Red,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Report {
    pub verdict: Verdict,
    pub findings: Vec<Finding>,
}

const NOT_INSTALLABLE: &str = "Palm cannot install this download";
const FOR_VIPER: &str = "Made for VIper";
const WRONG_SYSTEM: &str = "Built for the wrong system";
const GAME_MOVED: &str = "Your game version changed";

impl Report {
    /// The download itself is the problem, whatever else is on this PC.
    pub fn never_installable(&self) -> bool {
        self.findings.iter().any(|f| [NOT_INSTALLABLE, WRONG_SYSTEM].contains(&f.title.as_str()))
    }
    pub(crate) fn add(&mut self, level: Level, basis: Basis, title: impl Into<String>, detail: impl Into<String>) -> &mut Finding {
        self.findings.push(Finding {
            level,
            basis,
            title: title.into(),
            detail: detail.into(),
            risk: String::new(),
            advice: String::new(),
            files: vec![],
            mods: vec![],
            fix: None,
            security: false,
            by: None,
        });
        self.findings.last_mut().unwrap()
    }
    fn close(mut self) -> Self {
        self.findings.sort_by_key(|f| std::cmp::Reverse(f.level));
        self.verdict = match self.findings.first().map(|f| f.level) {
            Some(Level::Block) => Verdict::Red,
            Some(Level::Warn) => Verdict::Yellow,
            _ => Verdict::Green,
        };
        self
    }
}

impl Finding {
    pub(crate) fn risk(&mut self, s: impl Into<String>) -> &mut Self {
        self.risk = s.into();
        self
    }
    pub(crate) fn advice(&mut self, s: impl Into<String>) -> &mut Self {
        self.advice = s.into();
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Integrity {
    /// Matched a SHA-256 published by the host.
    Verified,
    /// The host publishes no checksum.
    NoChecksum,
    /// Picked from this PC.
    Local,
}

/// Hotkeys per installed mod, by record id.
type Keys = HashMap<String, Vec<String>>;

pub struct Env<'a> {
    pub runner: Option<&'a Runner>,
    pub game_build: Option<&'a str>,
    pub records: &'a [Record],
    pub found: &'a [FoundMod],
    /// The runner's data folders, where some mods keep the settings the game changes.
    pub data_roots: Vec<PathBuf>,
    keys: OnceCell<Keys>,
}

impl<'a> Env<'a> {
    pub fn new(runner: Option<&'a Runner>, game_build: Option<&'a str>, records: &'a [Record], found: &'a [FoundMod]) -> Self {
        Self { runner, game_build, records, found, data_roots: vec![], keys: OnceCell::new() }
    }
    /// Also read settings from these data folders, under each mod's name.
    pub fn with_data(mut self, roots: Vec<PathBuf>) -> Self {
        self.data_roots = roots;
        self
    }
    /// Other mods that are switched on in this Vodka folder. Ones that are off cannot clash.
    fn active(&self, uid: &str) -> impl Iterator<Item = &'a Record> {
        self.records.iter().filter(move |r| self.is_active(r, uid))
    }
    fn is_active(&self, r: &Record, uid: &str) -> bool {
        r.info.uid != uid && self.runner.is_none_or(|x| same_path(&x.dir, &r.runner_dir)) && r.state() != State::Off
    }
    /// Read once, and only when a check needs them.
    fn keys(&self) -> &Keys {
        self.keys.get_or_init(|| {
            let mut all: Keys = self
                .records
                .iter()
                .map(|r| {
                    let mut files = library::option_files(r);
                    files.extend(library::data_option_files(r, &self.data_roots));
                    (r.id.clone(), read_keys(&files))
                })
                .collect();
            // A loader's keys are those of the menus it brings and has switched on.
            for b in self.runner.map(|r| crate::foundation::list(r, self.records)).unwrap_or_default() {
                let Some(id) = &b.record else { continue };
                let mine = all.entry(id.clone()).or_default();
                for m in b.menus.iter().filter(|m| m.enabled) {
                    if !mine.contains(&m.key) {
                        mine.push(m.key.clone());
                    }
                }
            }
            all
        })
    }
}

fn read_keys(files: &[PathBuf]) -> Vec<String> {
    let mut all: Vec<String> = files.iter().flat_map(|p| keys::read_file(p)).collect();
    all.sort();
    all.dedup();
    all
}

/// Does a mod work on one runner, as far as anyone said. `No` is somebody's report that it does
/// not; missing reports are `Unknown`, whatever is known about another runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Yes,
    No,
    Unknown,
}

/// What testers and the author say about one runner. Shown on cards and inside reports.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Word {
    pub runner: &'static str,
    pub status: Status,
    /// works | mixed | broken | early | author | none
    pub kind: &'static str,
    pub yes: u32,
    pub total: u32,
    pub text: String,
    /// The author's own sentence, when the word comes from it.
    pub quote: Option<String>,
}

pub fn words(info: &ModInfo) -> Vec<Word> {
    RUNNERS.iter().map(|(name, build)| word(info, name, build)).collect()
}

fn word(info: &ModInfo, runner: &'static str, build: &str) -> Word {
    let (yes, n, dev) = info.works.iter().find(|w| w.build == build).map_or((0, 0, false), |w| (w.yes, w.n, w.dev));
    let of = format!("{yes} of {n}");
    // PortWatch's own rule: three answers make a verdict, and three in four must say yes.
    let (status, kind, text) = if n == 0 {
        (Status::Unknown, "none", format!("No {runner} test results"))
    } else if n >= 3 && yes * 4 >= n * 3 {
        (Status::Yes, "works", format!("Works on {runner} for {of} testers"))
    } else if n >= 3 && yes * 4 <= n {
        (Status::No, "broken", format!("Broken on {runner}: worked for only {of} testers"))
    } else if n >= 3 {
        (Status::Unknown, "mixed", format!("Mixed results on {runner}: worked for {of} testers"))
    } else if dev && n == 1 && yes == 1 {
        (Status::Yes, "author", format!("Its author has confirmed it on {runner}"))
    } else if dev && n == 1 {
        (Status::No, "broken", format!("Its author says it does not work on {runner}"))
    } else if yes == 0 {
        (Status::Unknown, "broken", format!("Did not work on {runner} for the {n} who tried"))
    } else {
        (Status::Unknown, "early", format!("Worked on {runner} for {of}, too few to be sure"))
    };
    let w = Word { runner, status, kind, yes, total: n, text, quote: None };
    // The author's statement settles what too few testers leave open, never what testers contradict.
    let open = kind == "none" || kind == "early";
    match info.said.iter().find(|s| s.runner == runner) {
        Some(s) if open && s.yes => Word { status: Status::Yes, kind: "author", text: format!("Its author says it works on {runner}"), quote: Some(s.quote.clone()), ..w },
        Some(s) if kind == "none" => Word { status: Status::No, kind: "broken", text: format!("Its author says it does not work on {runner}"), quote: Some(s.quote.clone()), ..w },
        _ => w,
    }
}

/// The word for the runner in use, and only for that one.
fn runner_finding(info: &ModInfo, r: Option<&Runner>, out: &mut Report) {
    if r.is_some_and(|r| r.custom) {
        out.add(Level::Unknown, Basis::None, "Custom folder, not an official runner", "Palm copies the files into the folder you chose. It cannot tell which program loads them, or whether they work there.");
        return;
    }
    let Some(w) = words(info).into_iter().find(|w| r.is_some_and(|r| r.name == w.runner)) else { return };
    let runner = w.runner;
    match (w.status, w.kind) {
        (Status::Yes, "works") => {
            out.add(Level::Pass, Basis::Testers, w.text, "From PortWatch testers. Their runner, mod and game versions may differ from yours.");
        }
        (Status::Yes, _) => {
            out.add(Level::Pass, Basis::Author, w.text, w.quote.unwrap_or_else(|| "Stated by the author on PortWatch.".into()));
        }
        (Status::No, _) | (_, "broken" | "mixed") => {
            // Someone else's PC and versions: worth knowing, no reason to stop this install.
            let (basis, detail) = match w.quote {
                Some(q) => (Basis::Author, q),
                None => (Basis::Testers, "Reported on PortWatch.".into()),
            };
            out.add(Level::Unknown, basis, w.text, detail)
                .risk("It may do nothing, or crash the game at start.")
                .advice("Read the mod's page for known problems before installing.");
        }
        (_, "none") => {
            out.add(Level::Unknown, Basis::None, w.text, format!("Nobody has reported whether it works on {runner}, so Palm cannot say."));
        }
        _ => {
            out.add(Level::Unknown, Basis::Testers, w.text, "PortWatch needs three answers before it gives a verdict.");
        }
    }
}

/// Checks possible before download, from listing details alone.
pub fn before_download(info: &ModInfo, env: &Env) -> Report {
    let mut out = Report::default();
    crashes(&info.uid, info.version.as_deref(), &mut out);
    runner_ready(env, &mut out);
    if let Some(why) = policy::refused(info) {
        out.add(Level::Block, Basis::Checked, "Palm does not install this kind of mod", why);
    }
    security::unreviewed(info, &mut out);
    runner_finding(info, env.runner, &mut out);
    rivals(info, env, false, &mut out);
    if let Some(r) = env.runner {
        reviewed(info, None, r, env, &mut out);
    }
    if let Some(r) = env.runner.filter(|_| info.uid == crate::foundation::VISE) {
        own_vise(r, &mut out);
    }
    out.close()
}

/// Where native mods are allowed again, in the runner's own launcher.
fn mods_on(r: &Runner) -> &'static str {
    match r.name.as_str() {
        crate::runner::LMB => "Allow mods again in LMB's launcher.",
        _ => "Turn native mods on in your runner.",
    }
}

fn runner_ready(env: &Env, out: &mut Report) {
    let Some(r) = env.runner else {
        out.add(Level::Block, Basis::Checked, "No runner chosen", "Palm does not know where to install mods yet.")
            .advice("Set one up under Runners.");
        return;
    };
    if r.running {
        out.add(Level::Block, Basis::Checked, format!("{} is running", r.name), "Mods cannot be changed safely while the game is open.")
            .risk("Files in use could be left half replaced.")
            .advice("Close the game, then check again.");
    }
}

/// Two trainers can be on together, so a listing only mentions it. `installing`: the user is asked,
/// and can switch the other menu off right there.
fn rivals(info: &ModInfo, env: &Env, installing: bool, out: &mut Report) {
    let own = crate::foundation::info(&info.uid).map(|m| m.name);
    // ViceHook is a loader, and brings a menu of its own.
    if info.category != "menus" && own.as_deref() != Some("ViceHook") {
        return;
    }
    // An update changes nothing about which menus share the game: both were there before.
    if env.records.iter().any(|r| r.info.uid == info.uid && env.runner.is_none_or(|x| same_path(&x.dir, &r.runner_dir))) {
        return;
    }
    // A loader is no menu. The menu it brings is named below, by its own file.
    let mut others: Vec<String> = env
        .active(&info.uid)
        .filter(|r| r.info.category == "menus" && r.framework.is_none())
        .map(|r| r.info.name.clone())
        .collect();
    let menus: Vec<crate::foundation::Menu> = env
        .runner
        .map(crate::foundation::active_menus)
        .unwrap_or_default()
        .into_iter()
        // Not the menu of the loader that is being installed.
        .filter(|m| !(own.as_deref() == Some("ViceHook") && m.name == "ViceMenu") && !(own.as_deref() == Some("VISE") && m.name == "VISE Menu"))
        .collect();
    others.extend(menus.iter().map(|m| format!("{} ({})", m.name, m.key)));
    if !others.is_empty() {
        let level = if installing { Level::Warn } else { Level::Unknown };
        let f = out.add(level, Basis::Checked, "You already have a mod menu", "Mod menus often share hotkeys and change the same game values.");
        f.files = menus.iter().filter_map(|m| m.file.as_ref()).map(|p| p.display().to_string()).collect();
        f.mods = others;
        f.risk("Keys may open both menus, and one can undo the other's settings.")
            .advice(if installing { "Keep both, or switch the other menu off below. You can switch it back on in Your mods." } else { "Keep both, or switch one off in Your mods." });
    }
}

/// The same hotkey in two mods' settings, or in a mod and a menu VISE or ViceHook brings.
/// `installing`: only mentioned, since a key can be changed once the mod is there.
fn hotkeys(mine: &[String], info: &ModInfo, env: &Env, installing: bool, out: &mut Report) {
    if mine.is_empty() {
        return;
    }
    let (mut mods, mut shared, mut pairs): (Vec<String>, Vec<String>, Vec<String>) = (vec![], vec![], vec![]);
    for r in env.records {
        let same: Vec<String> = env.keys().get(&r.id).into_iter().flatten().filter(|k| mine.contains(k)).cloned().collect();
        // Asked last, because it looks at the disk.
        if !same.is_empty() && env.is_active(r, &info.uid) {
            let name = crate::foundation::info(&r.info.uid).map_or(r.info.name.clone(), |m| m.name);
            pairs.push(format!("{name}: {}", same.join(", ")));
            mods.push(name);
            shared.extend(same);
        }
    }
    // A loader put there by hand has no record, but its menus take their keys all the same.
    for b in env.runner.map(|r| crate::foundation::list(r, env.records)).unwrap_or_default() {
        if b.record.is_some() || !b.present || !b.enabled || b.uid == info.uid {
            continue;
        }
        let same: Vec<String> = b.menus.iter().filter(|m| m.enabled && mine.contains(&m.key)).map(|m| m.key.clone()).collect();
        if !same.is_empty() {
            pairs.push(format!("{}: {}", b.name, same.join(", ")));
            mods.push(b.name.into());
            shared.extend(same);
        }
    }
    if mods.is_empty() {
        return;
    }
    // A shared letter often means nothing, so on its own it is only mentioned.
    let level = if installing || shared.iter().all(|k| keys::is_plain(k)) { Level::Unknown } else { Level::Warn };
    let f = out.add(level, Basis::Checked, "Uses the same keys as another mod", format!("Their settings or menus use the same keys. {}.", pairs.join("; ")));
    f.mods = mods;
    f.risk("One key press may set off both mods.").advice("Change the key in one of them: Your mods, open the mod, Mod settings.");
}

/// Mods that were on in every crash report of one kind and in no other, with the version it was. Another version is not warned about.
const CRASHES: &[(&str, &str)] = &[("github:hemmer-zsy/kerosene-nude-plus", "1.0")];

fn crashes(uid: &str, version: Option<&str>, out: &mut Report) {
    if CRASHES.iter().any(|(m, v)| *m == uid && version.is_none_or(|have| crate::plan::cmp_version(have, v).is_eq())) {
        out.add(Level::Warn, Basis::Testers, "Reported to crash the game for some players", "This mod was on each time the same crash was reported to Palm. That does not prove it is the cause.")
            .risk("The game may crash.")
            .advice("If the game crashes, turn this mod off first.");
    }
}

pub struct Candidate<'a> {
    pub info: &'a ModInfo,
    pub version: Option<&'a str>,
    pub plan: &'a Plan,
    pub stage: &'a Path,
    pub targets: &'a [PathBuf],
    pub integrity: Integrity,
    /// What Windows Security and Palm's own look said about the download. `None` in tests of other checks.
    pub looked: Option<&'a security::Looked>,
}

/// The full check, run on the extracted files right before every install.
pub fn full(c: &Candidate, env: &Env) -> Report {
    let mut out = Report::default();
    runner_ready(env, &mut out);
    let Some(r) = env.runner else { return out.close() };
    let plan = c.plan;
    crashes(&c.info.uid, c.version, &mut out);

    // Whatever else its author puts beside it, such as VISE Manager: an update to that would remove VISE.
    if c.info.uid == crate::foundation::VISE && plan.framework.as_deref() != Some("vise") {
        out.add(Level::Block, Basis::Checked, "This is not VISE", "This is not VISE itself but another program of its author. Your runner needs VISE-Runner-Bundle.");
    }
    for p in &plan.problems {
        out.add(Level::Block, Basis::Checked, NOT_INSTALLABLE, p.clone());
    }
    if !plan.variants.is_empty() && plan.variant.is_none() {
        out.add(Level::Block, Basis::Checked, "Choose a version", "This download holds several versions of the mod for different setups.")
            .advice("Pick the one that matches your setup. If none names your runner, check the mod's page.");
    }
    if let Some((title, detail)) = &plan.game_problem {
        let level = if plan.files.is_empty() { Level::Block } else { Level::Unknown };
        out.add(level, Basis::Checked, title.clone(), detail.clone());
    }
    let viper: Vec<String> = plan
        .files
        .iter()
        .filter(|f| f.slot.is_some() && f.rel.rsplit('/').next().is_some_and(|n| n.to_lowercase().starts_with("viper_")))
        .map(|f| f.rel.clone())
        .collect();
    if !viper.is_empty() {
        // Known by its file name alone, so the user may know better.
        let f = out.add(Level::Warn, Basis::Checked, FOR_VIPER, "VIper is a different mod loader. Your runner cannot run these files by itself.");
        f.files = viper;
        f.risk("The mod would do nothing, or crash the game.").advice("Look for a ViceHook or VISE version of this mod.");
    }
    security::check(c, r, env, &mut out);
    files_overlap(c, r, env, &mut out);
    kept(c, r, env, &mut out);
    libraries(plan, &mut out);
    frameworks(c, r, env, &mut out);
    builds(plan, env, &mut out);
    declared(plan, c.info, env, &mut out);
    reviewed(c.info, Some(plan), r, env, &mut out);
    runner_finding(c.info, Some(r), &mut out);
    rivals(c.info, env, true, &mut out);
    // An update keeps the settings already there, so those are the ones that count.
    let settings: Vec<PathBuf> = plan
        .files
        .iter()
        .zip(c.targets)
        .filter(|(_, to)| library::is_settings(to))
        .map(|(f, to)| if to.is_file() && (f.keep_existing || env.records.iter().any(|r| r.info.uid == c.info.uid && r.owns(to))) { to.clone() } else { c.stage.join(&f.src) })
        .collect();
    hotkeys(&read_keys(&settings), c.info, env, true, &mut out);

    if plan.files.iter().any(|f| f.slot == Some(Slot::Native))
        && let Some(why) = &r.native_disabled
    {
        out.add(Level::Unknown, Basis::Checked, "Native mods are switched off", why.clone())
            .risk("The mod would be installed but never load.")
            .advice(mods_on(r));
    }
    // About the runner, not about this mod: Runners shows it, and every install asking would only repeat it.
    for w in &r.warnings {
        out.add(Level::Unknown, Basis::Checked, "Runner setup needs a look", w.clone());
    }
    let own: Vec<String> = plan.files.iter().filter(|f| crate::policy::is_program(&f.rel)).map(|f| f.rel.clone()).collect();
    if !own.is_empty() {
        let f = if plan.alone {
            out.add(Level::Pass, Basis::Checked, "This mod is a program", "Palm keeps it in a folder of its own and updates it there, but never starts it. Start it yourself, only if you trust its author.")
        } else {
            out.add(Level::Pass, Basis::Checked, "Installs the mod's own programs", "You allow programs, so Palm installs and updates them with the mod. Palm never starts them, but the mod may.")
        };
        f.files = own;
        f.security = true;
    }
    let helpers = plan.programs.clone();
    // A loader's own release may pack tools for mod authors. The loader works without them.
    if !helpers.is_empty() && !plan.files.is_empty() && plan.framework.is_none() {
        // Whether the mod needs it is a guess from the file's name. Your mods keeps naming it.
        let f = out.add(Level::Unknown, Basis::Checked, format!("Comes with {}, which Palm does not install", helpers.join(", ")), "Palm installs only the game-side files. This mod also brings its own program.");
        f.files = helpers;
        f.fix = Some("program".into());
        f.risk("If the mod relies on that program, part of it may not work.")
            .advice("Set the program up the way the mod's page or README says, if you trust it.");
    }
    let stale = old_programs(plan, c.stage, r);
    if !stale.is_empty() {
        let f = out.add(Level::Unknown, Basis::Checked, "An older helper program stays", "Palm does not install programs, so the copy from an earlier version is left in place and does not match this one.");
        f.files = stale;
        f.risk("The mod may call the old program and fail or act differently.")
            .advice("Copy it from the download yourself after installing, if you trust it.");
    }
    out.close()
}

/// Programs Palm leaves out that already sit, different, where this mod's files go.
fn old_programs(plan: &Plan, stage: &Path, r: &Runner) -> Vec<String> {
    let mut out = vec![];
    for (f, _) in plan.skipped.iter().filter(|(f, _)| f.to_ascii_lowercase().ends_with(".exe")) {
        let parts: Vec<&str> = f.split('/').collect();
        // The longest tail of its archive path, two parts at least, that exists under the runner.
        let found = (0..parts.len().saturating_sub(1))
            .flat_map(|i| [&r.dir, &r.native_dir].map(|root| root.join(parts[i..].join("/"))))
            .find(|p| p.is_file());
        if let Some(p) = found
            && !matches!((fsx::sha256_file(&p), fsx::sha256_file(&stage.join(f))), (Ok(a), Ok(b)) if a == b)
        {
            out.push(p.display().to_string());
        }
    }
    out
}

fn files_overlap(c: &Candidate, r: &Runner, env: &Env, out: &mut Report) {
    let others: Vec<&Record> =
        env.records.iter().filter(|o| !(o.info.uid == c.info.uid && same_path(&o.runner_dir, &r.dir))).collect();
    let mine = env.records.iter().find(|o| o.info.uid == c.info.uid && same_path(&o.runner_dir, &r.dir));
    let before = out.findings.len();
    let (mut owned, mut owners, mut differ, mut vital, mut older) = (vec![], vec![], vec![], false, vec![]);
    for (f, path) in c.plan.files.iter().zip(c.targets) {
        if let Some(o) = others.iter().find(|o| o.owns(path)) {
            owned.push(f.rel.clone());
            if !owners.contains(&o.info.name) {
                owners.push(o.info.name.clone());
            }
            continue;
        }
        if !path.exists() || f.keep_existing || mine.is_some_and(|m| m.owns(path)) {
            continue;
        }
        if f.root == Root::Game {
            continue; // has its own finding
        }
        let same = matches!((fsx::sha256_file(path), fsx::sha256_file(&c.stage.join(&f.src))), (Ok(a), Ok(b)) if a == b);
        let loader = c.plan.framework.is_some();
        if security::is_runner_part(c, r, path) {
            vital = true; // `security` stops that one
        } else if !same && loader {
            // A loader's release over files nobody recorded is that loader's older version, put there by hand.
            older.push(f.rel.clone());
        } else if !same {
            differ.push(f.rel.clone());
        }
    }
    if !owned.is_empty() {
        let f = out.add(Level::Block, Basis::Checked, "Another mod uses the same files", format!("{} already installed these files.", owners.join(", ")));
        f.files = owned;
        f.mods = owners;
        f.risk("Replacing them would break that mod, and removing either one later would break the other.")
            .advice("Uninstall the other mod first, or keep the one you have.");
    }
    if !older.is_empty() {
        let f = out.add(Level::Pass, Basis::Checked, "Replaces the older version", "These files belong to the version that is already there. Palm backs them up first and puts them back when you uninstall.");
        f.files = older;
    }
    if !differ.is_empty() {
        // Most often the same mod, copied there by hand. Nothing is lost either way.
        let f = out.add(Level::Unknown, Basis::Checked, "Replaces files already there", "Palm did not install these files. Usually they are an older copy of the same mod.");
        f.files = differ;
        f.risk("Whatever used them may change or stop working.")
            .advice("Palm backs them up first and puts them back when you uninstall.");
    }

    // The same library under two loaders, or in two folders, is loaded twice or hidden.
    let (mut twice, mut hidden) = (vec![], vec![]);
    for (f, path) in c.plan.files.iter().zip(c.targets) {
        let Some(slot) = f.slot else { continue };
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        for e in env.found.iter().filter(|e| e.enabled && e.name.to_lowercase() == name && e.path != *path) {
            if mine.is_some_and(|m| m.owns(&e.path)) {
                continue;
            }
            let shown = e.path.display().to_string();
            if slot == Slot::Native && e.slot == Slot::Native { hidden.push(shown) } else { twice.push(shown) }
        }
    }
    if !twice.is_empty() {
        // Your mods offers to park the spare copy, and `health` names it until that is done.
        let f = out.add(Level::Unknown, Basis::Checked, "The same mod would load twice", "A file with this name is already active in another loader's folder.");
        f.files = twice;
        f.risk("Two copies running together usually crash the game or double every action.")
            .advice("Switch the other copy off in Your mods.");
    }
    if !hidden.is_empty() {
        let f = out.add(Level::Unknown, Basis::Checked, "Another copy has the same name", "The runner loads only the first file with a given name and skips the rest.");
        f.files = hidden;
        f.risk("You may keep running the other version.").advice("Remove or switch off the copy you do not want.");
    }
    if !c.plan.files.is_empty() && out.findings.len() == before && !vital {
        out.add(Level::Pass, Basis::Checked, "No file conflicts", format!("None of its {} files clash with what is in your mod folders.", c.plan.files.len()));
    }
}

/// An update never replaces the user's own version unasked: changed files, or "Keep this version".
fn kept(c: &Candidate, r: &Runner, env: &Env, out: &mut Report) {
    let mine = env.records.iter().find(|o| o.info.uid == c.info.uid && same_path(&o.runner_dir, &r.dir));
    let (had, gets) = (mine.map_or(0, |m| m.files.len()), c.plan.files.len());
    // Nothing of the whole mod is there for it to go on top of.
    if let Some(whole) = c.plan.fix.as_deref().filter(|w| !w.is_empty() && had <= gets && c.plan.add.is_none()) {
        out.add(Level::Warn, Basis::Checked, "This looks like only a fix", format!("It is far smaller than the mod's main file on its page. The whole mod is {whole}."))
            .risk("Without the whole mod it will probably do nothing.")
            .advice("Install the whole mod first. Then install this file again: Palm offers to add it to the mod.");
    }
    let Some(mine) = mine else { return };
    if c.plan.add == Some(true) {
        // A part that lands beside the one it is for would load as a second copy.
        let name = |p: &Path| p.file_name().unwrap_or_default().to_ascii_lowercase();
        let beside: Vec<String> = c.plan.files.iter().zip(c.targets).filter(|(f, t)| f.slot.is_some() && !mine.owns(t) && mine.files.iter().any(|o| name(&o.path) == name(t))).map(|(_, t)| t.display().to_string()).collect();
        if !beside.is_empty() {
            let f = out.add(Level::Warn, Basis::Checked, "May not replace the right file", "The mod you have keeps a file with this name in another folder, so both would be there.");
            f.files = beside;
            f.risk("Two copies running together usually crash the game or double every action.")
                .advice("Cancel, and look on the mod's page where its files belong.");
        }
    }
    // A hotfix or an update "to copy over the old files" is far smaller than the mod.
    let small = || {
        let on_disk = |p: &Path| p.metadata().map_or(0, |m| m.len());
        let have: u64 = mine.files.iter().filter_map(|f| f.locate()).map(|(at, _)| on_disk(&at)).sum();
        have > 1 << 20 && c.plan.files.iter().map(|f| on_disk(&c.stage.join(&f.src))).sum::<u64>() * 10 < have
    };
    let asks = c.plan.add.is_none() && mine.framework.is_none() && c.plan.variant.is_none() && c.plan.variants.is_empty();
    if asks && had > gets && (c.plan.fix.is_some() || had >= 8 && gets * 4 < had || small()) {
        out.add(Level::Warn, Basis::Checked, "Holds far fewer files than the mod you have", format!("The mod you have has {had} files, this download {gets}. It may be only an update to copy over the old files, not the whole mod."))
            .risk("Palm removes the files the new version does not hold, so the mod may stop working.")
            .advice("If it is only a fix, add it to the mod you have: Palm then keeps the other files. If you are not sure, cancel and look on the mod's page.");
    }
    let mut changed = mine.changed();
    if c.plan.add == Some(true) {
        changed.retain(|p| c.targets.contains(p));
    }
    if !changed.is_empty() {
        let f = out.add(Level::Warn, Basis::Checked, "Replaces your changed files", "These files differ from the version Palm installed, for example a translation or your own build.");
        f.files = changed.iter().map(|p| p.display().to_string()).collect();
        f.risk("The update puts the files from the source in their place.")
            .advice("Palm backs them up first, so Settings, Backups can undo the update. To keep your version, cancel.");
    } else if mine.keep {
        out.add(Level::Warn, Basis::Checked, "You keep this version", "This mod is set to Keep this version, so Palm asks before it updates.")
            .advice("Go on to update it anyway, or cancel to keep the version you have.");
    }
}

fn libraries(plan: &Plan, out: &mut Report) {
    if !plan.not_x64.is_empty() {
        let f = out.add(Level::Block, Basis::Checked, WRONG_SYSTEM, "These libraries are not 64-bit Windows files, so your runner cannot load them.");
        f.files = plan.not_x64.clone();
        f.advice("Look for a Windows x64 download.");
    }
    if !plan.unreadable.is_empty() {
        let f = out.add(Level::Unknown, Basis::Checked, "Damaged or unusual library", "Palm could not read these files as Windows libraries.");
        f.files = plan.unreadable.clone();
        f.risk("They will probably fail to load.").advice("Download the mod again, or ask its author.");
    }
}

/// ScriptHook VI itself, beside the runner's other native mods.
fn has_shvi(r: &Runner) -> bool {
    r.native_dirs.iter().chain([&r.native_dir]).any(|d| d.join(SHVI).is_file())
}

const SHVI: &str = "shvi_core.dll";

/// Whether only ScriptHook VI starts this library. VISE has a stand-in for it, which reads VISE's own plugins folder and no other.
fn wants_shvi(p: &pe::PeInfo, slot: Option<Slot>) -> bool {
    p.imports.iter().any(|i| i.starts_with("scripthook")) || (p.exports("shvi_plugin_load") && !p.exports("vise_plugin_init") && slot != Some(Slot::Plugin))
}

/// Suspect brings VISE but not ScriptHook VI, so a mod for that installs fine and then does nothing.
fn shvi_on_suspect(c: &Candidate, r: &Runner, env: &Env, out: &mut Report) {
    let name = |f: &str| f.rsplit('/').next().unwrap_or_default().to_ascii_lowercase();
    let mut files: Vec<String> = c
        .plan
        .files
        .iter()
        .filter(|f| [".asi", ".dll"].iter().any(|e| name(&f.rel).ends_with(e)))
        .filter(|f| pe::inspect(&c.stage.join(&f.src)).is_some_and(|p| wants_shvi(&p, f.slot)))
        .map(|f| f.rel.clone())
        .collect();
    if files.is_empty() && !c.plan.needs.scripthook {
        return;
    }
    if has_shvi(r) || c.plan.files.iter().any(|f| name(&f.rel) == SHVI) {
        out.add(Level::Unknown, Basis::Checked, "Uses ScriptHook VI", "ScriptHook VI is there. Nobody has confirmed that it works on Suspect.");
        return;
    }
    // An update changes nothing about it, and the user was asked the first time.
    let update = env.records.iter().any(|x| x.info.uid == c.info.uid && same_path(&x.runner_dir, &r.dir));
    let f = out.add(if update { Level::Unknown } else { Level::Warn }, Basis::Checked, "Needs ScriptHook VI", "Suspect does not bring ScriptHook VI, and it is not in your mods folder. VISE has a stand-in for it, but that does not cover every mod.");
    f.files.append(&mut files);
    f.risk("The mod will probably do nothing.").advice("Look for a VISE or ViceHook version of this mod.");
}

fn frameworks(c: &Candidate, r: &Runner, env: &Env, out: &mut Report) {
    let mut n = c.plan.needs.clone();
    // What the mod itself says comes first.
    let listed = c.info.reviewed.iter().flat_map(|k| &k.needs).find(|o| o.uid == crate::foundation::VISE).and_then(|o| o.min.clone());
    n.vise_min = n.vise_min.or(listed.map(|min| (min, AVIARY.into())));
    let n = &n;
    let own = c.plan.framework.as_deref();
    if own == Some("vise") {
        own_vise(r, out);
        vise_itself(r, out);
    }
    if n.vise && own != Some("vise") {
        match &r.vise {
            None => {
                let f = out.add(Level::Block, Basis::Checked, "Needs VISE", "This mod is loaded by VISE, which is not in your runner's folder.");
                f.fix = Some("vise".into());
                f.risk("Without it the mod does nothing.").advice("Install VISE first.");
            }
            Some(v) if v.own => {
                if !v.enabled {
                    out.add(Level::Unknown, Basis::Checked, "VISE is switched off", "The menu in the game, which is VISE, is off in Suspect's launcher.")
                        .risk("The mod would not load.")
                        .advice("Turn it on on the launcher's Mods page.");
                }
                match (&n.vise_min, v.version.as_deref()) {
                    (_, None) => {
                        out.add(Level::Pass, Basis::Checked, "Suspect brings VISE", "Its launcher puts VISE in place when the game starts for the first time.");
                    }
                    (min, have) => vise_version(min.as_ref(), n.vise_min_firm, have, out),
                }
            }
            Some(v) => {
                if !v.enabled {
                    out.add(Level::Unknown, Basis::Checked, "VISE is switched off", "VISE is installed, but its loader is turned off.")
                        .risk("The mod would not load.")
                        .advice("Turn VISE on in Your mods.");
                }
                for (need, has, part) in [(n.luau, v.has_luau, "vise-luau.asi"), (n.vfs, v.has_vfs, "vise-vfs.asi")] {
                    if need && !has {
                        let f = out.add(Level::Block, Basis::Checked, format!("Needs VISE's {part}"), "That part of VISE is missing or switched off.");
                        f.files = vec![part.into()];
                        f.fix = Some("vise".into());
                        f.risk("The mod's files would be ignored.").advice("Switch it on, or reinstall VISE.");
                    }
                }
                vise_version(n.vise_min.as_ref(), n.vise_min_firm, v.version.as_deref(), out);
            }
        }
        // VISE says in its bundle file whether it loads packages, and asks not to go by its version.
        let old = |b: serde_json::Value| !b["features"].as_array().is_some_and(|f| f.iter().any(|x| x == "packages"));
        let bundle = r.dir.join("vise-bundle.json");
        if n.packages && bundle.is_file() && fsx::read_json(&bundle).is_ok_and(old) {
            let f = out.add(Level::Block, Basis::Checked, "Needs a newer VISE", "This mod comes as a VISE package, and your VISE does not load packages yet.");
            f.fix = Some("vise".into());
            f.risk("Without it the mod does nothing.").advice("Update VISE first.");
        }
    }
    let brings: Vec<String> = c
        .plan
        .files
        .iter()
        .filter(|f| own != Some("vise") && f.rel.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case("vicehook.dll")))
        .map(|f| f.rel.clone())
        .collect();
    if let Some(same) = c.plan.shared_hook {
        if same {
            out.add(Level::Pass, Basis::Checked, "Shares the ViceHook you have", "It brings the same copy, so yours stays in place for both.");
        } else {
            let f = out.add(Level::Unknown, Basis::Checked, "Brings a different ViceHook", "Palm keeps the copy you already have, because other mods use it.");
            f.files = vec!["ViceHook.dll".into()];
            f.risk("The mod may not start if it needs a newer ViceHook.")
                .advice("If it does not start, update the mod that brought ViceHook, or uninstall that mod first.");
        }
    } else if n.vicehook {
        if !brings.is_empty() {
            out.add(Level::Pass, Basis::Checked, "Brings its own ViceHook", "ViceHook.dll is part of this download.");
        } else if r.vicehook_native {
            out.add(Level::Pass, Basis::Checked, "ViceHook found", "ViceHook.dll is in your mods folder.");
        } else if r.vise.as_ref().is_some_and(|v| v.has_vicehook) {
            out.add(Level::Pass, Basis::Checked, "ViceHook found through VISE", "VISE includes its own ViceHook. A mod written for a newer ViceHook may still need the original.");
        } else if own != Some("vicehook") {
            let f = out.add(Level::Block, Basis::Checked, "Needs ViceHook", "Its library links to ViceHook.dll, which is not installed.");
            f.fix = Some("vicehook".into());
            f.risk("Windows will refuse to load the mod.").advice(if r.vise.as_ref().is_some_and(|v| v.own) { "Install ViceHook first." } else { "Install ViceHook first. VISE also includes it." });
        }
    }
    if !brings.is_empty() && r.vise.as_ref().is_some_and(|v| v.enabled && v.has_vicehook) {
        // VISE checks for a ViceHook that is already loaded and then skips its own bridge, so both can stay.
        let f = out.add(Level::Pass, Basis::Checked, "Runs side by side with VISE", "This download brings ViceHook. VISE notices it and leaves its own ViceHook bridge out.");
        f.files = brings;
    }
    if r.name == crate::runner::SUSPECT {
        shvi_on_suspect(c, r, env, out);
    } else if n.scripthook {
        if r.vise.is_some() {
            out.add(Level::Unknown, Basis::None, "Uses ScriptHook VI", "VISE includes a ScriptHook VI compatibility layer. Palm cannot tell whether it covers this mod.");
        } else {
            let f = out.add(Level::Block, Basis::Checked, "Needs ScriptHook VI", "Neither ScriptHook VI nor VISE's compatible version is installed.");
            f.fix = Some("vise".into());
            f.advice("Install VISE first.");
        }
    }
}

fn vise_version(min: Option<&(String, String)>, firm: bool, have: Option<&str>, out: &mut Report) {
    let Some((min, from)) = min else {
        out.add(Level::Unknown, Basis::None, "No VISE version stated", "The mod does not say which VISE version it needs.");
        return;
    };
    match have {
        Some(h) if cmp_version(h, min).is_ge() => {
            out.add(Level::Pass, Basis::Author, format!("VISE {h} is new enough"), format!("According to {from}, it needs {min} or newer."));
        }
        Some(h) => {
            let f = out.add(if firm { Level::Block } else { Level::Unknown }, Basis::Author, format!("Needs VISE {min}"), format!("You have {h}. The requirement comes from {from}."));
            f.fix = Some("vise".into());
            f.risk("The mod may not load, or may crash.").advice("Update VISE first.");
        }
        None => {
            let f = out.add(Level::Unknown, Basis::None, format!("Needs VISE {min}"), "Your VISE has no version file, so it is probably older than 0.3.1.");
            f.fix = Some("vise".into());
            f.risk("The mod may not load, or may crash.").advice("Update VISE first.");
        }
    }
}

/// Suspect comes with a VISE. Palm puts the author's in its place and keeps the launcher away from it: see `suspect`.
fn own_vise(r: &Runner, out: &mut Report) {
    if r.vise.as_ref().is_some_and(|v| v.own) {
        out.add(Level::Warn, Basis::Checked, "Replaces the VISE that comes with Suspect", "Palm then looks after VISE here, with updates, a switch and undo. It turns off the menu switch in Suspect's launcher, so the launcher leaves this VISE alone.")
            .risk("Nobody has confirmed this VISE with Suspect yet. The menu loses Suspect's look, and the launcher can no longer turn on its Kerosene.")
            .advice("To go back, uninstall VISE in Palm: Suspect's own VISE and the switch return. Your mods stay.");
    }
}

/// Follows VISE's launcher integration guide, sections 2 to 4.
fn vise_itself(r: &Runner, out: &mut Report) {
    let proxy = r.dir.join("xinput1_4.dll");
    if proxy.exists() && !crate::runner::is_vise_proxy(&proxy) {
        // BBC Mods brings a loader of its own, and its author does not support VISE beside it.
        let bbc = r.dir.join("bbc_mods.dll").is_file();
        let what = if bbc { "xinput1_4.dll in your runner's folder belongs to BBC Mods, which has its own loader and does not work together with VISE." } else { "xinput1_4.dll in your runner's folder belongs to something else." };
        let f = out.add(Level::Block, Basis::Checked, "Another loader is in VISE's place", what);
        f.files = vec!["xinput1_4.dll".into()];
        f.risk("Replacing it would switch that loader, and every mod it runs, off.");
        f.advice(if bbc { "Choose one of the two. For VISE, remove BBC Mods first: uninstall it where you installed it, or use Restore in BBC Mod Manager." } else { "Remove that loader first." });
    }
    let others = [".vise-manage-manifest.json", ".vise-stage-manifest.json"];
    if let Some(m) = others.iter().find(|m| r.dir.join(m).exists()) {
        let f = out.add(Level::Block, Basis::Checked, "VISE is managed by its own tool", "This VISE was installed with vise-manage, which checks file hashes.");
        f.files = vec![(*m).into()];
        f.risk("Your runner would stop recognising VISE if Palm replaced its files.").advice("Update VISE with the tool that installed it.");
    } else if r.vise.as_ref().is_some_and(|v| !v.own) {
        out.add(Level::Pass, Basis::Checked, "Updates your existing VISE", "Your vise.ini, plugin settings, scripts and other mods stay as they are.");
    }
}

fn builds(plan: &Plan, env: &Env, out: &mut Report) {
    match (&plan.needs.builds, env.game_build) {
        (Some((want, from)), Some(have)) if want.iter().any(|w| w == have) => {
            out.add(Level::Pass, Basis::Author, format!("Made for your game version ({have})"), format!("According to {from}."));
        }
        (Some((want, from)), Some(have)) => {
            let firm = from.contains("mod.json") || from.contains("bundle");
            // A README may name a version for any reason. Only a manifest says what the mod is made for.
            out.add(if firm { Level::Warn } else { Level::Unknown }, Basis::Author, "Made for a different game version", format!("You have {have}. {from} names {}.", want.join(", ")))
                .risk("Mods that hook the game's code usually crash on another version.")
                .advice("Look for a release that names your version.");
        }
        (Some((want, _)), None) => {
            out.add(Level::Unknown, Basis::None, "Your game version is unknown", format!("The mod names {}. Set your game folder in Settings so Palm can compare.", want.join(", ")));
        }
        (None, _) => {
            out.add(Level::Unknown, Basis::None, "No game version stated", "The mod does not say which game version it was made for.");
        }
    }
}

/// A game update can break a mod that worked before.
fn game_moved(rec: &Record, env: &Env, out: &mut Report) {
    let Some(have) = env.game_build else { return };
    let named = rec.builds.as_ref();
    if named.is_some_and(|(want, _)| want.iter().any(|w| w == have)) {
        return;
    }
    let Some(seen) = rec.seen_build.as_deref().filter(|s| *s != have) else { return };
    let detail = match named {
        Some((want, from)) => format!("It was here with game version {seen}, and yours is now {have}. {from} names {}.", want.join(", ")),
        None => format!("It was here with game version {seen}, and yours is now {have}. The mod does not say which versions it supports."),
    };
    // Without a word from the author, "may break" is a guess that would mark every mod after a game update.
    out.add(if named.is_some() { Level::Warn } else { Level::Unknown }, Basis::Checked, GAME_MOVED, detail)
        .risk("Mods that hook the game's code often crash after a game update.")
        .advice("Check for an update. If it still works for you, press It still works.")
        .fix = Some("seen".into());
}

/// Is an installed mod still in order? Looks at the disk only, never the network.
pub fn health(rec: &Record, env: &Env) -> Report {
    let mut out = Report::default();
    let shared = rec.shared().filter(|p| !p.is_file());
    let missing: Vec<String> = rec.files.iter().filter(|f| f.locate().is_none()).map(|f| f.path.clone()).chain(shared).map(|p| p.display().to_string()).collect();
    if !missing.is_empty() {
        let f = out.add(Level::Warn, Basis::Checked, "Files are missing", "Something outside Palm removed or renamed them.");
        f.files = missing;
        f.risk("The mod may not work.").advice("Install it again, or uninstall it to clear the entry.");
    }
    let Some(r) = env.runner.filter(|r| same_path(&r.dir, &rec.runner_dir)) else {
        out.add(Level::Unknown, Basis::None, "In a different runner folder", format!("Installed in {}, which is not the folder chosen in Settings.", rec.runner_dir.display()));
        return out.close();
    };
    crashes(&rec.info.uid, rec.version.as_deref(), &mut out);
    let vise = r.vise.as_ref();
    let has = |n: &str| match n {
        "vise" => vise.is_some_and(|v| v.enabled),
        "vicehook" => r.vicehook_native || vise.is_some_and(|v| v.has_vicehook),
        _ => vise.is_some() || has_shvi(r),
    };
    for (id, name) in [("vise", "VISE"), ("vicehook", "ViceHook"), ("scripthook-vi", "ScriptHook VI")] {
        if rec.needs.iter().any(|n| n == id) && !has(id) {
            let f = out.add(Level::Block, Basis::Checked, format!("{name} is missing or off"), "This mod cannot load without it.");
            if vise.is_none() {
                f.fix = Some("vise".into());
            }
            f.advice(if id == "vise" && vise.is_some_and(|v| v.own) { "Turn it on on the launcher's Mods page." } else { "Install it, or turn it on in Your mods." });
        }
    }
    let wanted: Vec<String> = rec.needs.iter().filter_map(|n| n.strip_prefix("mod:")).filter(|m| !mod_present(m, env)).map(str::to_owned).collect();
    if !wanted.is_empty() {
        let f = out.add(Level::Block, Basis::Author, format!("Needs {}", wanted.join(", ")), "The mod says it needs these, and they are not in this runner.");
        f.mods = wanted;
        f.fix = Some("mods".into());
        f.risk("The mod will not load without them.").advice("Install them in this runner.");
    }
    let apart: Vec<String> = rec.files.iter().filter(|f| f.slot == Some(Slot::Script)).filter_map(|f| f.locate()).filter(|(p, on)| *on && wants_package(p)).map(|(p, _)| p.display().to_string()).collect();
    if !apart.is_empty() {
        let f = out.add(Level::Block, Basis::Checked, "Installed in the wrong folders", "This mod is a VISE package, which needs a folder of its own. Its files were split up, so it cannot find them.");
        f.files = apart;
        f.fix = Some("again".into());
        f.risk("The mod does not work.").advice("Install it again. Palm then puts it in the right place.");
    }
    let programs: Vec<String> = rec.needs.iter().filter_map(|n| n.strip_prefix("program:")).map(str::to_owned).collect();
    if !programs.is_empty() {
        let f = out.add(Level::Unknown, Basis::Checked, format!("Also needs {} running", programs.join(", ")), "Palm installed the game-side files only. The mod's own program has to be set up by you.");
        f.files = programs;
        f.fix = Some("program".into());
        f.advice("Follow the mod's README to set the program up, if you trust it.");
    }
    if rec.files.iter().any(|f| f.slot == Some(Slot::Native))
        && let Some(why) = &r.native_disabled
    {
        out.add(Level::Warn, Basis::Checked, "Native mods are switched off", why.clone()).advice(mods_on(r));
    }
    let clash: Vec<String> = env
        .found
        .iter()
        .filter(|f| f.enabled)
        .filter(|f| rec.files.iter().any(|m| m.slot.is_some() && m.path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(&f.name))))
        .filter(|f| !rec.owns(&f.path))
        .map(|f| f.path.display().to_string())
        .collect();
    if !clash.is_empty() {
        let f = out.add(Level::Warn, Basis::Checked, "Another copy has the same name", "Only one may load, or both may load and clash.");
        f.files = clash;
        f.advice("Switch the copy you do not want off in Your mods.");
    }
    if rec.state() != State::Off {
        // Two menus side by side are no problem by themselves. What matters is a key they share,
        // and Palm reads the keys: that is the finding below. The question about a second menu
        // belongs to installing one, not to a mod that is already there.
        hotkeys(env.keys().get(&rec.id).map_or(&[], Vec::as_slice), &rec.info, env, false, &mut out);
    }
    game_moved(rec, env, &mut out);
    runner_finding(&rec.info, Some(r), &mut out);
    out.close()
}

/// A script outside any package that asks for a file of its own package, `require("@/...")`. VISE refuses that.
fn wants_package(script: &Path) -> bool {
    static ASKS: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r#"\brequire\s*\(?\s*["']@/"#).unwrap());
    runner::package_form(script, true).is_none() && std::fs::read(script).is_ok_and(|b| String::from_utf8_lossy(&b).lines().any(|l| !l.trim_start().starts_with("--") && ASKS.is_match(l)))
}

/// VISE or ViceHook switched off. Only its loader file is parked then, so its other files still say it is partly on.
pub fn loader_off(rec: &Record, r: &Runner) -> bool {
    match rec.framework.as_deref() {
        _ if r.custom || rec.state() == State::Damaged => false,
        Some("vise") => r.vise.as_ref().is_some_and(|v| !v.enabled),
        Some("vicehook") => !r.vicehook_native,
        _ => false,
    }
}

/// Why nothing of this kind loads now, because the loader it needs is off or missing.
fn slot_off(slot: Slot, r: &Runner) -> Option<&'static str> {
    let vise = r.vise.as_ref();
    match slot {
        Slot::Native => r.native_disabled.is_some().then_some("Native mods are switched off"),
        Slot::Plugin | Slot::Script if vise.is_none() => Some("VISE is not installed"),
        Slot::Plugin | Slot::Script if !vise.is_some_and(|v| v.enabled) => Some("VISE is switched off"),
        Slot::Script if !vise.is_some_and(|v| v.has_luau) => Some("VISE's vise-luau.asi is missing or off"),
        _ => None,
    }
}

/// Whether the runner loads a file it finds in its folders, whoever put it there.
pub fn loads(f: &FoundMod, r: &Runner) -> bool {
    f.enabled && !f.shadowed && (r.custom || slot_off(f.slot, r).is_none())
}

/// Why the runner does not load a mod that is switched on, going by what the runner reads now. None: it does.

pub fn not_loaded(rec: &Record, health: &Report, env: &Env) -> Option<String> {
    let Some(r) = env.runner else { return Some("No runner is set".into()) };
    if let Some(b) = health.findings.iter().find(|f| f.level == Level::Block) {
        return Some(b.title.clone());
    }
    let vise = r.vise.as_ref();
    if rec.framework.as_deref() == Some("vise") {
        return (!vise.is_some_and(|v| v.enabled)).then(|| "VISE is switched off".into());
    }
    if rec.files.iter().any(|f| f.slot.is_some() && f.locate().is_none()) {
        return Some("Files are missing".into());
    }
    // One part that does not load is enough: a mod counts as active only when all that is on is loaded.
    for f in rec.files.iter() {
        let (Some(slot), Some((at, on))) = (f.slot, f.locate()) else { continue };
        if !on || r.custom {
            continue; // Palm only copies into a custom folder: being there and on is all it can know
        }
        let seen = env.found.iter().find(|e| e.path.file_name().zip(at.file_name()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)) && same_path(&e.path, &at));
        let no = match slot_off(slot, r) {
            Some(why) => why,
            None if seen.is_none() => "It is in a folder the runner does not read",
            None if seen.is_some_and(|e| e.shadowed) => "Another copy has the same name",
            None => continue,
        };
        return Some(no.into());
    }
    None
}

/// Is a mod another one needs here, by its manifest id, its GTA6-Mods.io or GTA6-Mods.fr name, or its `6mods-<id>` library?
fn mod_present(id: &str, env: &Env) -> bool {
    let Some(r) = env.runner else { return false };
    let here = |rec: &&crate::library::Record| same_path(&rec.runner_dir, &r.dir);
    env.records.iter().filter(here).any(|rec| rec.is(id))
        || r.native_dirs.iter().any(|d| ["dll", "asi"].iter().any(|x| d.join(format!("6mods-{id}.{x}")).is_file()))
}

/// Links between mods from `mod.json`, in both directions where records allow.
fn declared(plan: &Plan, info: &ModInfo, env: &Env, out: &mut Report) {
    // Only mods that are on in this runner: a copy in another runner, or one switched off, cannot clash.
    let have = |id: &String| env.active(&info.uid).find(|r| r.manifest_id.as_ref() == Some(id));
    let missing: Vec<String> = plan.needs.other_mods.iter().filter(|id| !mod_present(id, env)).cloned().collect();
    if !missing.is_empty() {
        let f = out.add(Level::Block, Basis::Author, format!("Needs {}", missing.join(", ")), "The mod says it needs these, and Palm did not find them in this runner.");
        f.mods = missing;
        f.fix = Some("mods".into());
        f.risk("The mod will not load without them.").advice("Install them first, then this mod.");
    }
    let clash: Vec<String> = plan.needs.conflicts.iter().filter_map(|id| have(id).map(|r| r.info.name.clone())).collect();
    if !clash.is_empty() {
        let f = out.add(Level::Warn, Basis::Author, "Known to clash with an installed mod", "The author lists these as incompatible.");
        f.mods = clash;
        f.advice("Switch the other mod off, or uninstall it.");
    }
}

const AVIARY: &str = "aVIary's reviewed list";

/// What aVIary's reviewers know about it. Someone else's word, so it asks and never refuses, and it
/// stays quiet where the mod's own files already said the same.
fn reviewed(info: &ModInfo, plan: Option<&Plan>, r: &Runner, env: &Env, out: &mut Report) {
    let here = |rec: &&Record| same_path(&rec.runner_dir, &r.dir);
    // It has been running here, so an update does not ask again.
    let level = if env.records.iter().filter(here).any(|x| x.info.uid == info.uid) { Level::Unknown } else { Level::Warn };
    let needs = plan.map(|p| &p.needs);
    for o in info.reviewed.iter().flat_map(|k| &k.needs) {
        let (title, fix) = match o.uid.as_str() {
            crate::foundation::VISE => {
                if needs.is_some_and(|n| n.vise) || plan.is_some_and(|p| p.framework.as_deref() == Some("vise")) {
                    continue; // `frameworks` has looked
                }
                if let Some(v) = &r.vise {
                    if let Some(min) = o.min.as_ref().filter(|_| v.version.is_some()) {
                        vise_version(Some(&(min.clone(), AVIARY.into())), false, v.version.as_deref(), out);
                    }
                    continue;
                }
                ("Needs VISE".to_owned(), "vise")
            }
            crate::foundation::VICEHOOK => {
                let brings = plan.is_some_and(|p| p.files.iter().any(|f| f.rel.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case("vicehook.dll"))));
                if brings || needs.is_some_and(|n| n.vicehook) || r.vicehook_native || r.vise.as_ref().is_some_and(|v| v.has_vicehook) {
                    continue;
                }
                ("Needs ViceHook".to_owned(), "vicehook")
            }
            _ => {
                let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
                let by_hand = || env.found.iter().any(|f| f.path.file_stem().is_some_and(|s| plain(&s.to_string_lossy()) == plain(&o.name)));
                match env.records.iter().filter(here).find(|x| o.is(&x.info)) {
                    Some(x) => {
                        let old = o.min.as_ref().zip(x.version.as_ref()).filter(|(min, have)| cmp_version(have, min).is_lt());
                        if let Some((min, have)) = old {
                            out.add(level, Basis::None, format!("Needs {} {min}", o.name), format!("You have {have}. The requirement comes from {AVIARY}."))
                                .advice("Update that mod first.")
                                .by = Some("aVIary".into());
                        }
                        continue;
                    }
                    None if by_hand() => continue,
                    None => (format!("Needs {}", o.name), "mods"),
                }
            }
        };
        let f = out.add(level, Basis::None, title, "aVIary's reviewed list says this mod needs it, and Palm did not find it in this runner.");
        f.by = Some("aVIary".into());
        f.fix = Some(fix.into());
        f.mods = if fix == "mods" { vec![o.name.clone()] } else { vec![] };
        f.risk("The mod may not work without it.").advice("Install it first, then this mod.");
    }
    // Either of the two may be the one that names the other.
    let clash: Vec<String> = env
        .active(&info.uid)
        .filter(|x| info.reviewed.iter().flat_map(|k| &k.clashes).any(|o| o.is(&x.info)) || x.info.reviewed.iter().flat_map(|k| &k.clashes).any(|o| o.is(info)))
        .filter(|x| !needs.is_some_and(|n| n.conflicts.iter().any(|id| x.manifest_id.as_ref() == Some(id))))
        .map(|x| x.info.name.clone())
        .collect();
    if !clash.is_empty() {
        let f = out.add(level, Basis::None, "Known to clash with an installed mod", "aVIary's reviewed list says these do not work together.");
        f.by = Some("aVIary".into());
        f.mods = clash;
        f.advice("Switch the other mod off, or uninstall it.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        library,
        plan::{self, Place},
        runner::{self, tests::fixture},
        sources::Works,
    };
    use std::fs;

    fn check(setup: impl Fn(&Path), files: &[(&str, &str)], build: Option<&str>, info: ModInfo) -> Report {
        let (t, exe) = fixture();
        setup(exe.parent().unwrap());
        let stage = t.path().join("s");
        for (f, b) in files {
            fs::create_dir_all(stage.join(f).parent().unwrap()).unwrap();
            fs::write(stage.join(f), b).unwrap();
        }
        let r = runner::inspect(&exe, None, None).unwrap();
        let plan = plan::build(&stage, &r, None, Place::Auto, None).unwrap();
        let targets = library::targets(&r, &plan, None).unwrap();
        let found = runner::scan(&r);
        full(
            &Candidate { info: &info, version: None, plan: &plan, stage: &stage, targets: &targets, integrity: Integrity::Verified, looked: None },
            &Env::new(Some(&r), build, &[], &found),
        )
    }
    fn has(r: &Report, level: Level, title: &str) -> bool {
        r.findings.iter().any(|f| f.level == level && f.title.contains(title))
    }
    fn works(yes: u32, n: u32, dev: bool) -> ModInfo {
        ModInfo { works: vec![Works { build: "vodka".into(), name: "vodka".into(), yes, n, dev }], ..Default::default() }
    }

    #[test]
    fn what_aviarys_reviewers_know_is_asked_about_once() {
        use crate::sources::{Other, Reviewed};
        let (_t, exe) = fixture();
        let r = runner::inspect(&exe, None, None).unwrap();
        let other = |uid: &str, name: &str, min: Option<&str>| Other { uid: uid.into(), name: name.into(), min: min.map(Into::into) };
        let known = |needs: Vec<Other>, clashes: Vec<Other>| ModInfo { uid: "t:a".into(), name: "A".into(), reviewed: Some(Reviewed { needs, clashes, keep: vec![] }), ..Default::default() };
        let record = |info: &ModInfo, version: &str| -> Record {
            serde_json::from_value(serde_json::json!({
                "id": info.uid, "change": "a", "info": info, "version": version, "asset": "", "runnerDir": r.dir, "installedAt": "", "updatedAt": "", "files": [], "dirs": [],
                "framework": null, "manifestId": null, "needs": [], "builds": null, "seenBuild": null, "adopted": false, "report": null
            }))
            .unwrap()
        };
        let look = |info: &ModInfo, records: &[Record]| {
            let mut out = Report::default();
            reviewed(info, None, &r, &Env::new(Some(&r), None, records, &[]), &mut out);
            out
        };
        let a = known(vec![other("github:b/b", "Bee", Some("1.2"))], vec![]);
        let bee = |v: &str| record(&ModInfo { uid: "gta6mods:bee".into(), name: "BEE".into(), ..Default::default() }, v);
        assert!(has(&look(&a, &[]), Level::Warn, "Needs Bee"));
        assert!(has(&look(&a, &[bee("1.1")]), Level::Warn, "Needs Bee 1.2"));
        assert!(look(&a, &[bee("1.10")]).findings.is_empty());
        assert!(has(&look(&a, &[record(&a, "1")]), Level::Unknown, "Needs Bee"), "an update does not ask again");
        // Whichever of the two names the other.
        let (c, plain) = (known(vec![], vec![other("t:d", "Dee", None)]), ModInfo { uid: "t:d".into(), name: "Dee".into(), ..Default::default() });
        let on = |i: &ModInfo| Record { files: vec![], ..record(i, "1") };
        assert!(has(&look(&c, &[on(&plain)]), Level::Warn, "Known to clash"));
        assert!(has(&look(&plain, &[on(&c)]), Level::Warn, "Known to clash"));
        assert!(look(&plain, &[]).findings.is_empty());
        // VISE's oldest version, when the mod itself names none.
        assert!(r.vise.is_some() || has(&look(&known(vec![other(crate::foundation::VISE, "VISE", Some("0.9"))], vec![]), &[]), Level::Warn, "Needs VISE"));
    }

    #[test]
    fn a_mod_for_scripthook_vi_is_questioned_on_suspect() {
        let lib = |imports: &[&str], exports: &[&str]| pe::PeInfo { x64: true, imports: imports.iter().map(|s| s.to_string()).collect(), exports: exports.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        // Bloodline-VI lies in mods/shvi/plugins and links to nothing of ScriptHook VI.
        assert!(wants_shvi(&lib(&[], &["shvi_plugin_load"]), None));
        assert!(wants_shvi(&lib(&["scripthookvi.dll"], &[]), Some(Slot::Plugin)));
        assert!(!wants_shvi(&lib(&[], &["shvi_plugin_load"]), Some(Slot::Plugin)), "VISE's stand-in starts it there");
        assert!(!wants_shvi(&lib(&[], &["shvi_plugin_load", "vise_plugin_init"]), Some(Slot::Native)));
        assert!(!wants_shvi(&lib(&["kernel32.dll"], &["vise_plugin_init"]), None));

        let (t, exe) = fixture();
        let mut r = runner::inspect(&exe, None, None).unwrap();
        r.name = runner::SUSPECT.into();
        let stage = t.path().join("s");
        fs::create_dir_all(&stage).unwrap();
        fs::write(stage.join("A.asi"), "MZ").unwrap();
        let mut plan = plan::build(&stage, &r, None, Place::Auto, None).unwrap();
        let targets = library::targets(&r, &plan, None).unwrap();
        let info = ModInfo { uid: "t:a".into(), ..Default::default() };
        let look = |r: &Runner, plan: &Plan, records: &[Record]| {
            full(&Candidate { info: &info, version: None, plan, stage: &stage, targets: &targets, integrity: Integrity::Verified, looked: None }, &Env::new(Some(r), None, records, &[]))
        };
        assert!(!look(&r, &plan, &[]).findings.iter().any(|f| f.title.contains("ScriptHook")));
        plan.needs.scripthook = true;
        assert!(has(&look(&r, &plan, &[]), Level::Warn, "Needs ScriptHook VI"));
        let there: Record = serde_json::from_value(serde_json::json!({
            "id": "a", "change": "a", "info": info, "version": null, "asset": "", "runnerDir": r.dir, "installedAt": "", "updatedAt": "", "files": [], "dirs": [],
            "framework": null, "manifestId": null, "needs": [], "builds": null, "seenBuild": null, "adopted": false, "report": null
        }))
        .unwrap();
        assert!(has(&look(&r, &plan, &[there]), Level::Unknown, "Needs ScriptHook VI"), "an update does not ask again");
        fs::write(r.native_dir.join(SHVI), "MZ").unwrap();
        assert!(has(&look(&r, &plan, &[]), Level::Unknown, "Uses ScriptHook VI"));
        r.name = "Vodka".into();
        assert!(has(&look(&r, &plan, &[]), Level::Unknown, "Uses ScriptHook VI"), "other runners as before");
    }

    #[test]
    fn an_older_helper_program_left_behind_is_named() {
        let old = |d: &Path| {
            fs::create_dir_all(d.join("plugins/ES/converter")).unwrap();
            fs::write(d.join("plugins/ES/converter/esconvert.exe"), "MZ 1.1.2").unwrap();
        };
        let files = [("plugins/ES.asi", "MZ"), ("plugins/ES/converter/esconvert.exe", "MZ 1.2.1")];
        assert!(has(&check(old, &files, None, ModInfo::default()), Level::Unknown, "older helper program"));
        assert!(!has(&check(|_| {}, &files, None, ModInfo::default()), Level::Unknown, "older helper program"));
    }

    #[test]
    fn a_6mods_requirement_and_a_helper_program_are_named() {
        let gps = [("6mods.json", r#"{"format":1,"requires":["sixcore"],"gameBuilds":["1.0.2.1"]}"#), ("game/6mods-gps.dll", "MZ")];
        assert!(has(&check(|_| {}, &gps, Some("1.0.2.1"), ModInfo::default()), Level::Block, "Needs sixcore"));
        let sixcore = |d: &Path| {
            fs::create_dir_all(d.join("mods")).unwrap();
            fs::write(d.join("mods/6mods-sixcore.dll"), "MZ").unwrap();
        };
        assert!(!has(&check(sixcore, &gps, Some("1.0.2.1"), ModInfo::default()), Level::Block, "Needs sixcore"));
        let rpc = [("scripts/discord_rpc.luau", ""), ("gta6_rpc.exe", "MZ"), ("install.cmd", "")];
        let r = check(|_| {}, &rpc, None, ModInfo::default());
        assert!(r.verdict == Verdict::Green && has(&r, Level::Unknown, "Comes with gta6_rpc.exe"), "{:#?}", r.findings.iter().map(|f| (&f.title, &f.files)).collect::<Vec<_>>());
        let setup = [("scripts/a.luau", ""), ("setup.exe", "MZ"), ("Mod-Setup-1.2.exe", "MZ")];
        assert!(!has(&check(|_| {}, &setup, None, ModInfo::default()), Level::Unknown, "which Palm does not install"));
    }

    #[test]
    fn green_still_lists_what_is_unknown() {
        let r = check(|_| {}, &[("scripts/a.luau", "")], Some("1.0.2.1"), ModInfo::default());
        assert_eq!(r.verdict, Verdict::Green, "{:#?}", r.findings);
        for t in ["No Vodka test results", "No game version stated", "No VISE version stated"] {
            assert!(has(&r, Level::Unknown, t), "{t}");
        }
    }

    #[test]
    fn missing_or_old_vise_is_caught() {
        let gone = |d: &Path| fs::remove_file(d.join("vise_core.dll")).unwrap();
        let r = check(gone, &[("scripts/a.luau", "")], None, ModInfo::default());
        assert!(r.verdict == Verdict::Red && has(&r, Level::Block, "Needs VISE"));
        let pack = [("p/vise.mod.json", r#"{"schema": "vise.mod.v1", "id": "p"}"#), ("p/scripts/main.luau", "")];
        for (features, fine) in [("", false), (r#""features": ["packages"]"#, true)] {
            let r = check(|d| fs::write(d.join("vise-bundle.json"), format!("{{{features}}}")).unwrap(), &pack, None, ModInfo::default());
            assert_eq!(r.findings.iter().any(|f| f.title == "Needs a newer VISE"), !fine);
        }
        let r = check(|_| {}, &[("scripts/a.luau", ""), ("README.md", "Requires VISE 0.7.0+")], None, ModInfo::default());
        assert!(r.verdict == Verdict::Green && has(&r, Level::Unknown, "Needs VISE 0.7.0"), "a README only gives a hint");
        let manifest = r#"{"spec":1,"id":"a.b","framework":{"id":"vise","version":">=0.7"},"builds":["xbox-1.0.2.1"]}"#;
        let r = check(|_| {}, &[("scripts/a.luau", ""), ("mod.json", manifest)], Some("1.0.3.0"), ModInfo::default());
        assert!(has(&r, Level::Block, "Needs VISE 0.7") && has(&r, Level::Warn, "different game version"));
    }

    #[test]
    fn replacing_a_hand_installed_copy_is_noted_without_asking() {
        let put = |d: &Path| fs::write(d.join("mods/a.ini"), "mine").unwrap();
        let r = check(put, &[("mods/a.asi", "MZ"), ("mods/a.ini", "theirs")], None, ModInfo::default());
        assert!(r.verdict == Verdict::Green && has(&r, Level::Unknown, "Replaces files already there"));
        let r = check(put, &[("mods/a.asi", "MZ"), ("mods/a.ini", "mine")], None, ModInfo::default());
        assert!(!has(&r, Level::Unknown, "Replaces files already there"));
    }

    #[test]
    fn a_mod_seen_in_the_same_crash_again_and_again_is_warned_about_in_that_version_only() {
        let title = "Reported to crash";
        let warned = |uid: &str, v: Option<&str>| {
            let mut out = Report::default();
            crashes(uid, v, &mut out);
            has(&out, Level::Warn, title)
        };
        let bad = "github:hemmer-zsy/kerosene-nude-plus";
        assert!(warned(bad, Some("v1.0")) && warned(bad, None));
        assert!(!warned(bad, Some("v1.1")) && !warned("github:a/b", Some("v1.0")));
        let info = ModInfo { uid: bad.into(), ..Default::default() };
        let r = check(|_| {}, &[("mods/a.luau", "x")], None, info.clone());
        assert!(r.verdict != Verdict::Green && has(&r, Level::Warn, title));
        assert!(has(&before_download(&info, &Env::new(None, None, &[], &[])), Level::Warn, title));
    }

    #[test]
    fn a_loaders_update_over_its_hand_installed_version_is_no_conflict() {
        let old = |d: &Path| fs::write(d.join("mods/ViceHook.dll"), "MZ 0.19").unwrap();
        let r = check(old, &[("bin/ViceHook.dll", "MZ 0.24"), ("bin/ViceMenu.asi", "MZ")], None, ModInfo::default());
        assert!(!has(&r, Level::Warn, "Replaces files already there"), "{:#?}", r.findings.iter().map(|f| &f.title).collect::<Vec<_>>());
        assert!(has(&r, Level::Pass, "Replaces the older version"));
    }

    #[test]
    fn same_library_in_two_loaders_is_flagged() {
        let r = check(|d| fs::write(d.join("plugins/a.asi"), "MZ").unwrap(), &[("mods/a.asi", "MZ")], None, ModInfo::default());
        assert!(r.verdict == Verdict::Green && has(&r, Level::Unknown, "load twice"));
    }

    #[test]
    fn another_loaders_proxy_blocks_vise() {
        let sum = |s: &str| {
            use sha2::Digest;
            hex::encode(sha2::Sha256::digest(s.as_bytes()))
        };
        let bundle = r#"{"schema":"vise.bundle_manifest.v1","platform":"windows-x64","target_build":"1.0.2.1","preserved_user_files":["vise.ini"]}"#;
        let sums = format!("{}  vise-bundle.json\n{}  vise_core.dll\n{}  xinput1_4.dll\n", sum(bundle), sum("MZc"), sum("MZp"));
        let files = [("V/vise-bundle.json", bundle), ("V/vise_core.dll", "MZc"), ("V/xinput1_4.dll", "MZp"), ("V/SHA256SUMS.txt", sums.as_str())];
        assert_ne!(check(|_| {}, &files, Some("1.0.2.1"), ModInfo::default()).verdict, Verdict::Red);
        let r = check(|d| fs::write(d.join("xinput1_4.dll"), "MZ other").unwrap(), &files, None, ModInfo::default());
        assert!(has(&r, Level::Block, "Another loader"));

        // VISE-Kelvaroq: a script hook for another runner, no xinput1_4.dll.
        let hook = r#"{"schema":"vise.bundle_manifest.v1","platform":"windows-x64","target_build":"1.0.2.1","entry_hook":"vise_kelvaroq_hook.dll"}"#;
        let sums = format!("{}  vise-bundle.json\n{}  vise_core.dll\n", sum(hook), sum("MZc"));
        let files = [("V/vise-bundle.json", hook), ("V/vise_core.dll", "MZc"), ("V/SHA256SUMS.txt", sums.as_str())];
        let r = check(|_| {}, &files, Some("1.0.2.1"), ModInfo::default());
        assert_eq!(r.verdict, Verdict::Red, "{:#?}", r.findings.iter().map(|f| &f.title).collect::<Vec<_>>());
    }

    /// Two installed mods, each one library with a settings file, in a real folder.
    fn two(dir: &Path, r: &Runner, a: &str, b: &str) -> Vec<Record> {
        [("one", a), ("two", b)]
            .map(|(n, ini)| {
                let path = dir.join(format!("mods/{n}.asi"));
                fs::write(&path, n).unwrap();
                fs::write(path.with_extension("ini"), ini).unwrap();
                serde_json::from_value(serde_json::json!({
                    "id": n, "change": n, "info": ModInfo { uid: n.into(), name: n.into(), category: "menus".into(), ..Default::default() },
                    "version": null, "asset": "", "runnerDir": r.dir, "installedAt": "", "updatedAt": "",
                    "files": [{ "path": path, "sha256": "", "slot": "native", "backup": null }],
                    "dirs": [], "framework": null, "manifestId": null, "needs": [], "adopted": false, "report": null
                }))
                .unwrap()
            })
            .into()
    }

    #[test]
    fn keys_in_the_data_folder_and_a_loaders_menu_count_too() {
        let (t, exe) = fixture();
        let dir = exe.parent().unwrap();
        let r = runner::inspect(&exe, None, None).unwrap();
        let recs = two(dir, &r, "volume=1", "MenuKey=F9\nopen_key=Insert");
        // "one" keeps its key where the game writes it: the runner's data folder, under its name.
        let data = t.path().join("data");
        fs::create_dir_all(data.join("one")).unwrap();
        fs::write(data.join("one/config.ini"), "key = F9\n").unwrap();
        let plain = health(&recs[1], &Env::new(Some(&r), None, &recs, &[]));
        assert!(!plain.findings.iter().any(|f| f.detail.contains("one: F9")), "without the data folder Palm cannot know");
        let h = health(&recs[1], &Env::new(Some(&r), None, &recs, &[]).with_data(vec![data]));
        assert!(h.findings.iter().any(|f| f.detail.contains("one: F9")), "{:#?}", h.findings);
        // VISE's menu, put there by hand and switched on, opens with Insert.
        fs::write(dir.join("plugins/vise-menu.asi"), "MZ").unwrap();
        let h = health(&recs[1], &Env::new(Some(&r), None, &recs, &[]));
        assert!(h.findings.iter().any(|f| f.detail.contains("VISE: Insert")), "{:#?}", h.findings);
        fs::rename(dir.join("plugins/vise-menu.asi"), dir.join("plugins/.disabled/vise-menu.asi")).ok();
    }

    #[test]
    fn a_second_menu_is_asked_about_only_while_installing() {
        let (_t, exe) = fixture();
        let dir = exe.parent().unwrap();
        let r = runner::inspect(&exe, None, None).unwrap();
        let recs = two(dir, &r, "", "");
        let new = ModInfo { uid: "new".into(), name: "new".into(), category: "menus".into(), ..Default::default() };
        let look = |info: &ModInfo, installing: bool| {
            let mut out = Report::default();
            rivals(info, &Env::new(Some(&r), None, &recs, &[]), installing, &mut out);
            out.close()
        };
        let asked = look(&new, true);
        assert!(has(&asked, Level::Warn, "already have a mod menu"));
        assert_eq!(asked.findings[0].mods, ["one", "two"], "each menu that is on can be switched off");
        assert_eq!(look(&new, false).verdict, Verdict::Green, "a listing only mentions it");
        assert_eq!(look(&recs[0].info, true).verdict, Verdict::Green, "an update changes nothing");
        for n in ["one", "two"] {
            fs::rename(dir.join(format!("mods/{n}.asi")), dir.join(format!("mods/{n}.asi.disabled"))).unwrap();
        }
        assert_eq!(look(&new, true).verdict, Verdict::Green, "with the others off the install goes on");
    }

    #[test]
    fn a_package_that_was_split_up_is_to_be_installed_again() {
        let (_t, exe) = fixture();
        let dir = exe.parent().unwrap();
        let r = runner::inspect(&exe, None, None).unwrap();
        let look = |at: &str, text: &str| {
            let path = dir.join(at);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            let rec = Record { files: vec![library::RecFile { path, sha256: String::new(), slot: Some(Slot::Script), backup: None, game: false }], ..two(dir, &r, "", "").remove(0) };
            health(&rec, &Env::new(Some(&r), None, &[], &[])).findings.iter().any(|f| f.fix.as_deref() == Some("again"))
        };
        assert!(look("scripts/main.luau", "local a = 1\nlocal shop = require(\"@/scripts/lib/shop\")"));
        assert!(!look("scripts/main.luau", "local kit = require('lib/kit')\n-- require(\"@/x\")"), "a loose script may use loose files");
        fs::create_dir_all(dir.join("packages/shop")).unwrap();
        fs::write(dir.join("packages/shop/vise.mod.json"), "{}").unwrap();
        assert!(!look("packages/shop/scripts/main.luau", "require(\"@/scripts/lib/shop\")"));
    }

    #[test]
    fn a_mod_that_is_off_clashes_with_nothing() {
        let (_t, exe) = fixture();
        let dir = exe.parent().unwrap();
        let r = runner::inspect(&exe, None, None).unwrap();
        let recs = two(dir, &r, "MenuKey=F5", "toggle_key = 0x74");
        let look = || health(&recs[0], &Env::new(Some(&r), None, &recs, &[]));
        let on = look();
        assert!(has(&on, Level::Warn, "same keys"), "{:#?}", on.findings);
        assert!(!has(&on, Level::Warn, "already have a mod menu"), "an installed menu is only a finding when it shares a key");
        assert!(on.findings.iter().any(|f| f.detail.contains("two: F5")));
        fs::rename(dir.join("mods/two.asi"), dir.join("mods/two.asi.disabled")).unwrap();
        assert_eq!(look().verdict, Verdict::Green, "{:#?}", look().findings);
    }

    #[test]
    fn an_update_asks_before_replacing_the_users_own_version() {
        let (t, exe) = fixture();
        let r = runner::inspect(&exe, None, None).unwrap();
        let mut recs = two(exe.parent().unwrap(), &r, "", "");
        let stage = t.path().join("s");
        fs::create_dir_all(stage.join("mods")).unwrap();
        fs::write(stage.join("mods/one.asi"), "MZ new").unwrap();
        let plan = plan::build(&stage, &r, None, Place::Auto, None).unwrap();
        let targets = library::targets(&r, &plan, None).unwrap();
        let info = recs[0].info.clone();
        let run = |recs: &[Record]| {
            full(&Candidate { info: &info, version: None, plan: &plan, stage: &stage, targets: &targets, integrity: Integrity::Verified, looked: None }, &Env::new(Some(&r), None, recs, &[]))
        };
        assert!(has(&run(&recs), Level::Warn, "Replaces your changed files"));
        recs[0].files[0].sha256 = fsx::sha256_file(&recs[0].files[0].path).unwrap();
        let same = run(&recs);
        assert!(!has(&same, Level::Warn, "Replaces your changed") && !has(&same, Level::Warn, "You keep this version"));
        recs[0].keep = true;
        assert!(has(&run(&recs), Level::Warn, "You keep this version"));
        // An update that would leave one file of many
        let few = "Holds far fewer files";
        let one = recs[0].files[0].clone();
        recs[0].files = vec![one.clone(); 4];
        assert!(!has(&run(&recs), Level::Warn, few));
        recs[0].files = vec![one; 40];
        assert!(has(&run(&recs), Level::Warn, few));
        // The user said what to do with it, so that is not asked again.
        let with = |recs: &[Record], add: Option<bool>, fix: Option<&str>| {
            let plan = Plan { add, fix: fix.map(Into::into), ..plan.clone() };
            full(&Candidate { info: &info, version: None, plan: &plan, stage: &stage, targets: &targets, integrity: Integrity::Verified, looked: None }, &Env::new(Some(&r), None, recs, &[]))
        };
        assert!(!has(&with(&recs, Some(true), None), Level::Warn, few) && !has(&with(&recs, Some(false), None), Level::Warn, few));
        // Two small files of many, or of a few large ones.
        let big = exe.parent().unwrap().join("mods/big.bin");
        fs::write(&big, vec![0; 2 << 20]).unwrap();
        recs[0].files.truncate(1);
        let first = recs[0].files[0].clone();
        recs[0].files.push(library::RecFile { path: big, ..first });
        assert!(has(&run(&recs), Level::Warn, few));
        // The page lists a far larger file, and nothing of that is here.
        let only = "This looks like only a fix";
        assert!(has(&with(&[], None, Some("m.zip, 861.63 MB")), Level::Warn, only) && !has(&with(&recs, None, Some("m.zip, 861.63 MB")), Level::Warn, only));
        // It would lie beside the file it is for.
        let moved = exe.parent().unwrap().join("plugins/one.asi");
        recs[0].files[0].path = moved;
        assert!(has(&with(&recs, Some(true), None), Level::Warn, "May not replace the right file"));
    }

    #[test]
    fn another_program_of_vises_author_never_installs_as_vise() {
        let files = [("python313.dll", "MZ"), ("web/index.html", "x")];
        let vise = ModInfo { uid: crate::foundation::VISE.into(), ..Default::default() };
        assert!(has(&check(|_| {}, &files, None, vise), Level::Block, "This is not VISE"));
        assert!(!has(&check(|_| {}, &files, None, ModInfo::default()), Level::Block, "This is not VISE"));
    }

    #[test]
    fn a_shared_letter_is_mentioned_but_does_not_stop_anyone() {
        let (_t, exe) = fixture();
        let r = runner::inspect(&exe, None, None).unwrap();
        let recs = two(exe.parent().unwrap(), &r, "UseKey=E", "UseKey=E");
        let h = health(&recs[0], &Env::new(Some(&r), None, &recs, &[]));
        assert!(has(&h, Level::Unknown, "same keys"), "{:#?}", h.findings);
    }

    #[test]
    fn a_game_update_is_noticed_until_the_user_confirms() {
        let (_t, exe) = fixture();
        let r = runner::inspect(&exe, None, None).unwrap();
        let mut rec = two(exe.parent().unwrap(), &r, "", "").remove(0);
        let at = |level, rec: &Record, build| has(&health(rec, &Env::new(Some(&r), build, &[], &[])), level, GAME_MOVED);
        let moved = |rec: &Record, build| at(Level::Warn, rec, build);
        assert!(!moved(&rec, Some("1.0.3.0")), "older records name no version");
        rec.seen_build = Some("1.0.2.1".into());
        assert!(!moved(&rec, Some("1.0.2.1")) && !moved(&rec, None));
        assert!(!moved(&rec, Some("1.0.3.0")) && at(Level::Unknown, &rec, Some("1.0.3.0")), "nobody said it breaks");
        rec.builds = Some((vec!["1.0.3.0".into()], "mod.json".into()));
        assert!(!moved(&rec, Some("1.0.3.0")), "its author names the new version");
        rec.builds = Some((vec!["1.0.2.1".into()], "mod.json".into()));
        assert!(moved(&rec, Some("1.0.3.0")));
        rec.seen_build = Some("1.0.3.0".into());
        assert!(!moved(&rec, Some("1.0.3.0")), "confirmed");
    }

    #[test]
    fn a_declared_conflict_counts_only_while_the_other_mod_is_on() {
        let (t, exe) = fixture();
        let dir = exe.parent().unwrap();
        let r = runner::inspect(&exe, None, None).unwrap();
        let mut recs = two(dir, &r, "", "");
        recs[0].manifest_id = Some("x.one".into());
        let mut plan = Plan::default();
        plan.needs.conflicts = vec!["x.one".into()];
        let clash = |recs: &[Record]| {
            let mut out = Report::default();
            declared(&plan, &ModInfo::default(), &Env::new(Some(&r), None, recs, &[]), &mut out);
            has(&out, Level::Warn, "Known to clash")
        };
        assert!(clash(&recs));
        recs[0].runner_dir = t.path().join("another runner");
        assert!(!clash(&recs), "another runner's mods never run beside this one");
        recs[0].runner_dir = r.dir.clone();
        fs::rename(dir.join("mods/one.asi"), dir.join("mods/one.asi.disabled")).unwrap();
        assert!(!clash(&recs));
    }

    #[test]
    fn a_mod_counts_as_active_only_when_the_runner_loads_it() {
        let (_t, exe) = fixture();
        let dir = exe.parent().unwrap();
        let mut r = runner::inspect(&exe, None, None).unwrap();
        let mut recs = two(dir, &r, "", "");
        let idle = |rec: &Record, r: &Runner| {
            let found = runner::scan(r);
            let env = Env::new(Some(r), None, &[], &found);
            not_loaded(rec, &health(rec, &env), &env)
        };
        assert_eq!(idle(&recs[0], &r), None);
        r.native_disabled = Some("off in vodka.toml".into());
        assert_eq!(idle(&recs[0], &r).as_deref(), Some("Native mods are switched off"));
        r.native_disabled = None;
        // A plugin needs VISE running, whatever its own file says.
        fs::write(dir.join("plugins/p.asi"), "MZ").unwrap();
        (recs[1].files[0].path, recs[1].files[0].slot) = (dir.join("plugins/p.asi"), Some(Slot::Plugin));
        assert_eq!(idle(&recs[1], &r), None);
        // A mod of a library and a script, with VISE's script part gone, is not active as a whole.
        fs::write(dir.join("scripts/s.luau"), "").unwrap();
        let mut both = recs[0].clone();
        both.files.push(crate::library::RecFile { path: dir.join("scripts/s.luau"), slot: Some(Slot::Script), ..both.files[0].clone() });
        r.vise.as_mut().unwrap().has_luau = false;
        assert_eq!(idle(&both, &r).as_deref(), Some("VISE's vise-luau.asi is missing or off"));
        r.vise.as_mut().unwrap().enabled = false;
        assert_eq!(idle(&recs[1], &r).as_deref(), Some("VISE is switched off"));
        fs::remove_file(dir.join("mods/one.asi")).unwrap();
        assert_eq!(idle(&recs[0], &r).as_deref(), Some("Files are missing"));
    }

    #[test]
    fn a_file_put_there_by_hand_loads_like_a_managed_one() {
        let (_t, exe) = fixture();
        let dir = exe.parent().unwrap();
        let mut r = runner::inspect(&exe, None, None).unwrap();
        let file = |slot, enabled, shadowed| FoundMod { name: "a".into(), path: dir.join("a"), slot, enabled, size: 1, shadowed };
        assert!(loads(&file(Slot::Native, true, false), &r) && loads(&file(Slot::Script, true, false), &r));
        assert!(!loads(&file(Slot::Native, false, false), &r) && !loads(&file(Slot::Native, true, true), &r));
        r.vise.as_mut().unwrap().has_luau = false;
        assert!(!loads(&file(Slot::Script, true, false), &r) && loads(&file(Slot::Plugin, true, false), &r));
        r.vise.as_mut().unwrap().enabled = false;
        r.native_disabled = Some("off".into());
        assert!(!loads(&file(Slot::Plugin, true, false), &r) && !loads(&file(Slot::Native, true, false), &r));
        r.custom = true;
        assert!(loads(&file(Slot::Native, true, false), &r));
    }

    #[test]
    fn a_loader_is_off_once_its_main_file_is_parked() {
        let (_t, exe) = fixture();
        let dir = exe.parent().unwrap();
        fs::write(dir.join("mods/ViceHook.dll"), "MZ").unwrap();
        let mut r = runner::inspect(&exe, None, None).unwrap();
        let mut rec = two(dir, &r, "", "").remove(0);
        rec.files.push(crate::library::RecFile { path: dir.join("mods/ViceHook.dll"), ..rec.files[0].clone() });
        rec.framework = Some("vicehook".into());
        assert!(!loader_off(&rec, &r));
        fs::rename(dir.join("mods/ViceHook.dll"), dir.join("mods/ViceHook.dll.disabled")).unwrap();
        r = runner::inspect(&exe, None, None).unwrap();
        assert!(rec.state() == State::Partly && loader_off(&rec, &r));
        rec.framework = None;
        assert!(!loader_off(&rec, &r), "any other mod goes by its own files");
        rec.framework = Some("vise".into());
        assert!(!loader_off(&rec, &r));
        r.vise.as_mut().unwrap().enabled = false;
        assert!(loader_off(&rec, &r));
        rec.framework = Some("vicehook".into());
        fs::remove_file(dir.join("mods/ViceHook.dll.disabled")).unwrap();
        assert!(!loader_off(&rec, &r), "a missing file is damage, not a switch");
    }

    #[test]
    fn tester_words_never_overclaim() {
        for (y, n, dev, kind) in [(3, 3, true, "works"), (3, 4, false, "works"), (2, 4, false, "mixed"), (1, 4, false, "broken"), (1, 1, true, "author"), (2, 2, false, "early"), (0, 1, false, "broken")] {
            assert_eq!(words(&works(y, n, dev))[0].kind, kind, "{y}/{n}");
        }
        assert!(words(&ModInfo::default()).iter().all(|w| w.kind == "none" && w.status == Status::Unknown));
    }

    #[test]
    fn each_runner_has_a_word_of_its_own() {
        use crate::sources::said::Said;
        let state = |m: &ModInfo| words(m).iter().map(|w| w.status).collect::<Vec<_>>();
        let (y, n, u) = (Status::Yes, Status::No, Status::Unknown);
        let test = |build: &str, yes, n, dev| Works { build: build.into(), name: build.into(), yes, n, dev };
        let said = |r: &str, yes| Said { runner: r.into(), yes, quote: "q".into() };
        // Vodka's success is no news about the others, and neither are its forks'.
        assert_eq!(state(&works(9, 9, false)), [y, u, u, u, u, u]);
        assert_eq!(state(&ModInfo { works: vec![test("vodka-rdna", 5, 5, false), test("larp", 5, 5, false)], ..Default::default() }), [u, u, u, u, u, u]);
        assert_eq!(state(&ModInfo { works: vec![test("vodka", 0, 4, false), test("larp-more-better", 1, 1, true)], ..Default::default() }), [n, u, y, u, u, u]);
        assert_eq!(state(&ModInfo { works: vec![test("vodka-continued", 4, 4, false)], ..Default::default() }), [u, u, u, u, y, u]);
        assert_eq!(state(&ModInfo { works: vec![test("recompdev-tequila", 4, 4, false)], ..Default::default() }), [u, u, u, u, u, y]);
        // One stranger's report, good or bad, confirms nothing.
        assert_eq!(state(&works(1, 1, false)), [u, u, u, u, u, u]);
        assert_eq!(state(&works(0, 1, false)), [u, u, u, u, u, u]);
        // The author fills a gap, and settles few reports, but never overrules testers.
        let mut m = ModInfo { said: vec![said("Vodka", true), said("Shadder", false), said("LMB", true)], ..works(1, 4, false) };
        assert_eq!(state(&m), [n, n, y, u, u, u]);
        m.works[0] = test("vodka", 1, 1, false);
        assert_eq!(state(&m), [y, n, y, u, u, u]);
        m.works[0] = test("vodka", 0, 1, false);
        assert_eq!(state(&m), [u, n, y, u, u, u]);
    }

    #[test]
    fn a_report_speaks_of_the_runner_in_use() {
        let (_t, exe) = fixture();
        let mut r = runner::inspect(&exe, None, None).unwrap();
        let info = works(9, 9, false);
        let titles = |r: &Runner| before_download(&info, &Env::new(Some(r), None, &[], &[])).findings.into_iter().map(|f| f.title).collect::<Vec<_>>();
        assert!(titles(&r).iter().any(|t| t == "Works on Vodka for 9 of 9 testers"));
        for name in ["Shadder", "LMB", "Suspect", runner::CONTINUED, runner::TEQUILA] {
            (r.name, r.is_vodka) = (name.into(), false);
            let all = titles(&r);
            assert!(all.iter().any(|t| *t == format!("No {name} test results")) && !all.iter().any(|t| t.replace(runner::CONTINUED, "").contains("Vodka")), "{all:?}");
        }
    }

    /// Real archives against the real runner folders, read only. Set PALM_ARCHIVES to a folder of mod
    /// files, PALM_RUNNERS to runner exes separated by `;` and PALM_RECORDS to an installed.json.
    /// `cargo test real_archives -- --ignored --nocapture`
    #[test]
    #[ignore = "needs real mods on this PC"]
    fn real_archives() {
        let var = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("set {n}"));
        let records: Vec<Record> = fsx::read_json(Path::new(&var("PALM_RECORDS"))).unwrap();
        for file in fs::read_dir(var("PALM_ARCHIVES")).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()) {
            let t = tempfile::tempdir().unwrap();
            let stage = t.path().join("s");
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            if let Err(e) = crate::archive::extract(&file, &stage) {
                println!("{name}: {e:#}");
                continue;
            }
            let info = records.iter().find(|r| r.asset == name).map(|r| r.info.clone()).unwrap_or_default();
            let looked = security::Looked { files: crate::assess::files(&stage, &mut Default::default()).unwrap(), scanned: security::Scanned::Nothing };
            for exe in var("PALM_RUNNERS").split(';') {
                let r = runner::inspect(Path::new(exe), None, None).unwrap();
                // Both as the update of a known mod and as one Palm has no record of, put there by hand.
                for (how, recs) in [("known", records.clone()), ("by hand", records.iter().filter(|o| o.info.uid != info.uid).cloned().collect::<Vec<_>>())] {
                    let mut plan = plan::build(&stage, &r, None, Place::Auto, None).unwrap();
                    library::share_hook(&mut plan, &stage, &r, &recs, &info.uid).unwrap();
                    let targets = library::targets(&r, &plan, None).unwrap();
                    let found = runner::scan(&r);
                    let report = full(
                        &Candidate { info: &info, version: None, plan: &plan, stage: &stage, targets: &targets, integrity: Integrity::Verified, looked: Some(&looked) },
                        &Env::new(Some(&r), Some("1.0.2.1"), &recs, &found),
                    );
                    let asks: Vec<_> = report.findings.iter().filter(|f| f.level >= Level::Warn).map(|f| format!("{:?} {}", f.level, f.title)).collect();
                    println!("{name} | {} {} | {how} | {:?} | {}", r.name, r.version.as_deref().unwrap_or("?"), report.verdict, asks.join("; "));
                }
            }
        }
    }
}
