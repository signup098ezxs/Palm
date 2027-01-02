//! The commands the interface calls, and the state behind them. Anything that decides
//! whether a file may be written is worked out here again, never taken from the interface.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State as Tauri};
use tauri_plugin_updater::UpdaterExt;

use crate::{
    archive, browser,
    assess::{self, Assessed},
    compat::{self, Env, Integrity, Level, Report, Word},
    defender,
    detect, downloads::{self, Downloads, Item},
    gamemods, good,
    fsx,
    handoff,
    known,
    library::{self, Install, Library, Preview, RecFile, Record},
    modpacks,
    net::Net,
    plan::{self, Place, Plan},
    pe, places, play, policy, relocate, report, runnerkeys,
    runner::{self, FoundMod, Runner},
    saves, security, sessions,
    hunt::{self, Hunt, Step},
    sets::{self, Sets},
    signin,
    transfer,
    sources::{self, ModInfo, SourceInfo, facts::{self, Facts, IMAGE_HOSTS}, aviary, boards, forge, gta6mods, gta6modsfr},
    txn::BackupSet,
};

use crate::foundation::{self, VISE};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Allowed {
    uid: String,
    name: String,
    /// The other answer: the mod comes, its program stays out.
    #[serde(default)]
    without: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub runner_exe: Option<PathBuf>,
    /// A separate native mod folder, when Vodka is set up to read one.
    pub mods_dir: Option<PathBuf>,
    pub game_dir: Option<PathBuf>,
    pub download_dir: PathBuf,
    pub onboarded: bool,
    pub sources_off: Vec<String>,
    /// Optional sources the user turned on.
    pub sources_on: Vec<String>,
    /// Repositories the user added by link.
    pub links: Vec<ModInfo>,
    pub accent: String,
    pub reduce_motion: bool,
    pub sounds: bool,
    pub start_page: String,
    pub refresh_on_start: bool,
    /// Days to keep backups; 0 keeps them until deleted by hand.
    pub backup_days: u32,
    pub delete_after_install: bool,
    /// Install new Palm versions when the app starts.
    pub auto_update: bool,
    /// The program the Play button starts, when the user chose one.
    pub launcher_exe: Option<PathBuf>,
    /// Copy the game's saves before mods change.
    pub save_copies: bool,
    /// Mods saved for later, by uid.
    pub favourites: Vec<String>,
    /// The user's own named lists of mods, such as "Try later", by uid. Unlike mod sets they
    /// remember mods, installed or not, and never switch anything.
    pub lists: BTreeMap<String, Vec<String>>,
    /// The user's own notes on mods, by uid.
    pub notes: BTreeMap<String, String>,
    /// Time of the last crash report the user dismissed.
    pub seen_crash: u64,
    /// Crash reports may be sent by themselves. None until the user answered.
    pub crash_reports: Option<bool>,
    /// Only a game crash after this time is sent: the user's yes, or the last one sent.
    pub crash_from: u64,
    /// Other runners set up before, such as Shadder beside Vodka, with their own folders.
    pub targets: Vec<Target>,
    /// Runners the user called a test build (true) or a stable one (false), by lower-case exe path.
    pub test_runners: BTreeMap<String, bool>,
    /// The runner's new place the user said "later" to, so the offer to take the mods along is not repeated.
    pub move_skipped: Option<PathBuf>,
    /// The Palm version whose release notes were last shown.
    pub seen_notes: String,
    /// The notice that Palm supports Vodka Continued, and no longer the original Vodka, was read. Under a name of
    /// its own: who read the older one, about Vodka's end alone, sees this one once.
    #[serde(rename = "seenContinued")]
    pub seen_vodka: bool,
    /// The developer's word about virus warnings was read.
    pub seen_warnings: bool,
    /// Show the notice about game files each time Palm starts.
    pub startup_notice: bool,
    /// "auto" follows the Windows language; otherwise "en", "de" or "zh".
    pub language: String,
    /// AI agents may connect through `palm --mcp` and `--json` at all.
    pub agents_on: bool,
    /// Connected AI agents may install, update, switch and uninstall mods.
    pub agents_may_change: bool,
    /// VISE and ViceHook update only on their own button: Update all leaves them out.
    pub loaders_by_hand: bool,
    /// Get a missing VISE or ViceHook together with the mod that needs it, without asking.
    pub fetch_loaders: bool,
    /// Mod pages open in the user's own browser, which can translate them, instead of Palm's window.
    pub pages_in_browser: bool,
    /// The list of keys shows in the game. Kept here, not by its script alone: a runner update may take that away.
    pub keys_in_game: bool,
    /// The Windows key code that shows and hides that list, with the modifiers of `keys::pressed`.
    pub keys_in_game_key: u32,
    /// Mods that come with a program may be downloaded. Off unless the user read the warning.
    pub allow_programs: bool,
    /// Mods the user let through one by one while the others stay blocked.
    pub allowed_programs: Vec<Allowed>,
}

impl Settings {
    fn uses(&self, src: &SourceInfo) -> bool {
        let named = |l: &[String]| l.iter().any(|o| o == src.id);
        if src.optional { named(&self.sources_on) } else { !named(&self.sources_off) }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Target {
    pub exe: PathBuf,
    pub mods_dir: Option<PathBuf>,
    pub launcher_exe: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetInfo {
    pub(crate) exe: PathBuf,
    pub(crate) name: String,
    /// Mods Palm tracks there.
    pub(crate) mods: usize,
    pub(crate) current: bool,
    pub(crate) dir: Option<PathBuf>,
    pub(crate) version: Option<String>,
    /// A test build, such as a release candidate, kept apart from the stable one of its kind.
    pub(crate) test: bool,
    pub(crate) running: bool,
    /// Where its native mods go.
    pub(crate) mods_dir: Option<PathBuf>,
    /// The game's save folder it uses, when there is one.
    pub(crate) saves: Option<PathBuf>,
    /// Why it cannot be used right now, such as a moved folder.
    pub(crate) error: Option<String>,
    /// Problems Palm found in its folder that stop mods loading.
    pub(crate) warnings: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            runner_exe: None,
            mods_dir: None,
            game_dir: None,
            download_dir: PathBuf::new(),
            onboarded: false,
            sources_off: vec![],
            sources_on: vec![],
            links: vec![],
            accent: "sunset".into(),
            reduce_motion: false,
            sounds: true,
            start_page: "home".into(),
            refresh_on_start: true,
            backup_days: 0,
            delete_after_install: false,
            auto_update: true,
            launcher_exe: None,
            save_copies: true,
            favourites: vec![],
            lists: BTreeMap::new(),
            notes: BTreeMap::new(),
            seen_crash: 0,
            crash_reports: None,
            crash_from: 0,
            targets: vec![],
            test_runners: BTreeMap::new(),
            move_skipped: None,
            seen_notes: String::new(),
            seen_vodka: false,
            seen_warnings: false,
            startup_notice: true,
            language: "auto".into(),
            agents_on: false,
            agents_may_change: false,
            loaders_by_hand: true,
            fetch_loaders: false,
            pages_in_browser: false,
            keys_in_game: false,
            keys_in_game_key: crate::keylist::KEY,
            allow_programs: false,
            allowed_programs: vec![],
        }
    }
}

struct Staged {
    dir: PathBuf,
    info: ModInfo,
    version: Option<String>,
    asset: String,
    integrity: Integrity,
    place: Place,
    variant: Option<String>,
    replace_game: Option<bool>,
    /// The folders the user leaves out. None: as for the installed version.
    left_out: Option<Vec<String>>,
    /// The user's answer about a fix, see `Plan::add`.
    add: Option<bool>,
    /// See `Plan::fix`.
    fix: Option<String>,
    download: Option<String>,
    /// The user allows the mod's own programs.
    programs: bool,
    /// The file it came from: where a file of the user's own is, and its checksum.
    own: Option<PathBuf>,
    sha256: String,
    looked: security::Looked,
}

pub struct App {
    pub(crate) data: PathBuf,
    pub(crate) net: Arc<Net>,
    pub(crate) downloads: Arc<Downloads>,
    pub(crate) library: Library,
    settings: Mutex<Settings>,
    catalogue: Mutex<Vec<ModInfo>>,
    facts: Mutex<Facts>,
    learning: tokio::sync::Mutex<()>,
    staged: Mutex<HashMap<String, Staged>>,
    /// Downloads Windows Security blocked since Palm started, by mod.
    blocked: Mutex<HashMap<String, Blocked>>,
    /// Checksums of files of the user's own that may hold a program, until Palm closes.
    let_through: Mutex<HashSet<String>>,
    /// Held while files are being changed, so changes never overlap.
    busy: Mutex<()>,
    notice: Mutex<Option<String>>,
    /// The GitHub sign-in waiting for the user to enter its code.
    device: Mutex<Option<signin::Device>>,
    /// The error Palm itself stopped at last time, until it was offered for a report.
    pub(crate) crashed: Mutex<Option<String>>,
    /// LMB's engine the user said "later" to about taking the mods along. Asked again at the next start: until then
    /// the game does not load them.
    later: Mutex<Option<PathBuf>>,
}

pub(crate) type Res<T> = std::result::Result<T, String>;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn say(data: &Path, text: &str) {
    let path = data.join("palm.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = fs::rename(&path, data.join("palm.old.log"));
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {text}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }
}

/// Said when another Palm, such as the one an AI agent started, is changing mods.
pub const BUSY: &str = "Palm is busy changing mods. Try again in a moment.";

/// Held for the length of a change.
pub(crate) struct Claim<'a> {
    _one: MutexGuard<'a, ()>,
    _file: fs::File,
}

/// The file goes first: whoever waits for `_one` takes the file right after it.
impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let _ = self._file.unlock();
    }
}

impl App {
    /// One change at a time: in this process through `busy`, and between the window and an AI
    /// agent's `palm --mcp` through a lock on a file, which Windows releases even when Palm is killed.
    /// `wait` queues behind a change in this process; another process's change is refused at once.
    pub(crate) fn claim(&self, wait: bool) -> Result<Claim<'_>> {
        let one = match self.busy.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) if wait => lock(&self.busy),
            Err(std::sync::TryLockError::WouldBlock) => bail!(BUSY),
        };
        let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(self.data.join("busy.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Claim { _one: one, _file: file }),
            Err(fs::TryLockError::WouldBlock) => bail!(BUSY),
            Err(fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }

    /// Run a change under the claim, and log a failure.
    pub(crate) fn change<T>(&self, what: &str, f: impl FnOnce(&App) -> Result<T>) -> Result<T> {
        let _held = self.claim(true)?;
        let got = f(self).inspect_err(|e| say(&self.data, &format!("{what} failed: {e:#}")));
        self.settle_suspect();
        self.refresh_keys_in_game(None);
        got
    }

    /// Suspect's launcher leaves VISE alone in every engine where Palm looks after it, and only there.
    fn settle_suspect(&self) {
        let done = (|| -> Result<()> {
            let Some(r) = self.runner()?.filter(|r| r.name == runner::SUSPECT) else { return Ok(()) };
            let all = self.library.load()?;
            crate::suspect::settle(&runner::suspect_home(&r.dir), &|d| all.iter().any(|x| x.framework.as_deref() == Some("vise") && runner::same_path(&x.runner_dir, d)))
        })();
        if let Err(e) = done {
            say(&self.data, &format!("Suspect's launcher could not be told about VISE: {e:#}"));
        }
    }

    /// Keep the list of keys the game shows up to date, when it is switched on. `all`: when already read.
    fn refresh_keys_in_game(&self, all: Option<&[ModKeys]>) {
        let done = (|| -> Result<()> {
            let set = self.settings();
            let Some(r) = self.runner()?.filter(|r| set.keys_in_game && crate::keylist::able(r)) else { return Ok(()) };
            let read = if all.is_none() { keybindings_now(self)? } else { vec![] };
            crate::keylist::set_in_game(&r, true, all.unwrap_or(&read), &set)
        })();
        if let Err(e) = done {
            say(&self.data, &format!("The keys shown in the game could not be updated: {e:#}"));
        }
    }
}

/// Run file work off the interface thread, one change at a time, and log failures.
async fn work<T: Send + 'static>(app: AppHandle, what: &'static str, f: impl FnOnce(&App) -> Result<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(move || app.state::<App>().change(what, f).map_err(text))
        .await
        .map_err(|e| format!("{what} stopped unexpectedly: {e}"))?
}

pub(crate) fn text(e: anyhow::Error) -> String {
    fsx::explain(&e)
}

impl App {
    pub(crate) fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }
    fn installed(&self, uid: &str) -> Result<bool> {
        Ok(self.library.load()?.iter().any(|r| r.info.uid == uid))
    }
    /// Installed in the runner in use.
    fn has_here(&self, uid: &str) -> Result<bool> {
        let Ok(Some(r)) = self.runner() else { return Ok(false) };
        Ok(self.library.load()?.iter().any(|x| x.info.uid == uid && runner::same_path(&x.runner_dir, &r.dir)))
    }
    /// Put a checked fix on top of the mod that is there.
    pub(crate) fn add_to_mod(&self, token: &str) -> Result<Review> {
        lock(&self.staged).get_mut(token).context("This review has expired")?.add = Some(true);
        let r = self.review(token)?.0;
        ensure!(r.plan.add == Some(true), "There is no installed mod this could be added to.");
        Ok(r)
    }
    pub(crate) fn save_settings(&self, s: Settings) -> Result<()> {
        fsx::write_json(&self.data.join("settings.json"), &s)?;
        *lock(&self.settings) = s;
        Ok(())
    }
    /// Suspect puts each version in a folder of its own. Palm goes along by itself unless mods in the
    /// old version's folder would stay behind: those are offered first, see `relocate::offer`.
    fn follow(&self) -> Result<()> {
        let mut set = self.settings();
        let mut moved = self.follow_lmb(&mut set)?;
        // A runner chosen as a custom folder before Palm knew it, such as Tequila. The folder stays, so the records fit.
        for exe in set.runner_exe.iter_mut().chain(set.targets.iter_mut().map(|t| &mut t.exe)) {
            let Some(now) = runner::vodka_in(exe) else { continue };
            self.say(&format!("{} holds a runner Palm knows, so it uses {}", exe.display(), now.display()));
            *exe = now;
            moved = true;
        }
        let all = set.runner_exe.iter_mut().chain(set.targets.iter_mut().map(|t| &mut t.exe));
        for exe in all {
            let Some(now) = relocate::updated(exe) else { continue };
            let (old, new) = (exe.parent().unwrap_or(exe).to_path_buf(), now.parent().unwrap_or(&now).to_path_buf());
            let records = self.library.load()?;
            if relocate::left_behind(exe, &new, &records) > 0 {
                continue;
            }
            let mine: Vec<Record> = relocate::going(&records, &old, &new).iter().map(|r| relocate::rehomed(r, &old, &new)).collect();
            self.library.put(&mine)?;
            self.rehome_sets(&old, &new);
            self.say(&format!("Suspect now starts {}, so Palm follows it", now.display()));
            *exe = now;
            moved = true;
        }
        if moved {
            // An older engine chosen by hand ends up as the one that was there already.
            let mut seen: Vec<PathBuf> = set.runner_exe.iter().cloned().collect();
            set.targets.retain(|t| {
                let new = !seen.iter().any(|e| runner::same_path(e, &t.exe));
                seen.push(t.exe.clone());
                new
            });
            self.save_settings(set)?;
        }
        Ok(())
    }
    /// Suspect 3 gave its folder another name, with everything in it. Whatever Palm noted by the old one gets the new one.
    fn follow_name(&self) -> Result<()> {
        let set = self.settings();
        let all = set.runner_exe.iter().chain(set.targets.iter().map(|t| &t.exe));
        let Some((old, new)) = all.filter_map(|e| crate::suspect::renamed(e)).next() else { return Ok(()) };
        let files = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
        let sets = files(&self.data.join("backups")).into_iter().map(|d| d.join("set.json"));
        let saves = files(&self.data.join("saves")).into_iter().map(|d| d.join("copy.json"));
        let own = files(&self.data).into_iter().filter(|p| p.extension().is_some_and(|e| e == "json") && !p.ends_with("settings.json"));
        for file in sets.chain(saves).chain(own).filter(|p| p.is_file()) {
            let Ok(mut json) = fsx::read_json::<serde_json::Value>(&file) else { continue };
            if crate::suspect::repoint(&mut json, &old, &new) {
                fsx::write_json(&file, &json)?;
            }
        }
        // Last, so that a run that was cut off starts over.
        let mut json = serde_json::to_value(&set)?;
        crate::suspect::repoint(&mut json, &old, &new);
        self.save_settings(serde_json::from_value(json)?)?;
        self.say(&format!("Suspect's folder is now {}, so Palm follows it", new.display()));
        Ok(())
    }
    /// LMB's launcher starts the engine beside it once its setup made one, and the one in `bin` before that or when
    /// the new one was taken away. Each has its mods beside itself. Palm goes along at once, because mods beside
    /// the other engine do not load; `relocate::offer` then offers to take them along. True: `set` changed.
    fn follow_lmb(&self, set: &mut Settings) -> Result<bool> {
        let mut moved = false;
        let all = set.runner_exe.iter_mut().zip([&mut set.mods_dir]).chain(set.targets.iter_mut().map(|t| (&mut t.exe, &mut t.mods_dir)));
        for (exe, mods) in all {
            let now = runner::known_as(exe.clone());
            if runner::kind(exe) != Some(runner::LMB) || runner::same_path(&now, exe) || !runner::there(&now) {
                continue;
            }
            let (old, new) = (exe.parent().unwrap_or(exe), now.parent().unwrap_or(&now));
            *mods = mods.take().map(|m| relocate::shift(&m, old, new).unwrap_or(m));
            self.say(&format!("LMB now starts {}, so Palm follows it", now.display()));
            *exe = now;
            set.move_skipped = None;
            moved = true;
        }
        // Everything is there already, as when it was copied by hand: only the records go along.
        if let Some(exe) = set.runner_exe.clone().filter(|e| !set.move_skipped.as_ref().is_some_and(|s| runner::same_path(s, e))) {
            let records = self.library.load()?;
            if let Some((other, 0)) = relocate::lmb_waiting(&exe, &records) {
                let (old, new) = (other.parent().unwrap_or(&other), exe.parent().unwrap_or(&exe));
                let mine: Vec<Record> = relocate::going(&records, old, new).iter().map(|r| relocate::rehomed(r, old, new)).collect();
                if !mine.is_empty() {
                    self.library.put(&mine)?;
                    self.rehome_sets(old, new);
                }
                set.move_skipped = Some(exe);
                moved = true;
            }
        }
        Ok(moved)
    }
    pub(crate) fn runner(&self) -> Result<Option<Runner>> {
        let s = self.settings();
        let Some(exe) = s.runner_exe.map(runner::known_as) else { return Ok(None) };
        runner::inspect(&exe, s.mods_dir.as_deref(), launcher(&exe).as_ref()).map(Some)
    }
    /// The current runner or one of the others set up before.
    fn runner_at(&self, exe: &Path) -> Result<Runner> {
        let s = self.settings();
        let extra = if s.runner_exe.as_deref().is_some_and(|e| runner::same_path(e, exe)) {
            s.mods_dir
        } else {
            // A runner just replaced in the list (the old Vodka) can still be copied from.
            s.targets.iter().find(|t| runner::same_path(&t.exe, exe)).and_then(|t| t.mods_dir.clone())
        };
        runner::inspect(exe, extra.as_deref(), launcher(exe).as_ref())
    }
    /// Every runner set up, the current one first.
    pub(crate) fn targets(&self) -> Vec<TargetInfo> {
        let s = self.settings();
        let records = self.library.load().unwrap_or_default();
        s.runner_exe.iter().chain(s.targets.iter().map(|t| &t.exe)).enumerate().map(|(i, exe)| {
            let r = self.runner_at(exe);
            let test = is_test(&s, exe) && !r.as_ref().is_ok_and(|r| r.custom);
            let ok = r.as_ref().ok();
            let dir = ok.map_or_else(|| exe.parent().unwrap_or(exe), |r| r.dir.as_path());
            TargetInfo {
                exe: exe.clone(),
                name: ok.map_or_else(
                    || runner::kind(exe).map_or_else(|| exe.file_stem().unwrap_or_default().to_string_lossy().into_owned(), |k| format!("{k} (not found)")),
                    |r| if test { format!("{} test", r.name) } else { r.name.clone() },
                ),
                mods: records.iter().filter(|x| runner::same_path(&x.runner_dir, dir)).count(),
                current: i == 0,
                dir: ok.map(|r| r.dir.clone()),
                version: ok.and_then(|r| r.version.clone()),
                test,
                running: ok.is_some_and(|r| r.running),
                mods_dir: ok.map(|r| r.native_dir.clone()),
                saves: ok.and_then(|r| self.titles(r).into_iter().next()).map(|t| t.join("saves")).filter(|p| p.is_dir()),
                warnings: ok.map(|r| r.warnings.clone()).unwrap_or_default(),
                error: r.err().map(text),
            }
        }).collect()
    }
    /// The runner, ready to be changed.
    pub(crate) fn idle_runner(&self) -> Result<Runner> {
        let r = self.runner()?.context("Set up a runner first")?;
        ensure!(!r.running, "{} is running. Close the game first.", r.name);
        Ok(r)
    }
    /// The game folder, if it really holds the game.
    /// Falls back to the Vodka launcher's game folder when the saved one moved.
    fn game_dir(&self) -> Option<PathBuf> {
        let s = self.settings();
        s.game_dir.into_iter().chain(launcher(&s.runner_exe.unwrap_or_default()).and_then(|l| l.game)).find(|d| runner::validate_game(d).is_ok())
    }
    pub(crate) fn game_build(&self) -> Option<String> {
        runner::game_build(&self.game_dir()?)
    }
    /// A mod from the catalogue, the user's links or the installed list.
    pub(crate) fn say(&self, text: &str) {
        say(&self.data, text);
    }
    pub(crate) fn listed(&self) -> Vec<ModInfo> {
        lock(&self.catalogue).clone()
    }
    pub(crate) fn find(&self, uid: &str) -> Result<ModInfo> {
        // A mod whose updates come from another repository, such as a fork, is fetched from there.
        // ponytail: the first record with this uid wins; per-runner sources if one mod gets two.
        if let Some(r) = self.library.load().unwrap_or_default().into_iter().find(|r| r.info.uid == uid && r.update_from.is_some()) {
            return Ok(r.source());
        }
        if let Some(m) = lock(&self.catalogue).iter().find(|m| m.uid == uid) {
            let mut m = m.clone();
            // A listing names a loader after its repository; Palm calls it VISE or ViceHook everywhere.
            if let Some(base) = foundation::info(uid) {
                m.name = base.name;
            }
            return Ok(m);
        }
        if let Some(m) = self.settings().links.into_iter().find(|m| m.uid == uid) {
            return Ok(m);
        }
        let rec = self.library.load()?.into_iter().find(|r| r.info.uid == uid);
        rec.map(|r| r.info).or_else(|| foundation::info(uid)).context("This mod is no longer listed. Refresh Discover.")
    }
    fn with_env<T>(&self, f: impl FnOnce(&Env) -> Result<T>) -> Result<T> {
        let (runner, build, records) = (self.runner()?, self.game_build(), self.library.load()?);
        let found = runner.as_ref().map(runner::scan).unwrap_or_default();
        // The data folder is the one the game's title folder lies in.
        let roots = runner.as_ref().map(|r| self.titles(r).iter().filter_map(|t| t.parent().map(Path::to_path_buf)).collect()).unwrap_or_default();
        f(&Env::new(runner.as_ref(), build.as_deref(), &records, &found).with_data(roots))
    }
    /// Discover promises mods that install, so a release that cannot leaves the list.
    fn take_off_list(&self, uid: &str, version: Option<String>) -> Result<()> {
        let mut all = lock(&self.facts);
        let f = all.entry(uid.into()).or_default();
        (f.files, f.bad) = (Some(false), version);
        fsx::write_json(&self.data.join("facts.json"), &*all)
    }
    /// May this mod bring a program?
    pub(crate) fn allows(&self, uid: &str) -> bool {
        let set = self.settings();
        set.allow_programs || set.allowed_programs.iter().any(|a| a.uid == uid && !a.without)
    }
    /// The user lets this one mod through. A file of their own is known by its contents only: any other
    /// file may carry the same name. `without`: the mod may come, its program stays out, also of later versions.
    fn let_through(&self, uid: &str, path: Option<&Path>, without: bool) -> Result<()> {
        // What is unpacked already goes on from there.
        for st in lock(&self.staged).values_mut().filter(|st| if path.is_some() { st.own.as_deref() == path } else { st.info.uid == uid }) {
            st.programs = !without;
        }
        if let Some(p) = path {
            if !without {
                lock(&self.let_through).insert(fsx::sha256_file(p)?);
            }
            return Ok(());
        }
        let m = self.find(uid)?;
        ensure!(!policy::unlisted(&m), "Palm does not support this mod.");
        let mut set = self.settings();
        if !set.allowed_programs.iter().any(|a| a.uid == uid && a.without == without) {
            say(&self.data, &format!("The user {} the program in {uid}", if without { "leaves out" } else { "allows" }));
            set.allowed_programs.retain(|a| a.uid != uid);
            set.allowed_programs.push(Allowed { uid: uid.into(), name: m.name, without });
            self.save_settings(set)?;
        }
        Ok(())
    }
    /// Remember that this release holds a program, so its page says so from now on.
    fn note_program(&self, uid: &str, version: Option<&str>) {
        if let Some(m) = lock(&self.catalogue).iter_mut().find(|m| m.uid == uid) {
            m.program = true;
        }
        let mut all = lock(&self.facts);
        all.entry(uid.into()).or_default().program = Some(version.unwrap_or_default().into());
        if let Err(e) = fsx::write_json(&self.data.join("facts.json"), &*all) {
            say(&self.data, &format!("Could not note the program in {uid}: {e:#}"));
        }
    }
    fn launcher(&self, r: &Runner) -> Option<play::Launcher> {
        let s = self.settings();
        play::find(s.launcher_exe.as_deref(), r, launcher(&r.exe).as_ref(), &local(), self.game_dir().as_deref())
    }
    /// A mod's settings files: beside its own files, and in the runner's data folder under the mod's name.
    pub(crate) fn options_of(&self, rec: &Record) -> Vec<PathBuf> {
        // The data folder is the one the game's title folder lies in.
        let roots: Vec<PathBuf> = match self.runner() {
            Ok(Some(r)) if runner::same_path(&r.dir, &rec.runner_dir) => self.data_roots(&r),
            _ => vec![],
        };
        library::all_option_files(rec, &roots)
    }
    /// The data folders of the runner's titles, where some mods keep their settings.
    fn data_roots(&self, r: &Runner) -> Vec<PathBuf> {
        self.titles(r).iter().filter_map(|t| t.parent().map(Path::to_path_buf)).collect()
    }
    pub(crate) fn titles(&self, r: &Runner) -> Vec<PathBuf> {
        saves::folders(r, launcher(&r.exe).as_ref(), &local())
    }
    fn save_store(&self) -> PathBuf {
        self.data.join("saves")
    }
    fn copy_saves(&self, r: &Runner, why: &str, by_hand: bool) -> Result<Option<saves::Copy>> {
        let titles = self.titles(r);
        saves::keep(&self.save_store(), &titles, &self.settings_with(&titles, saves::settings(r, &titles)), why, by_hand)
    }
    /// `more`, and the settings of every runner that keeps its saves in one of these folders. In a
    /// fixed order, so that switching runners does not make the same files look like others.
    fn settings_with(&self, titles: &[PathBuf], mut more: Vec<PathBuf>) -> Vec<PathBuf> {
        for r in self.targets().iter().filter_map(|t| self.runner_at(&t.exe).ok()) {
            let own = self.titles(&r);
            if own.iter().any(|o| titles.iter().any(|t| runner::same_path(o, t))) {
                more.extend(saves::settings(&r, &own));
            }
        }
        more.retain(|p| p.is_file());
        more.sort();
        more.dedup();
        more
    }
    /// Copy the saves before mods change. A failure is logged and never stops the change.
    fn keep_saves(&self, r: &Runner, why: &str) {
        if self.settings().save_copies
            && let Err(e) = self.copy_saves(r, why, false)
        {
            say(&self.data, &format!("Copying the saves failed: {e:#}"));
        }
    }
    pub(crate) fn drop_stage(&self, token: &str) {
        if let Some(s) = lock(&self.staged).remove(token) {
            let _ = fs::remove_dir_all(s.dir);
        }
    }
    fn review(&self, token: &str) -> Result<(Review, Runner)> {
        let staged = lock(&self.staged);
        let s = staged.get(token).context("This review has expired. Open the mod again.")?;
        // VISE's and ViceHook's tools are for mod makers and stay out.
        let allow = s.programs && foundation::info(&s.info.uid).is_none();
        self.with_env(|env| {
            let r = env.runner.context("Set up a runner first")?.clone();
            let have = env.records.iter().find(|x| x.info.uid == s.info.uid && runner::same_path(&x.runner_dir, &r.dir));
            let in_game = have.is_some_and(Record::in_game);
            let dir = plan::program_dir(&s.info.uid);
            let own = allow.then_some(plan::Programs { dir: &dir, alone: s.info.beside && !in_game });
            let mut plan = plan::build(&s.dir, &r, s.variant.as_deref(), s.place, own)?;
            // The mod would be gone from the game until the user runs the program.
            ensure!(!(plan.alone && in_game), ONLY_PROGRAM);
            let game = self.game_dir();
            plan::game_archives(&mut plan, &s.dir, game.as_deref(), s.variant.as_deref(), s.replace_game)?;
            let left = s.left_out.as_deref().or(have.map(|x| x.left_out.as_slice())).unwrap_or_default();
            plan::leave_out(&mut plan, left, have.map_or(&[], |x| x.parts.as_slice()));
            library::keep_in_plugins(&mut plan, &r, env.records, &s.info.uid)?;
            library::share_hook(&mut plan, &s.dir, &r, env.records, &s.info.uid)?;
            let targets = library::targets(&r, &plan, game.as_deref())?;
            library::keep_own_settings(&mut plan, &targets, env.records);
            if let Some(known) = &s.info.reviewed {
                // Never a library: an old one beside new files would break the mod.
                for f in plan.files.iter_mut().filter(|f| f.root != plan::Root::Game && ![".dll", ".asi", ".exe"].iter().any(|x| f.rel.to_lowercase().ends_with(x))) {
                    f.keep_existing |= known.keeps(&f.rel);
                }
            }
            let whole = have.filter(|x| x.framework.is_none() && plan.framework.is_none() && !plan.alone && !plan.files.is_empty());
            plan.can_add = whole.is_some_and(|x| x.files.iter().any(|f| !targets.iter().any(|t| runner::same_path(t, &f.path))));
            plan.add = s.add.filter(|add| plan.can_add || !add);
            plan.fix.clone_from(&s.fix);
            let report = compat::full(
                &compat::Candidate { info: &s.info, version: s.version.as_deref(), plan: &plan, stage: &s.dir, targets: &targets, integrity: s.integrity, looked: Some(&s.looked) },
                env,
            );
            let installed = have.map(|x| x.version.clone().unwrap_or_else(|| "unknown version".into()));
            // Its installer is not needed, and a loader's tools are for mod makers: neither is worth a question.
            let settled = s.programs || plan.framework.is_some() || self.settings().allowed_programs.iter().any(|a| a.uid == s.info.uid);
            let base = |f: &str| f.rsplit('/').next().unwrap_or(f).to_owned();
            let ask = if settled { vec![] } else { s.looked.files.iter().filter(|f| plan.programs.contains(&base(&f.file))).cloned().collect() };
            let review = Review {
                ask,
                token: token.into(),
                info: s.info.clone(),
                version: s.version.clone(),
                asset: s.asset.clone(),
                targets: targets.iter().map(|t| t.display().to_string()).collect(),
                plan,
                report,
                installed,
            };
            Ok((review, r))
        })
    }
}

fn local() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default()
}

