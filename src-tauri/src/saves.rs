//! The game's saves and crash reports, in the data folder Vodka keeps for the title.
//! Folder rules follow Vodka's `crates/larp-core/src/config.rs`; the crash report format
//! follows `crates/larp-loader/src/crash.rs`.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{fsx, runner::{LauncherConfig, Runner, same_path}};

pub const TITLE: &str = "7952987A";
/// Automatic copies kept. Copies made by hand stay until deleted.
const KEEP: usize = 20;
const MOST: u64 = 1 << 30;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Copy {
    pub id: String,
    pub at: String,
    pub why: String,
    pub by_hand: bool,
    pub size: u64,
    sha: String,
    /// Save folders in order; each one's copy is the folder named by its position.
    from: Vec<PathBuf>,
    /// Settings files in order; each one's copy is `settings/<position>`.
    pub settings: Vec<PathBuf>,
}

/// A saved game, as the game's own list shows it.
#[derive(Debug, PartialEq, Serialize)]
pub struct Slot {
    pub name: String,
    pub at: Option<String>,
    /// The percentage the game's load menu shows for it, before rounding.
    pub progress: Option<f32>,
}

/// A copy and the saved games in it.
#[derive(Debug, Serialize)]
pub struct Listed {
    #[serde(flatten)]
    pub copy: Copy,
    slots: Vec<Slot>,
}

pub fn listed(store: &Path) -> Vec<Listed> {
    list(store)
        .into_iter()
        .map(|copy| Listed { slots: (0..copy.from.len()).flat_map(|i| slots(&store.join(i_dir(&copy.id, i)))).collect(), copy })
        .collect()
}

/// The file that holds a blob of a save: its place in the manifest, which other blobs, such as those of
/// VISE's scripts, can move. The manifest is the slot's name twice, then the blobs, each with its length first.
fn blob(dir: &Path, name: &str, usual: &str) -> PathBuf {
    let place = || {
        let bytes = fs::read(dir.join("manifest")).ok()?;
        let (mut rest, mut names) = (bytes.as_slice(), vec![]);
        while let Some((n, tail)) = rest.split_first_chunk::<4>() {
            let n = u32::from_le_bytes(*n) as usize;
            names.push(tail.get(..n)?);
            rest = &tail[n..];
        }
        names.iter().skip(2).position(|n| *n == name.as_bytes())
    };
    dir.join(place().map_or_else(|| usual.into(), |i| i.to_string()))
}

/// The percentage in the plain start of a save's data, which must carry the same time as its header.
fn progress(data: &Path, time: &[u8]) -> Option<f32> {
    use std::io::Read;
    let mut b = [0; 0x15C];
    fs::File::open(data).ok()?.read_exact(&mut b).ok()?;
    let percent = f32::from_le_bytes(b[0x158..0x15C].try_into().ok()?);
    (b.starts_with(b"ASAV") && &b[0x20..0x28] == time && (0.0..=100.0).contains(&percent)).then_some(percent)
}

