//! Vodka integration. Folder order, host rules and the on/off file names mirror Vodka's
//! own code (`apps/larp/src/mods.rs`, `launcher/src-tauri/src/mods.rs`) and VISE's
//! `docs/launcher-integration.md`, so a mod toggled here shows the same state in Vodka's
//! Mods page and the other way round.

use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{fsx, pe};

pub const GAME_EXE: &str = "game_scarlett_master.exe";
const PROXY: &str = "xinput1_4.dll";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Runner {
    pub exe: PathBuf,
    pub dir: PathBuf,
    /// True for `vodka*.exe`. Other larp-family runners share the loader but are not Vodka.
    pub is_vodka: bool,
    /// What to call it: Vodka, Shadder, LMB or the exe's own name.
    pub name: String,
    /// Shadder's or LMB's own data folder, where its saves live.
    pub data_dir: Option<PathBuf>,
    pub version: Option<String>,
    /// A test build, such as a release candidate, going by its version or folder name.
    pub test: bool,
    /// Where new native mods go: the extra folder when one is set, else `mods` beside the exe.
    pub native_dir: PathBuf,
    /// Folders Vodka reads, in its order. The first copy of a file name wins.
    pub native_dirs: Vec<PathBuf>,
    pub native_disabled: Option<String>,
    pub launcher_config: Option<PathBuf>,
    pub vise: Option<Vise>,
    pub vicehook_native: bool,
    pub running: bool,
    pub warnings: Vec<String>,
    /// A mod folder the user chose without a supported runner. Palm only copies files into it.
    pub custom: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Vise {
    pub version: Option<String>,
    pub target_build: Option<String>,
    pub enabled: bool,
    pub plugins: String,
    pub scripts: String,
    pub has_luau: bool,
    pub has_vfs: bool,
    pub has_vicehook: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Slot {
    Native,
    Plugin,
    Script,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundMod {
    pub name: String,
    pub path: PathBuf,
    pub slot: Slot,
    pub enabled: bool,
    pub size: u64,
    /// A same-named file in an earlier folder is loaded instead of this one.
    pub shadowed: bool,
}

/// The parts of Vodka's `launcher-config.json` Palm reads. Palm never writes this file.
#[derive(Debug, Default, Clone)]
pub struct LauncherConfig {
    pub path: PathBuf,
    pub runner: Option<PathBuf>,
    pub game: Option<PathBuf>,
    pub mods_dir: Option<PathBuf>,
    pub data: Option<PathBuf>,
    pub native_disabled: bool,
}

pub fn launcher_config(roaming: &Path) -> Option<LauncherConfig> {
    let path = roaming.join("app.skuza.vodka").join("launcher-config.json");
    let json: Value = fsx::read_json(&path).ok()?;
    let dir = |k: &str| json["paths"][k].as_str().filter(|s| !s.is_empty()).map(PathBuf::from);
    json.is_object().then(|| LauncherConfig {
        runner: dir("larpExe"),
        game: dir("gameDir"),
        mods_dir: dir("modsDir"),
        data: dir("dataDir"),
        native_disabled: json["launch"]["disableNativeMods"] == true,
        path,
    })
}

pub fn is_runner_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".exe")
        && (n.starts_with("vodka") || n.starts_with("larp") || is_shadder(&n))
        && !["launcher", "setup", "update", "install", "crash"].iter().any(|w| n.contains(w))
}

/// The version a runner's own folder names.
pub fn version_of(exe: &Path) -> Option<String> {
    let dir = exe.parent()?;
    (kind(exe) == Some(LMB)).then(|| lmb_version(dir)).flatten().or_else(|| version(dir))
}

/// "Vodka", "Shadder" or "LMB" from the exe's own name and place, even when the file is gone.
pub fn kind(exe: &Path) -> Option<&'static str> {
    let n = exe.file_name()?.to_str()?.to_ascii_lowercase();
    if n.starts_with("vodka") {
        Some("Vodka")
    } else if is_shadder(&n) {
        Some("Shadder")
    } else if n.starts_with("larp") && is_runner_name(&n) && lmb_home(exe.parent()?).is_some() {
        Some(LMB)
    } else {
        None
    }
}

/// larp-more-better, by the short name its own launcher uses.
pub const LMB: &str = "LMB";
pub const LMB_LAUNCHER: &str = "larp-launcher.exe";

/// LMB keeps its engine in `bin`, and its launcher, settings, saves and a second `mods` one
/// folder up: that folder, for LMB's `bin`. A `bin` that is gone is judged by its name alone.
pub fn lmb_home(dir: &Path) -> Option<PathBuf> {
    let home = dir.parent().filter(|_| dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")))?;
    let there = [LMB_LAUNCHER, "lmb.toml", r"bin\version.json"].iter().any(|f| home.join(f).is_file());
    (there || !dir.is_dir()).then(|| home.to_path_buf())
}

/// Whether a file or folder name says it is the build for LMB, which is a larp runner.
pub fn names_lmb(name: &str) -> bool {
    name.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).any(|w| ["lmb", "larp", "larpmorebetter"].contains(&w))
}