/// The settings of Vodka's launcher, or of Vodka Continued's or Tequila's when that is the runner.
fn launcher(exe: &Path) -> Option<runner::LauncherConfig> {
    runner::config_for(exe, Path::new(&std::env::var_os("APPDATA")?))
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub(crate) token: String,
    info: ModInfo,
    version: Option<String>,
    asset: String,
    plan: Plan,
    targets: Vec<String>,
    pub(crate) report: Report,
    /// Version already installed, when this is an update or reinstall.
    installed: Option<String>,
    /// The mod's own programs, left out so far. The user has not said yet whether they may come along.
    pub(crate) ask: Vec<Assessed>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Boot {
    settings: Settings,
    version: &'static str,
    /// The short git commit of this build; empty when it was built without git.
    commit: &'static str,
    /// The GitHub repository this copy was built from, or Palm's homepage.
    repo: &'static str,
    data_dir: PathBuf,
    runner: Option<Runner>,
    runner_error: Option<String>,
    launcher: Option<play::Launcher>,
    game_build: Option<String>,
    game_error: Option<String>,
    sources: Vec<SourceInfo>,
    notice: Option<String>,
    targets: Vec<TargetInfo>,
    /// Palm was updated since the release notes were last shown.
    show_notes: bool,
    show_vodka: bool,
    show_warnings: bool,
    /// The Windows account name, for the welcome on Home. Shown only inside the app.
    user_name: Option<String>,
    /// This palm.exe, for the command that connects an AI agent.
    exe: PathBuf,
    /// The runner is somewhere else now and its mods are still in the old folder.
    moved: Option<relocate::Offer>,
    /// The last move of the mods into a runner's new folder, while it can be undone.
    move_done: Option<MoveDone>,
    /// The Americas Launcher still looks for the runner's saves in a folder that is gone.
    shared: Option<relocate::Shared>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MoveDone {
    from_dir: PathBuf,
    to_dir: PathBuf,
    name: String,
    version: Option<String>,
    mods: usize,
    copied: usize,
    /// The old folder is still there, with what was copied from it.
    old_there: bool,
}

/// Where the runner went, when its mods are still tracked in the old folder.
fn move_offer(s: &App) -> Option<relocate::Offer> {
    let set = s.settings();
    let exe = set.runner_exe.as_deref()?;
    if lock(&s.later).as_ref().is_some_and(|l| runner::same_path(l, exe)) {
        return None;
    }
    let records = s.library.load().ok()?;
    if s.data.join(MOVED).is_file() || !relocate::maybe(Some(exe), &records) {
        return None;
    }
    // Only what the launchers say: no drive is searched for this.
    let found = detect::run(&local(), &std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default(), &[]);
    let known: Vec<PathBuf> = set.targets.iter().map(|t| t.exe.clone()).collect();
    relocate::offer(exe, &records, &found.runners, &known, set.move_skipped.as_deref())
}

fn shared_saves(runner: Option<&Runner>) -> Option<relocate::Shared> {
    let r = runner?;
    relocate::shared(&local().join("AmericasLauncher"), &r.dir, &r.name)
}

/// What the last move changed, kept until it is undone or dismissed.
const MOVED: &str = "moved.json";

fn move_done(s: &App) -> Option<MoveDone> {
    let file = s.data.join(MOVED);
    let d: relocate::Done = file.is_file().then(|| fsx::read_json(&file).ok()).flatten()?;
    Some(MoveDone { old_there: d.from_dir.is_dir(), from_dir: d.from_dir, to_dir: d.to_dir, name: d.name, version: d.version, mods: d.mods, copied: d.copied })
}

/// The Windows account name with a capital first letter, so "josiah" greets as "Josiah".
fn user_name() -> Option<String> {
    let n = std::env::var("USERNAME").ok()?;
    let mut c = n.trim().chars();
    let first = c.next()?;
    Some(first.to_uppercase().chain(c).collect())
}

/// Where Palm stands, for an agent: versions, the runner, and whether the game runs.
pub(crate) fn status_now(s: &App) -> serde_json::Value {
    let (runner, error) = match s.runner() {
        Ok(r) => (r, None),
        Err(e) => (None, Some(text(e))),
    };
    serde_json::json!({
        "palm": env!("CARGO_PKG_VERSION"),
        "runner": runner.as_ref().map(|r| serde_json::json!({
            "name": r.name, "version": r.version, "folder": r.dir, "modsFolder": r.native_dir,
            "vise": r.vise.as_ref().map(|v| v.version.clone().unwrap_or_else(|| "unknown version".into())),
            "warnings": r.warnings,
        })),
        "runnerError": error,
        "gameBuild": s.game_build(),
        "gameRunning": runner.as_ref().is_some_and(|r| r.running),
        "agentsMayChange": s.settings().agents_may_change,
        "signedInToGitHub": s.net.login().is_some(),
    })
}

fn boot_now(s: &App) -> Boot {
    if let Err(e) = s.follow_name() {
        say(&s.data, &format!("Palm could not follow Suspect's folder to its new name: {e:#}"));
    }
    // A move that can still be undone keeps both versions as they are.
    if !s.data.join(MOVED).is_file()
        && let Err(e) = s.follow()
    {
        say(&s.data, &format!("Palm could not follow Suspect's update: {e:#}"));
    }
    let settings = s.settings();
    let (runner, runner_error) = match s.runner() {
        Ok(r) => (r, None),
        Err(e) => (None, Some(text(e))),
    };
    Boot {
        version: env!("CARGO_PKG_VERSION"),
        commit: env!("PALM_COMMIT"),
        repo: env!("PALM_REPO"),
        data_dir: s.data.clone(),
        launcher: runner.as_ref().and_then(|r| s.launcher(r)),
        shared: shared_saves(runner.as_ref()),
        runner,
        runner_error,
        game_build: s.game_build(),
        game_error: s.game_dir().is_none().then(|| settings.game_dir.as_deref().and_then(|d| runner::validate_game(d).err()).map(text)).flatten(),
        sources: sources::all().iter().map(|x| x.info()).collect(),
        notice: lock(&s.notice).clone(),
        targets: s.targets(),
        show_notes: settings.onboarded && settings.seen_notes != env!("CARGO_PKG_VERSION"),
        show_vodka: !settings.seen_vodka,
        show_warnings: !settings.seen_warnings,
        user_name: user_name(),
        moved: move_offer(s),
        move_done: move_done(s),
        exe: std::env::current_exe().unwrap_or_default(),
        settings,
    }
}

#[tauri::command(async)]
fn boot(s: Tauri<App>) -> Boot {
    let mut set = s.settings();
    let n = set.targets.len();
    let all: Vec<PathBuf> = set.runner_exe.iter().cloned().chain(set.targets.iter().map(|o| o.exe.clone())).collect();
    set.targets.retain(|t| !gone_twin(&t.exe, all.iter()));
    if set.targets.len() != n {
        let _ = s.save_settings(set);
    }
    boot_now(&s)
}

/// A runner whose exe is gone while another of its kind works, like Shadder v10 after v11 was set up.
fn gone_twin<'a>(exe: &Path, all: impl Iterator<Item = &'a PathBuf>) -> bool {
    let kind = runner::kind(exe);
    !runner::there(exe) && kind.is_some() && all.filter(|o| runner::there(o)).any(|o| runner::kind(o) == kind)
}

#[tauri::command(async)]
fn dismiss_notice(s: Tauri<App>) {
    *lock(&s.notice) = None;
}

#[tauri::command(async)]
fn allow_program(s: Tauri<App>, uid: String, path: Option<PathBuf>, without: bool) -> Res<()> {
    s.let_through(&uid, path.as_deref(), without).map_err(text)
}

#[tauri::command(async)]
fn save_settings(s: Tauri<App>, settings: Settings) -> Res<Boot> {
    let mut new = settings;
    (|| -> Result<()> {
        let old = s.settings();
        let mut starts = None;
        if let Some(e) = new.runner_exe.take() {
            let (exe, launcher) = runner::picked(e, &local())?;
            (new.runner_exe, starts) = (Some(exe), launcher);
        }
        if old.auto_update != new.auto_update {
            s.say(if new.auto_update { "Automatic updates were turned on" } else { "Automatic updates were turned off" });
        }
        if let Some(e) = new.runner_exe.as_ref().filter(|e| old.runner_exe.as_ref() != Some(e)) {
            runner::inspect(e, None, None)?;
        }
        if let Some(d) = new.game_dir.as_ref().filter(|d| old.game_dir.as_ref() != Some(d)) {
            runner::validate_game(d)?;
        }
        if let Some(d) = new.mods_dir.as_ref().filter(|d| old.mods_dir.as_ref() != Some(d)) {
            ensure!(d.is_absolute() && d.is_dir(), "{} is not a folder Palm can open", d.display());
            ensure!(!d.join(runner::GAME_EXE).exists(), "That is the game's own folder. Choose a separate mod folder.");
        }
        if let Some(p) = new.launcher_exe.as_ref().filter(|p| old.launcher_exe.as_ref() != Some(p)) {
            play::validate(p)?;
        }
        ensure!(new.download_dir.is_absolute(), "Choose a full path for downloads");
        fs::create_dir_all(&new.download_dir).with_context(|| format!("Cannot use {}", new.download_dir.display()))?;
        // Added through `add_link`, which checks them.
        new.links = old.links.clone();
        // The window may still hold the settings from before it was read.
        new.seen_vodka |= old.seen_vodka;
        new.seen_warnings |= old.seen_warnings;
        s.put_off(&mut new, &old);
        // What happened before the yes is not sent.
        let agreed = new.crash_reports == Some(true) && old.crash_reports != Some(true);
        new.crash_from = if agreed { crate::net::unix() } else { old.crash_from };
        // Switching runner keeps the old one, with its own folders, and brings back the new one's.
        new.targets = old.targets.clone();
        if new.runner_exe.as_ref() != old.runner_exe.as_ref() {
            let back = new.runner_exe.as_ref().and_then(|e| new.targets.iter().position(|t| runner::same_path(&t.exe, e)));
            let back = back.map(|i| new.targets.remove(i)).unwrap_or_default();
            (new.mods_dir, new.launcher_exe) = (back.mods_dir, back.launcher_exe);
            if new.launcher_exe.is_none() && new.runner_exe.as_deref().and_then(runner::kind) == Some(runner::SUSPECT) {
                new.launcher_exe = suspect_launcher(&old);
            }
            if let Some(exe) = old.runner_exe.clone() {
                new.targets.retain(|t| !runner::same_path(&t.exe, &exe));
                new.targets.insert(0, Target { exe, mods_dir: old.mods_dir.clone(), launcher_exe: old.launcher_exe.clone() });
            }
        }
        if starts.is_some() {
            new.launcher_exe = starts;
        }
        s.save_settings(new)
    })()
    .map_err(text)?;
    Ok(boot_now(&s))
}

#[tauri::command]
async fn find_folders() -> Res<detect::Found> {
    tauri::async_runtime::spawn_blocking(|| {
        let dir = |k: &str| std::env::var_os(k).map(PathBuf::from).unwrap_or_default();
        detect::run(&dir("LOCALAPPDATA"), &dir("APPDATA"), &detect::drives())
    })
    .await
    .map_err(|e| e.to_string())
}

#[derive(Serialize, Clone)]
pub struct Listed {
    #[serde(flatten)]
    pub(crate) info: ModInfo,
    /// One word for each runner Palm knows, each from its own evidence.
    pub(crate) runners: Vec<Word>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceState {
    pub(crate) id: &'static str,
    count: usize,
    fetched_at: Option<u64>,
    stale: Option<String>,
    pub(crate) error: Option<String>,
}

#[derive(Serialize)]
pub struct Catalogue {
    pub(crate) mods: Vec<Listed>,
    pub(crate) sources: Vec<SourceState>,
}

/// Everything the active sources list, before the GTA VI check.
async fn gather(s: &App, fresh: bool) -> (Vec<ModInfo>, Vec<SourceState>) {
    let settings = s.settings();
    let mut mods: Vec<ModInfo> = settings.links.clone();
    let mut states = vec![];
    let used: Vec<_> = sources::all().into_iter().filter(|x| settings.uses(&x.info())).collect();
    // All at once, so one slow site does not hold up the others. Sorted in below in their fixed order.
    let began = std::time::Instant::now();
    let read = futures_util::future::join_all(used.iter().map(|src| async move { (src.info().id, src.list(&s.net, fresh).await, began.elapsed().as_secs_f32()) })).await;
    if began.elapsed().as_secs() >= 5 {
        let each: Vec<String> = read.iter().map(|(id, _, t)| format!("{id} {t:.1} s")).collect();
        say(&s.data, &format!("The mod lists took {:.1} s: {}", began.elapsed().as_secs_f32(), each.join(", ")));
    }
    for (id, list, _) in read {
        match list {
            Ok(l) => {
                for m in l.mods.into_iter().filter(|m| !policy::unlisted(m)) {
                    // The first source to list a repository wins; PortWatch carries test results.
                    match mods.iter_mut().find(|o| o.uid == m.uid || gta6mods::same(&m, o)) {
                        None => mods.push(m),
                        // Its page there may show the picture the repository lacks.
                        Some(o) if o.source != m.source && !m.page.is_empty() && sources::is_mod_site(&m.source) => {
                            o.spare = o.spare.take().or(m.image);
                            o.downloads = o.downloads.max(m.downloads);
                            o.reviewed = o.reviewed.take().or(m.reviewed);
                            o.also.push(m.page);
                        }
                        Some(_) => {}
                    }
                }
                states.push(SourceState { id, count: 0, fetched_at: Some(l.fetched_at), stale: l.stale, error: None });
            }
            Err(e) => {
                say(&s.data, &format!("Source {id}: {e:#}"));
                states.push(SourceState { id, count: 0, fetched_at: None, stale: None, error: Some(text(e)) });
            }
        }
    }
    (mods, states)
}

/// What Discover shows: only listings proven to be GTA VI mods with a file Palm can install.
#[tauri::command]
async fn catalogue(s: Tauri<'_, App>, fresh: bool) -> Res<Catalogue> {
    Ok(catalogue_now(&s, fresh).await)
}

pub(crate) async fn catalogue_now(s: &App, fresh: bool) -> Catalogue {
    let (mut mods, mut states) = gather(s, fresh).await;
    let set = s.settings();
    let allow = |uid: &str| set.allow_programs || set.allowed_programs.iter().any(|a| a.uid == uid && !a.without);
    {
        let facts = lock(&s.facts);
        mods.retain(|m| facts::verified(m, facts.get(&m.uid)) || allow(&m.uid) && facts::only_a_program(m, facts.get(&m.uid)));
        for m in &mut mods {
            let known = facts.get(&m.uid).and_then(|f| f.program.as_deref());
            // A newer release may come without it.
            m.program = known.is_some_and(|v| m.version.as_ref().is_none_or(|n| v.is_empty() || !is_newer(n, v)));
            if let Some(f) = facts.get(&m.uid).filter(|f| f.at > 1) {
                m.image.clone_from(&f.image);
                m.said.clone_from(&f.said);
                m.downloads = m.downloads.max(f.downloads.unwrap_or(0));
            }
        }
    }
    // Compared with what is really shown, so a mod is never hidden by a listing that is not.
    let mine = s.library.load().unwrap_or_default().into_iter().map(|r| r.info.uid).collect();
    gta6modsfr::drop_known(&mut mods, &mine);
    for m in mods.iter_mut().filter(|m| m.image.is_none()) {
        m.image = m.spare.take();
    }
    mods.iter_mut().for_each(sources::genre);
    {
        let facts = lock(&s.facts);
        for m in mods.iter_mut().filter(|m| allow(&m.uid) && facts::only_a_program(m, facts.get(&m.uid))) {
            m.beside = true;
        }
    }
    for st in &mut states {
        st.count = mods.iter().filter(|m| m.source == st.id).count();
    }
    lock(&s.catalogue).clone_from(&mods);
    // For the next start. Not when a source is missing: the longer list from before says more.
    if states.iter().all(|x| x.error.is_none())
        && let Err(e) = s.net.keep(KEPT, &mods)
    {
        say(&s.data, &format!("Could not keep the mod list: {e:#}"));
    }
    listing(mods, states)
}

fn listing(mods: Vec<ModInfo>, sources: Vec<SourceState>) -> Catalogue {
    Catalogue { mods: mods.into_iter().map(|info| Listed { runners: compat::words(&info), info }).collect(), sources }
}

const KEPT: &str = "catalogue";

/// The mod list as it was last time, for the start: shown until the sources have answered. Asks nobody.
#[tauri::command(async)]
fn catalogue_kept(s: Tauri<App>) -> Option<Catalogue> {
    kept_now(&s)
}

fn kept_now(s: &App) -> Option<Catalogue> {
    let mut mods: Vec<ModInfo> = s.net.recall(KEPT);
    let settings = s.settings();
    let used: Vec<_> = sources::all().iter().map(|x| x.info()).filter(|x| settings.uses(x)).map(|x| x.id).collect();
    // A source switched off since then may still be in the file, when another one did not answer.
    mods.retain(|m| !policy::unlisted(m) && (used.iter().any(|id| *id == m.source) || settings.links.iter().any(|l| l.uid == m.uid)));
    let mut now = lock(&s.catalogue);
    if mods.is_empty() || !now.is_empty() {
        return None;
    }
    now.clone_from(&mods);
    Some(listing(mods, vec![]))
}

/// Check listings that are new or changed. Returns whether the catalogue may look different.
#[tauri::command]
async fn verify_listings(s: Tauri<'_, App>) -> Res<bool> {
    // Two runs at once would ask every question twice.
    let Ok(_one) = s.learning.try_lock() else { return Ok(false) };
    let (mods, _) = gather(&s, false).await;
    let known = lock(&s.facts).clone();
    let new = facts::learn(&s.net, &mods, &known).await;
    if new.is_empty() {
        return Ok(false);
    }
    let changed = new.iter().any(|(uid, f)| known.get(uid).is_none_or(|o| (o.vi, &o.image, o.files, o.setup, &o.said, o.downloads) != (f.vi, &f.image, f.files, f.setup, &f.said, f.downloads)));
    let mut all = lock(&s.facts);
    all.extend(new);
    fsx::write_json(&s.data.join("facts.json"), &*all).map_err(text)?;
    Ok(changed)
}

#[tauri::command]
async fn releases(s: Tauri<'_, App>, uid: String, fresh: bool) -> Res<Vec<forge::Release>> {
    let mut all = releases_now(&s, &uid, fresh).await.map_err(text)?;
    if s.allows(&uid) {
        forge::allow_programs(&mut all);
    }
    if s.has_here(&uid).map_err(text)? {
        forge::allow_updates(&mut all);
    }
    Ok(all)
}

pub(crate) async fn releases_now(s: &App, uid: &str, fresh: bool) -> Result<Vec<forge::Release>> {
    releases_of(s, s.find(uid)?, fresh).await
}

/// Also for a mod that is on no list here.
pub(crate) async fn releases_of(s: &App, m: ModInfo, fresh: bool) -> Result<Vec<forge::Release>> {
    if m.repo.is_empty() && m.source == aviary::ID {
        return aviary::versions(&s.net, &m, fresh).await;
    }
    if m.repo.is_empty() && let Ok((_, all)) = at_home(s, &m).await {
        return Ok(all);
    }
    if m.repo.is_empty() && m.source == gta6mods::ID {
        return gta6mods::versions(&s.net, &m, fresh).await;
    }
    if m.source == gta6modsfr::ID {
        return gta6modsfr::versions(&s.net, &m, fresh).await;
    }
    if m.repo.is_empty() && sources::by_hand(&m.source) {
        // These sites name a version in the listing at most.
        return Ok(m.version.map(|tag| forge::Release { tag, at: m.updated, ..Default::default() }).into_iter().collect());
    }
    builds(s, &m, fresh).await
}

/// A mod's releases, with the file for the current runner recommended.
async fn builds(s: &App, m: &ModInfo, fresh: bool) -> Result<Vec<forge::Release>> {
    let mut all = forge::releases(&s.net, m, fresh).await?;
    if let Some(kind) = s.settings().runner_exe.as_deref().and_then(runner::kind).filter(|k| [runner::LMB, runner::SUSPECT].contains(k)) {
        forge::prefer(&mut all, kind);
    }
    Ok(all)
}

/// The same mod in its author's own repository, for a mod from a site whose files are closed to
/// programs. Otherwise the reason, for the log.
async fn at_home(s: &App, m: &ModInfo) -> Result<(ModInfo, Vec<forge::Release>)> {
    let repo = sources::home(&s.net, m).await?.context("its page names no repository of its own")?;
    let home = ModInfo { forge: "github".into(), repo_url: format!("https://github.com/{repo}"), repo, ..m.clone() };
    let all = builds(s, &home, false).await.with_context(|| home.repo.clone())?;
    let (newest, _) = forge::best(&all).with_context(|| format!("{} has no file Palm can install", home.repo))?;
    if let Some(v) = &m.version {
        ensure!(!is_newer(v, &newest.tag), "{} has only {}, the site has {v}", home.repo, newest.tag);
    }
    Ok((home, all))
}

#[tauri::command]
async fn readme(s: Tauri<'_, App>, uid: String) -> Res<String> {
    readme_now(&s, &uid).await.map_err(text)
}

/// Every picture of the mod, for its page.
#[tauri::command]
async fn pictures(s: Tauri<'_, App>, uid: String) -> Res<Vec<String>> {
    let m = s.find(&uid).map_err(text)?;
    Ok(sources::gallery::pictures(&s.net, &m).await)
}

pub(crate) async fn readme_now(s: &App, uid: &str) -> Result<String> {
    readme_of(s, s.find(uid)?).await
}

pub(crate) async fn readme_of(s: &App, m: ModInfo) -> Result<String> {
    if let Some(page) = sources::page(&s.net, &m, false).await {
        return page.map(|p| p.about);
    }
    forge::readme(&s.net, &m).await
}

#[tauri::command(async)]
fn precheck(s: Tauri<App>, uid: String) -> Res<Report> {
    s.precheck(&uid).map_err(text)
}

impl App {
    /// The checks Palm shows on a mod's page, before anything is downloaded.
    pub(crate) fn precheck(&self, uid: &str) -> Result<Report> {
        let m = self.find(uid)?;
        self.with_env(|env| Ok(compat::before_download(&m, env)))
    }
}

#[tauri::command]
async fn add_link(s: Tauri<'_, App>, link: String) -> Res<Listed> {
    let m = forge::from_link(&s.net, &link).await.map_err(text)?;
    if policy::unlisted(&m) {
        return Err("Palm does not support this repository.".into());
    }
    let mut set = s.settings();
    let known = lock(&s.catalogue).iter().any(|o| o.uid == m.uid);
    if !known {
        set.links.push(m.clone());
        s.save_settings(set).map_err(text)?;
        lock(&s.catalogue).push(m.clone());
    }
    let info = s.find(&m.uid).map_err(text)?;
    Ok(Listed { runners: compat::words(&info), info })
}

#[tauri::command(async)]
fn remove_link(s: Tauri<App>, uid: String) -> Res<()> {
    let mut set = s.settings();
    set.links.retain(|m| m.uid != uid);
    lock(&s.catalogue).retain(|m| m.uid != uid || m.source != "link");
    s.save_settings(set).map_err(text)
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    /// The queued download, or nothing when it has to be done by hand.
    pub(crate) id: Option<String>,
    pub(crate) manual: Option<String>,
    /// The file is on a site that lets only people download: `site_open` shows its page.
    pub(crate) site: bool,
    /// The release holds several versions of the mod: ask which, then call again with this tag and that file.
    pub(crate) choices: Vec<forge::Asset>,
    pub(crate) tag: Option<String>,
}

/// Queue a mod's download: the named file, or the best one for Vodka when none is named.
/// The address is always looked up here; the interface never supplies one.
#[tauri::command]
async fn download(s: Tauri<'_, App>, uid: String, tag: Option<String>, asset: Option<String>) -> Res<Started> {
    download_now(&s, uid, tag, asset).await
}

/// A tag without a file name picks the best file of that release.
pub(crate) async fn download_now(s: &App, uid: String, mut tag: Option<String>, asset: Option<String>) -> Res<Started> {
    let mut m = s.find(&uid).map_err(text)?;
    if policy::unlisted(&m) {
        return Err(policy::refused(&m).unwrap_or("Palm does not support this mod.").into());
    }
    let allow = s.allows(&uid);
    if m.beside && !allow && !s.installed(&uid).map_err(text)? {
        return Err(policy::PROGRAM.into());
    }
    if let Some(page) = sources::page(&s.net, &m, false).await {
        // The list may have neither the version nor the description; both are needed from here on.
        let page = match page {
            Ok(p) => p,
            // The site turns programs away. The user can still open the page and download there.
            Err(e) if sources::by_hand(&m.source) && e.to_string().contains("answered with error 403") => {
                if let Some(why) = policy::refused(&m) {
                    return Err(why.into());
                }
                s.say(&format!("Download {uid} ({}): left to the user, its page could not be read: {e:#}", m.source));
                return Ok(Started { id: None, manual: Some("The site lets people download, but not programs.".into()), site: true, ..Default::default() });
            }
            Err(e) => return Err(text(e)),
        };
        if let Some(why) = policy::refused(&ModInfo { summary: page.about, ..m.clone() }) {
            return Err(why.into());
        }
        if let Some(listed) = lock(&s.catalogue).iter_mut().find(|o| o.uid == uid) {
            listed.version.clone_from(&page.version);
        }
        m.version = page.version;
    }
    let mut all = if m.repo.is_empty() && m.source == aviary::ID {
        aviary::versions(&s.net, &m, false).await.map_err(text)?
    } else if m.repo.is_empty() {
        match at_home(s, &m).await {
            Ok((home, all)) => {
                s.say(&format!("Download {uid} ({}): from its own repository {}", m.source, home.repo));
                if policy::unlisted(&home) {
                    return Err(policy::refused(&home).unwrap_or("Palm does not support this mod.").into());
                }
                // The site's name for a version is not always the repository's.
                tag = tag.and_then(|t| all.iter().find(|r| r.tag == t || !is_newer(&r.tag, &t) && !is_newer(&t, &r.tag))).map(|r| r.tag.clone());
                m = home;
                all
            }
            Err(why) => {
                s.say(&format!("Download {uid} ({}): left to the user, {why:#}", m.source));
                return Ok(Started { id: None, manual: Some("The site lets people download, but not programs.".into()), site: true, ..Default::default() });
            }
        }
    } else {
        builds(s, &m, false).await.map_err(text)?
    };
    if allow {
        forge::allow_programs(&mut all);
    }
    let old = match s.runner() {
        Ok(Some(r)) => s.library.load().map_err(text)?.into_iter().find(|x| x.info.uid == uid && runner::same_path(&x.runner_dir, &r.dir)),
        _ => None,
    };
    if tag.is_none() {
        tag = old.as_ref().and_then(|x| x.version.as_deref()).and_then(|v| from_test_version(&all, v));
    }
    let (tag, a) = match (tag, asset) {
        (Some(tag), Some(asset)) => {
            if old.is_some() {
                forge::allow_updates(&mut all);
            }
            let rel = all.into_iter().find(|r| r.tag == tag).ok_or("That release is gone. Refresh and try again.")?;
            (tag, rel.assets.into_iter().find(|a| a.name == asset).ok_or("That file is gone. Refresh and try again.")?)
        }
        (tag, _) => match forge::best(&all.iter().filter(|r| tag.as_ref().is_none_or(|t| &r.tag == t)).cloned().collect::<Vec<_>>()) {
            Some((r, a)) => {
                let have = old.as_ref().map(|x| (x.version.as_deref().unwrap_or_default(), x.asset.as_str()));
                // Palm knows which file of VISE and ViceHook to take.
                let list = if foundation::info(&uid).is_some() { vec![a] } else { forge::choices(&all, r, a, have) };
                if let [one] = list[..] {
                    (r.tag.clone(), one.clone())
                } else {
                    return Ok(Started { choices: list.into_iter().cloned().collect(), tag: Some(r.tag.clone()), ..Default::default() });
                }
            }
            None if tag.is_some() && !all.iter().any(|r| Some(&r.tag) == tag.as_ref()) => return Err("That release is gone. Refresh and try again.".into()),
            None => {
                let why = match all.iter().filter(|r| tag.as_ref().is_none_or(|t| &r.tag == t)).flat_map(|r| &r.assets).next() {
                    Some(a) if a.unusable.as_deref() == Some(forge::UPDATE_ONLY) => "This version is only an update for an older one, not the whole mod. Its page says how to add it.",
                    Some(_) => "Its author only shares it in a form Palm cannot install by itself, such as a setup program.",
                    None => "Its author has not attached a file to download.",
                };
                return Ok(Started { id: None, manual: Some(why.into()), ..Default::default() });
            }
        },
    };
    if let Some(why) = a.unusable {
        return Err(why);
    }
    if policy::refused_files([a.name.as_str()].into_iter()).is_some() {
        return Err("Palm does not support this mod.".into());
    }
    // Said before a large download instead of after it.
    if a.size > 100 << 20
        && let Some(files) = crate::peek::files(&s.net, &a.url).await
        && policy::needs_own_installer(&files.into_iter().map(|(f, _)| f).collect::<Vec<_>>())
    {
        return Err(policy::OWN_INSTALLER.into());
    }
    let id = s.downloads.add(&s.settings().download_dir, m, Some(tag), a.name, a.url, a.size, a.sha256).map_err(text)?;
    Ok(Started { id: Some(id), ..Default::default() })
}

/// Show a mod's own page in a window and take the file the user downloads there.
#[tauri::command]
async fn site_open(app: AppHandle, uid: String) -> Res<()> {
    let s = app.state::<App>();
    let m = s.find(&uid).map_err(text)?;
    if policy::unlisted(&m) || !sources::by_hand(&m.source) {
        return Err("Palm does not support this mod.".into());
    }
    handoff::open(&app, &m, s.settings().download_dir).map_err(text)
}

#[tauri::command]
async fn site_close(app: AppHandle) {
    handoff::close(&app);
}

/// The mod Palm was started for by a link, told once.
#[tauri::command]
fn wanted() -> Option<String> {
    static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    crate::link::wanted(std::env::args()).filter(|_| !TOLD.swap(true, std::sync::atomic::Ordering::SeqCst))
}

/// Show a line of Palm's own in the window on a mod's page.
#[tauri::command(async)]
fn site_say(app: AppHandle, text: String) {
    handoff::tell(&app, text);
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToPick {
    #[serde(flatten)]
    pick: sources::boards::Pick,
    /// The mod is there, so a fix for it may be what the user came for.
    have: bool,
}

/// Which file on a mod's page to download, where Palm can tell.
#[tauri::command]
async fn site_pick(s: Tauri<'_, App>, uid: String) -> Res<Option<ToPick>> {
    let m = s.find(&uid).map_err(text)?;
    let have = s.has_here(&uid).map_err(text)?;
    Ok(sources::boards::to_pick(&s.net, &m).await.map_err(text)?.map(|pick| ToPick { pick, have }))
}
#[tauri::command(async)]
fn list_downloads(s: Tauri<App>) -> Vec<Item> {
    s.downloads.list()
}

// Async so that starting a transfer has the runtime it needs.
#[tauri::command]
async fn download_action(s: Tauri<'_, App>, id: String, action: String) -> Res<()> {
    match action.as_str() {
        "start" => s.downloads.start(&id),
        "pause" => s.downloads.pause(&id),
        "cancel" => s.downloads.cancel(&id),
        "clear" => s.downloads.clear_done(false),
        "clear-files" => s.downloads.clear_done(true),
        _ => return Err("Unknown action".into()),
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum From {
    Download(String),
    File(PathBuf),
    /// A file the user got from a listed mod's own page.
    Page { uid: String, path: PathBuf },
}

/// A download Windows Security blocked, so the user can look into it before deciding.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Blocked {
    file: String,
    /// The files inside the download that were flagged.
    inner: Vec<String>,
    threat: Option<String>,
    version: Option<String>,
    from: String,
    /// The download's own checksum, to look it up elsewhere.
    sha256: Option<String>,
    /// The checksum is the one its source publishes.
    published: bool,
    /// Where a file of the user's own is. Palm's own download is fetched again.
    #[serde(skip)]
    own: Option<PathBuf>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Stopped {
    #[serde(flatten)]
    b: Blocked,
    grade: assess::Grade,
}

/// Said when a download would take a mod's files out of the game and leave only a program.
const ONLY_PROGRAM: &str = "This download is only a program, and the version you have puts files into the game. Palm left your version as it is. Choose another file of this mod, or uninstall it first.";

/// Said when a file belongs over an older version of the mod.
const ONLY_UPDATE: &str = "This file is only an update for an older version, not the whole mod. Install the whole mod first, then install this file again: Palm offers to add it to the mod.";

/// Said when a retry brings another file than the one the user looked into.
const SWAPPED: &str = "This is not the file Windows Security blocked before: its content changed. Palm stopped. Install it again to have the new file checked.";

#[tauri::command(async)]
fn blocked(s: Tauri<App>, uid: String) -> Option<Stopped> {
    let graded = |b: Blocked| Stopped { grade: assess::grade(b.threat.as_deref()), b };
    if let Some(b) = s.blocked_now(&uid) {
        return Some(graded(b));
    }
    // Windows removed it while it was still being written.
    let i = s.downloads.list().into_iter().find(|i| i.info.uid == uid && i.state == downloads::State::Failed && i.error.as_ref().is_some_and(|e| e.starts_with("Windows Security")))?;
    let (threat, inner) = defender::logged_soon(&i.path).unzip();
    let b = Blocked { file: i.file, inner: inner.unwrap_or_default(), threat, version: i.version, from: origin(&i.info), published: false, sha256: i.sha256, own: None };
    lock(&s.blocked).insert(uid, b.clone());
    Some(graded(b))
}

/// Before the user is alarmed: newer definitions may no longer call the file a threat. True when there are some.
#[tauri::command(async)]
fn defender_update(s: Tauri<App>) -> bool {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = lock(&LAST);
    if last.is_some_and(|t| t.elapsed().as_secs() < 600) {
        return false;
    }
    let newer = defender::update();
    *last = Some(std::time::Instant::now());
    say(&s.data, &format!("Asked Windows Security for new definitions: {}", if newer { "newer ones came" } else { "nothing newer" }));
    newer
}

/// The user read the warning and lets the blocked file through: it becomes an exclusion in Windows
/// Security. Only the window calls this, never an agent.
#[tauri::command(async)]
fn allow_blocked(s: Tauri<App>, uid: String) -> Res<()> {
    let b = s.may_let_past(&uid).map_err(text)?;
    (|| {
        let real = archive::real_name(&b.file);
        let file = b.own.clone().unwrap_or_else(|| {
            // What is left of the blocked download would keep its name from the next one.
            for i in s.downloads.list().iter().filter(|i| i.info.uid == uid && i.state == downloads::State::Failed) {
                s.downloads.cancel(&i.id);
            }
            downloads::free_name(&s.settings().download_dir, &real, &s.downloads.list())
        });
        let runner = s.runner()?;
        // The user may keep mods in a folder outside the runner.
        let mods: Vec<&Path> = runner.iter().flat_map(|r| [Some(r.dir.as_path()), Some(r.native_dir.as_path()).filter(|n| !n.starts_with(&r.dir))]).flatten().collect();
        let names = if b.inner.is_empty() { std::slice::from_ref(&real) } else { &b.inner };
        let mut places = names.iter().map(|n| defender::places(&file, n, &s.data, &mods)).collect::<Result<Vec<_>>>()?.concat();
        places.sort();
        places.dedup();
        defender::exclude(&places)?;
        let mut all = s.let_past();
        // The checksum too: another file under the same name is scanned again, out of the exclusion's reach.
        // shortcut: a file Windows took while it was written has none, so that one is asked about twice.
        all.extend(names.iter().cloned().chain([real.clone()]).chain(b.sha256.clone()));
        fsx::write_json(&s.data.join(LET_PAST), &all)?;
        say(&s.data, &format!("The user let {} [{}] through Windows Security ({})", b.file, b.inner.join(", "), b.threat.as_deref().unwrap_or("unnamed threat")));
        Ok(())
    })()
    .map_err(text)
}

/// Names and checksums of downloads, and names of flagged files inside them, the user let through Windows Security. Reading its exclusions takes administrator rights.
const LET_PAST: &str = "let-past.json";

fn origin(m: &ModInfo) -> String {
    if m.repo_url.is_empty() { m.page.clone() } else { m.repo_url.clone() }
}

/// Unpack into a private staging folder and report on what is inside. Changes nothing else.
#[tauri::command]
async fn prepare(app: AppHandle, from: From) -> Res<Review> {
    work(app, "Reading the mod", move |s| s.prepare_now(from)).await
}

impl App {
    fn let_past(&self) -> std::collections::BTreeSet<String> {
        fsx::read_json(&self.data.join(LET_PAST)).unwrap_or_default()
    }

    /// The window knows a file of the user's own by its path, as it has no listed mod.
    fn blocked_now(&self, key: &str) -> Option<Blocked> {
        let all = lock(&self.blocked);
        all.get(key).or_else(|| all.values().find(|b| b.own.as_deref() == Some(Path::new(key)))).cloned()
    }

    /// The blocked file, unless Windows knows it as malware: that one gets no exception from Palm.
    fn may_let_past(&self, uid: &str) -> Result<Blocked> {
        let b = self.blocked_now(uid).context("Palm no longer knows which file was blocked. Install the mod again.")?;
        ensure!(assess::grade(b.threat.as_deref()) != assess::Grade::Confirmed, "Windows Security names this file as known malware, so Palm does not make an exception for it.");
        Ok(b)
    }

    /// Unpack and check a mod. Run under `change`. A failure, and a check that found something
    /// worth asking about, are kept for "Ask an AI" and for a connected agent.
    pub(crate) fn prepare_now(&self, from: From) -> Result<Review> {
        let s = self;
        let (path, mut info, version, integrity, download) = match from {
            From::Download(id) => {
                let i = s.downloads.get(&id)?;
                ensure!(i.state == downloads::State::Done, "This download has not finished");
                let integrity = match &i.sha256 {
                    Some(want) => {
                        // A file that is gone is explained below.
                        ensure!(!i.path.exists() || fsx::sha256_file(&i.path)?.eq_ignore_ascii_case(want), "The file changed after it was downloaded. Download it again.");
                        Integrity::Verified
                    }
                    None => Integrity::NoChecksum,
                };
                (i.path, i.info, i.version, integrity, Some(id))
            }
            From::Page { uid, path } => {
                let info = s.find(&uid)?;
                ensure!(!policy::unlisted(&info), "Palm does not support this mod.");
                let version = info.version.clone();
                (path, info, version, Integrity::Local, None)
            }
            From::File(path) => {
                let name: &str = &archive::real_name(path.file_name().and_then(|n| n.to_str()).context("Unreadable file name")?);
                let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
                let version = plan::first_version(stem);
                // The same mod in a newer file should count as an update, so leave the version out.
                let cut = version.as_ref().and_then(|v| stem.find(v.as_str())).unwrap_or(stem.len());
                let title = stem[..cut].trim_end_matches(['v', 'V']).trim_end_matches(['-', '_', ' ', '.']);
                let title = if title.is_empty() { stem } else { title };
                let info = ModInfo {
                    uid: format!("file:{}", title.to_lowercase()),
                    source: "file".into(),
                    name: title.replace(['_', '-'], " "),
                    category: "unsorted".into(),
                    ..Default::default()
                };
                (path, info, version, Integrity::Local, None)
            }
        };
        let (what, was, info_name) = (info.clone(), version.clone(), info.name.clone());
        let own = download.is_none().then(|| path.clone());
        let got = (|| {
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if !path.exists() {
            if let Some((threat, inner)) = defender::logged(&path) {
                if let Some(id) = &download {
                    s.downloads.cancel(id); // nothing is left of it to install
                }
                lock(&s.blocked).insert(info.uid.clone(), Blocked { file, inner, threat: Some(threat), version: version.clone(), from: origin(&info), sha256: None, published: false, own: own.clone() });
                bail!(fsx::REMOVED);
            }
            ensure!(download.is_none(), downloads::MOVED);
            bail!("{file} is no longer in its folder. It was moved or deleted, or Windows Security removed it: Protection history in Windows Security shows that. Download it again, or choose the file again.");
        }
        // The rest of the mod would be removed. A file of no listed mod only adds its own.
        let named = info.source != "file" && forge::update_only(&file);
        ensure!(!named || s.has_here(&info.uid)?, ONLY_UPDATE);
        let fix = sources::boards::whole(&s.net, &info, path.metadata()?.len()).or(named.then(String::new));
        // Read before the scan: afterwards the file may be gone.
        let sha256 = fsx::sha256_file(&path)?;
        let before = lock(&s.blocked).get(&info.uid).cloned();
        if let Some(b) = before.filter(|b| b.version == version && b.sha256.as_ref().is_some_and(|x| !x.eq_ignore_ascii_case(&sha256))) {
            lock(&s.blocked).remove(&info.uid);
            say(&s.data, &format!("{}: {} is another file than the blocked {}", info.name, file, b.file));
            bail!(SWAPPED);
        }
        let real = archive::real_name(&file);
        let past = s.let_past();
        let let_in = past.contains(&sha256);
        let definitions = defender::definitions();
        let mut seen = assess::Seen::load(&s.data);
        let (answer, logged) = if !let_in && past.contains(&real) {
            defender::scan_apart(&path, &s.data)?
        } else if !let_in && seen.is_clean(&sha256, definitions.as_deref()) {
            (defender::Answer::Nothing, None)
        } else {
            let answer = defender::scan(&path);
            let logged = matches!(answer, defender::Answer::Threat(_)).then(|| defender::logged_soon(&path)).flatten();
            (answer, logged)
        };
        if let defender::Answer::Threat(threat) = answer {
            let named = logged.as_ref().map(|(name, _)| name.clone()).or_else(|| threat.contains(':').then(|| threat.clone()));
            let logged_name = named.clone();
            lock(&s.blocked).insert(info.uid.clone(), Blocked {
                file, inner: logged.map(|(_, inner)| inner).unwrap_or_default(), threat: named, version: version.clone(), from: origin(&info),
                sha256: Some(sha256), published: matches!(integrity, Integrity::Verified), own,
            });
            let threat = logged_name.unwrap_or(threat);
            say(&s.data, &format!("{} flagged by Windows Security: {threat} ({:?})", info.name, assess::grade(Some(&threat))));
            if let Some(id) = &download {
                let _ = fs::remove_file(&path);
                s.downloads.cancel(id);
            }
            bail!(
                "Windows Security flagged this download as {threat}, so Palm did not install it. Open Protection history to see what it found. \
                 Only if you trust the mod's author, choose Actions, Allow on device there, then install it again. Allowed files run inside your game with full access to your PC."
            );
        }
        lock(&s.blocked).remove(&info.uid);
        let scanned = match answer {
            _ if let_in => security::Scanned::Let,
            defender::Answer::Nothing => security::Scanned::Nothing,
            _ => security::Scanned::Silent,
        };
        if let (security::Scanned::Nothing, Some(d)) = (scanned, definitions) {
            seen.note_clean(&sha256, d);
        }
        let allow = s.allows(&info.uid) || info.source == "file" && lock(&s.let_through).contains(&sha256);
        let refuse = |uid: &str, what: &str| {
            say(&s.data, &format!("{} blocked, it holds a program: {what}", info_name));
            if let Some(id) = &download {
                let _ = fs::remove_file(&path);
                s.downloads.cancel(id);
                s.note_program(uid, version.as_deref());
            }
            anyhow::anyhow!(policy::PROGRAM)
        };
        if policy::is_program(&file) && download.is_some() {
            assess::mark(&path); // it may stay in the download folder, for the user to start
        }
        if policy::is_program(&file) && !allow {
            return Err(refuse(&info.uid, &file));
        }
        let token = format!("{}", chrono::Utc::now().timestamp_micros());
        let dir = s.data.join("staging").join(&token);
        let opened = archive::extract(&path, &dir).and_then(|_| {
            if info.source == "file" {
                name_from_contents(&dir, &mut info)?;
            }
            assess::files(&dir, &mut seen).map_err(|e| e.context(fsx::TOUCHED))
        });
        let touched = opened.as_ref().is_err_and(|e| fsx::explain(e) == fsx::TOUCHED);
        let taken = opened.as_ref().is_err_and(|e| fsx::explain(e) == fsx::REMOVED);
        if let Some((threat, inner)) = (taken || touched || s.let_past().contains(&real)).then(|| defender::unpacked(&dir, taken)).flatten() {
            let _ = fs::remove_dir_all(&dir);
            say(&s.data, &format!("{}: Windows Security blocked {} while unpacking", info.name, inner.join(", ")));
            lock(&s.blocked).insert(info.uid.clone(), Blocked {
                file: real, inner, threat, version: version.clone(), from: origin(&info),
                sha256: Some(sha256), published: matches!(integrity, Integrity::Verified), own,
            });
            if let Some(id) = &download {
                let _ = fs::remove_file(&path);
                s.downloads.cancel(id);
            }
            bail!(fsx::REMOVED);
        }
        let files = match opened {
            Ok(files) => files,
            Err(e) => {
                let _ = fs::remove_dir_all(&dir);
                return Err(e);
            }
        };
        let all = fsx::walk(&dir)?;
        let program = all.iter().find(|f| policy::is_program(f)).cloned();
        // The scripts of in-game pages are marked too: outside the game, a double click would run them in Windows.
        let web = plan::web_files(&all);
        all.iter().filter(|f| policy::is_program(f) || web.contains(*f)).for_each(|f| assess::mark(&dir.join(f)));
        // Without its program nothing is left for the game. Parts of it would only do harm there.
        let only = program.is_some() && (info.beside || plan::no_mod(&dir, &all));
        if allow && info.beside && program.is_none() && !s.installed(&info.uid)? {
            let _ = fs::remove_dir_all(&dir);
            bail!(policy::KEPT);
        }
        let asset = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let looked = security::Looked { files, scanned };
        if let Err(e) = seen.save(&s.data) {
            say(&s.data, &format!("Could not keep what the check found: {e:#}"));
        }
        let from_source = download.is_some(); // a file the user picked may be the wrong one
        lock(&s.staged).insert(token.clone(), Staged { dir, info, version: version.clone(), asset, integrity, place: Place::Auto, variant: None, replace_game: None, left_out: None, add: None, fix, download: download.clone(), programs: allow, own, sha256, looked });
        let review = s.review(&token);
        if let Some(e) = review.as_ref().err().filter(|e| fsx::explain(e) == fsx::TOUCHED) {
            say(&s.data, &format!("{info_name}: {e:#}"));
            let st = lock(&s.staged).remove(&token).context("The unpacked mod is gone")?;
            // If it was Windows Security, the user can allow the file here.
            let found = defender::unpacked(&st.dir, false);
            let _ = fs::remove_dir_all(&st.dir);
            if let Some((threat, inner)) = found {
                lock(&s.blocked).insert(st.info.uid.clone(), Blocked {
                    file: real, inner, threat, version: st.version, from: origin(&st.info),
                    sha256: Some(st.sha256), published: matches!(st.integrity, Integrity::Verified), own: st.own,
                });
                if let Some(id) = &download {
                    let _ = fs::remove_file(&path);
                    s.downloads.cancel(id);
                }
                bail!(fsx::REMOVED);
            }
        }
        if review.is_err() {
            s.drop_stage(&token);
        }
        let (r, _) = review?;
        if let Some(p) = &program {
            // A loader picked from disk is known by its contents.
            let ours = foundation::info(&r.info.uid).is_some() || r.info.source == "file" && r.plan.framework.is_some();
            let nothing = r.plan.files.is_empty() && r.plan.variants.is_empty() && r.plan.game.is_empty() && r.plan.game_problem.is_none() && r.plan.parts.is_empty();
            if !ours && !allow && !only && !nothing {
                // Its page and the "Without programs" filter know it from now on.
                if from_source && !r.plan.programs.is_empty() {
                    s.note_program(&r.info.uid, r.version.as_deref());
                }
            } else if !ours && (!allow || nothing) {
                s.drop_stage(&token);
                return Err(if allow { anyhow::anyhow!(policy::KEPT) } else { refuse(&r.info.uid, p) });
            }
        }
        if from_source && r.report.never_installable() {
            s.take_off_list(&r.info.uid, r.version.clone())?;
        }
        Ok(r)
        })();
        match &got {
            Ok(r) if r.report.verdict != compat::Verdict::Green => s.note_problem(&r.info, r.version.clone(), None, &r.report),
            // Palm did as it was told: no problem to look into.
            Err(e) if [policy::PROGRAM, policy::KEPT, policy::OWN_INSTALLER, policy::LOCKED].contains(&text_of(e).as_str()) => {}
            Err(e) => s.note_problem(&what, was, Some(text_of(e)), &Report::default()),
            Ok(_) => {}
        }
        got
    }
}

fn text_of(e: &anyhow::Error) -> String {
    format!("{e:#}")
}

/// A file picked from disk says little; its mod.json or first heading may say more. The
/// heading also lets the policy check see what the mod calls itself.
fn name_from_contents(dir: &Path, info: &mut ModInfo) -> Result<()> {
    let files = fsx::walk(dir)?;
    let shallow = |want: &str| {
        files.iter().filter(|f| f.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case(want))).min_by_key(|f| f.matches('/').count())
    };
    if let Some(f) = shallow("readme.md").or_else(|| shallow("readme.txt")) {
        let body = String::from_utf8_lossy(&fs::read(dir.join(f))?).into_owned();
        if let Some(h) = body.lines().map(str::trim).find(|l| !l.is_empty()) {
            info.summary = h.trim_start_matches('#').trim().chars().take(200).collect();
        }
    }
    if files.iter().any(|f| f.to_lowercase().ends_with("vise-bundle.json")) {
        // One record for VISE however it arrives.
        (info.uid, info.name) = (VISE.into(), "VISE".into());
        info.category = "hooks".into();
    } else if let Some(f) = shallow("mod.json") {
        let m: serde_json::Value = fsx::read_json(&dir.join(f)).unwrap_or_default();
        if let Some(n) = m["name"].as_str().filter(|n| !n.trim().is_empty()) {
            info.name = n.chars().take(80).collect();
        }
        if let Some(id) = m["id"].as_str() {
            info.uid = format!("file:{}", id.to_lowercase());
        }
    }
    Ok(())
}

#[tauri::command]
async fn choose(app: AppHandle, token: String, variant: Option<String>, place: Place, replace_game: Option<bool>, left_out: Option<Vec<String>>, add: Option<bool>) -> Res<Review> {
    work(app, "Checking the mod", move |s| {
        if let Some(st) = lock(&s.staged).get_mut(&token) {
            (st.variant, st.place, st.replace_game) = (variant, place, replace_game);
            if left_out.is_some() {
                st.left_out = left_out;
            }
            st.add = add.or(st.add);
        }
        s.review(&token).map(|(r, _)| r)
    })
    .await
}

#[tauri::command(async)]
fn discard(s: Tauri<App>, token: String) {
    s.drop_stage(&token);
}

fn progress(app: &AppHandle) -> impl Fn(usize, usize, &str) + use<> {
    let app = app.clone();
    move |i, n, what| {
        let _ = app.emit("progress", serde_json::json!({ "done": i, "total": n, "what": what }));
    }
}

#[tauri::command]
async fn install(app: AppHandle, token: String, accepted: bool) -> Res<Record> {
    let tell = progress(&app);
    work(app, "Install", move |s| s.install_now(&token, accepted, &tell)).await
}

impl App {
    /// Windows Security took a file on its way into the game. The unpacked mod stays, so the user can allow it and go on.
    fn note_blocked(&self, token: &str, r: &Runner) {
        let found = defender::logged_soon(&r.dir).or_else(|| defender::logged(&r.native_dir));
        let staged = lock(&self.staged);
        let Some(st) = staged.get(token) else { return };
        let (threat, inner) = found.unzip();
        // Copying stops at the first one. The others the user let through before, elsewhere, would follow one by one.
        let mut all: Vec<String> = self.let_past().into_iter().filter(|n| n.contains(['/', '\\']) && st.dir.join(n).is_file()).collect();
        for f in inner.unwrap_or_default() {
            let f = f.trim_end_matches(".palm-new");
            if !all.iter().any(|n| Path::new(n).file_name() == Path::new(f).file_name()) {
                all.push(f.to_owned());
            }
        }
        lock(&self.blocked).insert(st.info.uid.clone(), Blocked {
            file: st.asset.clone(), inner: all, threat, version: st.version.clone(), from: origin(&st.info), sha256: Some(st.sha256.clone()),
            published: matches!(st.integrity, Integrity::Verified), own: st.own.clone(),
        });
    }

    /// Put a checked mod in place. `accepted` means the user read the warnings. Run under `change`.
    pub(crate) fn install_now(&self, token: &str, accepted: bool, tell: &dyn Fn(usize, usize, &str)) -> Result<Record> {
        let s = self;
        let (review, r) = s.review(token)?;
        let (what, was, report) = (review.info.clone(), review.version.clone(), review.report.clone());
        let got = (|| {
        ensure!(!r.running, "{} is running. Close the game first.", r.name);
        // Something missing harms nothing: it may be there under another name, or come later. The user may go on.
        let missing = |f: &compat::Finding| !f.security && matches!(f.fix.as_deref(), Some("mods" | "vise" | "vicehook"));
        if let Some(b) = review.report.findings.iter().find(|f| f.level == Level::Block && !(accepted && missing(f))) {
            bail!("{}. {}", b.title, b.detail);
        }
        ensure!(
            accepted || !review.report.findings.iter().any(|f| f.level == Level::Warn),
            "The check found a possible problem. Read it and confirm before installing."
        );
        let (dir, download) = {
            let st = lock(&s.staged);
            let st = st.get(token).context("This review has expired")?;
            (st.dir.clone(), st.download.clone())
        };
        s.keep_saves(&r, &format!("Before installing {}", review.info.name));
        let rec = s.library.install(
            Install {
                runner: &r,
                game: s.game_dir().as_deref(),
                stage: &dir,
                plan: &review.plan,
                info: &review.info,
                version: review.version,
                asset: review.asset,
                report: review.report,
                game_build: s.game_build(),
            },
            tell,
        )?;
        s.drop_stage(token);
        say(&s.data, &format!("Installed {} {} ({} files)", rec.info.name, rec.version.as_deref().unwrap_or(""), rec.files.len()));
        // So these files are recognised later, for example in another runner or after a reinstall by hand.
        if let Err(e) = known::learn(&s.data, &rec) {
            say(&s.data, &format!("Could not note the installed file names: {e:#}"));
        }
        // Earlier downloads of this mod are no longer needed once a newer one is in.
        let used = download.as_ref().and_then(|id| s.downloads.get(id).ok()).map(|i| i.path);
        // With a fix on top, the download of the whole mod still is.
        for old in s.downloads.list().into_iter().filter(|i| review.plan.add != Some(true) && i.info.uid == rec.info.uid && i.state == downloads::State::Done && Some(&i.id) != download.as_ref()) {
            if used.as_ref().is_none_or(|u| !runner::same_path(u, &old.path)) {
                let _ = fs::remove_file(&old.path);
            }
            s.downloads.cancel(&old.id);
        }
        if let Some(id) = download.filter(|_| s.settings().delete_after_install)
            && let Ok(i) = s.downloads.get(&id)
        {
            let _ = fs::remove_file(&i.path);
            s.downloads.cancel(&id);
        }
        Ok(rec)
        })();
        if got.as_ref().is_err_and(|e| fsx::explain(e) == fsx::REMOVED) {
            s.note_blocked(token, &r);
        }
        if let Err(e) = &got {
            s.note_problem(&what, was, Some(text_of(e)), &report);
        }
        got
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledMod {
    pub(crate) record: Record,
    pub(crate) state: library::State,
    /// The runner loads it: switched on, in a folder the runner reads, with its loader on.
    active: bool,
    /// Why a mod that is switched on is not loaded.
    idle: Option<String>,
    pub(crate) health: Report,
    runners: Vec<Word>,
    /// Its settings files, so every row can offer them without asking first.
    options: Vec<PathBuf>,
}

#[tauri::command(async)]
fn installed(s: Tauri<App>) -> Res<Vec<InstalledMod>> {
    installed_now(&s).map_err(text)
}

pub(crate) fn installed_now(s: &App) -> Result<Vec<InstalledMod>> {
    if let (Ok(Some(r)), Ok(_one)) = (s.runner(), s.claim(false)) {
        match s.library.follow_plugins(&r) {
            Ok(names) if !names.is_empty() => say(&s.data, &format!("Moved to VISE's plugins folder by hand, so Palm follows them: {}", names.join(", "))),
            Ok(_) => {}
            Err(e) => say(&s.data, &format!("Could not look for moved mods: {e:#}")),
        }
    }
    // Mods without a noted game version get the present one. Skipped while files are being changed.
    if let (Some(build), Ok(_one)) = (s.game_build(), s.claim(false))
        && let Err(e) = s.library.note_build(&build, None)
    {
        say(&s.data, &format!("Could not note the game version: {e:#}"));
    }
    let make = |env: &Env| {
        // Test results move on after install, so use the current listing where there is one.
        let now = lock(&s.catalogue);
        // Each runner has its own list; without one, everything is shown.
        let here = |r: &Record| env.runner.is_none_or(|x| runner::same_path(&r.runner_dir, &x.dir));
        Ok(env
            .records
            .iter()
            .filter(|r| here(r))
            .map(|r| {
                let mut r = r.clone();
                if let Some(m) = now.iter().find(|m| m.uid == r.info.uid) {
                    r.info = m.clone();
                }
                let state = if env.runner.is_some_and(|x| compat::loader_off(&r, x)) { library::State::Off } else { r.state() };
                let health = compat::health(&r, env);
                let idle = if state == library::State::Off { None } else { compat::not_loaded(&r, &health, env) };
                InstalledMod { state, active: state != library::State::Off && idle.is_none(), idle, health, runners: compat::words(&r.info), options: library::all_option_files(&r, &env.data_roots), record: r }
            })
            .collect())
    };
    // A missing Vodka folder must not hide the list.
    s.with_env(make).or_else(|_| make(&Env::new(None, None, &s.library.load()?, &[])))
}

/// The user says these mods still work after the game changed.
#[tauri::command]
async fn still_works(app: AppHandle, ids: Vec<String>) -> Res<()> {
    work(app, "Noting the game version", move |s| {
        let build = s.game_build().context("Palm cannot read your game version")?;
        s.library.note_build(&build, Some(&ids))
    })
    .await
}

#[tauri::command(async)]
fn uninstall_preview(s: Tauri<App>, id: String) -> Res<Preview> {
    s.library.preview_uninstall(&id).map_err(text)
}

#[tauri::command]
async fn uninstall(app: AppHandle, id: String, remove_changed: bool) -> Res<Vec<PathBuf>> {
    let tell = progress(&app);
    work(app, "Uninstall", move |s| s.uninstall_now(&id, remove_changed, &tell)).await
}

#[tauri::command]
async fn set_enabled(app: AppHandle, id: String, on: bool) -> Res<()> {
    work(app, "Switching the mod", move |s| s.set_enabled_now(&id, on)).await
}

impl App {
    /// Run under `change`. Returns the changed files that were kept.
    pub(crate) fn uninstall_now(&self, id: &str, remove_changed: bool, tell: &dyn Fn(usize, usize, &str)) -> Result<Vec<PathBuf>> {
        // The folder may be gone; the mod can still be taken off the list then.
        if let Ok(Some(r)) = self.runner() {
            ensure!(!r.running, "{} is running. Close the game first.", r.name);
            self.keep_saves(&r, "Before uninstalling a mod");
        }
        let kept = self.library.uninstall(id, remove_changed, tell)?;
        say(&self.data, &format!("Uninstalled {id}, {} changed files kept", kept.len()));
        Ok(kept)
    }

    /// Run under `change`.
    pub(crate) fn set_enabled_now(&self, id: &str, on: bool) -> Result<()> {
        self.idle_runner()?;
        self.library.set_enabled(id, on)
    }
}

#[derive(Serialize)]
pub struct Update {
    pub(crate) tag: String,
    at: Option<String>,
    /// The user keeps the installed version, so this is a hint and "Update all" leaves it out.
    pub(crate) kept: bool,
}

#[derive(Serialize)]
pub struct Updates {
    /// By installed record id.
    pub(crate) updates: BTreeMap<String, Update>,
    pub(crate) errors: Vec<String>,
}

#[tauri::command]
async fn check_updates(s: Tauri<'_, App>, fresh: bool) -> Res<Updates> {
    updates_now(&s, fresh).await.map_err(text)
}

/// Without `fresh`, answers up to half an hour old will do.
pub(crate) async fn updates_now(s: &App, fresh: bool) -> Result<Updates> {
    let mut out = Updates { updates: BTreeMap::new(), errors: vec![] };
    let mut failed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // Files changed since install, such as a translation, are kept from now on. Skipped while files are being changed.
    if let Ok(_one) = s.claim(false) {
        match s.library.note_changes() {
            Ok(names) if !names.is_empty() => say(&s.data, &format!("Changed since install, so kept at their version: {}", names.join(", "))),
            Ok(_) => {}
            Err(e) => say(&s.data, &format!("Could not compare installed files: {e:#}")),
        }
    }
    // A runner folder that is gone, such as an old version of it, has nothing left to update.
    for r in s.library.load()?.into_iter().filter(|r| r.runner_dir.is_dir()) {
        match newer_for(s, &r, fresh).await {
            Ok(Some(u)) => {
                out.updates.insert(r.id, u);
            }
            Ok(None) => {}
            Err(e) => failed.entry(format!("{e:#}")).or_default().push(r.info.name),
        }
    }
    // VISE or ViceHook put there by hand still has a version to compare. One that is off is not worth a notice.
    if let Ok(Some(r)) = s.runner() {
        for f in s.bases(&r, &s.library.load()?).into_iter().filter(|f| f.enabled && !f.fixed && f.record.is_none()) {
            let Some(have) = f.version.clone() else { continue };
            match newer(s, &s.find(f.uid)?, f.uid, &have, false, fresh).await {
                Ok(Some(u)) => {
                    out.updates.insert(format!("foundation:{}", f.id), u);
                }
                Ok(None) => {}
                Err(e) => failed.entry(format!("{e:#}")).or_default().push(f.name.to_string()),
            }
        }
    }
    // Without a connection every mod fails for the same reason, which is told once.
    out.errors = failed.into_iter().map(|(why, names)| if let [one] = &names[..] { format!("{one}: {why}") } else { why }).collect();
    Ok(out)
}

/// A newer version of an installed mod, if its source has one.
pub(crate) async fn newer_for(s: &App, r: &Record, fresh: bool) -> Result<Option<Update>> {
    // A mod with a chosen repository but no known version, such as an own mod, takes that repository's newest.
    let have = match (&r.version, &r.update_from) {
        // Palm up to 1.0.11 took VISE Manager 1.0.0 for VISE: offer the real one, also at the same version.
        _ if wrong_vise(&r.info.uid, &r.files) => String::new(),
        (Some(v), _) => v.clone(),
        (None, Some(_)) => String::new(),
        // A listed mod whose version nobody knows, such as one linked by hand: any release is news.
        (None, None) if !r.info.repo.is_empty() => String::new(),
        (None, None) => return Ok(None),
    };
    newer(s, &r.source(), &r.info.uid, &have, r.keep, fresh).await
}

/// Installed as VISE, but without VISE's core.
fn wrong_vise(uid: &str, files: &[library::RecFile]) -> bool {
    uid == foundation::VISE && !files.iter().any(|f| f.path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("vise_core.dll")))
}

/// A version newer than `have` from `src`, the place updates come from for the mod `uid`.
async fn newer(s: &App, src: &ModInfo, uid: &str, have: &str, kept: bool, fresh: bool) -> Result<Option<Update>> {
    if src.repo.is_empty() {
        // Its site gives the version in the listing; there are no releases to ask for.
        let mut listed = lock(&s.catalogue).iter().find(|m| m.uid == uid).cloned();
        if let Some(m) = listed.as_mut().filter(|m| m.source == gta6modsfr::ID) {
            m.version = gta6modsfr::page(&s.net, m, false).await?.version;
        }
        let tag = listed.as_ref().and_then(|m| m.version.clone()).filter(|v| is_newer(v, have));
        return Ok(tag.map(|tag| Update { tag, at: listed.and_then(|m| m.updated), kept }));
    }
    let (list, old) = forge::releases_or_old(&s.net, src, fresh).await?;
    let found = newer_release(&list, have).map(|n| Update { tag: n.tag.clone(), at: n.at.clone(), kept });
    // An earlier answer can still show an update, but not that there is none. A page that is gone (404) has none.
    match old {
        Some(why) if found.is_none() && !why.contains("(404)") => bail!(why),
        _ => Ok(found),
    }
}

fn is_test_version(list: &[forge::Release], tag: &str) -> bool {
    list.iter().any(|x| x.tag == tag && x.prerelease)
}

/// The release an update from `have` leads to. Only who has a test version gets test versions.
fn newer_release<'a>(list: &'a [forge::Release], have: &str) -> Option<&'a forge::Release> {
    let pre = is_test_version(list, have);
    let newest = list.iter().find(|x| (pre || !x.prerelease) && x.assets.iter().any(|a| a.unusable.is_none()));
    newest.filter(|n| is_newer(&n.tag, have) || plan::later(&n.tag, have))
}

/// The release to fetch for who has a test version: the update that was offered, else the same one again.
/// The newest full release may be older than what they have.
fn from_test_version(list: &[forge::Release], have: &str) -> Option<String> {
    is_test_version(list, have).then(|| newer_release(list, have).map_or(have, |r| &r.tag).to_string())
}

/// Tags with numbers compare by number; anything else counts as new when it differs.
/// `-rc.1` and the like are left out: a site often names a version without them.
pub(crate) fn is_newer(tag: &str, have: &str) -> bool {
    match (plan::first_version(tag), plan::first_version(have)) {
        (Some(a), Some(b)) => plan::cmp_version(&a, &b).is_gt(),
        _ => tag != have,
    }
}

/// A new name for an own mod.
#[tauri::command]
async fn rename_mod(app: AppHandle, id: String, name: String) -> Res<Record> {
    work(app, "Renaming the mod", move |s| s.library.rename(&id, &name)).await
}

/// Listed mods that go by the name of this own mod or of its files, for the user to confirm.
#[tauri::command(async)]
fn own_matches(s: Tauri<App>, id: String) -> Res<Vec<ModInfo>> {
    let rec = s.library.load().map_err(text)?.into_iter().find(|r| r.id == id).ok_or("This mod is no longer installed")?;
    let mut names: Vec<String> = rec.files.iter().filter(|f| f.slot.is_some()).filter_map(|f| f.path.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
    names.push(rec.info.name.clone());
    Ok(known::guess(&names, &lock(&s.catalogue)))
}

/// An own mod becomes the listed mod the user says it is.
#[tauri::command]
async fn link_mod(app: AppHandle, id: String, uid: String) -> Res<Record> {
    work(app, "Linking the mod", move |s| {
        let info = s.find(&uid)?;
        let rec = s.library.relink(&id, info)?;
        say(&s.data, &format!("{} is now managed as the listed mod {}", rec.info.name, rec.info.uid));
        Ok(rec)
    })
    .await
}

/// Several own mods become one.
#[tauri::command]
async fn merge_mods(app: AppHandle, into: String, from: Vec<String>) -> Res<Record> {
    work(app, "Merging mods", move |s| s.library.merge(&into, &from)).await
}

/// "Keep this version" on or off.
#[tauri::command]
async fn set_keep(app: AppHandle, id: String, keep: bool) -> Res<Record> {
    work(app, "Keeping a version", move |s| s.library.set_keep(&id, keep)).await
}

/// Take updates from another GitHub repository, such as a fork, or from the mod's own listing again.
#[tauri::command]
async fn set_source(app: AppHandle, id: String, link: Option<String>) -> Res<Record> {
    let from = match link.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => {
            let m = forge::from_link(&app.state::<App>().net, l).await.map_err(text)?;
            if policy::unlisted(&m) {
                return Err("Palm does not support this repository.".into());
            }
            Some(m)
        }
        None => None,
    };
    work(app, "Changing the source", move |s| s.library.set_source(&id, from)).await
}

#[derive(Serialize)]
pub struct Loose {
    #[serde(flatten)]
    found: FoundMod,
    /// The runner loads it.
    active: bool,
    /// The installed mod or the foundation (VISE, ViceHook) it belongs to, when Palm knows.
    pub(crate) owner: Option<String>,
    /// The mod a file nobody manages belongs to, recognised by its name and checksum.
    known: Option<known::Hit>,
    /// The version the file itself states, when no checksum tells it.
    stated: Option<String>,
}

/// The version a file put there by hand states about itself, under its own name or its listing's.
fn stated(f: &FoundMod, hit: Option<&known::Hit>) -> Option<String> {
    let stem = f.name.split('.').next().unwrap_or_default();
    let repo = hit.and_then(|h| h.uid.rsplit(['/', ':']).next()).unwrap_or_default();
    pe::stated(&f.path, &[stem, hit.map_or("", |h| h.name.as_str()), repo])
}

#[tauri::command(async)]
fn mod_files(s: Tauri<App>) -> Res<Vec<Loose>> {
    mod_files_now(&s).map_err(text)
}

pub(crate) fn mod_files_now(s: &App) -> Result<Vec<Loose>> {
    s.with_env(|env| {
        let base = env.runner.map(|r| s.bases(r, env.records)).unwrap_or_default();
        let table = known::load(&s.data);
        Ok(env
            .found
            .iter()
            .map(|f| {
                let owner = env
                    .records
                    .iter()
                    .find(|r| r.owns(&f.path))
                    .map(|r| r.info.name.clone())
                    .or_else(|| foundation::owner(&f.path, &base).map(|b| b.name.to_string()));
                let known = if owner.is_none() { known::recognise(&f.path, &f.name, &table) } else { None };
                let stated = if owner.is_none() && !known.as_ref().is_some_and(|k| k.exact) { stated(f, known.as_ref()) } else { None };
                Loose { found: f.clone(), active: env.runner.is_some_and(|r| compat::loads(f, r)), owner, known, stated }
            })
            .collect())
    })
}

impl App {
    /// VISE and ViceHook here. A ViceHook put there by hand gets its version from its checksum, when Palm knows it.
    pub(crate) fn bases(&self, r: &Runner, records: &[Record]) -> Vec<foundation::Foundation> {
        let mut all = foundation::list(r, records);
        let table = known::load(&self.data);
        for f in all.iter_mut().filter(|f| f.version.is_none() && f.record.is_none()) {
            let on = f.files.iter().find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("vicehook.dll")));
            f.version = on
                .and_then(|p| known::recognise(p, "ViceHook.dll", &table))
                .filter(|h| h.exact && h.uid == f.uid)
                .and_then(|h| h.version)
                // The library names its own version, which also holds for a build Palm has no checksum of.
                .or_else(|| on.and_then(|p| pe::version(p)));
        }
        all
    }
}

/// The standing check of the runner's folders: files that load twice, lie where nothing loads them,
/// or have two loaders.
#[tauri::command(async)]
fn place_check(s: Tauri<App>) -> Res<Vec<places::Spot>> {
    place_check_now(&s).map_err(text)
}

pub(crate) fn place_check_now(s: &App) -> Result<Vec<places::Spot>> {
    let Some(r) = s.runner()? else { return Ok(vec![]) };
    Ok(places::check(&r, &s.library.load()?))
}

/// Move a plugin VISE would load, while VISE is missing, to the mods folder. Only files Palm does not manage.
#[tauri::command]
async fn move_file(app: AppHandle, path: PathBuf) -> Res<()> {
    work(app, "Moving the file", move |s| {
        let r = s.idle_runner()?;
        let spot = places::check(&r, &s.library.load()?).into_iter().find_map(|x| match x.fix {
            places::Fix::Move { path: p, to } if p == path => Some(to),
            _ => None,
        });
        let to = spot.context("Palm no longer suggests moving this file. Check again.")?;
        ensure!(!to.exists(), "{} already exists, so nothing was changed", to.display());
        fsx::rename_new(&path, &to)?;
        say(&s.data, &format!("Moved {} to {}", path.display(), to.display()));
        Ok(())
    })
    .await
}

/// VISE and ViceHook in the current runner, with their files and the mods that need them.
#[tauri::command(async)]
fn foundations(s: Tauri<App>) -> Res<Vec<foundation::Foundation>> {
    foundations_now(&s).map_err(text)
}

pub(crate) fn foundations_now(s: &App) -> Result<Vec<foundation::Foundation>> {
    let Some(r) = s.runner()? else { return Ok(vec![]) };
    Ok(s.bases(&r, &s.library.load()?))
}

fn scanned(r: &Runner, path: &Path) -> Result<FoundMod> {
    runner::scan(r).into_iter().find(|f| f.path == path).context("That file is no longer there")
}

#[tauri::command]
async fn toggle_file(app: AppHandle, path: PathBuf, on: bool) -> Res<()> {
    work(app, "Switching the file", move |s| {
        let f = scanned(&s.idle_runner()?, &path)?;
        runner::toggle(&f.path, f.slot, on).map(|_| ())
    })
    .await
}

/// Keep Suspect's launcher away from the VISE Palm looks after, when its menu switch was turned on again.
#[tauri::command]
async fn suspect_keep_off(app: AppHandle) -> Res<()> {
    work(app, "Turning Suspect's menu switch off", |s| {
        let r = s.idle_runner()?;
        ensure!(crate::suspect::ours(&r.dir), "Suspect's launcher manages its own VISE");
        crate::suspect::keep_off(&r.dir)
    })
    .await
}

#[tauri::command]
async fn toggle_vise(app: AppHandle, on: bool) -> Res<()> {
    work(app, "Switching VISE", move |s| runner::toggle_vise(&s.idle_runner()?, on)).await
}

/// Manage files that were put there by hand, as one mod. Only ever on the user's click.
#[tauri::command]
async fn adopt(app: AppHandle, paths: Vec<PathBuf>) -> Res<Record> {
    work(app, "Adding to your list", move |s| s.adopt_now(&paths)).await
}

impl App {
    /// A recognised mod is managed under its listing, with its version when the checksums match a
    /// release, and kept at its version when they do not. Anything else becomes a mod of its own.
    /// Without a matching checksum, the version is the one its files state, if they agree.
    pub(crate) fn adopt_now(&self, paths: &[PathBuf]) -> Result<Record> {
        let r = self.runner()?.context("Set up a runner first")?;
        let found = paths.iter().map(|p| scanned(&r, p)).collect::<Result<Vec<_>>>()?;
        let first = found.first().context("Choose a file first")?;
        let table = known::load(&self.data);
        let hits: Vec<Option<known::Hit>> = found.iter().map(|f| known::recognise(&f.path, &f.name, &table)).collect();
        let one = hits[0].clone().filter(|h| hits.iter().all(|x| x.as_ref().is_some_and(|x| x.uid == h.uid)));
        let mut says: Vec<String> = found.iter().zip(&hits).filter_map(|(f, h)| stated(f, h.as_ref())).collect();
        says.dedup();
        let says = says.pop().filter(|_| says.is_empty());
        let rec = match one {
            Some(h) => {
                let mut info = self.find(&h.uid).unwrap_or_else(|_| known::info(&h));
                if info.name.is_empty() {
                    info.name = h.name.clone();
                }
                let exact = hits.iter().all(|x| x.as_ref().is_some_and(|x| x.exact && x.version == h.version));
                self.library.adopt(&r, &found, info, if exact { h.version } else { says }, !exact)?
            }
            None => {
                let stem = first.name.split('.').next().unwrap_or(&first.name).to_string();
                let info = ModInfo {
                    uid: format!("file:{}", first.name.to_lowercase()),
                    source: "file".into(),
                    name: stem.replace(['_', '-'], " "),
                    category: "unsorted".into(),
                    ..Default::default()
                };
                self.library.adopt(&r, &found, info, says, false)?
            }
        };
        say(&self.data, &format!("Now managing {} ({} files), version {}", rec.info.name, rec.files.len(), rec.version.as_deref().unwrap_or("unknown")));
        Ok(rec)
    }
}

/// Manage a VISE or ViceHook that was put there by hand, with all its files. Only ever on the user's click.
#[tauri::command]
async fn adopt_base(app: AppHandle, id: String) -> Res<Record> {
    work(app, "Adding to your list", move |s| s.adopt_base_now(&id)).await
}

impl App {
    pub(crate) fn adopt_base_now(&self, id: &str) -> Result<Record> {
        let r = self.idle_runner()?;
        let f = self.bases(&r, &self.library.load()?).into_iter().find(|f| f.id == id).context("Palm does not know this loader")?;
        ensure!(f.present && f.record.is_none(), "{} is already in your installed list", f.name);
        ensure!(!f.fixed, "Suspect's launcher manages its own VISE");
        ensure!(f.enabled, "Turn {} on first", f.name);
        let scan = runner::scan(&r);
        // VISE's settings stay the user's own: a file Palm never recorded is left alone by every update.
        let files = f
            .files
            .iter()
            .filter(|p| !p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("vise.ini")))
            .map(|p| Ok(RecFile { path: p.clone(), sha256: fsx::sha256_file(p)?, slot: scan.iter().find(|x| x.path == *p).map(|x| x.slot), backup: None, game: false }))
            .collect::<Result<Vec<_>>>()?;
        let rec = self.library.adopt_files(&r, files, f.name.to_string(), self.find(f.uid)?, f.version.clone(), false, Some(f.id.to_string()), vec![])?;
        say(&self.data, &format!("Now managing {} ({} files), version {}", rec.info.name, rec.files.len(), rec.version.as_deref().unwrap_or("unknown")));
        Ok(rec)
    }
}