/// The saved games in a save folder, newest first. In a slot's header the time is at byte 16 and
/// the name at byte 36.
pub fn slots(dir: &Path) -> Vec<Slot> {
    let mut newest: std::collections::BTreeMap<String, (u64, PathBuf)> = Default::default();
    for f in fsx::walk(dir).unwrap_or_default() {
        let parts: Vec<&str> = f.split('/').collect();
        let [.., slot, version, _] = parts[..] else { continue };
        let Some(n) = version.strip_prefix('v').and_then(|v| v.parse().ok()).filter(|_| slot.starts_with("SARC")) else { continue };
        if newest.get(slot).is_none_or(|(old, _)| *old < n) {
            newest.insert(slot.into(), (n, dir.join(&f).parent().unwrap_or(dir).to_path_buf()));
        }
    }
    let read = |v: &Path| -> Option<Slot> {
        let b = fs::read(blob(v, "Save Game Header", "1")).ok().filter(|b| b.len() > 36)?;
        let name: Vec<u16> = b[36..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        let time = u32::from_le_bytes([b[16], b[17], b[18], b[19]]);
        let at = chrono::DateTime::<chrono::Utc>::from_timestamp(time.into(), 0).filter(|_| time > 0);
        Some(Slot { name: String::from_utf16_lossy(&name), at: at.map(|t| t.to_rfc3339()), progress: progress(&blob(v, "Save Game Data", "0"), &b[16..24]) })
    };
    let mut out: Vec<Slot> = newest.values().filter_map(|(_, f)| read(f)).collect();
    out.sort_by(|a, b| b.at.cmp(&a.at));
    out
}

/// The settings that go with the saves: the runner's own, VISE's and those beside the mods.
pub fn settings(r: &Runner, titles: &[PathBuf]) -> Vec<PathBuf> {
    let own = ["settings.ini", "menu_style.ini", "controls.ini", "storage/settings/settings.xml"];
    let mut out: Vec<PathBuf> = titles.iter().flat_map(|t| own.iter().map(|f| t.join(f))).collect();
    if r.name == crate::runner::SUSPECT {
        // Suspect keeps this one file for every title.
        out.extend(r.data_dir.iter().map(|d| d.join("suspect.toml")));
    }
    out.push(r.dir.join("vise.ini"));
    let plugins = r.vise.as_ref().map(|v| r.dir.join(&v.plugins));
    for dir in r.native_dirs.iter().chain([&r.native_dir]).chain(&plugins) {
        let mut found: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        found.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ini")) && !out.contains(p));
        found.sort();
        out.append(&mut found);
    }
    out.retain(|p| p.is_file());
    out
}

/// Every place this Vodka may keep the title's data. A launcher can point it elsewhere.
pub fn folders(r: &Runner, cfg: Option<&LauncherConfig>, local: &Path) -> Vec<PathBuf> {
    if r.custom {
        return vec![];
    }
    let cfg = cfg.filter(|c| c.runner.as_deref().is_some_and(|p| same_path(p, &r.exe)));
    let env = std::env::var_os("LARP_DATA_DIR").filter(|v| r.name != crate::runner::SUSPECT && !v.is_empty()).map(PathBuf::from);
    let mut out: Vec<PathBuf> = vec![];
    // Shadder names its own data folder; the shared larp one belongs to Vodka.
    let larp = r.data_dir.is_none().then(|| local.join("larp").join("data"));
    for base in [r.data_dir.clone(), env, cfg.and_then(|c| c.data.clone()), Some(r.dir.join("data")), larp] {
        let Some(dir) = base.map(|b| b.join(TITLE)).filter(|d| d.is_dir()) else { continue };
        if !out.iter().any(|o| same_path(o, &dir)) {
            out.push(dir);
        }
    }
    out
}

fn read(dir: &Path) -> Result<(String, u64)> {
    let (mut hash, mut size) = (Sha256::new(), 0);
    for rel in fsx::walk(dir)? {
        size += fs::metadata(dir.join(&rel))?.len();
        ensure!(size < MOST, "The save folder is unusually large, so Palm did not copy it");
        hash.update(rel.as_bytes());
        hash.update(fsx::sha256_file(&dir.join(&rel))?);
    }
    Ok((hex::encode(hash.finalize()), size))
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for rel in fsx::walk(from)? {
        fsx::copy_verified(&from.join(&rel), &to.join(&rel))?;
    }
    Ok(())
}

pub fn list(store: &Path) -> Vec<Copy> {
    let mut all: Vec<Copy> = fs::read_dir(store)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| fsx::read_json::<Copy>(&e.path().join("copy.json")).ok().filter(|c| !c.id.is_empty()))
        .collect();
    all.sort_by(|a, b| b.id.cmp(&a.id));
    all
}