/// The `key = value` lines under `[section]` of LMB's `lmb.toml`, texts without their quotes.
/// shortcut: one value per line, as LMB writes it; use a TOML parser if it starts to write more.
pub fn toml_section(text: &str, section: &str) -> Vec<(String, String)> {
    let mut here = false;
    let mut out = vec![];
    for line in text.lines().map(str::trim) {
        if let Some(head) = line.strip_prefix('[') {
            here = head.split(']').next().is_some_and(|s| s.trim() == section);
        } else if let Some((k, v)) = line.split_once('=').filter(|_| here && !line.starts_with('#')) {
            let v = v.trim();
            let value = match v.chars().next() {
                Some('\'') => v[1..].split('\'').next().unwrap_or_default().to_string(),
                // A basic string escapes like JSON does.
                Some('"') => serde_json::Deserializer::from_str(v).into_iter::<String>().next().and_then(Result::ok).unwrap_or_default(),
                _ => v.split('#').next().unwrap_or_default().trim().to_string(),
            };
            out.push((k.trim().trim_matches(['"', '\'']).to_string(), value));
        }
    }
    out
}

fn toml_value(text: &str, section: &str, key: &str) -> Option<String> {
    toml_section(text, section).into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
}

/// What Palm reads from `lmb.toml`. Palm never writes this file.
#[derive(Debug, Default)]
pub struct LmbConfig {
    pub game: Option<PathBuf>,
    /// The launcher's first setup is finished, so it can start the game by itself.
    pub ready: bool,
    /// Why LMB starts without native mods.
    no_mods: Option<&'static str>,
    /// Where the saves are. None: the folder all larp builds share.
    data: Option<PathBuf>,
}

pub fn lmb_config(home: &Path) -> LmbConfig {
    let text = fs::read_to_string(home.join("lmb.toml")).unwrap_or_default();
    let game = toml_value(&text, "meta", "game_dir").filter(|v| !v.trim().is_empty()).map(|v| PathBuf::from(v.trim()));
    LmbConfig {
        // The setting may name the game's exe instead of its folder.
        game: game.map(|g| if g.is_file() { g.parent().unwrap_or(&g).to_path_buf() } else { g }),
        ready: toml_value(&text, "meta", "setup_done").as_deref() == Some("true"),
        no_mods: if toml_value(&text, "mods", "clean_launch").as_deref() == Some("true") {
            Some("Clean Session is on in LMB's launcher, so the game starts without mods.")
        } else if toml_value(&text, "overrides", "LARP_NO_MODS").as_deref() == Some("1") {
            Some("LARP_NO_MODS=1 is set in LMB's launcher, so it loads no native mods.")
        } else {
            None
        },
        // LMB drops the variable when the override is empty, and the engine then uses the shared folder.
        data: match toml_value(&text, "overrides", "LARP_DATA_DIR") {
            Some(v) if v.is_empty() => None,
            Some(v) if Path::new(&v).is_absolute() => Some(v.into()),
            _ => Some(home.join("data")),
        },
    }
}

fn lmb_version(dir: &Path) -> Option<String> {
    let json: Value = fsx::read_json(&dir.join("version.json")).ok()?;
    json["version"].as_str().map(|v| v.trim_start_matches('v').to_string()).filter(|v| !v.is_empty())
}

/// Shadder's engine (`engine\shadder-v11-engine.exe`) is a Vodka-based runner with the same mod folders.
fn is_shadder(lower: &str) -> bool {
    lower.starts_with("shadder") && lower.contains("engine")
}

/// `DataDir` from Shadder's `shadder-*.ini`, one folder above the engine.
fn shadder_data(dir: &Path) -> Option<PathBuf> {
    let top = dir.parent()?;
    let ini = fs::read_dir(top).ok()?.flatten().map(|e| e.path()).find(|p| {
        let n = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        n.starts_with("shadder") && n.ends_with(".ini")
    })?;
    let text = fs::read_to_string(ini).ok()?;
    let v = text.lines().find_map(|l| l.trim().strip_prefix("DataDir=").map(str::trim))?;
    Some(PathBuf::from(v)).filter(|p| p.is_absolute())
}

pub fn validate_exe(exe: &Path) -> Result<PathBuf> {
    ensure!(exe.is_absolute(), "Choose a full path to vodka.exe");
    let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    ensure!(
        !name.to_ascii_lowercase().starts_with("shadder") || is_runner_name(name),
        "That is Shadder's launcher. Choose engine\\shadder-v11-engine.exe in the same folder instead."
    );
    ensure!(!name.eq_ignore_ascii_case(LMB_LAUNCHER), "That is LMB's launcher. Choose larp.exe in the bin folder beside it instead.");
    ensure!(
        is_runner_name(name),
        "{name} is not a supported runner. Choose vodka.exe itself, not its launcher or the game's own program."
    );
    ensure!(exe.is_file(), "{} does not exist or cannot be opened", exe.display());
    let dir = exe.parent().context("Runner has no folder")?;
    ensure!(
        !dir.join(GAME_EXE).exists() || dir.join("SDL3.dll").exists(),
        "This folder holds only the game. Choose the folder where Vodka is installed."
    );
    Ok(dir.to_path_buf())
}

