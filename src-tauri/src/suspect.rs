//! A VISE of the user's own in Suspect. Its launcher puts the VISE it comes with into the engine's folder
//! at every start while its menu switch is on. With the switch off and the launcher's note of its VISE out
//! of the way, it leaves any other VISE alone. Palm sees to both, and puts both back when its VISE goes.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    fsx,
    library::Record,
    plan::cmp_version,
    runner::{self, Runner},
};

/// In the engine's folder while the VISE there is the user's own.
const OURS: &str = "community/palm-vise.json";
/// Added to the name of the launcher's note while it is out of the way.
const ASIDE: &str = ".palm";

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Ours {
    /// The launcher's menu switch as the user had it.
    menu: bool,
}

/// Whether the VISE in this engine's folder is the user's own.
pub fn ours(dir: &Path) -> bool {
    dir.join(OURS).is_file()
}

/// The launcher's notes of the VISE it put there, `VISE-0.9.5.txt`, with this ending.
fn marks(dir: &Path, ending: &str) -> Vec<PathBuf> {
    let is = |n: &str| n.strip_prefix("VISE-").is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit())) && n.ends_with(&format!(".txt{ending}"));
    fs::read_dir(dir.join("community")).into_iter().flatten().flatten().filter(|e| is(&e.file_name().to_string_lossy())).map(|e| e.path()).collect()
}

/// Another VISE than the launcher's lies in this folder: its version, and the one the launcher put there.
pub fn foreign(dir: &Path) -> Option<(String, Option<String>)> {
    let bundle: Value = fsx::read_json(&dir.join("vise-bundle.json")).unwrap_or_default();
    let have = bundle["version"].as_str()?.to_string();
    let mark = marks(dir, "").first().and_then(|p| Some(p.file_stem()?.to_str()?.strip_prefix("VISE-")?.to_string()));
    (mark.as_deref() != Some(&have)).then_some((have, mark))
}

fn engines(home: &Path) -> Vec<PathBuf> {
    fs::read_dir(home.join("versions")).into_iter().flatten().flatten().map(|e| e.path()).filter(|d| runner::is_suspect_dir(d)).collect()
}

/// Turn the launcher's menu switch. Everything else in its settings stays.
fn set_menu(home: &Path, on: bool) -> Result<()> {
    let file = home.join("launcher").join("config.json");
    let mut json: Value = fsx::read_json(&file)?;
    // Without its settings the launcher starts with the switch on, whatever Palm would write.
    ensure!(json.is_object(), "Suspect's launcher has no settings yet. Open it once.");
    json["mod_menu"] = on.into();
    fsx::write_json(&file, &json)?;
    // As the launcher does when the switch is turned: what its last start could not do is settled.
    let _ = fs::remove_file(home.join("launcher").join("menu-problem.txt"));
    Ok(())
}

/// Keep the launcher away from the VISE in `dir`.
pub fn keep_off(dir: &Path) -> Result<()> {
    for m in marks(dir, "") {
        let mut to = m.clone().into_os_string();
        to.push(ASIDE);
        fs::rename(&m, to).with_context(|| format!("Moving {}", m.display()))?;
    }
    let home = runner::suspect_home(dir);
    if runner::suspect_config(&home).menu { set_menu(&home, false) } else { Ok(()) }
}

/// Bring the launcher in line with who looks after VISE in each engine of this home. `managed`: Palm does.
/// Only a change of hands is acted on, so a switch the user turns later stays as they want it.
pub fn settle(home: &Path, managed: &dyn Fn(&Path) -> bool) -> Result<()> {
    let all = engines(home);
    for dir in all.iter().filter(|d| managed(d) && !ours(d)) {
        // After an update of Suspect the switch is off already: the old engine's note says how it was.
        let was = |d: &PathBuf| fsx::read_json::<Ours>(&d.join(OURS)).is_ok_and(|o| o.menu);
        let menu = runner::suspect_config(home).menu || all.iter().any(was);
        fsx::write_json(&dir.join(OURS), &Ours { menu })?;
        keep_off(dir)?;
    }
    for dir in all.iter().filter(|d| !managed(d) && ours(d)) {
        let was: Ours = fsx::read_json(&dir.join(OURS))?;
        for m in marks(dir, ASIDE) {
            fs::rename(&m, m.with_extension("")).with_context(|| format!("Moving {}", m.display()))?;
        }
        if was.menu && !all.iter().any(|d| managed(d)) {
            set_menu(home, true)?;
        }
        fs::remove_file(dir.join(OURS))?;
    }
    Ok(())
}