/// Copy the saves, and the settings with them. Returns `None` when there are none, or when the newest copy already matches.
pub fn keep(store: &Path, titles: &[PathBuf], settings: &[PathBuf], why: &str, by_hand: bool) -> Result<Option<Copy>> {
    let from: Vec<PathBuf> = titles.iter().map(|t| t.join("saves")).filter(|d| fsx::walk(d).is_ok_and(|f| !f.is_empty())).collect();
    if from.is_empty() {
        return Ok(None);
    }
    let read = || -> Result<(String, u64)> {
        let mut all = from.iter().map(|d| read(d)).collect::<Result<Vec<_>>>()?;
        for p in settings {
            all.push((fsx::sha256_file(p)?, fs::metadata(p)?.len()));
        }
        Ok((all.iter().map(|(h, _)| h.as_str()).collect::<Vec<_>>().join("+"), all.iter().map(|(_, n)| n).sum()))
    };
    let (sha, size) = read()?;
    let old = list(store);
    // The newest copy of these same files: copies of another runner's saves may lie between.
    if let Some(c) = old.iter().find(|c| c.from == from && c.settings == settings).filter(|c| c.sha == sha) {
        if !by_hand || c.by_hand {
            return Ok(None);
        }
        // Asked for by hand: keep the automatic copy for good instead of copying it again.
        let c = Copy { by_hand, why: why.into(), ..c.clone() };
        fsx::write_json(&store.join(&c.id).join("copy.json"), &c)?;
        return Ok(Some(c));
    }
    let id = chrono::Utc::now().format("%Y%m%d-%H%M%S%3f").to_string();
    let dir = store.join(&id);
    let copied = || -> Result<Copy> {
        for (i, d) in from.iter().enumerate() {
            copy_dir(d, &dir.join(i.to_string()))?;
        }
        fs::create_dir_all(dir.join("settings"))?;
        for (i, p) in settings.iter().enumerate() {
            fsx::copy_verified(p, &dir.join("settings").join(i.to_string()))?;
        }
        ensure!(read()?.0 == sha, "The game was saving at that moment. Try again.");
        let c = Copy { id: id.clone(), at: chrono::Utc::now().to_rfc3339(), why: why.into(), by_hand, size, sha: sha.clone(), from: from.clone(), settings: settings.to_vec() };
        fsx::write_json(&dir.join("copy.json"), &c)?; // last: a copy without it is not listed
        Ok(c)
    };
    let c = copied().inspect_err(|_| {
        let _ = fs::remove_dir_all(&dir);
    })?;
    if !by_hand {
        for c in old.iter().filter(|c| !c.by_hand).skip(KEEP - 1) {
            let _ = fs::remove_dir_all(store.join(&c.id));
        }
    }
    Ok(Some(c))
}

pub fn forget(store: &Path, id: &str) -> Result<()> {
    ensure!(list(store).iter().any(|c| c.id == id), "This copy no longer exists");
    Ok(fs::remove_dir_all(store.join(id))?)
}

impl Copy {
    /// The title folders this copy came from, and goes back to.
    pub fn titles(&self) -> Vec<PathBuf> {
        self.from.iter().filter_map(|d| d.parent()).map(Into::into).collect()
    }
}

/// Put a copy back where it came from. The caller copies the present saves first.
pub fn restore(store: &Path, id: &str) -> Result<()> {
    let c = list(store).into_iter().find(|c| c.id == id).context("This copy no longer exists")?;
    let beside = |d: &Path, s: &str| d.with_file_name(format!("saves.palm-{s}"));
    // Everything is copied before anything is swapped.
    for (i, d) in c.from.iter().enumerate() {
        let new = beside(d, "new");
        let _ = fs::remove_dir_all(&new);
        copy_dir(&store.join(i_dir(&c.id, i)), &new)?;
    }
    let mut done: Vec<&PathBuf> = vec![];
    for d in &c.from {
        let (new, old) = (beside(d, "new"), beside(d, "old"));
        let swap = || -> Result<()> {
            ensure!(!old.exists(), "{} is left over from an earlier restore. Move it away first.", old.display());
            if d.exists() {
                fsx::rename_new(d, &old)?;
            }
            fsx::rename_new(&new, d).inspect_err(|_| {
                let _ = fsx::rename_new(&old, d);
            })
        };
        if let Err(e) = swap() {
            for d in done {
                if fsx::rename_new(d, &beside(d, "new")).is_ok() {
                    let _ = fsx::rename_new(&beside(d, "old"), d);
                }
            }
            for d in &c.from {
                let _ = fs::remove_dir_all(beside(d, "new"));
            }
            return Err(e.context("Your saves were left as they were"));
        }
        done.push(d);
    }
    for d in &c.from {
        let _ = fs::remove_dir_all(beside(d, "old"));
    }
    Ok(())
}