/// Read the game build from the manifest shipped beside the game. `None` means unknown.
pub fn game_build(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join("MicrosoftGame.Config")).ok()?;
    let re = regex::Regex::new(r#"<Identity[^>]*\sVersion="([\d.]+)""#).unwrap();
    Some(re.captures(&text)?[1].to_string())
}

pub fn validate_game(dir: &Path) -> Result<()> {
    ensure!(dir.is_dir(), "{} does not exist or cannot be opened", dir.display());
    ensure!(
        dir.join(GAME_EXE).is_file(),
        "{GAME_EXE} is not in this folder. Choose the folder that holds it."
    );
    Ok(())
}

/// Vodka stamps no version into its exe. The launcher notes the tag it installed: in `.al-release.txt`
/// beside the exe of a downloaded release (3.5.4 on), in `.launcher-source` at the source root of
/// one it built. Either names a release candidate in full (0.9.0-rc.4).
/// Otherwise the changelog's first release heading is the only local source, beside the exe in
/// a release or at the source root of a local build; it names a candidate as its release (0.9.0).
fn version(dir: &Path) -> Option<String> {
    let number = r"v?(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)";
    let read = |file: &str, re: &str| {
        let re = regex::Regex::new(re).unwrap();
        dir.ancestors().take(3).find_map(|d| Some(re.captures(&fs::read_to_string(d.join(file)).ok()?)?[1].to_string()))
    };
    let tag = format!(r"(?m)^tag={number}\s*$");
    read(".al-release.txt", &tag).or_else(|| read(".launcher-source", &tag)).or_else(|| read("CHANGELOG.md", &format!("(?m)^## {number}")))
}

/// A test build: its version has a pre-release part (0.9.0-rc.4), or its folder or the one
/// above is named like one (Vodka-0.9.0-rc.2, Vodka Beta). The user can say otherwise in Palm.
pub fn is_test_build(exe: &Path, version: Option<&str>) -> bool {
    const RELEASE: &[&str] = &["rc", "beta", "alpha", "preview", "pre", "prerelease", "nightly", "canary", "experimental"];
    // Plain words only count on the exe's own folder: C:\dev\Vodka or C:\Test\Vodka is a stable Vodka.
    const PLAIN: &[&str] = &["test", "testing", "dev"];
    let named = exe.ancestors().skip(1).take(2).enumerate().filter_map(|(i, d)| Some((i, d.file_name()?.to_str()?))).any(|(i, n)| {
        n.to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| RELEASE.contains(&w) || (i == 0 && PLAIN.contains(&w)) || (w.starts_with("rc") && w[2..].chars().all(|c| c.is_ascii_digit())))
    });
    named || version.is_some_and(|v| v.contains('-'))
}

fn vise(dir: &Path, warnings: &mut Vec<String>) -> Option<Vise> {
    if !dir.join("vise_core.dll").is_file() {
        return None;
    }
    let bundle: Value = fsx::read_json(&dir.join("vise-bundle.json")).unwrap_or_default();
    let (mut plugins, mut scripts) = ("plugins".to_string(), "scripts".to_string());
    for line in fs::read_to_string(dir.join("vise.ini")).unwrap_or_default().lines() {
        let line = line.split([';', '#']).next().unwrap_or_default();
        let Some((k, v)) = line.split_once('=') else { continue };
        let slot = match k.trim().to_ascii_lowercase().as_str() {
            "plugins_dir" => &mut plugins,
            "scripts_dir" => &mut scripts,
            _ => continue,
        };
        match fsx::safe_rel(v.trim()) {
            Ok(rel) => *slot = rel,
            Err(e) => warnings.push(format!("vise.ini: {e}")),
        }
    }
    let plugin = |n: &str| dir.join(&plugins).join(n).is_file();
    // Without the profile for its build VISE loads, matches nothing and runs no plugin or script.
    if let Some(b) = bundle["target_build"].as_str()
        && !dir.join("profiles").join(format!("{b}.json")).is_file()
    {
        warnings.push(format!("VISE is missing profiles\\{b}.json, so VISE and its mods will not load. Update or reinstall VISE."));
    }
    Some(Vise {
        version: bundle["version"].as_str().map(str::to_owned),
        target_build: bundle["target_build"].as_str().map(str::to_owned),
        enabled: dir.join(PROXY).is_file(),
        has_luau: plugin("vise-luau.asi"),
        has_vfs: plugin("vise-vfs.asi"),
        has_vicehook: dir.join("ViceHook.dll").is_file(),
        plugins,
        scripts,
    })
}