/// One key a mod uses, and how Palm knows.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyUse {
    pub key: String,
    /// The option's name, the menu, or the sentence of the description.
    pub action: String,
    /// `settings`: read from the mod's settings file. `loader`: a menu VISE or ViceHook brings.
    /// `text`: named in the mod's description, so it is the author's word, not a setting Palm read.
    pub origin: &'static str,
    pub file: Option<String>,
    /// The settings file, when Palm can change the key there.
    pub path: Option<PathBuf>,
    /// The key stands in an ini-like file as one option, so Palm can write another key in its place.
    pub editable: bool,
    /// The part of the mod or runner it belongs to is switched off: the key does nothing right now.
    pub off: bool,
    /// Works only in the mod's own menu or map, so it takes no key from the game or another mod.
    pub inside: bool,
    /// Controller buttons, not a key.
    pub pad: bool,
    /// Palm can switch it off in the mod's settings.
    pub can: bool,
    /// Palm knows what to write to switch it on again.
    pub back: bool,
}

/// What Palm switched off: by settings file and option, the value before and the one Palm wrote.
type KeysOff = BTreeMap<String, BTreeMap<String, (String, String)>>;

impl App {
    fn keys_off_file(&self) -> PathBuf {
        self.data.join("keys-off.json")
    }
    /// A missing or damaged file only means that Palm asks for the key when one is switched on again.
    fn keys_off(&self) -> KeysOff {
        fs::read(self.keys_off_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// The README as an earlier look at the mod's page left it in the cache. Nothing is fetched here.
    fn readme_seen(&self, m: &ModInfo) -> String {
        // A mod without a repository has its description on its page, not in a README.
        if m.source == gta6modsfr::ID {
            return gta6modsfr::about_seen(&self.net, m).unwrap_or_default();
        }
        if [boards::LIBERTY, boards::VICE].contains(&m.source.as_str()) {
            return boards::seen(&self.net, m).map(|p| p.about).unwrap_or_default();
        }
        let url = forge::raw_base(m).filter(|_| !m.repo.is_empty()).map(|b| format!("{b}/README.md"));
        url.and_then(|u| self.net.peek(&u)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
    }

    /// Key options the README of a mod lists for the `.ini` beside it, which may not be there yet.
    fn documented_keys(&self, rec: &Record) -> Vec<(PathBuf, Vec<crate::keys::Stated>)> {
        let info = lock(&self.catalogue).iter().find(|m| m.uid == rec.info.uid).cloned();
        let readme = self.readme_seen(info.as_ref().unwrap_or(&rec.info));
        let ini = rec.files.iter().filter(|f| f.slot.is_some() && f.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("asi") || e.eq_ignore_ascii_case("dll"))).map(|f| f.path.with_extension("ini"));
        ini.map(|p| (crate::keys::documented(&readme, &p.file_name().unwrap_or_default().to_string_lossy()), p)).filter(|(k, _)| !k.is_empty()).map(|(k, p)| (p, k)).collect()
    }

    /// Switch keys of one mod off or on again in its own settings files.
    fn switch_keys(&self, id: &str, uses: &[(PathBuf, String)], on: bool) -> Result<()> {
        self.idle_runner()?;
        let mut known = self.keys_off();
        let mut texts: BTreeMap<PathBuf, String> = BTreeMap::new();
        for (path, option) in uses {
            let text = match texts.get(path) {
                Some(t) => t.clone(),
                None => self.option_file(id, path)?,
            };
            let file = known.entry(test_key(path)).or_default();
            let was = file.get(option).map(|(was, _)| was.clone());
            let done = match crate::keys::script_of(path) {
                Some(script) => crate::keys::switched_script(&text, &script, option, on, was.as_deref()),
                None => crate::keys::switched(&text, option, on, was.as_deref()),
            };
            let (new, old, now) = done.with_context(|| format!("Palm cannot switch {option} by itself. Open the mod's settings to change it."))?;
            if !on && old != now {
                file.insert(option.clone(), (old, now));
            }
            texts.insert(path.clone(), new);
        }
        // First what brings the keys back, then the files.
        fsx::write_json(&self.keys_off_file(), &known)?;
        for (path, text) in &texts {
            fsx::write_atomic(path, text.as_bytes())?;
        }
        Ok(())
    }
}

/// Keys and controller buttons of one mod, off or on again. `uses`: settings file and option of each.
#[tauri::command]
async fn keys_switch(app: AppHandle, id: String, uses: Vec<(PathBuf, String)>, on: bool) -> Res<()> {
    work(app, "Switching keys of a mod", move |s| s.switch_keys(&id, &uses, on)).await
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModKeys {
    pub uid: String,
    pub name: String,
    /// The record, for reading and writing its settings file. `runner` for the runner's own file.
    pub record: Option<String>,
    pub on: bool,
    pub keys: Vec<KeyUse>,
    /// The runner's `bindings.ini`, when its keyboard and mouse controls are off: the file is
    /// there, but its keys do nothing, so they are not listed.
    pub idle_file: Option<PathBuf>,
}

/// The keys of every installed mod: from its settings files, from the menus VISE and ViceHook bring,
/// and, where no setting states a key, from what its description says. Nothing is fixed per mod,
/// so a mod installed tomorrow shows up by itself.
#[tauri::command]
async fn keybindings(s: Tauri<'_, App>) -> Res<Vec<ModKeys>> {
    let all = keybindings_now(&s).map_err(text)?;
    s.refresh_keys_in_game(Some(&all));
    Ok(all)
}

#[derive(Serialize)]
struct KeysInGame {
    on: bool,
    key: String,
}

/// The list of keys in the game: `set` switches it, `key` is the key that shows it, as in `keys::pressed`, neither only asks.
/// `None`: this runner cannot show it.
#[tauri::command]
async fn keys_in_game(s: Tauri<'_, App>, set: Option<bool>, key: Option<u32>) -> Res<Option<KeysInGame>> {
    (|| {
        let Some(r) = s.runner()? else { return Ok(None) };
        if set.is_some() || key.is_some() {
            let mut now = s.settings();
            if let Some(vk) = key {
                ensure!(crate::keys::pressed(vk).is_some(), "The list cannot open with this key. Choose another one, such as F11.");
                now.keys_in_game_key = vk;
            }
            now.keys_in_game = set.unwrap_or(now.keys_in_game);
            // A key alone, while the list is off, needs no script.
            if set.is_some() || now.keys_in_game {
                crate::keylist::set_in_game(&r, now.keys_in_game, &keybindings_now(&s)?, &now)?;
            }
            s.save_settings(now)?;
        }
        let now = s.settings();
        Ok(crate::keylist::able(&r).then(|| KeysInGame { on: now.keys_in_game, key: crate::keylist::opening_key(now.keys_in_game_key).1 }))
    })()
    .map_err(text)
}

/// The keyboard on the Key bindings page. Not async: Windows knows the layout in use for the window's own thread.
#[tauri::command]
fn keyboard(s: Tauri<App>) -> crate::keyboard::Board {
    crate::keyboard::board(s.runner().ok().flatten().as_ref())
}

/// ViceHook's own keys: one of them off or on, or on another key.
#[tauri::command]
async fn vicehook_keys(app: AppHandle, on: Option<bool>, name: Option<String>, key: Option<u32>) -> Res<()> {
    work(app, "Changing ViceHook's keys", move |s| {
        let r = s.idle_runner()?;
        let what = match (on, &name, key) {
            (Some(on), Some(name), _) => foundation::OwnKeys::Switch(name, on),
            (None, Some(name), Some(key)) => foundation::OwnKeys::One(name, key),
            _ => return Ok(()),
        };
        foundation::set_own(&r, &what)
    })
    .await
}

/// The Stream Deck on this PC, and what is on it.
#[tauri::command(async)]
fn stream_deck(s: Tauri<App>) -> crate::streamdeck::Status {
    let r = s.runner().ok().flatten();
    let used = r.as_ref().and_then(|r| s.launcher(r));
    let launchers = play::known(used, &local(), s.game_dir().as_deref());
    crate::streamdeck::status(&s.data, launchers, r.map(|r| r.exe).as_deref())
}

/// The deck as a profile file of its own, saved where Palm's downloads go and shown there.
#[tauri::command(async)]
fn stream_deck_export(s: Tauri<App>, deck: String, pages: Vec<Vec<Option<String>>>) -> Res<()> {
    let runner = s.runner().ok().flatten();
    reveal(crate::streamdeck::export(&s.data, &deck, &pages, runner.as_ref().map(|r| r.exe.as_path()), &s.settings().download_dir).map_err(text)?)
}

/// A program's own icon as an .ico or .png file, empty when it has none.
#[tauri::command(async)]
fn program_icon(path: PathBuf) -> tauri::ipc::Response {
    tauri::ipc::Response::new(crate::pe::icon(&path).unwrap_or_default())
}

/// Tell Elgato's app which program the profile belongs to.
#[tauri::command(async)]
fn stream_deck_link(s: Tauri<App>) -> Res<()> {
    let r = s.runner().map_err(text)?.ok_or("Choose your runner first")?;
    crate::streamdeck::link(&r.exe).map_err(text)
}

#[tauri::command(async)]
fn stream_deck_save(s: Tauri<App>, layout: crate::streamdeck::Layout) -> Res<()> {
    crate::streamdeck::save(&s.data, layout).map_err(text)
}

/// Hand Elgato's app the plugin. It asks the user before it takes it.
#[tauri::command(async)]
fn stream_deck_install(s: Tauri<App>) -> Res<()> {
    let set = s.settings();
    let mut games: Vec<String> = set.runner_exe.iter().chain(set.targets.iter().map(|t| &t.exe)).filter_map(|e| Some(e.file_name()?.to_str()?.to_string())).chain(["vodka.exe".to_string()]).collect();
    games.sort();
    games.dedup();
    let runner = s.runner().ok().flatten();
    crate::streamdeck::install(&s.data, &games, runner.as_ref().map(|r| r.exe.as_path())).map_err(text)
}

/// Stands for the runner where a record's id is expected: its keys, and its own settings file.
const RUNNER: &str = "runner";

/// Leads the name of a mod in the game's folder where a record's id is expected: `game:truekeys`.
const GAME: &str = "game:";

/// A mod Palm found in the game's folder, and the listed mod that goes by its name.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameModInfo {
    #[serde(flatten)]
    found: gamemods::GameMod,
    /// What a record's id is for other mods, for reading and writing its settings.
    id: String,
    folder: PathBuf,
    listed: Option<ModInfo>,
}

impl App {
    /// Mods that live in the game's own folder. Their installers put them there, not Palm.
    pub(crate) fn game_mods(&self) -> Vec<gamemods::GameMod> {
        self.game_dir().map(|d| gamemods::scan(&d)).unwrap_or_default()
    }
}

/// The mods in the game's folder, for Your mods. Palm shows them and their settings; it does not change them.
#[tauri::command(async)]
fn game_mods(s: Tauri<App>) -> Vec<GameModInfo> {
    let listed: Vec<ModInfo> = lock(&s.catalogue).clone();
    let folder = s.game_dir().unwrap_or_default();
    s.game_mods()
        .into_iter()
        .map(|found| GameModInfo { id: format!("{GAME}{}", found.name), listed: known::guess(std::slice::from_ref(&found.name), &listed).into_iter().next(), folder: folder.clone(), found })
        .collect()
}

/// A description that names more keys than this is a manual; the first ones are the mod's own.
const TOLD: usize = 6;

/// A loader's keys with its menus. The key that opens a menu also stands in that menu's own file, as
/// `open` in `ViceMenu.ini`: it is one key, so it shows once. The keys in a menu that is off do nothing.
fn with_menus(mut keys: Vec<KeyUse>, mut menus: Vec<KeyUse>) -> Vec<KeyUse> {
    for m in &mut menus {
        let ours = |k: &KeyUse| k.path.as_deref().and_then(Path::file_stem).is_some_and(|s| s.eq_ignore_ascii_case(&m.action));
        let open = keys.iter().find(|k| ours(k) && k.action == "open").cloned();
        keys.retain(|k| !ours(k) || !m.off && k.action != "open");
        if let Some(o) = open {
            (m.file, m.path, m.editable) = (o.file, o.path, o.editable);
        }
    }
    menus.extend(keys);
    menus
}

pub(crate) fn keybindings_now(s: &App) -> Result<Vec<ModKeys>> {
    let listed: Vec<ModInfo> = lock(&s.catalogue).clone();
    let runner = s.runner()?;
    let records: Vec<Record> = s.library.load()?.into_iter().filter(|r| runner.as_ref().is_some_and(|x| runner::same_path(&x.dir, &r.runner_dir))).collect();
    let bases = runner.as_ref().map(|r| s.bases(r, &records)).unwrap_or_default();
    // Every menu a loader brings, also one that is off: it is still the answer to "which key was that".
    let menus = |b: &foundation::Foundation| -> Vec<KeyUse> {
        b.menus.iter().map(|m| KeyUse { key: m.key.clone(), action: m.name.into(), origin: "loader", file: None, path: None, editable: false, off: !m.enabled, inside: false, ..Default::default() }).collect()
    };
    let switched_off = s.keys_off();
    // Once for all mods: asking for the runner looks at every running program.
    let roots = runner.as_ref().map(|r| s.data_roots(r)).unwrap_or_default();
    let mut out = vec![];
    for r in &records {
        let mut keys: Vec<KeyUse> = vec![];
        let is_loader = bases.iter().any(|b| b.record.as_deref() == Some(r.id.as_str()));
        let listed_keys = if is_loader { vec![] } else { s.documented_keys(r) };
        let mut paths = library::all_option_files(r, &roots);
        paths.extend(listed_keys.iter().map(|(p, _)| p.clone()).filter(|p| !paths.contains(p)).collect::<Vec<_>>());
        for p in paths {
            let file = p.file_name().map(|n| n.to_string_lossy().into_owned());
            let editable = p.extension().is_some_and(|e| ["ini", "cfg", "conf", "toml"].iter().any(|x| e.eq_ignore_ascii_case(x)));
            let mut stated = crate::keys::stated_file(&p);
            for k in listed_keys.iter().filter(|(x, _)| *x == p).flat_map(|(_, k)| k) {
                if !stated.iter().any(|x| x.name == k.name) {
                    stated.push(k.clone());
                }
            }
            // A loader's keys have their own switches under Loaders; its open options say nothing new.
            let loader = is_loader;
            stated.retain(|k| !loader || !k.pad && !k.key.is_empty());
            let named: Vec<(String, String)> = stated.iter().map(|k| (k.name.clone(), k.key.clone())).collect();
            let inside = crate::keys::inside(&p, &named);
            let off = r.parked_with(&p);
            let mine = switched_off.get(&test_key(&p));
            keys.extend(stated.into_iter().zip(inside).map(|(k, inside)| {
                let by_palm = mine.and_then(|m| m.get(&k.name)).filter(|(_, now)| *now == k.value && !k.flips);
                let back = k.flips || by_palm.is_some() || !k.home.is_empty();
                // What a script saves has no line to edit: such a key is switched on again only when Palm knows which.
                let script = !k.says.is_empty();
                KeyUse {
                    // One Palm switched off still says which key it had.
                    key: by_palm.map_or(k.key, |(was, _)| k.says.iter().find(|(v, _)| v == was).map(|(_, x)| x.clone()).or_else(|| crate::keys::named(was, k.pad)).unwrap_or_default()),
                    action: k.name,
                    origin: "settings",
                    file: file.clone(),
                    path: Some(p.clone()),
                    editable,
                    off: off || k.off || by_palm.is_some(),
                    inside,
                    pad: k.pad,
                    can: k.can && (editable || script && (!k.off || back)) && !off && !loader,
                    back,
                }
            }));
        }
        let base = bases.iter().find(|b| b.record.as_deref() == Some(r.id.as_str()));
        if let Some(b) = base {
            keys = with_menus(keys, menus(b));
        }
        // What the description says, for a mod whose settings state no key. A loader's README is
        // written for mod authors and names keys of other mods, so its menus above are the whole answer.
        let info = listed.iter().find(|m| m.uid == r.info.uid).unwrap_or(&r.info);
        let page = if base.is_none() { format!("{}\n{}", info.summary, s.readme_seen(info)) } else { String::new() };
        // The same for controller buttons, on their own: many settings files state only the key.
        if !keys.iter().any(|k| k.pad) {
            keys.extend(crate::keys::mentions_pad(&page).into_iter().take(TOLD).map(|(key, action)| KeyUse { key, action, origin: "text", pad: true, ..Default::default() }));
        }
        if !keys.iter().any(|k| !k.pad) {
            keys.extend(crate::keys::mentions(&page).into_iter().take(TOLD).map(|(key, action)| KeyUse { key, action, origin: "text", file: None, path: None, editable: false, off: false, inside: false, ..Default::default() }));
        }
        if !keys.is_empty() {
            let name = base.map_or(r.info.name.as_str(), |b| b.name);
            out.push(ModKeys { uid: r.info.uid.clone(), name: name.into(), record: Some(r.id.clone()), on: r.state() != library::State::Off && base.is_none_or(|b| b.enabled), keys, idle_file: None });
        }
    }
    // A loader put there by hand has no record, but its menus are there all the same.
    for b in bases.iter().filter(|b| b.present && b.record.is_none() && !b.menus.is_empty()) {
        out.push(ModKeys { uid: b.uid.into(), name: b.name.into(), record: None, on: b.enabled, keys: menus(b), idle_file: None });
    }
    // A mod in the game's folder states its keys in its settings there. Palm reads them; changing
    // them is for the mod's own program, which knows the file's own way of writing.
    for m in s.game_mods() {
        let keys: Vec<KeyUse> = m
            .settings
            .iter()
            .flat_map(|p| {
                let file = p.file_name().map(|n| n.to_string_lossy().into_owned());
                crate::keys::keyed_file(p).into_iter().map(move |(action, key)| KeyUse { key, action, origin: "settings", file: file.clone(), path: Some(p.clone()), editable: false, off: false, inside: false, ..Default::default() })
            })
            .collect();
        if !keys.is_empty() {
            let id = format!("{GAME}{}", m.name);
            out.push(ModKeys { uid: id.clone(), name: m.name.clone(), record: Some(id), on: true, keys, idle_file: None });
        }
    }
    // The runner's own keys: the ones built into it, and its keyboard and mouse controls.
    if let Some(r) = runner.as_ref().filter(|r| !r.custom) {
        let mut found = runnerkeys::list(r);
        // What the player chose in the runner's menu. The folder it wrote to last is the one in use.
        let set = s.titles(r).into_iter().map(|t| t.join("settings.ini")).filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p))).max();
        // A Suspect with suspect.toml no longer reads that file.
        if let Some(text) = set.filter(|_| r.name != runner::SUSPECT || !found.locked).and_then(|(_, p)| std::fs::read_to_string(p).ok()) {
            runnerkeys::chosen(&mut found.keys, &text);
        }
        let name = found.file.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
        let keys: Vec<KeyUse> = found
            .keys
            .into_iter()
            .map(|k| KeyUse {
                key: k.key,
                action: k.action,
                origin: if k.built_in { "runner" } else { "settings" },
                file: name.clone().filter(|_| !k.built_in),
                path: found.file.clone().filter(|_| !k.built_in),
                editable: !k.built_in && !found.locked,
                off: k.off,
                ..Default::default()
            })
            .collect();
        if !keys.is_empty() || found.idle {
            out.push(ModKeys { uid: RUNNER.into(), name: r.name.clone(), record: Some(RUNNER.into()), on: true, keys, idle_file: found.file.filter(|_| found.idle && !found.locked) });
        }
    }
    // The runner leads the list, then VISE, then ViceHook: their keys are the ones every mod has to live with.
    out.sort_by_key(|m| if m.uid == RUNNER { 0 } else if m.uid == foundation::VISE { 1 } else if m.uid == foundation::VICEHOOK { 2 } else { 3 });
    Ok(out)
}