/// Put a copy's settings back and leave the saves alone. The caller copies the present ones first.
pub fn restore_settings(store: &Path, id: &str) -> Result<()> {
    let c = list(store).into_iter().find(|c| c.id == id).context("This copy no longer exists")?;
    ensure!(!c.settings.is_empty(), "This backup holds no settings");
    // Everything is read before anything is written.
    let read = |(i, p)| -> Result<(&PathBuf, Vec<u8>)> { Ok((p, fs::read(store.join(&c.id).join("settings").join(usize::to_string(&i)))?)) };
    for (p, bytes) in c.settings.iter().enumerate().map(read).collect::<Result<Vec<_>>>()? {
        fs::create_dir_all(p.parent().context("No folder")?)?;
        fsx::write_atomic(p, &bytes)?;
    }
    Ok(())
}

/// A runner's saves at a glance.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// Save slots (`SARC*` folders).
    pub slots: usize,
    /// When the game last wrote a save.
    pub last: Option<String>,
}

pub fn summary(title: &Path) -> Option<Summary> {
    let dir = title.join("saves");
    let files = fsx::walk(&dir).ok().filter(|f| !f.is_empty())?;
    let slots = files
        .iter()
        .filter_map(|f| f.split('/').find(|p| p.starts_with("SARC")))
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let last = files.iter().filter_map(|f| fs::metadata(dir.join(f)).and_then(|m| m.modified()).ok()).max();
    Some(Summary { slots, last: last.map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339()) })
}