/// `any`: every runner exe in that folder counts. LMB's launcher starts the build made for the
/// PC's processor, such as larp-znver5.exe.
pub(crate) fn is_running(exe: &Path, any: bool) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    // If Windows will not list processes, a running game still holds its files open, which
    // stops the change and rolls it back.
    let Ok(mut sys) = System::new() else { return false };
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    let low = |p: &Path| p.to_string_lossy().to_ascii_lowercase();
    let sibling = |e: &Path| any && e.parent().map(low) == exe.parent().map(low) && e.file_name().is_some_and(|n| is_runner_name(&n.to_string_lossy()));
    sys.processes().values().any(|p| p.exe().is_some_and(|e| low(e) == low(exe) || sibling(e)))
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    // Spelled the same is the usual case, and needs no look at the disk.
    if a.as_os_str().eq_ignore_ascii_case(b.as_os_str()) {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
    }
}

/// The name a custom mod folder goes by, so it is never taken for an official runner.
pub const CUSTOM: &str = "Custom folder";

/// A folder the user chose to install mods into. It must exist and take new files.
pub fn custom(dir: &Path) -> Result<Runner> {
    ensure!(dir.is_absolute(), "Enter a full path, such as C:\\Games\\mods");
    ensure!(dir.is_dir(), "{} does not exist or is not a folder", dir.display());
    ensure!(!dir.join(GAME_EXE).exists(), "That is the game's own folder. Choose a separate mod folder.");
    let probe = dir.join(".palm-write-check");
    fs::write(&probe, b"").with_context(|| format!("Palm cannot write to {}", dir.display()))?;
    let _ = fs::remove_file(&probe);
    let mut warnings = Vec::new();
    Ok(Runner {
        is_vodka: false,
        name: CUSTOM.into(),
        data_dir: None,
        version: None,
        test: false,
        vicehook_native: dir.join("ViceHook.dll").is_file(),
        native_dir: dir.to_path_buf(),
        native_dirs: vec![dir.to_path_buf()],
        native_disabled: None,
        launcher_config: None,
        vise: vise(dir, &mut warnings),
        running: false,
        exe: dir.to_path_buf(),
        dir: dir.to_path_buf(),
        warnings,
        custom: true,
    })
}

/// A path without `.exe` is a custom mod folder.
pub fn is_custom(path: &Path) -> bool {
    !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

/// Inspect a runner. `extra` is the separate mod folder chosen in Palm, if any.
pub fn inspect(exe: &Path, extra: Option<&Path>, launcher: Option<&LauncherConfig>) -> Result<Runner> {
    if is_custom(exe) {
        return custom(exe);
    }
    let dir = validate_exe(exe)?;
    let mut warnings = Vec::new();
    let default = dir.join("mods");
    let home = kind(exe).filter(|k| *k == LMB).and_then(|_| lmb_home(&dir));
    let lmb = home.as_deref().map(lmb_config);
    // Vodka's launcher config only applies when that launcher starts this very exe.
    let launcher = launcher.filter(|l| l.runner.as_deref().is_some_and(|r| same_path(r, exe)));
    let from_vodka = launcher
        .and_then(|l| l.mods_dir.clone())
        .or_else(|| env::var_os("LARP_MODS_DIR").filter(|v| home.is_none() && !v.is_empty()).map(PathBuf::from))
        .or_else(|| home.as_ref().map(|h| h.join("mods")));
    let mut native_dirs: Vec<PathBuf> = from_vodka.iter().cloned().collect();
    if !native_dirs.iter().any(|d| same_path(d, &default)) {
        native_dirs.push(default.clone());
    }
    if home.is_some() {
        // The last place LMB looks, shared with other larp builds.
        native_dirs.extend(env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("larp").join("mods")).filter(|d| d.is_dir()));
    }
    let native_dir = match extra {
        Some(chosen) => {
            if !native_dirs.iter().any(|d| same_path(d, chosen)) {
                warnings.push(if home.is_some() {
                    format!("LMB does not read {}. Clear the separate mod folder in Palm's Settings.", chosen.display())
                } else {
                    format!(
                        "Vodka does not read {} yet. Set it as the extra mods folder in Vodka's launcher, or clear the separate mod folder in Palm's Settings.",
                        chosen.display()
                    )
                });
            }
            chosen.to_path_buf()
        }
        None => default,
    };
    let native_disabled = if launcher.is_some_and(|l| l.native_disabled) {
        Some("Native mods are switched off in Vodka's launcher.".to_string())
    } else if let Some(why) = lmb.as_ref().and_then(|l| l.no_mods) {
        Some(why.to_string())
    } else if env::var("LARP_NO_MODS").is_ok_and(|v| v.trim() == "1") {
        Some("LARP_NO_MODS=1 is set, so the runner loads no native mods.".to_string())
    } else {
        None
    };
    let name = exe.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let vise = vise(&dir, &mut warnings);
    let shadder = is_shadder(&name);
    let version = lmb.as_ref().and_then(|_| lmb_version(&dir)).or_else(|| version(&dir));
    Ok(Runner {
        is_vodka: name.starts_with("vodka"),
        name: kind(exe).map_or_else(|| name.trim_end_matches(".exe").into(), Into::into),
        data_dir: if shadder { shadder_data(&dir) } else { lmb.and_then(|l| l.data) },
        test: is_test_build(exe, version.as_deref()),
        version,
        vicehook_native: native_dirs.iter().any(|d| d.join("ViceHook.dll").is_file()),
        native_dir,
        native_dirs,
        native_disabled,
        launcher_config: launcher.map(|l| l.path.clone()),
        vise,
        running: is_running(exe, home.is_some()),
        exe: exe.to_path_buf(),
        dir,
        warnings,
        custom: false,
    })
}