/// Palm's own releases, newest first, with their notes.
#[tauri::command]
async fn palm_notes(s: Tauri<'_, App>, fresh: bool) -> Res<Vec<forge::Release>> {
    let palm = ModInfo { forge: "github".into(), repo: "signup098ezxs/Palm".into(), ..Default::default() };
    forge::releases(&s.net, &palm, fresh).await.map_err(text)
}

#[tauri::command(async)]
fn vodka_seen(s: Tauri<App>) -> Res<()> {
    let mut set = s.settings();
    set.seen_vodka = true;
    s.save_settings(set).map_err(text)
}

#[tauri::command(async)]
fn warnings_seen(s: Tauri<App>) -> Res<()> {
    let mut set = s.settings();
    set.seen_warnings = true;
    s.save_settings(set).map_err(text)
}

#[tauri::command(async)]
fn notes_seen(s: Tauri<App>) -> Res<()> {
    let mut set = s.settings();
    set.seen_notes = env!("CARGO_PKG_VERSION").into();
    s.save_settings(set).map_err(text)
}

fn test_key(exe: &Path) -> String {
    exe.to_string_lossy().to_lowercase()
}

/// The launcher known for Suspect. It can be anywhere, so an engine chosen by hand must not lose it.
fn suspect_launcher(set: &Settings) -> Option<PathBuf> {
    let all = set.runner_exe.iter().map(|e| (e, &set.launcher_exe)).chain(set.targets.iter().map(|t| (&t.exe, &t.launcher_exe)));
    all.filter(|(e, _)| runner::kind(e) == Some(runner::SUSPECT)).find_map(|(_, l)| l.clone())
}