/// Replace the saves in `to` with a copy of those in `from`. The caller copies `to`'s saves first.
pub fn import(from: &Path, to: &Path) -> Result<()> {
    let src = from.join("saves");
    ensure!(fsx::walk(&src).is_ok_and(|f| !f.is_empty()), "There are no saves to import");
    let (dst, new, old) = (to.join("saves"), to.join("saves.palm-new"), to.join("saves.palm-old"));
    ensure!(!old.exists(), "{} is left over from an earlier change. Move it away first.", old.display());
    let _ = fs::remove_dir_all(&new);
    let copied = || -> Result<()> {
        copy_dir(&src, &new)?;
        ensure!(read(&src)?.0 == read(&new)?.0, "The game was saving at that moment. Try again.");
        Ok(())
    };
    copied().inspect_err(|_| {
        let _ = fs::remove_dir_all(&new);
    })?;
    if dst.exists() {
        fsx::rename_new(&dst, &old)?;
    }
    if let Err(e) = fsx::rename_new(&new, &dst) {
        let _ = fsx::rename_new(&old, &dst);
        let _ = fs::remove_dir_all(&new);
        return Err(e.context("Your saves were left as they were"));
    }
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

fn i_dir(id: &str, i: usize) -> PathBuf {
    Path::new(id).join(i.to_string())
}

#[derive(Debug, PartialEq)]
pub struct Crash {
    pub at: u64,
    /// Libraries named in the report, the one nearest the fault first.
    pub files: Vec<String>,
    /// The game stopped itself in its own code, which Vodka's launcher explains as a missing or cut-off .rpf file.
    pub incomplete: bool,
}

/// A library in a crash report that is neither the game's, the runner's nor Windows' own, so it may come from a mod.
pub fn may_be_a_mod(file: &str, system: &Path) -> bool {
    static KNOWN: LazyLock<Regex> = LazyLock::new(|| {
        // The runner and its parts, graphics drivers and programs that draw over games. Loaders are in nearly every report.
        Regex::new(
            r"(?i)^(?:larp|vodka|shadder|suspect-image-|victory-suspect|sdl\d|d3d|dx|sl\.|nvngx|nvwgf|nvapi|nvoglv|nvgpucomp|nvmemmap|nvcuda|nvppe|nvldumd|nvrtum|amdxc|amdxn|amd_|amdihk|atiu|atidx|aticfx|igd|igc|igx|intel|libxess|xess|msvc|vcruntime|ucrt|concrt|gameoverlay|rtss|discord|graphics-hook|steam|eos|vise_core\.|vicehook\.)",
        )
        .unwrap()
    });
    !KNOWN.is_match(file) && !system.join(file).is_file()
}

/// The newest report in any crash log.
pub fn last_crash(titles: &[PathBuf]) -> Option<Crash> {
    titles.iter().filter_map(|t| parse_crash(&tail(&t.join("crashes.log"))?)).max_by_key(|c| c.at)
}

/// The time and the text of that report, for a problem report.
pub fn last_crash_text(titles: &[PathBuf]) -> Option<(u64, String)> {
    let logs = titles.iter().filter_map(|t| tail(&t.join("crashes.log")));
    let (crash, log) = logs.filter_map(|l| Some((parse_crash(&l)?, l))).max_by_key(|(c, _)| c.at)?;
    let from = log.rfind(&format!("unix time {}", crash.at))?;
    Some((crash.at, log[from..].into()))
}

fn tail(path: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(256 << 10))).ok()?;
    let mut b = vec![];
    f.read_to_end(&mut b).ok()?;
    Some(String::from_utf8_lossy(&b).into_owned())
}