/// `x.asi.off` and `x.asi.disabled` are both parked forms of `x.asi`.
fn active_name(file: &str) -> (&str, bool) {
    match file.rsplit_once('.') {
        Some((base, s)) if s.eq_ignore_ascii_case("off") || s.eq_ignore_ascii_case("disabled") => (base, false),
        _ => (file, true),
    }
}

fn has_ext(name: &str, exts: &[&str]) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Everything the loaders would pick up, on or off, whoever put it there.
pub fn scan(r: &Runner) -> Vec<FoundMod> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut read = |dir: &Path, slot: Slot, parked: bool, exts: &[&str]| {
        let Ok(entries) = fs::read_dir(dir) else { return };
        let mut files: Vec<_> = entries.flatten().collect();
        files.sort_by_key(|e| e.file_name());
        for entry in files {
            let Ok(file) = entry.file_name().into_string() else { continue };
            let Ok(meta) = fs::symlink_metadata(entry.path()) else { continue };
            let (name, active) = active_name(&file);
            if !meta.is_file() || !has_ext(name, exts) || file == crate::keylist::SCRIPT {
                continue;
            }
            let enabled = active && !parked;
            let shadowed = slot == Slot::Native && enabled && !seen.insert(name.to_ascii_lowercase());
            found.push(FoundMod { name: name.into(), path: entry.path(), slot, enabled, size: meta.len(), shadowed });
        }
    };
    for dir in &r.native_dirs {
        read(dir, Slot::Native, false, &["asi", "dll"]);
    }
    if !r.native_dirs.iter().any(|d| same_path(d, &r.native_dir)) {
        read(&r.native_dir, Slot::Native, false, &["asi", "dll"]);
    }
    if let Some(v) = &r.vise {
        for (rel, slot, ext) in [(&v.plugins, Slot::Plugin, "asi"), (&v.scripts, Slot::Script, "luau")] {
            let dir = r.dir.join(rel);
            read(&dir, slot, false, &[ext]);
            read(&dir.join(".disabled"), slot, true, &[ext]);
            if slot == Slot::Script && r.name == LMB {
                read(&dir.join("disabled"), slot, true, &[ext]);
            }
        }
    }
    found
}

/// The path a loadable file moves to when switched on or off. LMB's launcher parks scripts in
/// `scripts\disabled`; everything else that has a folder for it uses `.disabled`.
pub fn toggled_path(path: &Path, slot: Slot, enable: bool) -> Result<PathBuf> {
    let file = path.file_name().and_then(|n| n.to_str()).context("Unreadable file name")?;
    let (name, _) = active_name(file);
    let parent = path.parent().context("No parent folder")?;
    let lmb = |scripts: Option<&Path>| slot == Slot::Script && scripts.and_then(Path::parent).is_some_and(|bin| lmb_home(bin).is_some());
    let in_parked = parent.file_name().is_some_and(|n| n.eq_ignore_ascii_case(".disabled") || (n.eq_ignore_ascii_case("disabled") && lmb(parent.parent())));
    let home = if in_parked { parent.parent().context("No parent folder")? } else { parent };
    Ok(match (enable, slot) {
        (true, _) => home.join(name),
        (false, Slot::Native) => home.join(format!("{name}.disabled")),
        (false, _) => home.join(if lmb(Some(home)) { "disabled" } else { ".disabled" }).join(name),
    })
}

/// Move one loadable file on or off. Never replaces a file that is already there.
pub fn toggle(path: &Path, slot: Slot, enable: bool) -> Result<PathBuf> {
    let to = toggled_path(path, slot, enable)?;
    if to == path {
        return Ok(to);
    }
    ensure!(!to.exists(), "{} already exists, so nothing was changed", to.display());
    fs::create_dir_all(to.parent().context("No parent folder")?)?;
    fsx::rename_new(path, &to)?;
    // Leave no empty `.disabled` folder behind; this fails harmlessly while others are parked.
    if let Some(parked) = path.parent().filter(|_| enable && slot != Slot::Native && path.parent() != to.parent()) {
        let _ = fs::remove_dir(parked);
    }
    Ok(to)
}