/// A test build: what the user said, else what its version or folder name says. Only Vodka has a
/// test slot; the others have one card for every build.
fn is_test(set: &Settings, exe: &Path) -> bool {
    runner::kind(exe) == Some("Vodka")
        && set.test_runners.get(&test_key(exe)).copied().unwrap_or_else(|| runner::inspect(exe, None, None).map_or_else(|_| runner::is_test_build(exe, None), |r| r.test))
}

/// Set up Shadder, LMB, Suspect, Vodka Continued, Tequila or a custom folder, such as one with Vodka, without switching to it. One stable and one test build of each are
/// kept: a new one replaces the old of its kind and channel. `test` is the slot it was chosen for.
#[tauri::command(async)]
fn add_target(s: Tauri<App>, exe: PathBuf, test: Option<bool>) -> Res<Boot> {
    (|| -> Result<()> {
        let exe = runner::vodka_in(&exe).unwrap_or(exe);
        let (exe, launcher) = runner::picked(exe, &local())?;
        let r = runner::inspect(&exe, None, None)?;
        ensure!(["Vodka", runner::CONTINUED, runner::TEQUILA, "Shadder", runner::LMB, runner::SUSPECT].contains(&r.name.as_str()) || r.custom, "Palm supports Shadder, LMB, Suspect, Vodka Continued, Tequila and a custom folder here");
        let mut set = s.settings();
        let launcher = launcher.or_else(|| suspect_launcher(&set).filter(|_| r.name == runner::SUSPECT));
        if let Some(t) = test {
            set.test_runners.insert(test_key(&exe), t);
        }
        let chan = is_test(&set, &exe);
        let cur = set.runner_exe.as_ref().and_then(|e| runner::inspect(e, None, None).ok());
        let cur_same = set.runner_exe.as_ref().is_some_and(|e| is_test(&set, e) == chan);
        if cur.is_none_or(|c| c.name == r.name && cur_same) {
            // Takes the place of the current one of the same kind, or of none.
            if !set.runner_exe.as_ref().is_some_and(|e| runner::same_path(e, &exe)) {
                // It may already be in the list, set up for the other slot: it must not show twice.
                set.targets.retain(|t| !runner::same_path(&t.exe, &exe));
                (set.runner_exe, set.mods_dir, set.launcher_exe) = (Some(exe), None, None);
            }
            if launcher.is_some() {
                set.launcher_exe = launcher;
            }
        } else {
            // By name, so an old copy that is gone (Shadder v10 after updating to v11) is replaced too.
            let gone: Vec<PathBuf> = set.targets.iter().filter(|t| runner::kind(&t.exe) == Some(r.name.as_str()) && is_test(&set, &t.exe) == chan).map(|t| t.exe.clone()).collect();
            set.targets.retain(|t| !gone.contains(&t.exe));
            set.targets.push(Target { exe, launcher_exe: launcher, ..Default::default() });
        }
        s.save_settings(set)
    })()
    .map_err(text)?;
    Ok(boot_now(&s))
}

/// Move a runner between the stable and the test slot. One of its kind already there swaps
/// to the other slot, so neither drops out of sight.
#[tauri::command(async)]
fn set_runner_test(s: Tauri<App>, exe: PathBuf, test: bool) -> Res<Boot> {
    let mut set = s.settings();
    let kind = runner::kind(&exe);
    let all: Vec<PathBuf> = set.runner_exe.iter().cloned().chain(set.targets.iter().map(|t| t.exe.clone())).collect();
    for other in all.iter().filter(|e| !runner::same_path(e, &exe) && runner::kind(e) == kind) {
        if is_test(&set, other) == test {
            set.test_runners.insert(test_key(other), !test);
        }
    }
    set.test_runners.insert(test_key(&exe), test);
    s.save_settings(set).map_err(text)?;
    Ok(boot_now(&s))
}

#[tauri::command(async)]
fn forget_target(s: Tauri<App>, exe: PathBuf) -> Res<Boot> {
    let mut set = s.settings();
    set.targets.retain(|t| !runner::same_path(&t.exe, &exe));
    s.save_settings(set).map_err(text)?;
    Ok(boot_now(&s))
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Copied {
    id: String,
    name: String,
    /// Set when it replaced a version already there: undo restores that. Otherwise undo uninstalls it.
    undo_set: Option<String>,
    error: Option<String>,
}

impl App {
    fn two(&self, from: &Path, to: &Path) -> Result<(Runner, Runner)> {
        let (a, b) = (self.runner_at(from)?, self.runner_at(to)?);
        ensure!(!runner::same_path(&a.dir, &b.dir), "Choose two different runners");
        Ok((a, b))
    }
}

impl App {
    /// The old folder, the runner there while it still exists, the runner at the new place, and every record.
    fn moving(&self, from: &Path, to: &Path) -> Result<(PathBuf, Option<Runner>, Runner, Vec<Record>)> {
        let new = self.runner_at(to)?;
        let old = self.runner_at(from).ok();
        let old_dir = old.as_ref().map_or_else(|| from.parent().unwrap_or(from).to_path_buf(), |r| r.dir.clone());
        ensure!(!runner::same_path(&old_dir, &new.dir), "The runner is still in the same folder");
        Ok((old_dir, old, new, self.library.load()?))
    }
}

/// What taking the mods along from the runner's old folder would copy.
#[tauri::command(async)]
fn move_preview(s: Tauri<App>, from: PathBuf, to: PathBuf) -> Res<relocate::Preview> {
    (|| {
        let (old_dir, old, new, records) = s.moving(&from, &to)?;
        let controls = old.as_ref().and_then(runnerkeys::controls_file);
        let (items, missing) = relocate::plan(&old_dir, &new.dir, old.as_ref(), &records, controls.as_deref());
        Ok(relocate::preview(&items, missing, &relocate::going(&records, &old_dir, &new.dir), &old_dir))
    })()
    .map_err(text)
}

/// Take the mods along: copy the chosen parts into the runner's new folder and track them there.
/// The old folder is left as it is.
#[tauri::command]
async fn move_runner(app: AppHandle, from: PathBuf, to: PathBuf, parts: Vec<relocate::Part>) -> Res<Boot> {
    let tell = progress(&app);
    let handle = app.clone();
    work(app, "Moving the mods", move |s| {
        let (old_dir, old, new, records) = s.moving(&from, &to)?;
        ensure!(!new.running && !old.as_ref().is_some_and(|o| o.running), "{} is running. Close the game first.", new.name);
        ensure!(!s.data.join(MOVED).is_file(), "Undo or dismiss the last move first");
        s.keep_saves(&new, "Before moving the mods");
        let controls = old.as_ref().and_then(runnerkeys::controls_file);
        let (items, _) = relocate::plan(&old_dir, &new.dir, old.as_ref(), &records, controls.as_deref());
        let records = relocate::going(&records, &old_dir, &new.dir);
        let created = relocate::copy(&items, &parts, &new.dir, &tell)?;
        // A mod whose files were left behind stays tracked where they are.
        let part = |r: &Record| if relocate::is_loader(r) { relocate::Part::Loaders } else { relocate::Part::Mods };
        let before: Vec<Record> = records.iter().filter(|r| parts.contains(&part(r)) || (runner::kind(&to) == Some(runner::SUSPECT) && relocate::stays(r))).cloned().collect();
        let after: Vec<Record> = before.iter().map(|r| relocate::rehomed(r, &old_dir, &new.dir)).collect();
        if let Err(e) = s.library.put(&after) {
            relocate::remove(&created, &new.dir);
            return Err(e);
        }
        let was = s.settings();
        let mut set = was.clone();
        if set.runner_exe.as_deref().is_some_and(|e| runner::same_path(e, &from)) {
            set.runner_exe = Some(to.clone());
            set.mods_dir = set.mods_dir.take().map(|m| relocate::under(&m, &old_dir).map_or(m, |rel| new.dir.join(rel)));
        }
        set.targets.retain(|t| !runner::same_path(&t.exe, &to));
        // LMB's old files stay beside its other engine and are not offered again.
        set.move_skipped = Some(to.clone()).filter(|t| runner::kind(t) == Some(runner::LMB));
        s.save_settings(set)?;
        s.rehome_sets(&old_dir, &new.dir);
        say(&s.data, &format!("Moved {} mods from {} to {} ({} files copied)", before.len(), old_dir.display(), new.dir.display(), created.len()));
        let done = relocate::Done {
            from,
            to,
            from_dir: old_dir,
            to_dir: new.dir.clone(),
            name: new.name.clone(),
            version: new.version.clone(),
            mods: before.len(),
            copied: created.len(),
            created,
            before,
            runner_exe: was.runner_exe,
            mods_dir: was.mods_dir,
        };
        fsx::write_json(&s.data.join(MOVED), &done)
    })
    .await?;
    Ok(boot_now(&handle.state::<App>()))
}

/// Take the move back: the mods are tracked in the old folder again and what was copied is removed.
#[tauri::command]
async fn move_undo(app: AppHandle) -> Res<Boot> {
    let handle = app.clone();
    work(app, "Undoing the move", |s| {
        let file = s.data.join(MOVED);
        ensure!(file.is_file(), "There is no move to undo");
        let done: relocate::Done = fsx::read_json(&file)?;
        ensure!(done.from_dir.is_dir(), "The old folder is gone, so the move cannot be undone.");
        if let Ok(r) = s.runner_at(&done.to) {
            ensure!(!r.running, "{} is running. Close the game first.", r.name);
        }
        s.library.put(&done.before)?;
        relocate::take_back(&done);
        s.rehome_sets(&done.to_dir, &done.from_dir);
        let mut set = s.settings();
        if set.runner_exe.as_deref().is_some_and(|e| runner::same_path(e, &done.to)) && done.runner_exe.as_deref().is_some_and(|e| !runner::same_path(e, &done.to)) {
            set.runner_exe = done.runner_exe.clone();
            set.mods_dir = done.mods_dir.clone();
        }
        // The user just said no to it, so it is not offered again right away. LMB's engine does not load the mods
        // where they are now, and Palm lists none of them, so there the offer stays.
        set.move_skipped = Some(done.to.clone()).filter(|t| runner::kind(t) != Some(runner::LMB));
        s.save_settings(set)?;
        fs::remove_file(&file)?;
        say(&s.data, &format!("Undid the move to {}", done.to_dir.display()));
        Ok(())
    })
    .await?;
    Ok(boot_now(&handle.state::<App>()))
}

/// Name the runner's new save folder in the Americas Launcher's list.
#[tauri::command(async)]
fn share_saves(s: Tauri<App>) -> Res<Boot> {
    let found = shared_saves(Some(&s.idle_runner().map_err(text)?)).ok_or("The launcher's list of save folders is in order")?;
    relocate::share(&found).map_err(text)?;
    say(&s.data, &format!("Shared saves: the launcher's list names {} now, was {}", found.new.display(), found.old.display()));
    Ok(boot_now(&s))
}

/// Keep the move: it can no longer be undone and its notice goes.
#[tauri::command(async)]
fn move_keep(s: Tauri<App>) -> Boot {
    let _ = fs::remove_file(s.data.join(MOVED));
    boot_now(&s)
}

/// What copying every mod tracked in `from` into `to` would change.
#[tauri::command(async)]
fn copy_preview(s: Tauri<App>, from: PathBuf, to: PathBuf) -> Res<Vec<transfer::Item>> {
    (|| {
        let (a, b) = s.two(&from, &to)?;
        let all = s.library.load()?;
        let mine: Vec<Record> = all.iter().filter(|r| runner::same_path(&r.runner_dir, &a.dir)).cloned().collect();
        Ok(transfer::preview(&mine, &all, &a, &b))
    })()
    .map_err(text)
}

/// Install these mods from `from` into `to`, one at a time. A mod that fails is reported and the rest go on.
#[tauri::command]
async fn copy_mods(app: AppHandle, from: PathBuf, to: PathBuf, ids: Vec<String>) -> Res<Vec<Copied>> {
    let tell = progress(&app);
    work(app, "Copying mods", move |s| {
        let (a, b) = s.two(&from, &to)?;
        ensure!(!b.running, "{} is running. Close the game first.", b.name);
        s.keep_saves(&b, "Before copying mods");
        let mut recs: Vec<Record> =
            s.library.load()?.into_iter().filter(|r| ids.contains(&r.id) && runner::same_path(&r.runner_dir, &a.dir)).collect();
        recs.sort_by_key(|r| r.framework.is_none()); // VISE and ViceHook before the mods that use them
        let mut out = vec![];
        for rec in recs {
            let one = || -> Result<(String, Option<String>)> {
                if let Some(why) = transfer::refused(&rec, &b) {
                    bail!(why);
                }
                // Never undo an update made in the other runner.
                if let Some(v) = transfer::newer_there(&rec, &s.library.load()?, &b) {
                    bail!("{} already has a newer version ({v})", b.name);
                }
                let mut p = transfer::piece(&rec, &a);
                ensure!(!p.plan.files.is_empty(), "Nothing in it can be copied");
                let targets = library::targets(&b, &p.plan, None)?;
                let off: Vec<PathBuf> = p.off.iter().map(|&i| targets[i].clone()).collect();
                let dir = s.data.join("copying");
                let _ = fs::remove_dir_all(&dir);
                transfer::stage(&p, &dir)?;
                let all = s.library.load()?;
                let was = all.iter().any(|o| o.info.uid == rec.info.uid && runner::same_path(&o.runner_dir, &b.dir));
                library::share_hook(&mut p.plan, &dir, &b, &all, &rec.info.uid)?;
                let job = Install {
                    runner: &b,
                    game: None,
                    stage: &dir,
                    plan: &p.plan,
                    info: &rec.info,
                    version: rec.version.clone(),
                    asset: rec.asset.clone(),
                    report: rec.report.clone().unwrap_or_default(),
                    game_build: s.game_build(),
                };
                let new = s.library.install(job, &tell);
                let _ = fs::remove_dir_all(&dir);
                let new = new?;
                // Parts that are off in the source are off here too.
                for f in new.files.iter().filter(|f| off.contains(&f.path)) {
                    if let (Some(slot), Some((at, true))) = (f.slot, f.locate()) {
                        runner::toggle(&at, slot, false)?;
                    }
                }
                Ok((new.id, was.then_some(new.change)))
            };
            let name = rec.info.name.clone();
            out.push(match one() {
                Ok((id, undo_set)) => Copied { id, name, undo_set, error: None },
                Err(e) => Copied { id: rec.id.clone(), name, undo_set: None, error: Some(format!("{e:#}")) },
            });
        }
        let ok = out.iter().filter(|c| c.error.is_none()).count();
        say(&s.data, &format!("Copied {ok} of {} mods from {} to {}", out.len(), a.dir.display(), b.dir.display()));
        Ok(out)
    })
    .await
}

/// Take back a copy: uninstall what it added and restore what it updated. Returns what failed.
#[tauri::command]
async fn copy_undo(app: AppHandle, to: PathBuf, done: Vec<Copied>) -> Res<Vec<String>> {
    let tell = progress(&app);
    work(app, "Undoing the copy", move |s| {
        let b = s.runner_at(&to)?;
        ensure!(!b.running, "{} is running. Close the game first.", b.name);
        let mut failed = vec![];
        for c in done.iter().rev().filter(|c| c.error.is_none()) {
            let r = match &c.undo_set {
                Some(set) => s.library.restore(set, &tell),
                None => s.library.uninstall(&c.id, false, &tell).map(|_| ()),
            };
            if let Err(e) = r {
                failed.push(format!("{}: {e:#}", c.name));
            }
        }
        say(&s.data, &format!("Undid a copy into {}, {} failed", b.dir.display(), failed.len()));
        Ok(failed)
    })
    .await
}

/// Start the game through the user's launcher.
#[tauri::command(async)]
fn start_game(s: Tauri<App>) -> Res<()> {
    let r = s.idle_runner().map_err(text)?;
    let l = s.launcher(&r).ok_or("Choose your launcher in Settings first")?;
    s.refresh_keys_in_game(None);
    play::start(&l).map_err(text)?;
    say(&s.data, &format!("Started {}", l.name));
    Ok(())
}

#[derive(Serialize)]
pub struct SaveCopy {
    #[serde(flatten)]
    copy: saves::Listed,
    /// Whose saves these are, when that runner is still set up.
    runner: Option<String>,
}

#[tauri::command(async)]
fn save_list(s: Tauri<App>) -> Vec<SaveCopy> {
    let owners = s.save_owners();
    saves::listed(&s.save_store())
        .into_iter()
        .map(|copy| {
            let titles = copy.copy.titles();
            let runner = owners.iter().find(|(_, _, home)| titles.iter().any(|t| runner::same_path(t, home))).map(|(_, name, _)| name.clone());
            SaveCopy { copy, runner }
        })
        .collect()
}

/// Copy every runner's saves now. False when the newest copies are already the same.
#[tauri::command]
async fn save_now(app: AppHandle) -> Res<bool> {
    work(app, "Copying the saves", |s| {
        s.nothing_runs()?;
        let (mut found, mut new) = (false, false);
        for (exe, ..) in s.save_owners() {
            let r = s.runner_at(&exe)?;
            found |= s.titles(&r).iter().any(|t| t.join("saves").is_dir());
            new |= s.copy_saves(&r, "Saved by you", true)?.is_some();
        }
        ensure!(found, "Palm found no saves yet. Play and save once first.");
        Ok(new)
    })
    .await
}

#[tauri::command]
async fn save_restore(app: AppHandle, id: String, settings: bool) -> Res<()> {
    work(app, "Restoring the saves", move |s| {
        s.nothing_runs()?;
        let copy = saves::list(&s.save_store()).into_iter().find(|c| c.id == id).context("This copy no longer exists")?;
        // Not optional here: restoring must itself be possible to undo. The copy may belong to
        // another runner than the one in use, so its own folders are the ones to keep.
        let titles = copy.titles();
        let now = s.settings_with(&titles, copy.settings.clone());
        if settings {
            // Without saves there is no copy, and the present settings would be lost.
            ensure!(titles.iter().any(|t| saves::summary(t).is_some()), "Palm found no saves yet. Play and save once first.");
            saves::keep(&s.save_store(), &titles, &now, "Before restoring settings", true)?;
            saves::restore_settings(&s.save_store(), &id)?;
        } else {
            saves::keep(&s.save_store(), &titles, &now, "Before restoring a save", true)?;
            saves::restore(&s.save_store(), &id)?;
        }
        say(&s.data, &format!("Restored {} {id}", if settings { "settings" } else { "saves" }));
        Ok(())
    })
    .await
}

#[tauri::command]
async fn save_forget(app: AppHandle, id: String) -> Res<()> {
    work(app, "Deleting a save copy", move |s| saves::forget(&s.save_store(), &id)).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnerSaves {
    exe: PathBuf,
    name: String,
    saves: Option<saves::Summary>,
}

impl App {
    fn nothing_runs(&self) -> Result<()> {
        ensure!(!self.targets().iter().any(|t| t.running), "Close the game first.");
        Ok(())
    }
    /// Where a runner keeps its saves, even before the game has saved there once.
    fn save_home(&self, r: &Runner) -> Option<PathBuf> {
        if r.custom {
            return None;
        }
        self.titles(r).into_iter().next().or_else(|| Some(r.data_dir.clone().unwrap_or_else(|| local().join("larp").join("data")).join(saves::TITLE)))
    }
    /// Every saves folder with its runner. A stable and a test Vodka share one: it is listed
    /// once, under both names, so it is never imported onto itself.
    fn save_owners(&self) -> Vec<(PathBuf, String, PathBuf)> {
        let mut out: Vec<(PathBuf, String, PathBuf)> = vec![];
        for t in self.targets() {
            let Some(home) = self.runner_at(&t.exe).ok().and_then(|r| self.save_home(&r)) else { continue };
            match out.iter_mut().find(|(_, _, h)| runner::same_path(h, &home)) {
                Some(o) => o.1 = format!("{} + {}", o.1, t.name),
                None => out.push((t.exe, t.name, home)),
            }
        }
        out
    }
}

/// Saves in every runner set up, except a custom folder.
#[tauri::command(async)]
fn runner_saves(s: Tauri<App>) -> Vec<RunnerSaves> {
    s.save_owners().into_iter().map(|(exe, name, home)| RunnerSaves { exe, name, saves: saves::summary(&home) }).collect()
}

#[derive(Serialize)]
pub struct ModName {
    id: String,
    name: String,
}

/// Mods on in `from` that `to` does not have: a save made with them may need them.
#[tauri::command(async)]
fn saves_missing_mods(s: Tauri<App>, from: PathBuf, to: PathBuf) -> Res<Vec<ModName>> {
    (|| {
        let (a, b) = s.two(&from, &to)?;
        let all = s.library.load()?;
        let has = |uid: &str| all.iter().any(|o| o.info.uid == uid && runner::same_path(&o.runner_dir, &b.dir));
        Ok(all
            .iter()
            .filter(|r| runner::same_path(&r.runner_dir, &a.dir) && r.state() != library::State::Off && !has(&r.info.uid) && transfer::refused(r, &b).is_none())
            .map(|r| ModName { id: r.id.clone(), name: r.info.name.clone() })
            .collect())
    })()
    .map_err(text)
}

/// Replace `to`'s saves with a copy of `from`'s, after copying `to`'s saves to Palm's backups.
#[tauri::command]
async fn import_saves(app: AppHandle, from: PathBuf, to: PathBuf) -> Res<()> {
    work(app, "Importing saves", move |s| {
        let (a, b) = s.two(&from, &to)?;
        ensure!(!a.running && !b.running, "Close the game first.");
        let src = s.save_home(&a).context("This runner has no saves")?;
        let dst = s.save_home(&b).context("A custom folder has no saves")?;
        ensure!(!runner::same_path(&src, &dst), "{} and {} already share one saves folder", a.name, b.name);
        s.copy_saves(&b, &format!("Before importing saves from {}", a.name), true)?;
        fs::create_dir_all(&dst)?;
        saves::import(&src, &dst)?;
        say(&s.data, &format!("Imported saves from {} into {}", a.name, b.name));
        Ok(())
    })
    .await
}

#[derive(Serialize)]
pub struct SetInfo {
    name: String,
    /// What is on right now is exactly this set.
    active: bool,
    mods: Vec<String>,
}

#[derive(Serialize)]
pub struct ModSets {
    sets: Vec<SetInfo>,
    /// Everything was turned off and can be turned back on.
    paused: bool,
}

impl App {
    fn sets_file(&self) -> PathBuf {
        self.data.join("sets.json")
    }
    /// Mod sets name files by their place and modpacks the runner they were installed in, so they go along with a runner that moved. A failure never stops the move.
    fn rehome_sets(&self, old: &Path, new: &Path) {
        if let Err(e) = modpacks::rehome(&self.data, old, new) {
            self.say(&format!("The installed modpacks could not follow the runner: {e:#}"));
        }
        let go = || -> Result<()> {
            let file = self.sets_file();
            if !file.is_file() {
                return Ok(());
            }
            let mut all: Sets = fsx::read_json(&file)?;
            all.rehome(old, new);
            fsx::write_json(&file, &all)
        };
        if let Err(e) = go() {
            self.say(&format!("The mod sets could not follow the runner: {e:#}"));
        }
    }
}

#[tauri::command(async)]
fn mod_sets(s: Tauri<App>) -> Res<ModSets> {
    (|| -> Result<ModSets> {
        let all: Sets = fsx::read_json(&s.sets_file())?;
        let (r, records) = (s.runner()?, s.library.load()?);
        let is = |x: &sets::Set| r.as_ref().is_some_and(|r| sets::matches(r, &records, x).unwrap_or(false));
        let mine = |x: &sets::Set| r.as_ref().is_some_and(|r| sets::belongs(r, x));
        Ok(ModSets {
            paused: all.before.as_ref().is_some_and(mine),
            sets: all.sets.iter().filter(|(_, x)| mine(x)).map(|(n, x)| SetInfo { name: n.clone(), active: is(x), mods: r.as_ref().and_then(|r| sets::names(r, &records, x).ok()).unwrap_or_default() }).collect(),
        })
    })()
    .map_err(text)
}

/// `save`, `use`, `delete` or `rename` (to `to`) the named set; `off` turns everything off and `back` undoes that.
#[tauri::command]
async fn set_action(app: AppHandle, action: String, name: String, to: Option<String>) -> Res<()> {
    work(app, "Changing mod sets", move |s| {
        let mut all: Sets = fsx::read_json(&s.sets_file())?;
        let records = s.library.load()?;
        match action.as_str() {
            "save" => {
                let name = name.trim().to_string();
                ensure!(!name.is_empty() && name.chars().count() <= 40, "Give the set a name of up to 40 letters");
                let r = s.runner()?.context("Set up a runner first")?;
                all.sets.insert(name, sets::now(&r, &records)?);
            }
            "delete" => {
                all.sets.remove(&name);
            }
            "rename" => {
                let to = to.unwrap_or_default().trim().to_string();
                ensure!(!to.is_empty() && to.chars().count() <= 40, "Give the set a name of up to 40 letters");
                ensure!(to == name || !all.sets.contains_key(&to), "You already have a set with this name");
                let set = all.sets.remove(&name).context("This set no longer exists")?;
                all.sets.insert(to, set);
            }
            "use" | "off" | "back" => {
                let r = s.idle_runner()?;
                ensure!(all.hunt.as_ref().is_none_or(|h| !runner::same_path(&h.dir, &r.dir)), "Palm is searching for the mod that crashes the game. Finish or stop that first.");
                let want = match action.as_str() {
                    "use" => all.sets.get(&name).cloned().context("This set no longer exists")?,
                    "back" => all.before.clone().context("All mods are already back")?,
                    _ => Default::default(),
                };
                ensure!(sets::belongs(&r, &want), "That set was made for another runner. Switch to it first.");
                s.keep_saves(&r, "Before switching mods");
                let present = sets::now(&r, &records)?;
                if action == "off" {
                    // Written first: if Palm stops halfway, what was on is still known.
                    ensure!(present != Default::default(), "No mod is on that can be switched off");
                    ensure!(all.before.as_ref().is_none_or(|b| sets::belongs(&r, b)), "Mods on your other runner are still switched off. Turn them back on there first.");
                    all.before = Some(present);
                    fsx::write_json(&s.sets_file(), &all)?;
                    if let Err(e) = sets::apply(&r, &records, &want) {
                        all.before = None;
                        fsx::write_json(&s.sets_file(), &all)?;
                        return Err(e);
                    }
                } else {
                    sets::apply(&r, &records, &want)?;
                    all.before = None;
                }
                say(&s.data, &format!("Mod set: {action} {name}"));
            }
            _ => bail!("Unknown action"),
        }
        fsx::write_json(&s.sets_file(), &all)
    })
    .await
}

/// Where the search for a mod that crashes the game stands.
#[derive(Serialize)]
pub struct HuntView {
    /// `try`: play and say how it went. `found`, or `none`: it crashes without these mods too.
    state: &'static str,
    /// Which start of the game this is, and how many more there are at most, this one included.
    run: usize,
    left: u32,
    /// The mods under test that are on now.
    on: Vec<String>,
    all: usize,
    suspects: usize,
    found: Vec<String>,
    /// Loaders and mods without a switch, which stay on.
    fixed: Vec<String>,
}

fn hunt_view(h: &Hunt) -> HuntView {
    let mut v = HuntView { state: "none", run: h.answers.len() + 1, left: 0, on: vec![], all: h.len(), suspects: 0, found: vec![], fixed: h.fixed.clone() };
    match h.step() {
        Step::Try { on, suspects } => {
            v.state = "try";
            v.left = hunt::tries(suspects) + u32::from(h.answers.is_empty());
            v.on = h.names(&on);
            v.suspects = suspects;
        }
        Step::Found(i) => {
            v.state = "found";
            v.found = h.names(&[i]);
        }
        Step::NotThese => {}
    }
    v
}

#[tauri::command(async)]
fn hunt_state(s: Tauri<App>) -> Res<Option<HuntView>> {
    (|| -> Result<_> {
        let (all, r): (Sets, _) = (fsx::read_json(&s.sets_file())?, s.runner()?);
        Ok(all.hunt.filter(|h| r.is_some_and(|r| runner::same_path(&h.dir, &r.dir))).as_ref().map(hunt_view))
    })()
    .map_err(text)
}

impl App {
    /// For LMB, "later" is not "never", and what Palm noted itself stays.
    fn put_off(&self, new: &mut Settings, old: &Settings) {
        if new.move_skipped.as_deref().and_then(runner::kind) == Some(runner::LMB) {
            if new.move_skipped != old.move_skipped {
                *lock(&self.later) = new.move_skipped.take();
            }
            new.move_skipped = old.move_skipped.clone();
        }
    }
    /// Whether the user can still switch to the runner of this search.
    fn reachable(&self, h: &Hunt) -> bool {
        let s = self.settings();
        let mut all = s.runner_exe.iter().chain(s.targets.iter().map(|t| &t.exe));
        all.any(|e| runner::same_path(e, &h.exe)) && self.runner_at(&h.exe).is_ok()
    }
    /// Run under `change`. `start`, then `ran` or `crashed` after each try, `undo` for the last answer,
    /// `stop` to put everything back, or `done` to leave the found mod off.
    pub(crate) fn hunt_now(&self, action: &str) -> Result<()> {
        let file = self.sets_file();
        let mut all: Sets = fsx::read_json(&file)?;
        let (r, records) = (self.idle_runner()?, self.library.load()?);
        if action == "start" {
            if let Some(h) = all.hunt.take_if(|h| !runner::same_path(&h.dir, &r.dir) && !self.reachable(h)) {
                // No one can switch to that runner any more, as to LMB's older engine, so its search ends here.
                match self.runner_at(&h.exe) {
                    Ok(old) => sets::apply(&old, &records, &h.back(&old, &records)?)?,
                    Err(e) => self.say(&format!("The mods in {} could not be put back: {e:#}", h.dir.display())),
                }
                fsx::write_json(&file, &all)?;
            }
            let open = all.hunt.as_ref();
            ensure!(open.is_none_or(|h| !runner::same_path(&h.dir, &r.dir)), "Palm is already searching.");
            ensure!(open.is_none(), "A search on your other runner is still open. Switch to that runner and finish it first.");
            let h = Hunt::start(&r, &records)?;
            ensure!(!h.is_empty(), "No mod is on that can be switched off");
            self.keep_saves(&r, "Before switching mods");
            // Written first: if Palm stops halfway, what was on is still known.
            all.hunt = Some(h);
            fsx::write_json(&file, &all)?;
        }
        let h = all.hunt.as_mut().filter(|h| runner::same_path(&h.dir, &r.dir)).context("No search is open")?;
        let go = |h: &Hunt| sets::apply(&r, &records, &h.want(&r, &records)?);
        let was = h.answers.clone();
        let mut over = false;
        let done = match action {
            "start" => go(h),
            "ran" | "crashed" => {
                ensure!(matches!(h.step(), Step::Try { .. }), "The search is over already");
                if h.outdated(&r, &records)? {
                    sets::apply(&r, &records, &h.back(&r, &records)?)?;
                    let r = self.idle_runner()?;
                    let new = Hunt::start(&r, &records)?;
                    sets::apply(&r, &records, &new.want(&r, &records)?)?;
                    *h = new;
                    fsx::write_json(&file, &all)?;
                    bail!("Your mods changed since the search began, so Palm started it over. Start the game once more.");
                }
                if !sets::matches(&r, &records, &h.want(&r, &records)?)? {
                    go(h)?;
                    bail!("Your mods were switched since this try, so it does not count. Palm has set them up again. Start the game once more.");
                }
                h.answers.push(action == "crashed");
                go(h)
            }
            "undo" => {
                h.answers.pop();
                go(h)
            }
            "stop" | "done" => {
                ensure!(action == "stop" || matches!(h.step(), Step::Found(_)), "No mod is found yet");
                over = true;
                let end = if action == "stop" { h.back(&r, &records)? } else { h.want(&r, &records)? };
                sets::apply(&r, &records, &end)
            }
            _ => bail!("Unknown action"),
        };
        if let Err(e) = done {
            // The files are as before, so the answers must be too.
            h.answers = was;
            if action == "start" {
                all.hunt = None;
                fsx::write_json(&file, &all)?;
            }
            return Err(e);
        }
        self.say(&format!("Search for a crashing mod: {action}, {} answers", h.answers.len()));
        if over {
            all.hunt = None;
        }
        fsx::write_json(&file, &all)
    }
}

#[tauri::command]
async fn hunt_action(app: AppHandle, action: String) -> Res<()> {
    work(app, "Searching for the crashing mod", move |s| s.hunt_now(&action)).await
}

#[derive(Serialize)]
pub struct Suspect {
    /// The installed mod, when Palm manages it.
    id: Option<String>,
    name: String,
    on: bool,
}

#[derive(Serialize)]
pub struct CrashInfo {
    at: u64,
    /// Mods with a file in the crash report, the one nearest the fault first.
    named: Vec<Suspect>,
    /// The mod installed or updated last before the crash.
    newest: Option<Suspect>,
    /// Libraries in it that are no mod Palm knows here, such as one removed since, and whether each still lies beside the runner.
    strangers: Vec<(String, bool)>,
    /// The game's own files are the likely cause.
    incomplete: bool,
    /// What changed since the game last ran without a crash; null when Palm saw no such session.
    since: Option<good::Since>,
}

/// The last session and the latest save. What is not known is left out. Times are Unix seconds.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Played {
    running: bool,
    /// When the session started, and when it ended or was last seen.
    start: Option<u64>,
    at: Option<u64>,
    /// The end was not seen, so it lasted at least this long.
    at_least: bool,
    /// The game was saved after Palm closed, maybe in a later session: what Palm saw ends here.
    seen: Option<u64>,
    runner: Option<String>,
    save: Option<saves::Slot>,
}

/// `save` comes with the runners that keep it. Two that share a folder do not tell which one was played.
fn played(session: Option<sessions::Session>, save: Option<(String, saves::Slot)>) -> Played {
    let saved = save.as_ref().and_then(|(_, s)| chrono::DateTime::parse_from_rfc3339(s.at.as_deref()?).ok()).map(|t| t.timestamp() as u64);
    match session {
        // The game saved well after that session ended, so it was played again without Palm or a log noticing.
        Some(s) if s.live || saved.is_none_or(|t| t <= s.end + 60) => {
            Played { running: s.live, start: Some(s.start), at: Some(s.end), at_least: !s.live && !s.whole, seen: None, runner: Some(s.name), save: save.map(|(_, s)| s) }
        }
        s => {
            // Palm closed during that session. The save may belong to it or to a later one, so only what Palm saw is told.
            let cut = s.filter(|s| !s.whole);
            let (runner, save) = save.unzip();
            Played { running: false, start: cut.as_ref().map(|s| s.start), at: saved, at_least: false, seen: cut.map(|s| s.end), runner: runner.filter(|r| saved.is_some() && !r.contains(" + ")), save }
        }
    }
}

#[tauri::command(async)]
fn last_played(s: Tauri<App>) -> Played {
    let newest = s.save_owners().into_iter().filter_map(|(_, name, home)| Some((name, saves::slots(&home.join("saves")).into_iter().next()?)));
    played(sessions::load(&s.data), newest.max_by(|a, b| a.1.at.cmp(&b.1.at)))
}

/// Keep the record of the last session for as long as Palm is open.
fn watch_sessions(app: &AppHandle) {
    let s = app.state::<App>();
    let mut last = sessions::load(&s.data);
    let (mut watched, mut written) = (false, 0);
    loop {
        let (seen, now) = (sessions::running(), crate::net::unix());
        let mut next = sessions::step(last.clone(), seen, now, watched);
        // What was played while Palm was closed. A log is complete only once the game has ended.
        if !watched && !next.as_ref().is_some_and(|n| n.live) {
            let mut logs: Vec<_> = s.targets().iter().filter_map(|t| if runner::kind(&t.exe) == Some(runner::SUSPECT) { sessions::suspect(&t.exe) } else { sessions::lmb(&t.exe) }).collect();
            let like_vodka = s.targets().into_iter().map(|t| t.exe).filter(|e| runner::kind(e).and_then(runner::own_launcher).is_some());
            logs.extend(like_vodka.chain([PathBuf::new()]).filter_map(|e| sessions::vodka(&launcher(&e)?.path.parent()?.join("logs/launcher.log"))));
            next = sessions::later(next, logs);
        }
        let first = !watched;
        watched = true;
        let turned = next.as_ref().map(|n| (n.start, n.live)) != last.as_ref().map(|l| (l.start, l.live)) || next.as_ref().is_some_and(|n| !n.live && last.as_ref() != Some(n));
        if let Some(n) = next.as_ref().filter(|n| turned || (n.live && now >= written + 60)) {
            if let Err(e) = sessions::store(&s.data, n) {
                say(&s.data, &format!("Could not save the last session: {e:#}"));
            }
            written = now;
        }
        if let Some(n) = next.as_ref().filter(|n| turned && !n.live)
            && let Err(e) = s.note_good(n)
        {
            say(&s.data, &format!("Could not remember the mods of the last session: {e:#}"));
        }
        if turned {
            let _ = app.emit("played", ());
        }
        // The game has just ended, or may have crashed while Palm was closed.
        let live = next.as_ref().is_some_and(|n| n.live);
        if !live && (turned || first) {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { report::send_crash(&app.state::<App>()).await });
        }
        last = next;
        std::thread::sleep(sessions::EVERY);
    }
}