fn parse_crash(log: &str) -> Option<Crash> {
    static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^unix time (\d+), process (\d+)").unwrap());
    static FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)([^\s\\/:]+\.(?:asi|dll))(?:\.disabled|\.off)?\+0x").unwrap());
    let last = HEAD.captures_iter(log).last()?;
    // The game's own code is in larp-image-<hash>.dll, in Suspect suspect-image-<hash>.dll. A mod can stop with the same code for its own reasons.
    static STOPPED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)unhandled exception 0x80000003 at (?:larp|suspect)-image-").unwrap());
    // One crash can write several reports, all from the same process.
    let first = HEAD.captures_iter(log).find(|c| c[2] == last[2])?;
    let mut files: Vec<String> = vec![];
    let log = &log[first.get(0)?.start()..];
    for c in FILE.captures_iter(log) {
        if !files.iter().any(|f| f.eq_ignore_ascii_case(&c[1])) {
            files.push(c[1].into());
        }
    }
    Some(Crash { at: last[1].parse().ok()?, files, incomplete: STOPPED.is_match(log) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(t: &Path) -> PathBuf {
        let d = t.join("data").join(TITLE);
        fs::create_dir_all(d.join("saves/a/blobs")).unwrap();
        fs::write(d.join("saves/a/manifest"), "one").unwrap();
        d
    }

    #[test]
    fn importing_replaces_the_saves_and_leaves_nothing_beside_them() {
        let t = tempfile::tempdir().unwrap();
        let a = title(&t.path().join("a"));
        let b = t.path().join("b").join(TITLE);
        fs::create_dir_all(b.join("saves/old")).unwrap();
        fs::write(b.join("saves/old/x"), "old").unwrap();
        import(&a, &b).unwrap();
        assert_eq!(fs::read_to_string(b.join("saves/a/manifest")).unwrap(), "one");
        assert!(!b.join("saves/old").exists());
        assert_eq!(fs::read_dir(&b).unwrap().count(), 1);
        assert!(summary(&b).is_some_and(|s| s.slots == 0 && s.last.is_some()));
        let empty = t.path().join("c").join(TITLE);
        fs::create_dir_all(&empty).unwrap();
        assert!(import(&empty, &b).is_err());
        assert_eq!(fs::read_to_string(b.join("saves/a/manifest")).unwrap(), "one", "untouched after a failed import");
    }

    #[test]
    fn saves_round_trip_and_unchanged_ones_are_not_copied_again() {
        let t = tempfile::tempdir().unwrap();
        let (d, store) = (title(t.path()), t.path().join("store"));
        let dirs = [d.clone()];
        let first = keep(&store, &dirs, &[], "x", false).unwrap().unwrap();
        assert!(keep(&store, &dirs, &[], "x", false).unwrap().is_none());
        assert!(keep(&store, &dirs, &[], "mine", true).unwrap().is_some_and(|c| c.by_hand && c.id == first.id), "kept for good");
        assert!(keep(&store, &dirs, &[], "mine", true).unwrap().is_none());
        assert_eq!(list(&store).len(), 1);
        fs::write(d.join("saves/a/manifest"), "two").unwrap();
        fs::write(d.join("saves/new"), "n").unwrap();
        assert!(keep(&store, &dirs, &[], "y", true).unwrap().is_some());
        restore(&store, &first.id).unwrap();
        assert_eq!(fs::read_to_string(d.join("saves/a/manifest")).unwrap(), "one");
        assert!(!d.join("saves/new").exists());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "nothing left beside the saves");
        assert_eq!(list(&store).len(), 2);
        forget(&store, &first.id).unwrap();
        assert!(restore(&store, &first.id).is_err() && forget(&store, "../x").is_err());
    }

    #[test]
    fn a_copy_knows_its_own_folders_and_other_runners_do_not_cause_repeats() {
        let t = tempfile::tempdir().unwrap();
        let (a, b, store) = (title(&t.path().join("a")), title(&t.path().join("b")), t.path().join("store"));
        let first = keep(&store, &[a.clone()], &[], "x", true).unwrap().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
        let other = keep(&store, &[b.clone()], &[], "x", true).unwrap().unwrap();
        assert_eq!((first.titles(), other.titles()), (vec![a.clone()], vec![b]));
        assert!(keep(&store, &[a], &[], "x", true).unwrap().is_none(), "unchanged since its own newest copy");
    }

    #[test]
    fn reads_the_progress_of_a_save_whose_blobs_a_script_moved() {
        let t = tempfile::tempdir().unwrap();
        let v = t.path().join("0009/user/SARC0015~b/v2");
        fs::create_dir_all(&v).unwrap();
        let time = 1_798_177_746u64.to_le_bytes();
        let mut head = vec![0u8; 296];
        head[16..24].copy_from_slice(&time);
        head[36] = b'A';
        let mut data = vec![0u8; 0x200];
        data[..4].copy_from_slice(b"ASAV");
        data[0x20..0x28].copy_from_slice(&time);
        data[0x158..0x15C].copy_from_slice(&74.25f32.to_le_bytes());
        for (f, b) in [("0", vec![1; 123]), ("1", vec![1; 106]), ("2", data.clone()), ("3", head)] {
            fs::write(v.join(f), b).unwrap();
        }
        let names = ["SARC0015", "SARC0015", "ExtendedShops.outfits", "ExtendedShops.styles", "Save Game Data", "Save Game Header"];
        fs::write(v.join("manifest"), names.iter().flat_map(|n| [&(n.len() as u32).to_le_bytes()[..], n.as_bytes()].concat()).collect::<Vec<u8>>()).unwrap();
        let s = slots(t.path()).remove(0);
        assert_eq!((s.name.as_str(), s.progress), ("A", Some(74.25)));
        // Data of another save, or not a percentage: nothing rather than something wrong.
        data[0x20] ^= 1;
        fs::write(v.join("2"), &data).unwrap();
        assert_eq!(slots(t.path())[0].progress, None);
        data[0x20] ^= 1;
        data[0x158..0x15C].copy_from_slice(&f32::NAN.to_le_bytes());
        fs::write(v.join("2"), &data).unwrap();
        assert_eq!(slots(t.path())[0].progress, None);
    }

    #[test]
    fn a_copy_shows_its_saved_games_and_gives_the_settings_back_alone() {
        let t = tempfile::tempdir().unwrap();
        let (d, store) = (title(t.path()), t.path().join("store"));
        let game = |slot: &str, version: u32, name: &str, at: u32| {
            let mut b = vec![0u8; 296];
            b[16..20].copy_from_slice(&at.to_le_bytes());
            for (i, u) in name.encode_utf16().enumerate() {
                b[36 + i * 2..38 + i * 2].copy_from_slice(&u.to_le_bytes());
            }
            let v = d.join(format!("saves/0009/user/{slot}/v{version}"));
            fs::create_dir_all(&v).unwrap();
            fs::write(v.join("1"), b).unwrap();
        };
        game("SARC0000~a", 9, "Old", 1_700_000_000);
        game("SARC0000~a", 10, "Première", 1_700_000_100);
        game("SARC0015~b", 2, "(Auto) Last", 1_700_000_200);
        let ini = d.join("settings.ini");
        fs::write(&ini, "a=1").unwrap();
        let settings = [ini.clone()];
        let first = keep(&store, &[d.clone()], &settings, "x", false).unwrap().unwrap();
        let all = listed(&store);
        assert_eq!(all[0].slots.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["(Auto) Last", "Première"]);
        assert_eq!(all[0].slots[0].at.as_deref(), Some("2023-11-14T22:16:40+00:00"));
        assert_eq!(all[0].slots[0].progress, None);

        std::thread::sleep(std::time::Duration::from_millis(3));
        fs::write(&ini, "a=2").unwrap();
        fs::write(d.join("saves/a/manifest"), "two").unwrap();
        assert!(keep(&store, &[d.clone()], &settings, "y", false).unwrap().is_some());
        restore_settings(&store, &first.id).unwrap();
        assert_eq!(fs::read_to_string(&ini).unwrap(), "a=1");
        assert_eq!(fs::read_to_string(d.join("saves/a/manifest")).unwrap(), "two");
        // Settings alone are a change too, and copies from before this have none to give back.
        assert!(keep(&store, &[d.clone()], &settings, "z", false).unwrap().is_some());
        let bare = keep(&store, &[d.clone()], &[], "w", false).unwrap().unwrap();
        assert!(restore_settings(&store, &bare.id).is_err());
    }

    #[test]
    fn settings_are_the_runners_own_and_those_beside_the_mods() {
        let (_t, exe) = crate::runner::tests::fixture();
        let dir = exe.parent().unwrap();
        let d = title(dir);
        for f in ["mods/a.ini", "mods/a.asi", "plugins/b.ini", "vise.ini"] {
            fs::write(dir.join(f), "x").unwrap();
        }
        fs::write(d.join("settings.ini"), "x").unwrap();
        let r = crate::runner::inspect(&exe, None, None).unwrap();
        let found = settings(&r, &[d.clone()]);
        assert_eq!(found, [d.join("settings.ini"), dir.join("vise.ini"), dir.join("mods/a.ini"), dir.join("plugins/b.ini")]);
    }

    #[test]
    fn suspects_settings_are_copied_and_put_back() {
        let (t, exe, _) = crate::runner::tests::suspect_fixture();
        let home = crate::runner::suspect_home(exe.parent().unwrap());
        let (d, toml, store) = (title(&home), home.join("data/suspect.toml"), t.path().join("store"));
        fs::write(&toml, "[controls]\nold = 1\n").unwrap();
        let r = crate::runner::inspect(&exe, None, None).unwrap();
        let found = settings(&r, &[d.clone()]);
        assert_eq!(found, [toml.clone()]);
        let c = keep(&store, &[d], &found, "x", true).unwrap().unwrap();
        fs::write(&toml, "[controls]\nnew = 1\n").unwrap();
        restore_settings(&store, &c.id).unwrap();
        assert_eq!(fs::read_to_string(&toml).unwrap(), "[controls]\nold = 1\n");
    }

    #[test]
    fn old_automatic_copies_go_but_copies_by_hand_stay() {
        let t = tempfile::tempdir().unwrap();
        let (d, store) = (title(t.path()), t.path().join("store"));
        for i in 0..KEEP + 4 {
            fs::write(d.join("saves/a/manifest"), i.to_string()).unwrap();
            keep(&store, &[d.clone()], &[], "x", i == 0).unwrap().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        let all = list(&store);
        assert_eq!((all.len(), all.iter().filter(|c| c.by_hand).count()), (KEEP + 1, 1));
    }

    #[test]
    fn a_locked_save_leaves_everything_in_place() {
        let t = tempfile::tempdir().unwrap();
        let (d, store) = (title(t.path()), t.path().join("store"));
        let c = keep(&store, &[d.clone()], &[], "x", false).unwrap().unwrap();
        fs::write(d.join("saves/a/manifest"), "two").unwrap();
        let open = fs::File::open(d.join("saves/a/manifest")).unwrap();
        assert!(restore(&store, &c.id).is_err());
        drop(open);
        assert_eq!(fs::read_to_string(d.join("saves/a/manifest")).unwrap(), "two");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
    }

    #[test]
    fn crash_reports_name_the_libraries_of_the_last_crash_only() {
        let log = "unix time 100, process 7\nlarp: unhandled exception 0xc0000005 at old.asi+0x1\n\
                   unix time 200, process 9\nlarp: unhandled exception 0xc0000005 at game.exe+0x5\n  #0  vi_radio.asi+0x10\n  #1  ViceHook.dll+0x2\n\
                   unix time 201, process 9\n  #0  VI_RADIO.asi+0x99\n";
        let c = parse_crash(log).unwrap();
        assert_eq!((c.at, c.files, c.incomplete), (201, vec!["vi_radio.asi".to_string(), "ViceHook.dll".into()], false));
        let stopped = |at: &str| parse_crash(&format!("unix time 300, process 4\nlarp: unhandled exception {at}+0x2237178\n")).unwrap().incomplete;
        assert!(stopped("0x80000003 at larp-image-b99f876b74d4a77f.dll"));
        assert!(!stopped("0x80000003 at vi_radio.asi") && !stopped("0xc0000005 at larp-image-b99f876b74d4a77f.dll"));
        let before = "unix time 100, process 7\nlarp: unhandled exception 0x80000003 at larp-image-1.dll+0x1\nunix time 200, process 9\nlarp: unhandled exception 0xc0000005 at x.asi+0x1\n";
        assert!(!parse_crash(before).unwrap().incomplete, "only the last crash counts");
        assert_eq!(parse_crash(""), None);
        // From a real report: the mod was no longer in the mods folder.
        let real = "unix time 300, process 4\nlarp: unhandled exception 0x80000003 at larp-image-b99f876b74d4a77f.dll+0x3bf4\n  #0  larp-image-b99f876b74d4a77f.dll+0x3bf4\n  #8  bbc_mods.dll+0x8e94a\n  #15 vodka.exe+0x2a9c2e\n  #16 KERNEL32.DLL+0x2dda7\n  #17 ntdll.dll+0xc9c6c\n  #18 nvwgf2umx.dll+0x1\n  #19 D3D12Core.dll+0x1\n";
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let odd: Vec<_> = parse_crash(real).unwrap().files.into_iter().filter(|f| may_be_a_mod(f, &system)).collect();
        assert_eq!(odd, ["bbc_mods.dll"]);
    }
}