/// Switch VISE itself on or off, after confirming the proxy really is VISE's.
pub fn toggle_vise(r: &Runner, enable: bool) -> Result<()> {
    ensure!(r.vise.is_some(), "VISE is not installed");
    let on = r.dir.join(PROXY);
    let offs: Vec<_> =
        ["off", "disabled"].iter().map(|s| r.dir.join(format!("{PROXY}.{s}"))).filter(|p| p.exists()).collect();
    ensure!(
        on.exists() as usize + offs.len() == 1,
        "Expected exactly one xinput1_4.dll, on or off. Sort out the extra copies first."
    );
    let from = if on.exists() { on.clone() } else { offs[0].clone() };
    ensure!(is_vise_proxy(&from), "{} is not VISE's loader, so it was left alone", from.display());
    let to = if enable { on } else { r.dir.join(format!("{PROXY}.off")) };
    if from != to { fsx::rename_new(&from, &to) } else { Ok(()) }
}

/// VISE's proxy is recognised by the bootstrap symbol it looks up, as Vodka does.
pub fn is_vise_proxy(path: &Path) -> bool {
    let needle = b"vise_core_bootstrap\0";
    fs::metadata(path).is_ok_and(|m| m.len() < 16 << 20)
        && fs::read(path).is_ok_and(|b| b.starts_with(b"MZ") && b.windows(needle.len()).any(|w| w == needle))
}