/// The last game crash, from Vodka's own report, unless it was dismissed.
#[tauri::command(async)]
fn last_crash(s: Tauri<App>) -> Res<Option<CrashInfo>> {
    s.with_env(|env| {
        let Some(r) = env.runner else { return Ok(None) };
        let Some(c) = saves::last_crash(&s.titles(r)).filter(|c| c.at > s.settings().seen_crash) else { return Ok(None) };
        let suspect = |r: &Record| Suspect { id: Some(r.id.clone()), name: r.info.name.clone(), on: r.state() != library::State::Off };
        let (mut named, mut strangers): (Vec<Suspect>, Vec<(String, bool)>) = (vec![], vec![]);
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("System32");
        for file in &c.files {
            // A name with spaces is cut at the last one in the report.
            let is = |n: &str| n.eq_ignore_ascii_case(file) || n.to_lowercase().ends_with(&format!(" {}", file.to_lowercase()));
            let Some(f) = env.found.iter().find(|f| is(&f.name)) else {
                // A mod can also put its library beside the runner, where no list of mods looks.
                match env.records.iter().find(|r| r.files.iter().any(|f| f.path.file_name().is_some_and(|n| is(&n.to_string_lossy())))) {
                    Some(r) if !named.iter().any(|n| n.name == r.info.name) => named.push(suspect(r)),
                    None if saves::may_be_a_mod(file, &system) => strangers.push((file.clone(), r.dir.join(file).is_file())),
                    _ => {}
                }
                continue;
            };
            let x = match env.records.iter().find(|r| r.owns(&f.path)) {
                Some(r) => suspect(r),
                None => Suspect { id: None, name: f.name.clone(), on: f.enabled },
            };
            if !named.iter().any(|n| n.name == x.name) {
                named.push(x);
            }
        }
        let crashed = chrono::DateTime::from_timestamp(c.at as i64, 0).unwrap_or_default().to_rfc3339();
        let newest = env.records.iter().filter(|r| !r.adopted && r.updated_at < crashed).max_by(|a, b| a.updated_at.cmp(&b.updated_at)).map(suspect);
        let since = good::since(&s.data, &s.library, &r.dir, env.records, c.at);
        Ok(Some(CrashInfo { at: c.at, named, newest, strangers, incomplete: c.incomplete, since }))
    })
    .map_err(text)
}

/// Undo what changed since the game last ran without a crash.
#[tauri::command]
async fn undo_since(app: AppHandle) -> Res<()> {
    let tell = progress(&app);
    work(app, "Undoing changes", move |s| {
        let r = s.idle_runner()?;
        ensure!(!s.hunting(&r.dir)?, "Palm is searching for the mod that crashes the game. Finish or stop that first.");
        let crash = saves::last_crash(&s.titles(&r)).context("There is nothing to undo any more")?;
        let since = good::since(&s.data, &s.library, &r.dir, &s.library.load()?, crash.at).unwrap_or_default();
        ensure!(since.mods.iter().any(|c| c.undo), "There is nothing to undo any more");
        s.keep_saves(&r, "Before switching mods");
        s.say(&format!("Undoing {} changes since the game last ran well", since.mods.len()));
        good::undo(&s.library, &since.mods, &tell)
    })
    .await
}

impl App {
    /// Whether the search for a crashing mod is open in this runner's folder.
    fn hunting(&self, dir: &Path) -> Result<bool> {
        let all: Sets = fsx::read_json(&self.sets_file())?;
        Ok(all.hunt.is_some_and(|h| runner::same_path(&h.dir, dir)))
    }
    /// After a session without a crash, its mods are remembered as working.
    fn note_good(&self, session: &sessions::Session) -> Result<()> {
        let r = self.runner_at(&session.exe)?;
        // During a search most mods are off, so it says little about the others.
        if !good::ran_well(session, saves::last_crash(&self.titles(&r)).map(|c| c.at)) || self.hunting(&r.dir)? {
            return Ok(());
        }
        good::note(&self.data, &r.dir, &self.library.load()?, session.end)
    }
}

const OPTIONS_MOST: u64 = 512 << 10;

impl App {
    fn option_file(&self, id: &str, path: &Path) -> Result<String> {
        if id == RUNNER {
            // The runner has one settings file Palm edits: its keyboard and mouse controls.
            let r = self.runner()?.context("Set up a runner first")?;
            ensure!(runnerkeys::controls_file(&r).is_some_and(|f| runner::same_path(path, &f)), "That is not a settings file of the runner");
        } else if let Some(name) = id.strip_prefix(GAME) {
            // A mod in the game's folder: the settings files Palm found for it there.
            let found = self.game_mods().into_iter().find(|m| m.name == name).context("This mod is no longer in the game's folder")?;
            ensure!(found.settings.iter().any(|p| runner::same_path(p, path)), "That is not a settings file of this mod");
        } else {
            let rec = self.library.load()?.into_iter().find(|r| r.id == id).context("This mod is no longer installed")?;
            let there = self.options_of(&rec).iter().any(|p| p == path);
            // An option only the README names is written out at its default, so it can be changed like any other.
            if let Some((_, keys)) = self.documented_keys(&rec).into_iter().find(|(p, _)| p == path && (there || !p.exists())) {
                let text = if there { fs::read_to_string(path).context("Palm can only edit plain UTF-8 text")? } else { String::new() };
                ensure!(text.len() as u64 <= OPTIONS_MOST, "This file is too large to edit in Palm");
                return Ok(crate::keys::completed(&text, &path.file_stem().unwrap_or_default().to_string_lossy(), &keys));
            }
            ensure!(there, "That is not a settings file of this mod");
        }
        ensure!(fs::metadata(path)?.len() <= OPTIONS_MOST, "This file is too large to edit in Palm");
        fs::read_to_string(path).context("Palm can only edit plain UTF-8 text")
    }
}

#[tauri::command(async)]
fn options_list(s: Tauri<App>, id: String) -> Res<Vec<PathBuf>> {
    let rec = s.library.load().map_err(text)?.into_iter().find(|r| r.id == id);
    Ok(rec.map(|r| s.options_of(&r)).unwrap_or_default())
}

#[tauri::command(async)]
fn options_read(s: Tauri<App>, id: String, path: PathBuf) -> Res<String> {
    s.option_file(&id, &path).map_err(text)
}

/// `was` is the text the user started from, so a change the mod made meanwhile is not lost.
#[tauri::command]
async fn options_write(app: AppHandle, id: String, path: PathBuf, was: String, now: String) -> Res<()> {
    work(app, "Saving mod settings", move |s| {
        ensure!(s.option_file(&id, &path)? == was, "The file changed while you were editing. Close this and open it again.");
        ensure!(now.len() as u64 <= OPTIONS_MOST, "This file is too large to edit in Palm");
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) && serde_json::from_str::<serde_json::Value>(&was).is_ok() {
            serde_json::from_str::<serde_json::Value>(&now).context("This is no longer valid JSON, so it was not saved")?;
        }
        fsx::write_atomic(&path, now.as_bytes())
    })
    .await
}

/// New files in the browser's download folder that may be the mod the user is getting.
#[tauri::command(async)]
fn browser_files(app: AppHandle, uid: String, since: u64) -> Res<Vec<browser::Found>> {
    let s = app.state::<App>();
    // Only a test build looks elsewhere.
    let test = std::env::var_os("PALM_DOWNLOADS").filter(|_| cfg!(debug_assertions)).map(PathBuf::from);
    let dir = test.map_or_else(|| app.path().download_dir().map_err(|e| e.to_string()), Ok)?;
    Ok(browser::arrived(&dir, since, &s.find(&uid).map_err(text)?))
}

#[tauri::command(async)]
fn backups(s: Tauri<App>) -> Vec<BackupSet> {
    s.library.store.sets()
}

#[tauri::command]
async fn restore_backup(app: AppHandle, id: String) -> Res<()> {
    let tell = progress(&app);
    work(app, "Restore", move |s| {
        s.idle_runner()?;
        s.library.restore(&id, &tell)
    })
    .await
}

#[tauri::command]
async fn purge_backups(app: AppHandle, days: u32) -> Res<usize> {
    work(app, "Deleting backups", move |s| s.library.purge(i64::from(days))).await
}

#[tauri::command(async)]
fn log_tail(s: Tauri<App>) -> String {
    s.log_tail(300).join("\n")
}

impl App {
    pub(crate) fn log_tail(&self, n: usize) -> Vec<String> {
        let all = fs::read_to_string(self.data.join("palm.log")).unwrap_or_default();
        let lines: Vec<_> = all.lines().map(str::to_owned).collect();
        lines[lines.len().saturating_sub(n)..].to_vec()
    }
}

/// The user's profile folder as `%USERPROFILE%`, so a text that leaves the app holds no name.
pub(crate) fn scrub(text: &str) -> String {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    if home.is_empty() { text.into() } else { text.replace(&home, "%USERPROFILE%") }
}

/// Plain text for bug reports. The user's profile folder is shortened so it holds no name.
#[tauri::command(async)]
fn diagnostics(s: Tauri<App>) -> String {
    diagnostics_now(&s)
}

pub(crate) fn diagnostics_now(s: &App) -> String {
    use std::fmt::Write;
    let b = boot_now(s);
    let mut o = format!("Palm {}\n", b.version);
    let show = |p: &Option<PathBuf>| p.as_ref().map_or("not set".into(), |p| p.display().to_string());
    let _ = writeln!(o, "Runner: {} {}", show(&b.settings.runner_exe), b.runner_error.unwrap_or_default());
    let _ = writeln!(o, "Extra mods folder: {}", show(&b.settings.mods_dir));
    let _ = writeln!(o, "Game: {} build {} {}", show(&b.settings.game_dir), b.game_build.as_deref().unwrap_or("unknown"), b.game_error.unwrap_or_default());
    if let Some(r) = &b.runner {
        let _ = writeln!(o, "Runner version: {}, running: {}, native mods off: {}", r.version.as_deref().unwrap_or("unknown"), r.running, r.native_disabled.is_some());
        match &r.vise {
            Some(v) => {
                let _ = writeln!(o, "VISE: {} enabled: {}", v.version.as_deref().unwrap_or("unknown version"), v.enabled);
            }
            None => o.push_str("VISE: not installed\n"),
        }
        for f in runner::scan(r) {
            let _ = writeln!(o, "  {:?} {} {}", f.slot, f.name, if f.enabled { "on" } else { "off" });
        }
    }
    match s.library.load() {
        Ok(rs) => {
            for r in rs {
                let _ = writeln!(o, "Installed: {} {} {:?}", r.info.name, r.version.as_deref().unwrap_or(""), r.state());
            }
        }
        Err(e) => {
            let _ = writeln!(o, "Installed list: {e:#}");
        }
    }
    scrub(&o)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubState {
    login: Option<String>,
    /// "Sign in with GitHub" works: the OAuth app's client id is set.
    device: bool,
    /// GitHub turned the saved sign-in down and Palm signed out by itself.
    dropped: bool,
}

fn github_now(s: &App) -> GitHubState {
    GitHubState { login: s.net.login(), device: !signin::GITHUB_CLIENT_ID.is_empty(), dropped: s.net.dropped.load(std::sync::atomic::Ordering::SeqCst) }
}

#[tauri::command(async)]
fn github_state(s: Tauri<App>) -> GitHubState {
    github_now(&s)
}

#[tauri::command]
async fn github_sign_in(s: Tauri<'_, App>, token: String) -> Res<GitHubState> {
    let login = s.net.sign_in(&token).await.map_err(text)?;
    say(&s.data, &format!("Signed in to GitHub as {login}"));
    Ok(github_now(&s))
}

#[tauri::command(async)]
fn github_sign_out(s: Tauri<App>) -> Res<GitHubState> {
    *lock(&s.device) = None;
    s.net.sign_out().map_err(text)?;
    s.net.dropped.store(false, std::sync::atomic::Ordering::SeqCst);
    say(&s.data, "Signed out of GitHub");
    Ok(github_now(&s))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCode {
    user_code: String,
    uri: String,
}

/// Start "Sign in with GitHub": the interface shows the code and opens GitHub's page.
#[tauri::command]
async fn github_device_start(s: Tauri<'_, App>) -> Res<DeviceCode> {
    let d = s.net.device_start().await.map_err(text)?;
    let code = DeviceCode { user_code: d.user_code.clone(), uri: d.verification_uri.clone() };
    *lock(&s.device) = Some(d);
    Ok(code)
}

/// Wait until the code was entered on GitHub, or the sign-in was cancelled or expired.
#[tauri::command]
async fn github_device_wait(s: Tauri<'_, App>) -> Res<GitHubState> {
    let d = lock(&s.device).clone().ok_or("Start the sign-in again.")?;
    let same = || lock(&s.device).as_ref().is_some_and(|x| x.device_code == d.device_code);
    let got = s.net.device_wait(&d, || !same()).await;
    if same() {
        *lock(&s.device) = None;
    }
    let login = got.map_err(text)?;
    say(&s.data, &format!("Signed in to GitHub as {login}"));
    Ok(github_now(&s))
}

#[tauri::command(async)]
fn github_device_cancel(s: Tauri<App>) {
    *lock(&s.device) = None;
}

/// An install that failed, or whose check found something worth asking about.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Problem {
    pub at: String,
    pub uid: String,
    pub name: String,
    pub version: Option<String>,
    pub source: String,
    pub page: String,
    pub error: Option<String>,
    /// Warnings and conflicts only.
    pub findings: Vec<compat::Finding>,
}

/// Palm up to 0.9.2 took a mod that Windows Security flagged off Discover. The user decides about
/// such a mod in Windows Security, so it comes back.
fn relist(facts: &mut Facts, problems: &[Problem]) -> bool {
    let mut any = false;
    for p in problems.iter().filter(|p| p.version.is_some() && p.error.as_ref().is_some_and(|e| e.starts_with("Windows Security flagged"))) {
        if let Some(f) = facts.get_mut(&p.uid).filter(|f| f.bad == p.version) {
            (f.files, f.bad) = (Some(true), None);
            any = true;
        }
    }
    any
}

/// Kept in a file, not in memory: the window and an agent's `palm --mcp` are two processes.
const PROBLEMS_KEPT: usize = 5;

impl App {
    fn note_problem(&self, info: &ModInfo, version: Option<String>, error: Option<String>, report: &Report) {
        let path = self.data.join("problems.json");
        let mut all: Vec<Problem> = fsx::read_json(&path).unwrap_or_default();
        all.push(Problem {
            at: chrono::Utc::now().to_rfc3339(),
            uid: info.uid.clone(),
            name: info.name.clone(),
            version,
            source: info.source.clone(),
            page: info.page.clone(),
            error: error.map(|e| scrub(&e)),
            findings: report.findings.iter().filter(|f| f.level >= Level::Warn).cloned().collect(),
        });
        let extra = all.len().saturating_sub(PROBLEMS_KEPT);
        all.drain(..extra);
        let _ = fsx::write_json(&path, &all);
    }

    /// The last install problems, newest first.
    pub(crate) fn problems(&self) -> Vec<Problem> {
        let mut all: Vec<Problem> = fsx::read_json(&self.data.join("problems.json")).unwrap_or_default();
        all.reverse();
        all
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiContext {
    diagnostics: String,
    log: Vec<String>,
    problems: Vec<Problem>,
}

/// What "Ask an AI" puts in its request: the diagnostics text, the last log lines and install
/// problems, all with the user's folder name left out. Nothing here is sent anywhere.
#[tauri::command(async)]
fn ai_context(s: Tauri<App>) -> AiContext {
    AiContext { diagnostics: diagnostics_now(&s), log: s.log_tail(40).iter().map(|l| scrub(l)).collect(), problems: s.problems() }
}

#[tauri::command(async)]
fn clear_cache(s: Tauri<App>) -> Res<()> {
    s.net.clear().map_err(text)
}

/// Only an installed copy can replace itself; a bare palm.exe has no uninstaller beside it.
pub(crate) fn is_installed() -> bool {
    std::env::current_exe().is_ok_and(|e| e.with_file_name("uninstall.exe").is_file())
}

/// Whether this Palm is older than the oldest one its newest release still allows. The release workflow notes that
/// one in latest.json: the release before the newest.
fn too_old(have: &str, newest: &str, latest: &serde_json::Value) -> bool {
    let v = runner::semver;
    // One above the newest is a mistake, and would lock out the newest too.
    latest["oldest"].as_str().is_some_and(|o| v(have) < v(o) && v(o) <= v(newest))
}

#[derive(Serialize)]
struct PalmUpdate {
    version: String,
    /// This Palm is too old and must be updated before it is used.
    must: bool,
    installed: bool,
    /// Palm already handed this version to the installer and is still the old one.
    failed: bool,
}

const UPDATE_STOPPED: &str = "The update of Palm did not go through. Windows or a security program may have blocked the installer. Look in its history, then try again, or download the installer and run it yourself.";

/// Holds the version Palm last handed to the installer. Without it, an installer that something blocks would close
/// Palm again at every start.
fn update_tried(data: &Path) -> PathBuf {
    data.join("update-tried.txt")
}

fn update_failed(data: &Path, version: &str) -> bool {
    fs::read_to_string(update_tried(data)).is_ok_and(|v| v.trim() == version)
}

/// Windows says "access denied" (5) or "contains a virus" (225) when it or a security program stops the installer.
fn update_error(e: tauri_plugin_updater::Error) -> anyhow::Error {
    match &e {
        tauri_plugin_updater::Error::Io(io) if matches!(io.raw_os_error(), Some(5 | 225)) => anyhow::anyhow!(UPDATE_STOPPED),
        _ => e.into(),
    }
}

/// The newest Palm version, when it is newer than this one.
#[tauri::command]
async fn app_update(app: AppHandle) -> Res<Option<PalmUpdate>> {
    let found = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| format!("Could not check for a new version: {e}"))?;
    let found = found.map(|u| PalmUpdate { must: too_old(&u.current_version, &u.version, &u.raw_json), failed: update_failed(&app.state::<App>().data, &u.version), version: u.version, installed: is_installed() });
    if !is_installed() && !found.as_ref().is_some_and(|u| u.must) {
        return Err("This copy of Palm was not installed, so it cannot update itself. Run the installer once.".into());
    }
    Ok(found)
}

/// Download the new version, check its signature, then hand over to the installer, which
/// closes Palm and starts it again. Never begins while mod files are being changed.
/// The folder this Palm runs from, when Windows has another one noted for it. The installer goes by that note, so it
/// would update the other copy, and the old one would open again the next time.
fn other_folder(noted: Option<&Path>, exe: &Path) -> Option<PathBuf> {
    let here = exe.parent()?;
    (!noted.is_some_and(|n| runner::same_path(n, here))).then(|| here.to_path_buf())
}

/// The folder in Windows' list of installed programs, where the installer looks too.
fn noted_folder() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let mut buf = [0u16; 1024];
    let mut len = size_of_val(&buf) as u32;
    // SAFETY: both names end in a zero, and `len` is the size of `buf` in bytes.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Palm").as_ptr(),
            wide("UninstallString").as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    let text = String::from_utf16_lossy(buf.get(..(len as usize / 2).checked_sub(1)?)?);
    (code == 0).then(|| Path::new(text.trim_matches('"')).parent().map(Path::to_path_buf))?
}

#[tauri::command]
async fn app_update_install(app: AppHandle) -> Res<()> {
    let fail = |e: tauri_plugin_updater::Error| format!("The update failed: {e}");
    let mut updater = app.updater_builder();
    if let Some(dir) = std::env::current_exe().ok().and_then(|exe| other_folder(noted_folder().as_deref(), &exe)) {
        // Last and without quotes, also with spaces in it: that is how NSIS reads it.
        updater = updater.installer_arg(format!("/D={}", dir.display()));
    }
    let Some(update) = updater.build().map_err(fail)?.check().await.map_err(fail)? else { return Ok(()) };
    let bytes = update.download(|_, _| {}, || {}).await.map_err(fail)?;
    work(app, "Updating Palm", move |s| {
        say(&s.data, &format!("Updating Palm to {}", update.version));
        let _ = fs::write(update_tried(&s.data), &update.version);
        update.install(bytes).map_err(update_error)
    })
    .await
}

/// Close Palm and start it again, for example after a change that only a fresh start picks up.
/// Refused while files are being changed.
#[tauri::command]
fn restart_app(app: AppHandle) -> Res<()> {
    let s = app.state::<App>();
    let _held = s.claim(false).map_err(text)?;
    say(&s.data, "Restarting on request");
    if let Some(w) = app.get_webview_window("main") {
        keep_size(&w, &s.data.join("window.json"));
    }
    app.restart()
}

#[tauri::command(async)]
pub(crate) fn open_url(url: String) -> Res<()> {
    let u = reqwest::Url::parse(&url).map_err(|_| "Not a web address")?;
    if u.scheme() != "https" {
        return Err("Palm only opens secure web links.".into());
    }
    std::process::Command::new("rundll32.exe").arg("url.dll,FileProtocolHandler").arg(u.as_str()).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Windows Security's list of blocked files, where the user decides about a blocked download.
#[tauri::command(async)]
fn open_protection_history() -> Res<()> {
    std::process::Command::new("explorer.exe").arg("windowsdefender://threat/").spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Show a file in Explorer, or open a folder. Never opens a file itself.
#[tauri::command(async)]
fn reveal(path: PathBuf) -> Res<()> {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new("explorer.exe");
    if path.is_dir() {
        cmd.arg(&path);
    } else if path.exists() {
        // Explorer reads its own command line and wants the quotes exactly here.
        cmd.raw_arg(format!("/select,\"{}\"", path.display()));
    } else {
        return Err(format!("{} is no longer there", path.display()));
    }
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// How long a saved picture is shown before its host is asked again.
const PICTURE_DAYS: u64 = 7 * 86_400;

fn picture_kind(b: &[u8]) -> Result<&'static str> {
    Ok(match b.get(..12).context("Empty picture")? {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, ..] => "image/jpeg",
        [b'G', b'I', b'F', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => "image/webp",
        // A drawing. Inside a picture element it runs no scripts and loads nothing.
        _ if b[..b.len().min(4096)].windows(4).any(|w| w == b"<svg") => "image/svg+xml",
        _ => return Err(anyhow!("Not a picture")),
    })
}

/// Thumbnails go through the same cache as everything else. Only plain pictures pass.
async fn thumb(net: &Net, url: &str) -> Result<Vec<u8>> {
    let u = reqwest::Url::parse(url)?;
    ensure!(u.scheme() == "https" && u.host_str().is_some_and(|h| IMAGE_HOSTS.contains(&h)), "Host not allowed");
    let b = net.get(u.as_str(), PICTURE_DAYS, 12 << 20, false).await?.bytes;
    picture_kind(&b)?;
    Ok(b)
}

/// The same picture for a list: a copy as wide as asked, made once and kept, or the picture itself when it needs
/// none. False when a better one is on its way: a moving picture takes seconds, so until then the author's own shows.
async fn small_thumb(net: &Net, url: &str, width: u32) -> Result<(Vec<u8>, bool)> {
    // Full pictures take much memory while they are open.
    static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
    static MOVING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    static UNDER_WAY: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);
    ensure!(crate::small::WIDTHS.contains(&width), "Not a width Palm shows");
    // Written the way the cache knows it.
    let url = reqwest::Url::parse(url)?.to_string();
    let url = url.as_str();
    let (file, good) = net.small_copy(url, width);
    // The usual case: the author's picture, often many times the size, is not even read.
    if good && net.recent(url, PICTURE_DAYS) && let Ok(b) = fs::read(&file) {
        return Ok((b, true));
    }
    let full = match net.wider_copy(url, width).filter(|_| net.recent(url, PICTURE_DAYS)) {
        // A moving one is served as it is: making it narrower takes seconds.
        Some(b) if crate::small::moves(&b) => return Ok((b, true)),
        Some(b) => b,
        None => thumb(net, url).await?,
    };
    if net.small_copy(url, width).1 && let Ok(b) = fs::read(&file) {
        return Ok((b, true));
    }
    if crate::small::moves(&full) {
        let mut under_way = lock(&UNDER_WAY);
        if !under_way.contains(&file) {
            under_way.push(file.clone());
            let b = full.clone();
            tauri::async_runtime::spawn(async move {
                let _turn = MOVING.acquire().await;
                let to = file.clone();
                let _ = tauri::async_runtime::spawn_blocking(move || {
                    // One that cannot be read here still shows in the window, and is not tried again.
                    let copy = crate::small::moving(&b, width).unwrap_or(b);
                    let _ = fsx::write_atomic(&to, &copy);
                })
                .await;
                lock(&UNDER_WAY).retain(|x| *x != file);
            });
        }
        return Ok((full, false));
    }
    let _turn = TURNS.acquire().await?;
    let made = tauri::async_runtime::spawn_blocking(move || {
        let copy = crate::small::copy(&full, width);
        (full, copy)
    });
    match made.await? {
        (_, Ok(Some(b))) => {
            let _ = fsx::write_atomic(&file, &b);
            Ok((b, true))
        }
        // One that cannot be read here may still show in the window.
        (full, _) => Ok((full, true)),
    }
}

impl App {
    /// Read the data folder and get ready. `agent` is set for `palm --mcp` and `--json`, which may run
    /// beside the window: it leaves the window's settings and downloads alone.
    pub(crate) fn open(data: PathBuf, agent: bool, notify: &dyn Fn() -> downloads::Notify) -> Result<App> {
        fs::create_dir_all(&data)?;
        let mut notes = vec![];
        let mut settings: Settings = fsx::read_json(&data.join("settings.json")).unwrap_or_else(|e| {
            if !agent {
                let _ = fs::rename(data.join("settings.json"), data.join("settings.damaged.json"));
                notes.push(format!("Your settings file was damaged and has been reset. The old one is kept as settings.damaged.json. ({e:#})"));
            }
            Settings::default()
        });
        if settings.download_dir.as_os_str().is_empty() {
            settings.download_dir = data.join("downloads");
        }
        // A new install has nothing to catch up on; release notes show after updates only.
        if !agent && !settings.onboarded && settings.seen_notes.is_empty() {
            settings.seen_notes = env!("CARGO_PKG_VERSION").into();
            let _ = fsx::write_json(&data.join("settings.json"), &settings);
        }
        let net = Arc::new(Net::new(data.join("cache"), Some(signin::Vault::new(&data)))?);
        let list = data.join(if agent { "agent-downloads.json" } else { "downloads.json" });
        let downloads = Downloads::new(list.clone(), net.clone(), notify()).or_else(|e| {
            say(&data, &format!("Download list reset: {e:#}"));
            let _ = fs::rename(&list, list.with_extension("damaged.json"));
            Downloads::new(list, net.clone(), notify())
        })?;
        let mut facts = facts::load(&data.join("facts.json"));
        if relist(&mut facts, &fsx::read_json::<Vec<Problem>>(&data.join("problems.json")).unwrap_or_default()) {
            let _ = fsx::write_json(&data.join("facts.json"), &facts);
        }
        let app = App {
            net,
            downloads,
            library: Library::new(&data),
            settings: Mutex::new(settings),
            catalogue: Mutex::default(),
            facts: Mutex::new(facts),
            learning: tokio::sync::Mutex::default(),
            staged: Mutex::default(),
            blocked: Mutex::default(),
            let_through: Default::default(),
            busy: Mutex::default(),
            notice: Mutex::default(),
            device: Mutex::default(),
            crashed: Mutex::default(),
            later: Mutex::default(),
            data,
        };
        // Undoing an interrupted change is only safe while no other Palm is in the middle of one.
        if let Ok(_held) = app.claim(false) {
            if !agent {
                // The window's reviews; an agent's never outlive the change it holds the claim for.
                let _ = fs::remove_dir_all(app.data.join("staging"));
            }
            match app.library.recover() {
                Ok(Some(what)) => notes.push(format!("\"{what}\" was interrupted last time. Palm put every file back as it was.")),
                Ok(None) => {}
                Err(e) => notes.push(format!("An interrupted change could not be undone yet: {e:#}. Close the game and restart Palm.")),
            }
            let days = app.settings().backup_days;
            if !agent
                && days > 0
                && let Err(e) = app.library.purge(i64::from(days))
            {
                say(&app.data, &format!("Deleting old backups failed: {e:#}"));
            }
        }
        for n in &notes {
            say(&app.data, n);
        }
        let from = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.display().to_string())).unwrap_or_default();
        // The folder tells two copies of Palm apart.
        say(&app.data, &format!("Palm {} started{} from {}", env!("CARGO_PKG_VERSION"), if agent { " for an AI agent" } else { "" }, scrub(&from)));
        *lock(&app.notice) = (!notes.is_empty()).then(|| notes.join("\n"));
        Ok(app)
    }

    /// Settings and listing facts as the window last saved them. An agent reads them before each tool call.
    pub(crate) fn reread(&self) {
        if let Ok(mut set) = fsx::read_json::<Settings>(&self.data.join("settings.json")) {
            if set.download_dir.as_os_str().is_empty() {
                set.download_dir = self.data.join("downloads");
            }
            *lock(&self.settings) = set;
        }
        *lock(&self.facts) = facts::load(&self.data.join("facts.json"));
    }

    pub(crate) fn settings_now(&self) -> Settings {
        self.settings()
    }
}