/// Something wrong with VISE in Suspect. The page has the sentence for each `id`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    pub id: &'static str,
    /// The file or mods it is about.
    pub name: String,
    pub have: String,
    pub need: String,
}

/// The VISE a mod asked for when it was installed, whatever VISE was there then.
fn wants(rec: &Record) -> Option<String> {
    let re = regex::Regex::new(r"^(?:Needs VISE (\d[\d.]*)|VISE .*\n.*it needs (\d[\d.]*\d) or newer)").unwrap();
    let all = &rec.report.as_ref()?.findings;
    all.iter().find_map(|f| re.captures(&format!("{}\n{}", f.title, f.detail)).and_then(|c| Some(c.get(1).or(c.get(2))?.as_str().to_string())))
}

/// What is wrong with VISE in this Suspect. `here`: the mods installed in it.
pub fn check(r: &Runner, here: &[&Record]) -> Vec<Check> {
    let (dir, home) = (&r.dir, runner::suspect_home(&r.dir));
    let mut out = vec![];
    let mut add = |id, name: &str, have: &str, need: &str| out.push(Check { id, name: name.into(), have: have.into(), need: need.into() });
    let proxy = dir.join("xinput1_4.dll");
    if proxy.is_file() && !runner::is_vise_proxy(&proxy) {
        add("other", "xinput1_4.dll", "", "");
    } else if dir.join("vise").exists() {
        add("other", "vise", "", "");
    }
    if let Some(b) = r.vise.as_ref().and_then(|v| v.target_build.as_deref()).filter(|b| !dir.join("profiles").join(format!("{b}.json")).is_file()) {
        add("gone", &format!("profiles\\{b}.json"), "", "");
    }
    let config = runner::suspect_config(&home);
    if ours(dir) {
        let parked = ["off", "disabled"].iter().any(|e| dir.join(format!("xinput1_4.dll.{e}")).is_file());
        for f in ["vise_core.dll", "xinput1_4.dll"].iter().filter(|f| !dir.join(f).is_file() && !(parked && f.starts_with('x'))) {
            add("gone", f, "", "");
        }
        if config.menu || !marks(dir, "").is_empty() {
            add("switch", "", "", "");
        }
    } else {
        // The launcher's note of what its last start could not do, for "<version> on".
        let note = fs::read_to_string(home.join("launcher").join("menu-problem.txt")).unwrap_or_default();
        let of = format!("{} on", dir.file_name().unwrap_or_default().to_string_lossy());
        let why = note.split_once('\n').filter(|(l, _)| config.menu && l.trim() == of).and_then(|(_, w)| w.lines().next()).unwrap_or_default();
        if let Some((have, mark)) = foreign(dir) {
            add("mixed", mark.as_deref().unwrap_or_default(), &have, "");
        } else if let Some(f) = why.strip_prefix("menu_blocked:").filter(|f| !dir.join(f).is_file()) {
            add("taken", f, "", "");
        } else if let Some(f) = why.strip_prefix("vise_shared:VISE conflict: ") {
            add("conflict", f, "", "");
        }
        // An antivirus can take a plugin between two starts, when the launcher has noted nothing yet.
        for f in ["vise-menu.asi", "vise-luau.asi", "vise-vfs.asi"] {
            let at = dir.join("plugins");
            if config.menu && !why.contains(f) && !marks(dir, "").is_empty() && !at.join(f).is_file() && !at.join(".disabled").join(f).is_file() {
                add("part", &format!("plugins\\{f}"), "", "");
            }
        }
        let need: Vec<&str> = here.iter().filter(|x| x.needs.iter().any(|n| n == "vise")).map(|x| x.info.name.as_str()).collect();
        if !config.menu && !need.is_empty() && r.vise.as_ref().is_some_and(|v| !v.enabled) {
            add("off", &need.join(", "), "", "");
        }
    }
    if let Some(have) = r.vise.as_ref().and_then(|v| v.version.as_deref()) {
        for (x, need) in here.iter().filter_map(|x| Some((x, wants(x)?))).filter(|(_, n)| cmp_version(have, n).is_lt()) {
            add("old", &x.info.name, have, &need);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::tests::{suspect_fixture, suspect_install};

    const PROXY: &str = "MZ vise_core_bootstrap\0";

    /// An engine as the launcher leaves it after a start, with its settings.
    fn started() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let (t, exe, _) = suspect_fixture();
        let dir = exe.parent().unwrap().to_path_buf();
        let home = runner::suspect_home(&dir);
        for (f, text) in [
            ("vise_core.dll", "MZ"),
            ("xinput1_4.dll", PROXY),
            ("vise-bundle.json", r#"{"version":"0.9.5","target_build":"1.0.2.1"}"#),
            ("profiles/1.0.2.1.json", "{}"),
            ("plugins/vise-menu.asi", "MZ"),
            ("plugins/vise-luau.asi", "MZ"),
            ("plugins/.disabled/vise-vfs.asi", "MZ"),
            ("community/VISE-0.9.5.txt", "licence"),
            ("community/VISE-menu-credits.txt", "credits"),
        ] {
            fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            fs::write(dir.join(f), text).unwrap();
        }
        fs::create_dir_all(home.join("launcher")).unwrap();
        fs::write(home.join("launcher/config.json"), r#"{"game_dir":"C:\\G","mod_menu":true,"defaults_round":3,"later":{"a":1}}"#).unwrap();
        (t, dir, home)
    }

    fn look(dir: &Path) -> Runner {
        runner::inspect(&dir.join("victory-suspect.exe"), None, None).unwrap()
    }
    fn found(dir: &Path, here: &[&Record]) -> Vec<String> {
        check(&look(dir), here).into_iter().map(|c| [c.id, &c.name, &c.have, &c.need].join("|").trim_end_matches('|').to_string()).collect()
    }
    fn rec(name: &str, title: &str, detail: &str) -> Record {
        serde_json::from_value(serde_json::json!({
            "id": name, "change": "1", "info": { "uid": name, "name": name }, "version": null, "asset": "", "runnerDir": "", "installedAt": "", "updatedAt": "",
            "files": [], "dirs": [], "framework": null, "manifestId": null, "needs": ["vise"], "adopted": false,
            "report": { "verdict": "green", "findings": [{ "level": "pass", "basis": "author", "title": title, "detail": detail, "risk": "", "advice": "", "files": [], "mods": [], "fix": null }] }
        }))
        .unwrap()
    }

    #[test]
    fn vise_changes_hands_and_back_without_losing_the_launchers_settings() {
        let (_t, dir, home) = started();
        let before = fs::read(home.join("launcher/config.json")).unwrap();
        let json = || fsx::read_json::<Value>(&home.join("launcher/config.json")).unwrap();
        settle(&home, &|_| false).unwrap();
        assert_eq!(fs::read(home.join("launcher/config.json")).unwrap(), before, "nothing to do, nothing written");
        assert!(look(&dir).vise.unwrap().own);

        settle(&home, &|_| true).unwrap();
        let v = look(&dir).vise.unwrap();
        assert!(!v.own && v.enabled && ours(&dir));
        assert_eq!((&json()["mod_menu"], &json()["later"]["a"], &json()["game_dir"]), (&false.into(), &1.into(), &"C:\\G".into()));
        assert!(marks(&dir, "").is_empty() && dir.join("community/VISE-menu-credits.txt").is_file());
        assert!(found(&dir, &[]).is_empty());

        // The user turns the switch on in the launcher: Palm says so and leaves it, until they ask.
        set_menu(&home, true).unwrap();
        fs::write(home.join("launcher/menu-problem.txt"), "v2.2.1 on\nvise_shared:VISE conflict: vise_core.dll").unwrap();
        settle(&home, &|_| true).unwrap();
        assert_eq!((found(&dir, &[]), &json()["mod_menu"]), (vec!["switch".to_string()], &true.into()));
        keep_off(&dir).unwrap();
        assert!(found(&dir, &[]).is_empty() && !home.join("launcher/menu-problem.txt").exists());

        // Suspect updates: the new engine takes over how the switch was, and the old one is given back.
        let new = suspect_install(&home, "v2.3.0", "suspect.toml", 200).parent().unwrap().to_path_buf();
        settle(&home, &|d| d == new).unwrap();
        assert!(ours(&new) && !ours(&dir) && marks(&dir, "").len() == 1);
        assert_eq!(json()["mod_menu"], false);
        settle(&home, &|_| false).unwrap();
        assert_eq!(json()["mod_menu"], true, "as the user had it");
        assert!(!ours(&new) && look(&dir).vise.unwrap().own);
    }

    #[test]
    fn a_switch_that_was_off_stays_off() {
        let (_t, dir, home) = started();
        set_menu(&home, false).unwrap();
        settle(&home, &|_| true).unwrap();
        settle(&home, &|_| false).unwrap();
        assert!(!runner::suspect_config(&home).menu && !ours(&dir));
    }

    #[test]
    fn the_check_names_what_is_wrong() {
        let (_t, dir, home) = started();
        let shops = rec("Shops", "VISE 0.9.10 is new enough", "According to the mod's readme.md, it needs 0.9.7 or newer.");
        let mirror = rec("Mirror", "Needs VISE 0.8", "You have 0.7. The requirement comes from its page.");
        assert_eq!(found(&dir, &[&shops, &mirror]), ["old|Shops|0.9.5|0.9.7"]);
        fs::remove_file(dir.join("plugins/vise-luau.asi")).unwrap();
        assert_eq!(found(&dir, &[]), ["part|plugins\\vise-luau.asi"]);
        fs::remove_file(dir.join("plugins/vise-menu.asi")).unwrap();
        fs::write(dir.join("plugins/vise-luau.asi"), "MZ").unwrap();
        let note = |t: &str| fs::write(home.join("launcher/menu-problem.txt"), format!("v2.2.1 on\n{t}")).unwrap();
        note("menu_blocked:plugins/vise-menu.asi\ntried 1");
        assert_eq!(found(&dir, &[]), ["taken|plugins/vise-menu.asi"]);
        note("vise_shared:VISE conflict: plugins/vise-luau.asi");
        fs::write(dir.join("plugins/vise-menu.asi"), "MZ").unwrap();
        assert_eq!(found(&dir, &[]), ["conflict|plugins/vise-luau.asi"]);
        // A newer VISE put over the launcher's by hand
        fs::write(dir.join("vise-bundle.json"), r#"{"version":"0.9.10","target_build":"1.0.2.1"}"#).unwrap();
        assert_eq!(found(&dir, &[&shops]), ["mixed|0.9.5|0.9.10"]);
        set_menu(&home, false).unwrap();
        assert!(look(&dir).vise.unwrap().enabled, "the launcher parks only its own");
        settle(&home, &|_| true).unwrap();
        fs::remove_file(dir.join("profiles/1.0.2.1.json")).unwrap();
        fs::rename(dir.join("xinput1_4.dll"), dir.join("xinput1_4.dll.off")).unwrap();
        assert_eq!(found(&dir, &[]), ["gone|profiles\\1.0.2.1.json"], "switched off in Palm is no problem");
        fs::write(dir.join("xinput1_4.dll"), "MZ other").unwrap();
        fs::remove_file(dir.join("vise_core.dll")).unwrap();
        assert_eq!(found(&dir, &[]), ["other|xinput1_4.dll", "gone|vise_core.dll"]);
    }

    #[test]
    fn a_menu_switched_off_is_named_only_when_mods_need_it() {
        let (_t, dir, home) = started();
        set_menu(&home, false).unwrap();
        assert!(found(&dir, &[]).is_empty());
        assert_eq!(found(&dir, &[&rec("Shops", "", "")]), ["off|Shops"]);
    }
}