/// What an existing native library needs, for the Vodka page.
pub fn needs_vicehook(path: &Path) -> bool {
    pe::inspect(path).is_some_and(|p| p.imports_from("vicehook.dll"))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A runner folder with VISE, shaped like the real ones. No real install is touched.
    pub fn fixture() -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("runner");
        fs::create_dir_all(dir.join("mods")).unwrap();
        fs::create_dir_all(dir.join("plugins")).unwrap();
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("vodka.exe"), "MZ").unwrap();
        fs::write(dir.join("SDL3.dll"), "MZsdl").unwrap();
        fs::write(dir.join("vise_core.dll"), "MZ").unwrap();
        fs::write(dir.join("ViceHook.dll"), "MZ").unwrap();
        fs::write(dir.join(PROXY), b"MZ..vise_core_bootstrap\0..").unwrap();
        fs::write(dir.join("plugins/vise-luau.asi"), "MZ").unwrap();
        fs::write(dir.join("plugins/vise-vfs.asi"), "MZ").unwrap();
        fs::write(dir.join("vise-bundle.json"), r#"{"version":"0.6.2","target_build":"1.0.2.1"}"#).unwrap();
        fs::create_dir_all(dir.join("profiles")).unwrap();
        fs::write(dir.join("profiles/1.0.2.1.json"), "{}").unwrap();
        let exe = dir.join("vodka.exe");
        (t, exe)
    }

    #[test]
    fn the_launchers_tag_names_a_release_candidate_the_changelog_does_not() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("target").join("release");
        fs::create_dir_all(&dir).unwrap();
        fs::write(t.path().join("CHANGELOG.md"), "# Changelog\n\n## 0.9.0 - Smooth frame pacing\n\n## 0.8.2 - Older\n").unwrap();
        assert_eq!(version(&dir).as_deref(), Some("0.9.0"));
        fs::write(t.path().join(".launcher-source"), "channel=version\ntag=v0.9.0-rc.4\nhead=2c10381\n").unwrap();
        assert_eq!(version(&dir).as_deref(), Some("0.9.0-rc.4"));
        assert!(is_test_build(&dir.join("vodka.exe"), version(&dir).as_deref()));
        // A tag that is no version, such as a branch build, leaves the changelog's word
        fs::write(t.path().join(".launcher-source"), "channel=branch\ntag=main\n").unwrap();
        assert_eq!(version(&dir).as_deref(), Some("0.9.0"));
        // A release the launcher downloaded has its tag beside the exe
        fs::write(dir.join(".al-release.txt"), "tag=v0.9.1-rc.1\nexe=vodka.exe\nprerelease=1\n").unwrap();
        assert_eq!(version(&dir).as_deref(), Some("0.9.1-rc.1"));
    }

    #[test]
    fn toggles_use_vodkas_own_names_and_round_trip() {
        let (_t, exe) = fixture();
        let dir = exe.parent().unwrap();
        for (rel, slot, off) in [
            ("mods/a.asi", Slot::Native, "mods/a.asi.disabled"),
            ("plugins/p.asi", Slot::Plugin, "plugins/.disabled/p.asi"),
            ("scripts/s.luau", Slot::Script, "scripts/.disabled/s.luau"),
        ] {
            fs::write(dir.join(rel), "x").unwrap();
            let parked = toggle(&dir.join(rel), slot, false).unwrap();
            assert_eq!(parked, dir.join(off));
            let r = inspect(&exe, None, None).unwrap();
            assert!(scan(&r).iter().any(|m| m.path == parked && !m.enabled));
            assert_eq!(toggle(&parked, slot, true).unwrap(), dir.join(rel));
        }
    }

    #[test]
    fn toggle_refuses_to_replace() {
        let (_t, exe) = fixture();
        let mods = exe.parent().unwrap().join("mods");
        fs::write(mods.join("a.asi"), "new").unwrap();
        fs::write(mods.join("a.asi.disabled"), "old").unwrap();
        assert!(toggle(&mods.join("a.asi"), Slot::Native, false).is_err());
        assert_eq!(fs::read_to_string(mods.join("a.asi.disabled")).unwrap(), "old");
    }

    #[test]
    fn launcher_settings_apply_only_to_the_runner_it_starts() {
        let (t, exe) = fixture();
        let extra = t.path().join("extra");
        fs::create_dir_all(&extra).unwrap();
        fs::write(extra.join("x.asi"), "1").unwrap();
        fs::write(exe.parent().unwrap().join("mods/X.ASI"), "2").unwrap();
        let mut l = LauncherConfig {
            runner: Some(exe.clone()),
            mods_dir: Some(extra.clone()),
            native_disabled: true,
            ..Default::default()
        };
        let r = inspect(&exe, None, Some(&l)).unwrap();
        assert_eq!(r.native_dirs[0], extra);
        assert!(r.native_disabled.is_some());
        let shadowed: Vec<_> = scan(&r).into_iter().filter(|m| m.shadowed).collect();
        assert_eq!(shadowed.len(), 1);
        assert_eq!(shadowed[0].name, "X.ASI");
        l.runner = Some(t.path().join("other.exe"));
        let r = inspect(&exe, None, Some(&l)).unwrap();
        assert_eq!(r.native_dirs.len(), 1);
        assert!(r.native_disabled.is_none());
    }

    #[test]
    fn vise_toggle_checks_the_proxy() {
        let (_t, exe) = fixture();
        let r = inspect(&exe, None, None).unwrap();
        assert_eq!(r.vise.as_ref().unwrap().version.as_deref(), Some("0.6.2"));
        toggle_vise(&r, false).unwrap();
        assert!(r.dir.join("xinput1_4.dll.off").exists());
        toggle_vise(&r, true).unwrap();
        fs::write(r.dir.join(PROXY), "MZ someone else").unwrap();
        assert!(toggle_vise(&r, false).is_err());
    }

    #[test]
    fn shadder_engine_is_a_runner_with_its_own_data_folder() {
        let t = tempfile::tempdir().unwrap();
        let top = t.path().join("SHADDER-v10.0-Windows");
        let eng = top.join("engine");
        fs::create_dir_all(eng.join("mods")).unwrap();
        fs::write(top.join("Shadder.exe"), "MZ").unwrap();
        fs::write(eng.join("shadder-v10-engine.exe"), "MZ").unwrap();
        let data = t.path().join("data");
        fs::write(top.join("shadder-v10.ini"), format!("GameExe=C:\\x\\game_scarlett_master.exe\nDataDir={}\n", data.display())).unwrap();
        assert!(validate_exe(&top.join("Shadder.exe")).unwrap_err().to_string().contains("engine"));
        let r = inspect(&eng.join("shadder-v10-engine.exe"), None, None).unwrap();
        assert_eq!((r.name.as_str(), r.is_vodka), ("Shadder", false));
        assert_eq!(r.data_dir, Some(data));
        assert_eq!(r.native_dir, eng.join("mods"));
    }

    /// An LMB folder as its release unpacks it, with VISE in `bin`. Returns the engine's exe.
    pub fn lmb_fixture() -> (tempfile::TempDir, PathBuf) {
        let (t, old) = fixture();
        let home = t.path().join("LarpMoreBetter-0.8.1");
        fs::create_dir_all(home.join("mods")).unwrap();
        fs::rename(old.parent().unwrap(), home.join("bin")).unwrap();
        fs::rename(home.join("bin/vodka.exe"), home.join("bin/larp.exe")).unwrap();
        fs::write(home.join("bin/larp-znver5.exe"), "MZ").unwrap();
        fs::write(home.join("bin/version.json"), r#"{"version":"v0.8.1"}"#).unwrap();
        fs::write(home.join(LMB_LAUNCHER), "MZ").unwrap();
        (t, home.join("bin").join("larp.exe"))
    }

    #[test]
    fn lmb_is_read_from_bin_and_the_folder_above() {
        let (t, exe) = lmb_fixture();
        let bin = exe.parent().unwrap();
        let home = bin.parent().unwrap();
        let r = inspect(&exe, None, None).unwrap();
        assert_eq!((r.name.as_str(), r.is_vodka, r.version.as_deref(), r.test), (LMB, false, Some("0.8.1"), false));
        assert_eq!(r.native_dirs[..2], [home.join("mods"), bin.join("mods")], "LMB's own order");
        assert_eq!((&r.native_dir, r.data_dir.clone()), (&bin.join("mods"), Some(home.join("data"))));
        assert!(r.native_disabled.is_none() && r.vise.is_some());
        assert!(validate_exe(&home.join(LMB_LAUNCHER)).unwrap_err().to_string().contains("bin folder"));

        // The launcher's settings, written as TOML in either kind of quotes
        let game = t.path().join("GTA VI");
        fs::write(home.join("lmb.toml"), format!("[meta]\ngame_dir = '{}' # mine\nsetup_done = true\n[mods]\nclean_launch = true\n[overrides]\nLARP_DATA_DIR = \"E:\\\\Saves\\\\larp\"\n", game.display())).unwrap();
        let c = lmb_config(home);
        assert_eq!((c.game, c.ready), (Some(game), true));
        let r = inspect(&exe, None, None).unwrap();
        assert_eq!(r.data_dir, Some(PathBuf::from(r"E:\Saves\larp")));
        assert!(r.native_disabled.unwrap().contains("Clean Session"));

        // Known by its place once the folder is gone; a plain larp build elsewhere is not LMB
        assert_eq!(kind(Path::new(r"C:\gone\LMB\bin\larp.exe")), Some(LMB));
        assert_eq!(kind(Path::new(r"C:\gone\larp\larp.exe")), None);
        let other = t.path().join("other").join("bin");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("larp.exe"), "MZ").unwrap();
        assert_eq!(inspect(&other.join("larp.exe"), None, None).unwrap().name, "larp");
    }

    #[test]
    fn lmb_parks_scripts_where_its_launcher_does() {
        let (_t, exe) = lmb_fixture();
        let bin = exe.parent().unwrap();
        for (rel, slot, off) in [
            ("scripts/s.luau", Slot::Script, "scripts/disabled/s.luau"),
            ("plugins/p.asi", Slot::Plugin, "plugins/.disabled/p.asi"),
            ("../mods/a.asi", Slot::Native, "../mods/a.asi.disabled"),
        ] {
            let on = bin.join(rel);
            fs::write(&on, "x").unwrap();
            let parked = toggle(&on, slot, false).unwrap();
            assert_eq!(parked, bin.join(off));
            let name = on.file_name().unwrap().to_string_lossy().into_owned();
            assert!(scan(&inspect(&exe, None, None).unwrap()).iter().any(|m| m.name == name && !m.enabled), "{rel}");
            assert_eq!(toggle(&parked, slot, true).unwrap(), on);
        }
        assert!(!bin.join("scripts/disabled").exists());
        // Parked by Palm before it knew LMB
        assert_eq!(toggled_path(&bin.join("scripts/.disabled/s.luau"), Slot::Script, true).unwrap(), bin.join("scripts/s.luau"));
    }

    #[test]
    fn refuses_launchers_and_the_game_itself() {
        let (_t, exe) = fixture();
        let dir = exe.parent().unwrap();
        for n in ["vodka-launcher.exe", GAME_EXE] {
            fs::write(dir.join(n), "MZ").unwrap();
            assert!(validate_exe(&dir.join(n)).is_err());
        }
        assert!(validate_exe(Path::new("vodka.exe")).is_err());
    }

    #[test]
    fn a_custom_folder_is_its_own_mod_folder_and_never_an_official_runner() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("my mods");
        fs::create_dir_all(&dir).unwrap();
        let r = inspect(&dir, None, None).unwrap();
        assert!(r.custom && !r.is_vodka);
        assert_eq!((r.name.as_str(), &r.native_dir, &r.dir), (CUSTOM, &dir, &dir));
        assert!(!dir.join(".palm-write-check").exists());
        assert!(inspect(&t.path().join("missing"), None, None).unwrap_err().to_string().contains("does not exist"));
        assert!(inspect(Path::new("relative"), None, None).is_err());
        fs::write(dir.join(GAME_EXE), "MZ").unwrap();
        assert!(inspect(&dir, None, None).unwrap_err().to_string().contains("game"));
    }

    #[test]
    fn tells_test_builds_from_stable_ones() {
        let p = |s: &str| PathBuf::from(s);
        assert!(is_test_build(&p(r"C:\Games\Vodka-0.9.0-rc.2\vodka.exe"), Some("0.9.0")));
        assert!(is_test_build(&p(r"C:\Games\Vodka Beta\vodka.exe"), None));
        assert!(is_test_build(&p(r"C:\Games\Vodka\vodka.exe"), Some("0.9.1-rc.1")));
        assert!(is_test_build(&p(r"C:\Games\VodkaRC3\vodka.exe"), None) == false, "only whole words count");
        assert!(is_test_build(&p(r"C:\Games\Vodka rc3\vodka.exe"), None));
        assert!(!is_test_build(&p(r"C:\Games\Vodka\vodka.exe"), Some("0.8.2")));
        assert!(!is_test_build(&p(r"D:\Devices\Vodka\vodka.exe"), None));
        assert!(!is_test_build(&p(r"C:\dev\Vodka\vodka.exe"), Some("0.8.2")), "a plain word above the folder is not a test build");
        assert!(is_test_build(&p(r"C:\Games\Vodka Test\vodka.exe"), None));
        assert!(is_test_build(&p(r"C:\Games\Vodka-0.9.0-rc.2\Vodka\vodka.exe"), None));
        assert!(!is_test_build(&p(r"C:\Users\x\Desktop\Vodka-0.8.2\vodka.exe"), Some("0.8.2")));
    }
}