/// The data folder: PALM_DATA keeps a second, separate set of data, for testing or a portable copy.
pub(crate) fn data_dir(standard: impl FnOnce() -> Result<PathBuf>) -> Result<PathBuf> {
    std::env::var_os("PALM_DATA").map(PathBuf::from).map_or_else(standard, Ok)
}

fn setup(app: &AppHandle) -> Result<()> {
    let data = data_dir(|| Ok(app.path().app_data_dir()?))?;
    let out = app.clone();
    let notify = move || -> downloads::Notify {
        let out = out.clone();
        Box::new(move |items: &[Item]| {
            let _ = out.emit("downloads", items);
        })
    };
    if let Some(w) = app.get_webview_window("main") {
        size_again(&w, &data.join("window.json"));
    }
    let state = App::open(data, false, &notify)?;
    *lock(&state.crashed) = report::crashed(&state.data);
    let window = app.clone();
    report::watch(state.data.clone(), move |what| {
        let _ = window.emit("trouble", what);
    });
    app.manage(state);
    let app = app.clone();
    let watch = app.clone();
    std::thread::spawn(move || watch_sessions(&watch));
    let later = app.clone();
    tauri::async_runtime::spawn(async move { report::send_waiting(&later.state::<App>()).await });
    std::thread::spawn(move || {
        let s = app.state::<App>();
        if let Ok(freed @ 1..) = s.net.tidy(crate::net::unix().saturating_sub(14 * 86_400), 300 << 20) {
            say(&s.data, &format!("Deleted {} MB of old saved pictures", freed.div_ceil(1 << 20)));
        }
        if let freed @ 1.. = s.library.share_backups() {
            say(&s.data, &format!("Freed {} MB: backups with the same files now share them", freed.div_ceil(1 << 20)));
        }
    });
    Ok(())
}

/// The window's size when Palm was last closed, in the units of the screen's scaling.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct WindowSize {
    width: f64,
    height: f64,
    maximized: bool,
}

/// What of a remembered size fits: no smaller than the window may be, no larger than the screen it opens on.
fn fitting(want: WindowSize, screen: (f64, f64)) -> Option<(f64, f64)> {
    let ok = |v: f64, least: f64, most: f64| v.min(most).max(least);
    (want.width >= 1.0 && want.height >= 1.0).then(|| (ok(want.width, 980.0, screen.0), ok(want.height, 640.0, screen.1)))
}

/// Open the window as large as it was, and remember its size when it closes. Not worth an error: without it Palm opens as always.
fn size_again(w: &tauri::WebviewWindow, file: &Path) {
    let had: WindowSize = fsx::read_json(file).unwrap_or_default();
    if let Ok(Some(m)) = w.current_monitor() {
        let area = m.work_area().size.to_logical::<f64>(m.scale_factor());
        if let Some((width, height)) = fitting(had, (area.width, area.height)) {
            let _ = w.set_size(tauri::LogicalSize::new(width, height));
            let _ = w.center();
        }
    }
    if had.maximized {
        let _ = w.maximize();
    }
    let (win, file) = (w.clone(), file.to_path_buf());
    w.on_window_event(move |e| {
        if matches!(e, tauri::WindowEvent::CloseRequested { .. }) {
            keep_size(&win, &file);
        }
    });
}

fn keep_size(w: &tauri::WebviewWindow, file: &Path) {
    // Minimised it has no size of its own.
    if w.is_minimized().unwrap_or(true) {
        return;
    }
    let had: WindowSize = fsx::read_json(file).unwrap_or_default();
    let maximized = w.is_maximized().unwrap_or(false);
    let (Ok(size), Ok(scale)) = (w.inner_size(), w.scale_factor()) else { return };
    let size = size.to_logical::<f64>(scale);
    // The size to go back to from full screen stays the one before.
    let now = if maximized { WindowSize { maximized, ..had } } else { WindowSize { width: size.width, height: size.height, maximized } };
    if now != had {
        let _ = fsx::write_json(file, &now);
    }
}

pub fn run() {
    let context = tauri::generate_context!();
    // `palm --mcp` and `palm --json` serve AI agents and scripts: no window, no single-instance check.
    if let Some(code) = crate::agent::main(&context.config().identifier) {
        std::process::exit(code);
    }
    if let Some(code) = crate::streamdeck::main() {
        std::process::exit(code);
    }
    let mut app = tauri::Builder::default();
    // Two copies writing the same records would damage them. A test build with its own data
    // may run beside the installed Palm.
    if !cfg!(debug_assertions) || std::env::var_os("PALM_DATA").is_none() {
        app = app.plugin(tauri_plugin_single_instance::init(|app, args, _| crate::link::arrived(app, args)));
    }
    app.plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol("thumb", |ctx, req, reply| {
            let app = ctx.app_handle().clone();
            // "u" asks for the author's own picture, "s240" for a copy 240 wide.
            let (size, url) = req.uri().query().and_then(|q| q.split_once('=')).unwrap_or_default();
            let width = size.strip_prefix('s').and_then(|w| w.parse().ok());
            let url = hex::decode(url).ok().and_then(|b| String::from_utf8(b).ok()).filter(|u| !u.is_empty());
            tauri::async_runtime::spawn(async move {
                let got = match url {
                    Some(u) => match width {
                        Some(w) => small_thumb(&app.state::<App>().net, &u, w).await,
                        None => thumb(&app.state::<App>().net, &u).await.map(|b| (b, true)),
                    },
                    None => Err(anyhow!("No address")),
                };
                let r = tauri::http::Response::builder();
                let r = match got.and_then(|(b, done)| Ok((picture_kind(&b)?, b, done))) {
                    Ok((kind, b, done)) => r.header("Content-Type", kind).header("Access-Control-Allow-Origin", "*").header("Cache-Control", if done { "max-age=86400" } else { "no-store" }).header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; sandbox").body(b),
                    Err(_) => r.status(404).body(vec![]),
                };
                reply.respond(r.expect("valid response"));
            });
        })
        .setup(|app| Ok(setup(app.handle())?))
        .invoke_handler(tauri::generate_handler![
            boot, dismiss_notice, save_settings, allow_program, find_folders, catalogue, catalogue_kept, verify_listings, releases, readme, pictures, precheck, add_link, remove_link,
            download, site_open, site_close, site_say, site_pick, wanted, list_downloads, download_action, prepare, choose, discard, install, installed, still_works, uninstall_preview,
            uninstall, set_enabled, check_updates, set_keep, set_source, rename_mod, merge_mods, own_matches, link_mod, mod_files, foundations, place_check, move_file, toggle_file, toggle_vise, suspect_keep_off, adopt, adopt_base, keybindings, keys_switch, keys_in_game, keyboard, vicehook_keys, stream_deck, stream_deck_save, stream_deck_install, stream_deck_link, stream_deck_export, program_icon, backups, restore_backup,
            purge_backups, log_tail, diagnostics, clear_cache, app_update, app_update_install, open_url, blocked, allow_blocked, defender_update, open_protection_history, restart_app, reveal,
            start_game, save_list, save_now, save_restore, save_forget, mod_sets, set_action, hunt_state, hunt_action, last_crash, undo_since, last_played,
            options_list, options_read, options_write, browser_files, palm_notes, notes_seen, vodka_seen, warnings_seen, add_target, set_runner_test, forget_target, copy_preview, copy_mods, copy_undo, game_mods, move_preview, move_runner, move_undo, move_keep, share_saves, runner_saves, saves_missing_mods, import_saves,
            github_state, github_sign_in, github_sign_out, github_device_start, github_device_wait, github_device_cancel, ai_context,
            report::report_state, report::report_make, report::report_send, report::report_mail, report::report_answer, report::report_reopen, report::report_seen, report::report_retry, report::report_drop, report::report_save,
            modpacks::packs_list, modpacks::packs_mine, modpacks::pack_open, modpacks::pack_scan, modpacks::pack_publish, modpacks::pack_delete, modpacks::pack_key, modpacks::packs_here, modpacks::pack_done, modpacks::pack_forget, modpacks::stars, modpacks::stars_mine, modpacks::star
        ])
        .run(context)
        .expect("Palm could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_goes_to_the_copy_that_runs() {
        let exe = Path::new(r"D:\Games pack\Palm\palm.exe");
        assert_eq!(other_folder(Some(Path::new(r"d:\games pack\palm")), exe), None);
        for noted in [None, Some(Path::new(r"C:\Users\a\AppData\Local\Palm"))] {
            assert_eq!(other_folder(noted, exe), Some(r"D:\Games pack\Palm".into()));
        }
    }

    #[test]
    fn the_last_session_and_save_are_never_mixed_up() {
        let session = |live, whole| sessions::Session { exe: "C:/a/vodka.exe".into(), name: "Vodka 0.9.0".into(), start: 1_000, end: 4_600, live, whole };
        let save = |name: &str, at: i64| Some((name.to_string(), saves::Slot { name: "A".into(), at: chrono::DateTime::from_timestamp(at, 0).map(|t| t.to_rfc3339()), progress: Some(74.25) }));
        let nothing = played(None, None);
        assert_eq!((nothing.at, nothing.runner, nothing.save), (None, None, None));
        let p = played(Some(session(false, true)), save("LMB", 4_000));
        assert_eq!((p.start, p.at, p.at_least, p.runner.as_deref()), (Some(1_000), Some(4_600), false, Some("Vodka 0.9.0")));
        assert!(played(Some(session(false, false)), None).at_least);
        let live = played(Some(session(true, false)), save("LMB", 9_000));
        assert_eq!((live.running, live.start, live.at_least), (true, Some(1_000), false));
        // A save made long after the session: the game was played since, for an unknown time.
        let since = played(Some(session(false, true)), save("LMB", 90_000));
        assert_eq!((since.start, since.at, since.runner.as_deref()), (None, Some(90_000), Some("LMB")));
        assert_eq!(since.seen, None);
        assert_eq!(played(None, save("Vodka + Vodka test", 90_000)).runner, None);
        // Palm was closed during the game, which saved later: the time Palm saw stays known, with its end.
        let cut = played(Some(session(false, false)), save("LMB", 9_000));
        assert_eq!((cut.start, cut.seen, cut.at, cut.at_least), (Some(1_000), Some(4_600), Some(9_000), false));
    }

    /// The real values of this PC, for a look by hand: cargo test real_last_session -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_last_session() {
        let exe = PathBuf::from(std::env::var("PALM_RUNNER").unwrap());
        println!("running {:?}", sessions::running());
        println!("lmb {:?}", sessions::lmb(&exe));
        println!("vodka {:?}", launcher(&exe).and_then(|l| sessions::vodka(&l.path.parent()?.join("logs/launcher.log"))));
        let r = runner::inspect(&exe, None, None).unwrap();
        for t in saves::folders(&r, None, &local()) {
            println!("{} {:#?}", t.display(), saves::slots(&t.join("saves")));
        }
        let live = sessions::step(None, sessions::running(), crate::net::unix(), false);
        let save = saves::folders(&r, None, &local()).first().and_then(|t| saves::slots(&t.join("saves")).into_iter().next());
        println!("shown {}", serde_json::to_string(&played(live, save.map(|s| ("LMB".into(), s)))).unwrap());
    }

    /// The interface knows this message by its words and asks the user instead of failing.
    #[test]
    fn the_interface_knows_when_an_install_needs_an_answer() {
        let words = "The check found a possible problem. Read it and confirm before installing.";
        for file in [include_str!("app.rs"), include_str!("../../src/install.ts")] {
            assert!(file.lines().any(|l| l.contains(words) && !l.contains("let words")));
        }
    }

    #[test]
    fn palm_follows_suspects_folder_to_its_new_name() {
        let t = tempfile::tempdir().unwrap();
        let (old, new) = (t.path().join("VIctorySuspect"), t.path().join("Suspect"));
        let exe = runner::tests::suspect_install(&old, "v2.4.0", "suspect.toml", 100);
        std::fs::create_dir_all(old.join("mods")).unwrap();
        std::fs::write(old.join("mods/N.asi"), "MZ").unwrap();
        let app = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        app.save_settings(Settings { runner_exe: Some(exe.clone()), ..app.settings() }).unwrap();
        let r = app.runner().unwrap().unwrap();
        let info = ModInfo { uid: "github:a/n".into(), name: "N".into(), ..Default::default() };
        app.library.adopt(&r, &runner::scan(&r), info, None, false).unwrap();
        let copy = app.data.join("saves/1/copy.json");
        fsx::write_json(&copy, &serde_json::json!({ "from": [old.join("data/saves")] })).unwrap();
        std::fs::rename(&old, &new).unwrap();
        app.follow_name().unwrap();
        assert_eq!(app.settings().runner_exe, Some(exe.clone()), "gone, but nothing says it was renamed");
        std::fs::create_dir_all(new.join("launcher")).unwrap();
        std::fs::write(new.join("launcher/home-moved.txt"), format!("{}\n2026-12-28\n", old.display())).unwrap();
        app.follow_name().unwrap();
        assert!(std::fs::read_to_string(&copy).unwrap().contains("Suspect") && !std::fs::read_to_string(&copy).unwrap().contains("VIctory"));
        let rec = app.library.load().unwrap().remove(0);
        let dir = new.join("versions").join("v2.4.0");
        assert_eq!(app.settings().runner_exe, Some(dir.join("victory-suspect.exe")));
        assert_eq!((rec.state(), rec.runner_dir), (library::State::On, dir));
    }

    #[test]
    fn the_key_of_a_menu_shows_once_and_a_menu_that_is_off_hides_its_own_keys() {
        let k = |action: &str, origin, file: Option<&str>, off| KeyUse { key: "F4".into(), action: action.into(), origin, file: file.map(Into::into), path: file.map(Into::into), editable: file.is_some(), off, inside: action == "up", ..Default::default() };
        let set = |off| vec![k("open", "settings", Some("ViceMenu.ini"), off), k("up", "settings", Some("ViceMenu.ini"), off), k("other", "settings", Some("x.ini"), false)];
        let got = |off| with_menus(set(off), vec![k("ViceMenu", "loader", None, off), k("Console", "loader", None, false)]).into_iter().map(|k| (k.action, k.editable)).collect::<Vec<_>>();
        let is = |l: &[(&str, bool)]| l.iter().map(|(a, e)| (a.to_string(), *e)).collect::<Vec<_>>();
        assert_eq!(got(false), is(&[("ViceMenu", true), ("Console", false), ("up", true), ("other", true)]));
        assert_eq!(got(true), is(&[("ViceMenu", true), ("Console", false), ("other", true)]));
    }

    #[test]
    fn a_search_survives_a_restart_and_ignores_a_try_with_other_mods() {
        let t = tempfile::tempdir().unwrap();
        let open = || App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let s = open();
        let (_f, runner) = crate::runner::tests::fixture();
        let mods = runner.parent().unwrap().join("mods");
        s.save_settings(Settings { runner_exe: Some(runner), ..s.settings() }).unwrap();
        assert!(s.hunt_now("start").is_err() && s.hunt_now("ran").is_err(), "nothing to switch");
        for f in ["a", "b", "c", "d"] {
            fs::write(mods.join(format!("{f}.asi")), f).unwrap();
        }
        let on = |f: &str| mods.join(format!("{f}.asi")).exists();
        let all = || ["a", "b", "c", "d"].map(on);
        s.hunt_now("start").unwrap();
        assert!(s.hunt_now("start").is_err() && s.hunt_now("done").is_err() && all() == [false; 4]);
        drop(s);
        let s = open();
        s.hunt_now("ran").unwrap();
        assert_eq!(all(), [true, true, false, false]);
        fs::rename(mods.join("a.asi"), mods.join("a.asi.disabled")).unwrap();
        assert!(s.hunt_now("crashed").unwrap_err().to_string().contains("does not count"));
        assert_eq!(all(), [true, true, false, false], "set up again");
        s.hunt_now("crashed").unwrap();
        s.hunt_now("undo").unwrap();
        assert_eq!(all(), [true, true, false, false]);
        s.hunt_now("ran").unwrap();
        assert_eq!(all(), [true, true, true, false]);
        s.hunt_now("ran").unwrap();
        assert_eq!(all(), [true, true, true, false], "d is found and stays off");
        assert!(s.hunt_now("ran").is_err());
        s.hunt_now("done").unwrap();
        assert!(all() == [true, true, true, false] && s.hunt_now("stop").is_err());
        s.hunt_now("start").unwrap();
        s.hunt_now("crashed").unwrap();
        s.hunt_now("stop").unwrap();
        assert_eq!(all(), [true, true, true, false], "back to how it was");
    }

    #[test]
    fn a_search_starts_over_when_a_mod_was_updated() {
        let t = tempfile::tempdir().unwrap();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let (_f, runner) = crate::runner::tests::fixture();
        let (dir, mods) = (runner.parent().unwrap().to_path_buf(), runner.parent().unwrap().join("mods"));
        s.save_settings(Settings { runner_exe: Some(runner), ..s.settings() }).unwrap();
        for f in ["a.asi", "b.asi", "off.asi.disabled"] {
            fs::write(mods.join(f), f).unwrap();
        }
        let rec = |file: &str| -> Record {
            serde_json::from_value(serde_json::json!({
                "id": "a", "change": "a", "info": ModInfo { uid: "t:a".into(), name: "a".into(), ..Default::default() }, "version": "1", "asset": "a.zip",
                "runnerDir": dir, "installedAt": "", "updatedAt": "", "files": [{ "path": mods.join(file), "sha256": "", "slot": "native", "backup": null }], "dirs": [],
                "framework": null, "manifestId": null, "needs": [], "builds": null, "seenBuild": null, "adopted": false, "report": null
            }))
            .unwrap()
        };
        fsx::write_json(&s.data.join("installed.json"), &[rec("a.asi")]).unwrap();
        let there = |f: &str| mods.join(f).exists();
        s.hunt_now("start").unwrap();
        s.hunt_now("ran").unwrap();
        // The new version has another file name and is off, as the mod was.
        s.hunt_now("undo").unwrap();
        fs::remove_file(mods.join("a.asi.disabled")).unwrap();
        fs::write(mods.join("a-2.asi.disabled"), "2").unwrap();
        s.library.put(&[rec("a-2.asi")]).unwrap();
        let over = |s: &App| assert!(s.hunt_now("ran").unwrap_err().to_string().contains("started it over"));
        over(&s);
        assert!(!there("a-2.asi") && !there("b.asi"));
        s.hunt_now("ran").unwrap();
        assert!(there("a-2.asi") != there("b.asi"), "the new file is under test");
        // One the user had off is on now: it was in none of the tries before.
        fs::rename(mods.join("off.asi.disabled"), mods.join("off.asi")).unwrap();
        over(&s);
        assert!(!there("a-2.asi") && !there("b.asi") && !there("off.asi"));
        s.hunt_now("stop").unwrap();
        assert!(there("a-2.asi") && there("b.asi") && there("off.asi"));
    }

    #[test]
    fn a_tequila_set_up_as_a_custom_folder_becomes_tequila() {
        let (t, exe) = runner::tests::tequila_fixture();
        let app = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let old = Target { exe: exe.clone(), ..Default::default() };
        app.save_settings(Settings { runner_exe: exe.parent().map(Path::to_path_buf), targets: vec![old], ..app.settings() }).unwrap();
        assert!(app.runner().unwrap().unwrap().custom);
        app.follow().unwrap();
        let r = app.runner().unwrap().unwrap();
        assert_eq!((r.name.as_str(), r.native_dir, app.settings().targets.len()), (runner::TEQUILA, exe.parent().unwrap().join("mods"), 0));
    }

    #[test]
    fn later_to_lmbs_move_asks_again_at_the_next_start() {
        let (t, exe) = runner::tests::lmb_fixture();
        let open = || App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let app = open();
        fs::write(exe.parent().unwrap().join("mods/A.asi"), "a").unwrap();
        app.save_settings(Settings { runner_exe: Some(exe.clone()), ..app.settings() }).unwrap();
        let new = runner::tests::lmb_native(&exe);
        app.follow().unwrap();
        assert!(move_offer(&app).is_some());
        let old = app.settings();
        let mut set = Settings { move_skipped: Some(new), ..old.clone() };
        app.put_off(&mut set, &old);
        app.save_settings(set).unwrap();
        assert!(move_offer(&app).is_none(), "quiet until Palm closes");
        drop(app);
        let app = open();
        app.follow().unwrap();
        assert!(move_offer(&app).is_some(), "asked again");
    }

    #[test]
    fn lmbs_new_engine_ends_the_search_beside_the_old_one() {
        let (t, exe) = runner::tests::lmb_fixture();
        let app = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let a = exe.parent().unwrap().join("plugins/A.asi");
        fs::create_dir_all(a.parent().unwrap()).unwrap();
        fs::write(&a, "a").unwrap();
        app.save_settings(Settings { runner_exe: Some(exe.clone()), ..app.settings() }).unwrap();
        app.hunt_now("start").unwrap();
        assert!(!a.exists());
        // Another runner that is still set up keeps its search.
        let (_f, other) = crate::runner::tests::fixture();
        fs::write(other.parent().unwrap().join("mods/x.asi"), "x").unwrap();
        let old = Target { exe: exe.clone(), ..Default::default() };
        app.save_settings(Settings { runner_exe: Some(other), targets: vec![old], ..app.settings() }).unwrap();
        assert!(app.hunt_now("start").unwrap_err().to_string().contains("still open"));

        let new = runner::tests::lmb_native(&exe);
        app.save_settings(Settings { runner_exe: Some(exe), targets: vec![], ..app.settings() }).unwrap();
        app.follow().unwrap();
        // Without VISE only native mods load there.
        let b = new.with_file_name("mods").join("B.asi");
        fs::create_dir_all(b.parent().unwrap()).unwrap();
        fs::write(&b, "b").unwrap();
        app.hunt_now("start").unwrap();
        assert!(a.exists() && !b.exists(), "the old one is put back, the new one runs");
        app.hunt_now("stop").unwrap();
        assert!(b.exists());
    }

    #[test]
    fn a_mod_with_a_program_is_blocked_until_the_user_allows_it() {
        let t = tempfile::tempdir().unwrap();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        assert!(!s.settings().allow_programs && !serde_json::from_str::<Settings>("{}").unwrap().allow_programs, "blocked by default");
        let (_f, runner) = crate::runner::tests::fixture();
        s.save_settings(Settings { runner_exe: Some(runner), ..s.settings() }).unwrap();
        let exe = t.path().join("Tool.exe");
        fs::write(&exe, "MZ").unwrap();
        let said = |s: &App, p: &Path| s.prepare_now(From::File(p.into())).err().map(|e| e.to_string());
        assert_eq!(said(&s, &exe).as_deref(), Some(policy::PROGRAM));
        assert!(exe.exists(), "a file of the user's own stays");
        s.save_settings(Settings { allow_programs: true, ..s.settings() }).unwrap();
        let r = s.prepare_now(From::File(exe)).unwrap();
        assert!(r.plan.alone && r.plan.files.len() == 1 && r.report.verdict == compat::Verdict::Green, "{:?}", r.plan);
        assert!(policy::is_program("a/B.EXE") && policy::is_program("x.exe. ") && !policy::is_program("exe") && !policy::is_program("a.exe.txt"));
        for words in [policy::PROGRAM, policy::KEPT] {
            for file in [include_str!("../../src/install.ts"), include_str!("../../src/de.ts"), include_str!("../../src/zh.ts")] {
                assert!(file.contains(words), "{words}");
            }
        }
    }

    #[test]
    fn a_mod_installs_without_its_program_until_the_user_lets_it_in() {
        let t = tempfile::tempdir().unwrap();
        let (_f, exe) = crate::runner::tests::fixture();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        s.save_settings(Settings { runner_exe: Some(exe), ..s.settings() }).unwrap();
        let zip = |name: &str, files: &[(&str, &[u8])]| {
            let p = t.path().join(name);
            crate::archive::tests::make_zip(&p, files);
            p
        };
        let mixed = zip("Radio.zip", &[("plugins/Radio.asi", b"MZ"), ("Radio.exe", b"MZ")]);
        let only = zip("Tool.zip", &[("Tool/Tool.exe", b"MZ")]);
        let hook = zip("Hook.zip", &[("bin/ViceHook.dll", b"MZ"), ("bin/ViceMenu.asi", b"MZ"), ("vicerpf/vicerpf.exe", b"MZ")]);
        let plain = zip("Plain.zip", &[("plugins/Plain.asi", b"MZ")]);
        let look = |p: &Path| s.prepare_now(From::File(p.into())).map(|r| r.plan.files.len()).map_err(|e| e.to_string());
        // Libraries beside a program alone are parts of it, not a mod.
        let tool = zip("Kit.zip", &[("Kit/Kit.exe", b"MZ"), ("Kit/helper.dll", b"MZ")]);
        assert_eq!((look(&mixed), look(&only), look(&tool)), (Ok(1), Err(policy::PROGRAM.into()), Err(policy::PROGRAM.into())));
        assert_eq!((look(&hook), look(&plain)), (Ok(2), Ok(1)));
        assert_eq!(lock(&s.staged).len(), 3, "nothing of a blocked mod is left behind");
        // An installer alone is no reason to ask: Palm does its work.
        let setup = s.prepare_now(From::File(zip("ES.zip", &[("mods/ES.asi", b"MZ"), ("ES-Setup.exe", b"MZ")]))).unwrap();
        assert!(setup.ask.is_empty() && setup.report.verdict == compat::Verdict::Green && setup.plan.files.len() == 1, "{:#?}", setup.report.findings);
        // One that may do part of the work is asked about once. The mod goes on either way, from what is unpacked.
        let r = s.prepare_now(From::File(mixed.clone())).unwrap();
        assert_eq!(r.ask.iter().map(|a| a.file.as_str()).collect::<Vec<_>>(), ["Radio.exe"]);
        s.let_through("", Some(&mixed), false).unwrap();
        let (r, _) = s.review(&r.token).unwrap();
        assert!(r.ask.is_empty() && r.plan.files.len() == 2);
        lock(&s.let_through).clear();
        s.save_settings(Settings { allow_programs: true, ..s.settings() }).unwrap();
        assert_eq!((look(&mixed), look(&only), look(&hook), look(&plain)), (Ok(2), Ok(1), Ok(2), Ok(1)), "with its program");
    }

    #[test]
    fn one_mod_can_be_let_through_while_the_others_stay_blocked() {
        let t = tempfile::tempdir().unwrap();
        let (_f, exe) = crate::runner::tests::fixture();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        s.save_settings(Settings { runner_exe: Some(exe), ..s.settings() }).unwrap();
        lock(&s.catalogue).extend(["a", "b"].map(|n| ModInfo { uid: format!("github:x/{n}"), source: "github".into(), name: n.into(), repo: format!("x/{n}"), ..Default::default() }));
        let zip = |name: &str, body: &[u8]| {
            let p = t.path().join(name);
            crate::archive::tests::make_zip(&p, &[("mods/M.asi", b"MZ"), ("mods/M/m.exe", body)]);
            p
        };
        let p = zip("M.zip", b"MZ1");
        let page = |n: &str| s.prepare_now(From::Page { uid: format!("github:x/{n}"), path: p.clone() }).map(|r| r.plan.files.len()).map_err(|e| e.to_string());
        let asks = |n: &str| !s.prepare_now(From::Page { uid: format!("github:x/{n}"), path: p.clone() }).unwrap().ask.is_empty();
        assert!(page("a") == Ok(1) && asks("a"));
        s.let_through("github:x/a", None, true).unwrap();
        assert!(page("a") == Ok(1) && !asks("a") && !s.allows("github:x/a"), "left out for good, without asking again");
        s.let_through("github:x/a", None, false).unwrap();
        s.let_through("github:x/a", None, false).unwrap();
        assert_eq!((page("a"), page("b"), asks("a"), asks("b")), (Ok(2), Ok(1), false, true));
        let set = s.settings();
        assert!(!set.allow_programs && set.allowed_programs.len() == 1 && set.allowed_programs[0].name == "a");
        s.save_settings(Settings { allowed_programs: vec![], ..set }).unwrap();
        assert_eq!(page("a"), Ok(1), "taken back");
        // A file from the PC: this one, not another with its name.
        let file = |p: &Path| s.prepare_now(From::File(p.into())).map(|r| r.plan.files.len()).map_err(|e| e.to_string());
        s.let_through("", Some(&p), false).unwrap();
        assert_eq!(file(&p), Ok(2));
        assert_eq!(file(&zip("M.zip", b"MZ2")), Ok(1));
        assert!(s.settings().allowed_programs.is_empty());
    }

    #[test]
    fn a_harmful_looking_file_stops_the_install_and_one_left_out_is_asked_about() {
        let t = tempfile::tempdir().unwrap();
        let (_f, exe) = crate::runner::tests::fixture();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        s.save_settings(Settings { runner_exe: Some(exe), allow_programs: true, ..s.settings() }).unwrap();
        let get = |name: &str, files: &[(&str, &[u8])]| {
            let p = t.path().join(name);
            crate::archive::tests::make_zip(&p, files);
            s.prepare_now(From::File(p)).unwrap()
        };
        let bad = get("Bad.zip", &[("mods/Bad.asi", b"MZ \\Discord\\Local Storage\\leveldb")]);
        assert_eq!(bad.report.verdict, compat::Verdict::Red);
        assert!(s.install_now(&bad.token, true, &|_, _, _| {}).unwrap_err().to_string().starts_with("High risk"), "also after a yes");
        let odd = get("Odd.zip", &[("mods/Odd.asi", b"MZ"), ("Readme.txt.bat", b"echo hi")]);
        assert_eq!(odd.report.verdict, compat::Verdict::Yellow);
        assert!(s.install_now(&odd.token, false, &|_, _, _| {}).is_err());
        // An ordinary script is left out without a question.
        let fine = get("Fine.zip", &[("mods/Fine.asi", b"MZ"), ("install.bat", b"copy a b"), ("tool.ps1", b"Copy-Item a b")]);
        assert_eq!(fine.report.verdict, compat::Verdict::Green, "{:#?}", fine.report.findings);
        // A program Palm installs keeps the mark that makes Windows check it.
        let prog = get("Prog.zip", &[("mods/P.asi", b"MZ"), ("mods/P/run.exe", b"MZ")]);
        let rec = s.install_now(&prog.token, true, &|_, _, _| {}).unwrap();
        let run = rec.files.iter().find(|f| f.path.ends_with("run.exe")).unwrap();
        assert!(fs::read_to_string(format!("{}:Zone.Identifier", run.path.display())).unwrap().contains("ZoneId=3"));
    }

    #[test]
    fn known_malware_gets_no_exception_from_palm() {
        let t = tempfile::tempdir().unwrap();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let ask = |threat: &str| {
            lock(&s.blocked).insert("github:x/m".into(), Blocked { file: "M.zip".into(), inner: vec![], threat: Some(threat.into()), version: None, from: String::new(), sha256: None, published: false, own: None });
            s.may_let_past("github:x/m").map(|b| b.file).map_err(|e| e.to_string())
        };
        assert!(ask("Virus:DOS/EICAR_Test_File").unwrap_err().contains("known malware"));
        assert_eq!(ask("Trojan:Win32/Wacatac.B!ml").unwrap(), "M.zip", "a guess stays the user's decision");
    }

    #[test]
    fn an_update_brings_a_mods_programs_along_and_can_be_undone() {
        let t = tempfile::tempdir().unwrap();
        let (_f, exe) = crate::runner::tests::fixture();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        s.save_settings(Settings { runner_exe: Some(exe), ..s.settings() }).unwrap();
        let get = |name: &str, files: &[(&str, &[u8])]| {
            let p = t.path().join(name);
            crate::archive::tests::make_zip(&p, files);
            let r = s.prepare_now(From::File(p)).map_err(|e| e.to_string())?;
            s.install_now(&r.token, true, &|_, _, _| {}).map_err(|e| format!("{e:#}"))
        };
        let old = get("ES-1.0.zip", &[("mods/ES.asi", b"MZ1"), ("mods/ES/a.png", b"1")]).unwrap();
        let native = s.runner().unwrap().unwrap().native_dir;
        let is = |f: &str| fs::read_to_string(native.join(f)).unwrap_or_default();
        // Put there by hand, or by the mod's own setup.
        fs::create_dir_all(native.join("ES/bin")).unwrap();
        fs::write(native.join("ES/bin/convert.exe"), "MZ1").unwrap();
        s.save_settings(Settings { allow_programs: true, ..s.settings() }).unwrap();
        let v2: &[(&str, &[u8])] = &[("mods/ES.asi", b"MZ2"), ("mods/ES/a.png", b"2"), ("mods/ES/bin/convert.exe", b"MZ2"), ("ES-Setup.exe", b"MZ")];
        let new = get("ES-2.0.zip", v2).unwrap();
        assert_eq!((new.id.as_str(), is("ES.asi").as_str(), is("ES/bin/convert.exe").as_str(), new.files.len()), (old.id.as_str(), "MZ2", "MZ2", 3));
        s.library.restore(&new.change, &|_, _, _| {}).unwrap();
        assert_eq!((is("ES.asi"), is("ES/bin/convert.exe")), ("MZ1".into(), "MZ1".into()));
        // A download that is only the setup program does not take the mod out of the game.
        assert_eq!(get("ES-3.0.zip", &[("ES-Setup.exe", b"MZ")]).unwrap_err(), ONLY_PROGRAM);
        assert_eq!(is("ES.asi"), "MZ1");

        // A mod that is only a program: updated in its folder, with its settings, and removed whole.
        let tool = get("Tool-1.0.zip", &[("Tool-1.0/Tool.exe", b"MZ1"), ("Tool-1.0/tool.ini", b"d")]).unwrap();
        let dir = tool.files[0].path.parent().unwrap().to_owned();
        fs::write(dir.join("tool.ini"), "mine").unwrap();
        let two = get("Tool-2.0.zip", &[("Tool-2.0/Tool.exe", b"MZ2"), ("Tool-2.0/tool.ini", b"d2")]).unwrap();
        assert_eq!((fs::read(dir.join("Tool.exe")).unwrap(), fs::read(dir.join("tool.ini")).unwrap()), (b"MZ2".to_vec(), b"mine".to_vec()));
        s.library.uninstall(&two.id, true, &|_, _, _| {}).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn a_file_that_is_gone_or_only_an_update_is_explained() {
        let t = tempfile::tempdir().unwrap();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        lock(&s.catalogue).push(ModInfo { uid: "github:x/m".into(), source: "github".into(), name: "M".into(), ..Default::default() });
        let page = |n: &str| s.prepare_now(From::Page { uid: "github:x/m".into(), path: t.path().join(n) }).err().unwrap().to_string();
        assert!(page("M-1.0.zip").starts_with("M-1.0.zip is no longer in its folder."));
        crate::archive::tests::make_zip(&t.path().join("M-1.1-update-part1.zip"), &[("mods/M.asi", b"MZ")]);
        assert_eq!(page("M-1.1-update-part1.zip"), ONLY_UPDATE);
    }

    #[test]
    fn a_fix_is_added_to_the_mod_that_is_there() {
        let t = tempfile::tempdir().unwrap();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let dir = t.path().join("run");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("vodka.exe"), "MZ").unwrap();
        s.save_settings(Settings { runner_exe: Some(dir.join("vodka.exe")), ..s.settings() }).unwrap();
        lock(&s.catalogue).push(ModInfo { uid: "github:x/m".into(), source: "github".into(), name: "M".into(), ..Default::default() });
        let tell = |_: usize, _: usize, _: &str| {};
        let get = |n: &str, files: &[(&str, &[u8])]| {
            crate::archive::tests::make_zip(&t.path().join(n), files);
            s.prepare_now(From::Page { uid: "github:x/m".into(), path: t.path().join(n) })
        };
        let whole = get("M-1.0.zip", &[("mods/M.asi", b"MZ1"), ("mods/M/a.png", b"a"), ("mods/M/b.png", b"b")]).unwrap();
        assert!(!whole.plan.can_add);
        s.install_now(&whole.token, true, &tell).unwrap();
        let fix = get("M-1.1-update-only.zip", &[("mods/M.asi", b"MZ2")]).unwrap();
        let asks = |r: &Review| r.report.findings.iter().any(|f| f.title.starts_with("Holds far fewer"));
        assert!(fix.plan.can_add && asks(&fix));
        let fix = s.add_to_mod(&fix.token).unwrap();
        assert!(!asks(&fix));
        let rec = s.install_now(&fix.token, true, &tell).unwrap();
        assert_eq!((rec.files.len(), rec.asset.as_str()), (3, "M-1.0.zip"));
        assert!(dir.join("mods/M/a.png").exists() && fs::read(dir.join("mods/M.asi")).unwrap() == b"MZ2");
    }

    #[test]
    fn a_block_while_copying_names_what_was_let_through_before() {
        let t = tempfile::tempdir().unwrap();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let (exe, dir) = (t.path().join("run/vodka.exe"), t.path().join("stage"));
        fs::create_dir_all(dir.join("M/bins")).unwrap();
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, "MZ").unwrap();
        fs::write(dir.join("M/bins/x.dll"), "MZ").unwrap();
        fsx::write_json(&s.data.join(LET_PAST), &["M.zip", "M/bins/x.dll", "Other/y.dll"]).unwrap();
        let info = ModInfo { uid: "github:x/m".into(), ..Default::default() };
        lock(&s.staged).insert("1".into(), Staged { dir, info, version: Some("v1".into()), asset: "M.zip".into(), integrity: Integrity::Verified, place: Place::Auto, variant: None, replace_game: None, left_out: None, add: None, fix: None, download: None, programs: false, own: None, sha256: "ab".into(), looked: security::Looked { files: vec![], scanned: security::Scanned::Nothing } });
        s.note_blocked("1", &runner::inspect(&exe, None, None).unwrap());
        let b = s.blocked_now("github:x/m").unwrap();
        assert_eq!((b.file.as_str(), b.inner, b.sha256.as_deref(), b.published), ("M.zip", vec!["M/bins/x.dll".to_string()], Some("ab"), true));
        assert!(lock(&s.staged).contains_key("1"), "the install goes on from here");
    }

    #[test]
    fn a_folder_left_out_stays_out_on_updates_until_it_is_chosen_again() {
        let t = tempfile::tempdir().unwrap();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let dir = t.path().join("run");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("vodka.exe"), "MZ").unwrap();
        s.save_settings(Settings { runner_exe: Some(dir.join("vodka.exe")), ..s.settings() }).unwrap();
        let tell = |_: usize, _: usize, _: &str| {};
        let badge = dir.join("mods/textures/brands/badges/b.dds");
        let base: Vec<(&str, &[u8])> = vec![
            ("mods/brands.asi", b"MZ"),
            ("mods/textures/brands/shoes/s.dds", b"shoes"),
            ("mods/textures/brands/badges/b.dds", b"badges"),
            ("mods/textures/brands/badges/code.luau", b"-- code"),
            ("mod.json", br#"{"id":"brands","name":"Brands"}"#),
        ];
        let prepare = |name: &str, extra: &[(&str, &[u8])]| {
            let zip = t.path().join(name);
            crate::archive::tests::make_zip(&zip, &[&base[..], extra].concat());
            s.prepare_now(From::File(zip)).map_err(|e| format!("{e:#}")).unwrap()
        };
        let leave = |token: &str, off: &[&str]| lock(&s.staged).get_mut(token).unwrap().left_out = Some(off.iter().map(|x| x.to_string()).collect());

        let first = prepare("a.zip", &[]);
        assert_eq!(first.plan.parts.iter().map(|p| (p.dir.as_str(), p.files, p.left)).collect::<Vec<_>>(), [("mods/textures/brands/badges", 1, false), ("mods/textures/brands/shoes", 1, false)]);
        s.install_now(&first.token, true, &tell).unwrap();
        assert!(badge.exists());

        // Changing the choice takes the files away again, but never code.
        let again = prepare("b.zip", &[]);
        leave(&again.token, &["mods/textures/Brands/badges"]);
        let rec = s.install_now(&again.token, true, &tell).unwrap();
        assert!(!badge.exists() && dir.join("mods/textures/brands/badges/code.luau").exists() && dir.join("mods/brands.asi").exists());
        assert_eq!(rec.state(), library::State::On);

        // An update keeps the choice and names the folder that is new.
        let update = prepare("c.zip", &[("mods/textures/brands/hats/h.dds", b"hats")]);
        assert_eq!(update.plan.parts.iter().filter(|p| p.new).map(|p| p.dir.as_str()).collect::<Vec<_>>(), ["mods/textures/brands/hats"]);
        let rec = s.install_now(&update.token, true, &tell).unwrap();
        assert!(!badge.exists() && dir.join("mods/textures/brands/hats/h.dds").exists());
        assert_eq!((rec.left_out.len(), rec.parts.len()), (1, 3));

        let back = prepare("d.zip", &[]);
        leave(&back.token, &[]);
        let rec = s.install_now(&back.token, true, &tell).unwrap();
        assert!(badge.exists() && rec.left_out.is_empty() && rec.parts.is_empty());
        // The backup of that change brings the choice back too.
        s.library.restore(&rec.change, &tell).unwrap();
        assert!(!badge.exists() && s.library.load().unwrap()[0].left_out.len() == 1);
    }

    #[test]
    fn a_mod_without_any_part_left_is_stopped_but_stays_listed() {
        let file = |rel: &str| plan::PlannedFile { src: rel.into(), root: plan::Root::Runner, rel: rel.into(), size: 1, slot: None, keep_existing: false };
        let mut p = plan::Plan { files: vec![file("mods/stream/cars/a.zft"), file("mods/stream/cars/lod/b.zft")], ..Default::default() };
        (p.needs.vise, p.needs.vfs) = (true, true);
        plan::leave_out(&mut p, &["mods/stream/cars".into()], &[]);
        assert_eq!((p.files.len(), p.needs.vise, p.game_problem.is_none()), (1, true, true));
        plan::leave_out(&mut p, &["mods/stream/cars/lod".into()], &[]);
        assert!(p.files.is_empty() && !p.needs.vise && !p.needs.vfs && p.game_problem.is_some() && p.problems.is_empty());
    }

    #[test]
    fn a_vise_file_changed_after_unpacking_is_explained_and_nothing_stays_behind() {
        let t = tempfile::tempdir().unwrap();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let exe = t.path().join("run/vodka.exe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, "MZ").unwrap();
        s.save_settings(Settings { runner_exe: Some(exe), ..s.settings() }).unwrap();
        let zip = t.path().join("VISE.zip");
        let bundle = br#"{"schema":"vise.bundle_manifest.v1","platform":"windows-x64","entry_proxy":"xinput1_4.dll"}"#;
        let sums = format!("{}  plugins/vise-luau.asi\n", "0".repeat(64));
        crate::archive::tests::make_zip(&zip, &[("V/vise-bundle.json", bundle), ("V/vise_core.dll", b"MZ"), ("V/xinput1_4.dll", b"MZ"), ("V/plugins/vise-luau.asi", b"MZ"), ("V/SHA256SUMS.txt", sums.as_bytes())]);
        let e = s.prepare_now(From::File(zip.clone())).err().unwrap();
        assert_eq!(fsx::explain(&e), fsx::TOUCHED, "{e:#}");
        assert!(format!("{e:#}").contains("vise-luau.asi"), "the log names the file");
        assert!(zip.exists() && lock(&s.staged).is_empty() && lock(&s.blocked).is_empty());
        assert!(fs::read_dir(s.data.join("staging")).map_or(0, |d| d.count()) == 0);
    }

    #[test]
    fn a_retry_with_another_file_than_the_blocked_one_stops() {
        let t = tempfile::tempdir().unwrap();
        let s = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let path = t.path().join("thing.asi");
        fs::write(&path, "MZ now something else").unwrap();
        let b = Blocked { file: "thing.asi".into(), inner: vec![], threat: None, version: None, from: String::new(), sha256: Some("00".into()), published: false, own: Some(path.clone()) };
        lock(&s.blocked).insert("file:thing".into(), b);
        assert!(s.blocked_now(&path.to_string_lossy()).is_some() && s.blocked_now("file:other").is_none());
        assert_eq!(s.prepare_now(From::File(path)).err().unwrap().to_string(), SWAPPED);
        // The user was told, so the next try looks at the new file afresh.
        assert!(lock(&s.blocked).is_empty());
    }

    #[test]
    fn the_last_mod_list_is_there_at_the_next_start() {
        let t = tempfile::tempdir().unwrap();
        let open = || App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let s = open();
        assert!(kept_now(&s).is_none(), "nothing was read yet");
        let listed = |uid: &str, source: &str| ModInfo { uid: uid.into(), name: "A".into(), source: source.into(), ..Default::default() };
        s.net.keep(KEPT, &vec![listed("github:a/b", "github"), listed("vice:c", boards::VICE), listed("vice:d", boards::VICE)]).unwrap();
        lock(&s.settings).links = vec![listed("vice:d", boards::VICE)];
        let kept: Vec<_> = kept_now(&s).unwrap().mods.into_iter().map(|m| m.info.uid).collect();
        assert_eq!(kept, ["github:a/b", "vice:d"], "a source that is off stays out, the user's own link does not");
        let s = open();
        assert_eq!(kept_now(&s).unwrap().mods[0].info.name, "A");
        assert_eq!(lock(&s.catalogue).len(), 1, "its page opens before the sources answer");
        assert!(kept_now(&s).is_none(), "never over a list that is newer");
    }

    #[test]
    fn a_remembered_window_size_fits_the_screen() {
        let had = |width, height| WindowSize { width, height, maximized: false };
        assert_eq!(fitting(had(1600.0, 900.0), (1920.0, 1040.0)), Some((1600.0, 900.0)));
        assert_eq!(fitting(had(3000.0, 200.0), (1920.0, 1040.0)), Some((1920.0, 640.0)));
        assert_eq!(fitting(WindowSize::default(), (1920.0, 1040.0)), None);
    }

    #[test]
    fn a_mod_windows_security_flagged_returns_to_discover() {
        let gone = |v: &str| facts::Fact { files: Some(false), bad: Some(v.into()), ..Default::default() };
        let mut all = Facts::from([("flagged".to_string(), gone("v2")), ("empty".to_string(), gone("v1"))]);
        let p = |uid: &str, v: &str, e: &str| Problem { uid: uid.into(), version: Some(v.into()), error: Some(e.into()), ..Default::default() };
        let seen = [p("flagged", "v2", "Windows Security flagged this download as X, so Palm did not install it."), p("empty", "v1", "Nothing to install")];
        assert!(relist(&mut all, &seen));
        assert_eq!((all["flagged"].files, &all["flagged"].bad), (Some(true), &None));
        assert_eq!(all["empty"], gone("v1"), "a release without files stays off the list");
        assert!(!relist(&mut all, &seen), "nothing left to do");
    }

    #[test]
    fn a_gone_runner_is_dropped_only_when_a_working_one_of_its_kind_is_set_up() {
        let t = tempfile::tempdir().unwrap();
        let new = t.path().join("shadder-v11-engine.exe");
        fs::write(&new, "MZ").unwrap();
        let old = t.path().join("gone").join("shadder-v10-engine.exe");
        let vodka = t.path().join("vodka.exe");
        assert!(gone_twin(&old, [&new].into_iter()));
        assert!(!gone_twin(&old, [&vodka].into_iter()));
        assert!(!gone_twin(&new, [&new].into_iter()));
    }

    #[test]
    fn an_optional_source_waits_to_be_turned_on() {
        let all: Vec<SourceInfo> = sources::all().iter().map(|s| s.info()).collect();
        let used = |s: &Settings| all.iter().filter(|i| s.uses(i)).map(|i| i.id).collect::<Vec<_>>();
        // Settings saved by an earlier Palm do not know the new list.
        let mut s: Settings = serde_json::from_str(r#"{"sourcesOff":["github"]}"#).unwrap();
        assert_eq!(used(&s), ["portwatch", "gta6mods"]);
        assert!(s.lists.is_empty(), "lists are new and start empty");
        s.sources_on.push(gta6modsfr::ID.into());
        assert_eq!(used(&s), ["portwatch", "gta6mods", gta6modsfr::ID]);
        s.sources_on.push(boards::LIBERTY.into());
        assert_eq!(used(&s).last(), Some(&boards::LIBERTY));
    }

    #[test]
    fn a_palm_two_releases_behind_must_update() {
        use serde_json::json;
        let latest = json!({ "version": "1.0.20", "oldest": "1.0.19" });
        let must = |have| too_old(have, "1.0.20", &latest);
        assert!(must("1.0.18") && must("1.0.9") && !must("1.0.19") && !must("1.0.20"));
        assert!(!too_old("1.0.25", "1.1.0", &json!({ "oldest": "1.0.25" })) && too_old("1.0.24", "1.1.0", &json!({ "oldest": "1.0.25" })));
        for odd in [json!({}), json!({ "oldest": null }), json!({ "oldest": "" }), json!({ "oldest": "9.0.0" })] {
            assert!(!too_old("1.0.1", "1.0.20", &odd), "{odd}");
        }
    }

    #[test]
    fn an_update_that_did_not_go_through_is_remembered() {
        let t = tempfile::tempdir().unwrap();
        assert!(!update_failed(t.path(), "1.1.6"));
        fs::write(update_tried(t.path()), "1.1.6").unwrap();
        assert!(update_failed(t.path(), "1.1.6") && !update_failed(t.path(), "1.1.7"));
        let said = |code| update_error(std::io::Error::from_raw_os_error(code).into()).to_string();
        assert!(said(5) == UPDATE_STOPPED && said(225) == UPDATE_STOPPED && said(2) != UPDATE_STOPPED);
    }

    #[test]
    fn newer_means_a_higher_number() {
        assert!(is_newer("v0.10.0", "v0.9.2") && !is_newer("v0.9.0", "v0.9.2") && !is_newer("1.0", "v1.0.0"));
        assert!(is_newer("nightly-b", "nightly-a") && !is_newer("x", "x"));
    }

    #[test]
    fn vise_manager_installed_as_vise_is_told_from_vise() {
        let wrong = |uid: &str, file: &str| wrong_vise(uid, &[library::RecFile { path: file.into(), sha256: String::new(), slot: None, backup: None, game: false }]);
        assert!(wrong(foundation::VISE, "mods/python313.dll"));
        assert!(!wrong(foundation::VISE, "bin/vise_core.dll") && !wrong("x", "mods/python313.dll"));
        assert!(is_newer("v1.0.0", ""));
    }

    #[test]
    fn palm_follows_the_engine_lmb_starts_and_back() {
        let (t, exe) = runner::tests::lmb_fixture();
        let app = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let (bin, home) = (exe.parent().unwrap().to_path_buf(), exe.parent().unwrap().parent().unwrap().to_path_buf());
        let rec = |id: &str, at: PathBuf| -> Record {
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(&at, id).unwrap();
            let file = library::RecFile { sha256: fsx::sha256_file(&at).unwrap(), path: at, slot: Some(runner::Slot::Plugin), backup: None, game: false };
            serde_json::from_value(serde_json::json!({
                "id": id, "change": id, "info": ModInfo { uid: id.into(), name: id.into(), ..Default::default() }, "version": "1", "asset": "a.zip",
                "runnerDir": bin, "installedAt": "", "updatedAt": "", "files": [file], "dirs": [],
                "framework": null, "manifestId": null, "needs": [], "builds": null, "seenBuild": null, "adopted": false, "report": null
            })).unwrap()
        };
        fsx::write_json(&app.data.join("installed.json"), &[rec("t:a", bin.join("plugins/A.asi"))]).unwrap();
        app.save_settings(Settings { runner_exe: Some(exe.clone()), mods_dir: Some(bin.join("mods")), ..app.settings() }).unwrap();
        app.follow().unwrap();
        assert_eq!(app.settings().runner_exe, Some(exe.clone()), "hosted: nothing changes");

        // Native: new installs go beside the launcher at once, and the mod left in bin waits for an answer.
        let new = runner::tests::lmb_native(&exe);
        assert_eq!(app.runner().unwrap().unwrap().dir, home);
        app.follow().unwrap();
        let set = app.settings();
        assert_eq!((set.runner_exe, set.mods_dir, set.move_skipped), (Some(new.clone()), Some(home.join("mods")), None));
        assert_eq!(app.library.load().unwrap()[0].runner_dir, bin);
        assert_eq!(move_offer(&app).map(|o| (o.to, o.mods)), Some((new.clone(), 3)), "the mod and the two plugins of VISE");

        // Copied over by hand: only the record goes along, and nothing is asked.
        fs::create_dir_all(home.join("plugins")).unwrap();
        for f in ["A.asi", "vise-luau.asi", "vise-vfs.asi"] {
            fs::copy(bin.join("plugins").join(f), home.join("plugins").join(f)).unwrap();
        }
        app.follow().unwrap();
        let all = app.library.load().unwrap();
        assert_eq!((all.len(), &all[0].runner_dir, &all[0].files[0].path), (1, &home, &home.join("plugins/A.asi")));
        assert!(move_offer(&app).is_none());

        // Back to the engine in bin, which still has the same file.
        fs::rename(&new, home.join("larp.exe.off")).unwrap();
        app.follow().unwrap();
        assert_eq!((app.settings().runner_exe, app.library.load().unwrap()[0].runner_dir.clone()), (Some(exe), bin));
    }

    #[test]
    fn a_change_that_waits_its_turn_is_not_refused() {
        let t = tempfile::tempdir().unwrap();
        let app = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| (0..300).for_each(|_| drop(app.claim(true).unwrap())));
            }
        });
    }

    #[test]
    fn a_test_version_updates_to_the_next_one_and_never_to_an_older_release() {
        let list = |tags: &[(&str, bool)]| -> Vec<forge::Release> {
            let asset = |t: &str| forge::Asset { name: "m.zip".into(), url: format!("https://x/{t}"), size: 0, sha256: None, unusable: None, recommended: true, score: 0 };
            tags.iter().map(|(t, pre)| forge::Release { tag: (*t).into(), prerelease: *pre, assets: vec![asset(t)], ..Default::default() }).collect()
        };
        let offered = |l: &[forge::Release], have: &str| newer_release(l, have).map(|r| r.tag.clone());
        let l = list(&[("v0.4.0-rc.2", true), ("v0.4.0-rc.1", true), ("v0.3.3", false)]);
        assert_eq!(offered(&l, "v0.4.0-rc.1").as_deref(), Some("v0.4.0-rc.2"));
        assert_eq!(from_test_version(&l, "v0.4.0-rc.1").as_deref(), Some("v0.4.0-rc.2"), "not v0.3.3");
        assert_eq!(from_test_version(&l, "v0.4.0-rc.2").as_deref(), Some("v0.4.0-rc.2"), "installed again, not v0.3.3");
        assert_eq!((offered(&l, "v0.3.3"), from_test_version(&l, "v0.3.3")), (None, None), "a full release gets no test version");
        let l = list(&[("v0.4.0", false), ("v0.4.0-rc.2", true)]);
        assert_eq!(offered(&l, "v0.4.0-rc.2").as_deref(), Some("v0.4.0"));
        assert_eq!(offered(&l, "v0.4.0"), None);
    }

    #[test]
    fn a_download_deleted_while_palm_is_open_is_named_so_it_can_be_fetched_again() {
        let t = tempfile::tempdir().unwrap();
        let (data, file) = (t.path().join("data"), t.path().join("m.luau"));
        fs::create_dir_all(&data).unwrap();
        fs::write(&file, "x").unwrap();
        let item = downloads::Item { id: "1".into(), info: ModInfo::default(), version: None, file: "m.luau".into(), url: "https://x/m.luau".into(), path: file.clone(), sha256: Some("ab".into()), size: 1, received: 1, state: downloads::State::Done, error: None, speed: 0, etag: None, added: String::new() };
        fsx::write_json(&data.join("downloads.json"), &[item]).unwrap();
        let app = App::open(data, false, &|| Box::new(|_| {})).unwrap();
        fs::remove_file(file).unwrap();
        assert_eq!(app.prepare_now(From::Download("1".into())).err().unwrap().to_string(), downloads::MOVED);
    }

    #[tokio::test]
    async fn an_old_answer_never_says_there_is_no_update() {
        let t = tempfile::tempdir().unwrap();
        let app = App::open(t.path().join("data"), true, &|| Box::new(|_| {})).unwrap();
        let url = "https://api.github.com/repos/a/b/releases?per_page=10";
        let saved = t.path().join("data/cache").join(hex::encode(<sha2::Sha256 as sha2::Digest>::digest(url)));
        fs::create_dir_all(saved.parent().unwrap()).unwrap();
        fs::write(&saved, r#"[{"tag_name":"v1.2.1","assets":[{"name":"m.zip","browser_download_url":"https://x/m.zip"}]}]"#).unwrap();
        let asked = |at: u64| fs::write(saved.with_extension("json"), serde_json::json!({ "url": url, "etag": null, "at": at }).to_string()).unwrap();
        app.net.hold("api.github.com");
        let m = ModInfo { uid: "github:a/b".into(), forge: "github".into(), repo: "a/b".into(), ..Default::default() };
        asked(crate::net::unix());
        assert!(newer(&app, &m, &m.uid, "v1.2.1", false, false).await.unwrap().is_none(), "asked just now");
        asked(0);
        assert!(newer(&app, &m, &m.uid, "v1.2.1", false, false).await.is_err());
        assert_eq!(newer(&app, &m, &m.uid, "v1.2.0", false, false).await.unwrap().unwrap().tag, "v1.2.1");
    }

    #[test]
    fn local_files_are_named_by_what_they_hold() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("README.md"), "\n# Free GTA+ for all\ntext").unwrap();
        fs::write(t.path().join("mod.json"), r#"{"id":"A.B","name":"Nice"}"#).unwrap();
        let mut i = ModInfo { name: "x".into(), ..Default::default() };
        name_from_contents(t.path(), &mut i).unwrap();
        assert_eq!((i.name.as_str(), i.uid.as_str()), ("Nice", "file:a.b"));
        assert!(policy::refused(&i).is_some());
    }
}
