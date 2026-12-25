//! The runner's own keys: the ones built into it, which no file changes, and its keyboard and
//! mouse controls, which it keeps in a file of its own and also lets the player set in the game.
//! Vodka and the larp builds differ in both, so nothing here assumes one runner.

use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;

use crate::{keys, runner::{self, Runner}};

/// Vodka's built-in keys, as its README names them ("Other shortcuts", the overlay and the
/// settings menu). `true`: read only while keyboard and mouse controls are on.
const VODKA: [(&str, &str, bool); 7] = [
    ("F5", "Use on-foot controls for a moment", true),
    ("F6", "Lock or unlock the cursor", true),
    ("F7", "Switch between first and third person", false),
    ("F8", "Cycle the vehicle camera's auto-center", true),
    ("F9", "Performance overlay", false),
    ("F10", "Settings menu", false),
    ("F11", "Dismiss a performance alert", false),
];

/// What a larp build names in its README when Palm cannot read that file.
const LARP: [(&str, &str); 3] = [("F7", "First-person view"), ("F9", "Performance overlay"), ("F10", "Settings menu")];

/// Suspect's own keys, each with its line under `[suspect]` in `suspect.toml`.
const SUSPECT: [(&str, &str, &str); 3] = [("menu_key", "F10", "Settings menu"), ("monitor_key", "F9", "Performance overlay"), ("compare_key", "F3", "Compare settings")];

/// "F9  performance panel,  F10  settings menu": a key, two or more spaces, what it does.
static README_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(F\d{1,2})\s{2,}([^,\n]+)").unwrap());

/// Words a controls file uses for keys Palm's own key names do not cover.
const KEY_WORDS: [&str; 22] = [
    "ctrl", "lctrl", "rctrl", "shift", "lshift", "rshift", "alt", "lalt", "ralt", "space", "enter", "tab", "esc", "escape", "backspace", "capslock", "up", "down", "left", "right", "lbracket",
    "rbracket",
];

/// One key the runner takes.
#[derive(Debug, Clone, PartialEq)]
pub struct RunnerKey {
    pub key: String,
    pub action: String,
    /// Built into the runner. Otherwise it is an option in its controls file.
    pub built_in: bool,
    /// Does nothing right now, because keyboard and mouse controls are off.
    pub off: bool,
}

/// What Palm found about a runner's keys.
#[derive(Debug, Default)]
pub struct Found {
    pub keys: Vec<RunnerKey>,
    /// The runner's controls file, when there is one: `bindings.ini` beside Vodka, `controls.ini`
    /// beside a larp build or one folder up, next to its `options.ini`.
    pub file: Option<PathBuf>,
    /// The file says keyboard and mouse controls are off, so its keys do nothing.
    pub idle: bool,
    /// Its launcher writes this file, together with every other setting: Palm only shows its keys.
    pub locked: bool,
}

/// LMB from 0.7 on keeps its controls in `lmb.toml`, and then reads no other controls file. Suspect
/// has the same sections in `suspect.toml`.
fn lmb_toml(r: &Runner) -> Option<PathBuf> {
    if r.name == runner::SUSPECT {
        return r.data_dir.as_ref().map(|d| d.join("suspect.toml")).filter(|p| p.is_file());
    }
    r.dir.parent().filter(|_| r.name == runner::LMB).map(|h| h.join("lmb.toml")).filter(|p| p.is_file())
}

/// The file a runner keeps its keyboard and mouse controls in, if it has one Palm may change.
pub fn controls_file(r: &Runner) -> Option<PathBuf> {
    if r.name == runner::SUSPECT || lmb_toml(r).is_some() {
        return None;
    }
    let up = r.dir.parent().map(Path::to_path_buf);
    if let Some(home) = up.as_ref().filter(|_| r.name == runner::LMB) {
        // What F10 saves in the game wins over the keys LMB came with.
        return ["controls.ini", "bindings.ini"].map(|f| home.join(f)).into_iter().find(|p| p.is_file());
    }
    [Some(r.dir.join("bindings.ini")), Some(r.dir.join("controls.ini")), up.map(|d| d.join("controls.ini"))].into_iter().flatten().find(|p| p.is_file())
}

fn is_key(word: &str) -> bool {
    let w = word.trim().to_ascii_lowercase();
    KEY_WORDS.contains(&w.as_str()) || (w.starts_with("mouse") && w.len() == 6) || keys::known(word).is_some()
}

/// Whether keyboard and mouse controls are on, and every control with the keys bound to it.
/// A line counts as a control when every word of its value is a key: `Horn = N`, `cover = Q, MOUSE3`.
/// `profile = classic`, `Sensitivity = 0.135` and `Enabled = 1` are settings.
pub fn controls(text: &str) -> (bool, Vec<(String, Vec<String>)>) {
    let (mut on, mut out) = (true, vec![]);
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(['#', ';'])) {
        let Some((name, value)) = line.split_once('=') else { continue };
        let (name, value) = (name.trim(), value.trim());
        if name.eq_ignore_ascii_case("Enabled") {
            on = value != "0";
            continue;
        }
        let words: Vec<&str> = value.split(',').map(str::trim).filter(|w| !w.is_empty()).collect();
        if words.is_empty() || !words.iter().all(|w| is_key(w)) {
            continue;
        }
        out.push((name.to_string(), words.into_iter().map(written).collect()));
    }
    (on, out)
}

/// One spelling per key, whatever case the file uses: `SPACE` and `Space`, `MOUSE3` and `Mouse3`.
fn written(word: &str) -> String {
    if let Some(known) = keys::known(word) {
        return known;
    }
    let low = word.trim().to_ascii_lowercase();
    match low.as_str() {
        "capslock" => "CapsLock".into(),
        "lbracket" => "[".into(),
        "rbracket" => "]".into(),
        "escape" => "Esc".into(),
        _ => low[..1].to_ascii_uppercase() + &low[1..],
    }
}

/// The built-in keys a larp build's own README names under CONTROLS.
fn from_readme(text: &str) -> Vec<(String, String)> {
    let Some(at) = text.find("CONTROLS") else { return vec![] };
    let part: String = text[at..].lines().skip(1).take(4).collect::<Vec<_>>().join("\n");
    README_KEY
        .captures_iter(&part)
        .map(|c| {
            let said = c[2].trim().trim_end_matches('.');
            let mut rest = said.chars();
            (c[1].to_string(), rest.next().map(|f| f.to_uppercase().to_string()).unwrap_or_default() + rest.as_str())
        })
        .collect()
}

/// What the runner's `settings.ini` says about its built-in keys: the performance overlay may have
/// another key or none, and F7 does nothing while first-person view is off.
pub fn chosen(keys: &mut [RunnerKey], text: &str) {
    let value = |name: &str| {
        text.lines().filter_map(|l| l.split_once('=')).find(|(n, _)| n.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_ascii_lowercase())
    };
    let (view, panel) = (value("first_person"), value("panel_key"));
    for k in keys.iter_mut().filter(|k| k.built_in) {
        match k.key.as_str() {
            "F7" => k.off |= view.as_deref() == Some("off"),
            "F9" => match panel.as_deref() {
                Some("off") => k.off = true,
                Some(p) => k.key = keys::known(p).unwrap_or_else(|| k.key.clone()),
                None => {}
            },
            _ => {}
        }
    }
}

/// The keys this runner takes.
pub fn list(r: &Runner) -> Found {
    let toml = lmb_toml(r);
    let locked = toml.is_some();
    let file = toml.or_else(|| controls_file(r));
    let read = |text: &str| {
        if !locked {
            return controls(text);
        }
        let lines = |section: &str| runner::toml_section(text, section).into_iter().map(|(k, v)| format!("{k} = {v}\n")).collect::<String>();
        (!lines("controls").contains("kbm_enabled = false"), controls(&lines("controls.bindings")).1)
    };
    let (on, bound) = file.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).as_deref().map(read).unwrap_or((true, vec![]));
    let mut keys = vec![];
    if r.is_vodka {
        keys.extend(VODKA.iter().map(|(key, action, needs)| RunnerKey { key: (*key).into(), action: (*action).into(), built_in: true, off: *needs && !on }));
    } else if r.name == runner::SUSPECT {
        let text = file.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        let set = runner::toml_section(&text, "suspect");
        keys.extend(SUSPECT.iter().map(|(line, usual, action)| {
            let now = set.iter().find(|(k, v)| k == line && !v.is_empty()).map(|(_, v)| v.as_str());
            let off = now == Some("off");
            RunnerKey { key: now.filter(|_| !off).and_then(keys::known).unwrap_or_else(|| (*usual).into()), action: (*action).into(), built_in: true, off }
        }));
    } else if r.exe.file_stem().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().starts_with("larp")) {
        // Its README sits beside it, or one folder up when the exe lies in bin.
        let readme = [Some(r.dir.clone()), r.dir.parent().map(Path::to_path_buf)].into_iter().flatten().find_map(|d| std::fs::read_to_string(d.join("README.txt")).ok());
        let mut named = readme.as_deref().map(from_readme).unwrap_or_default();
        if named.is_empty() {
            named = LARP.iter().map(|(k, a)| ((*k).to_string(), (*a).to_string())).collect();
        }
        named.sort_by_key(|(k, _)| k[1..].parse::<u32>().unwrap_or(0));
        keys.extend(named.into_iter().map(|(key, action)| RunnerKey { key, action, built_in: true, off: false }));
    }
    // With the controls off, the file's keys do nothing, so they are not listed one by one.
    if on {
        for (action, bound) in bound {
            keys.extend(bound.into_iter().map(|key| RunnerKey { key, action: action.clone(), built_in: false, off: false }));
        }
    }
    Found { keys, idle: file.is_some() && !on, file, locked }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_are_told_from_settings_in_both_runners_files() {
        // Vodka's bindings.ini
        let text = "# Live hotkeys: F5 = on-foot mode\nEnabled = 1\nSensitivity = 0.135\nPrompts = auto\nSprint = none\nSprintMode = tap\nHorn = N\nA = Shift, Enter\nVehicleAim = Mouse2\nFocus = CapsLock, Mouse4\n";
        let (on, bound) = controls(text);
        assert!(on);
        let pairs = |b: &[(String, Vec<String>)]| b.iter().map(|(n, k)| format!("{n}={}", k.join("+"))).collect::<Vec<_>>();
        assert_eq!(pairs(&bound), ["Horn=N", "A=Shift+Enter", "VehicleAim=Mouse2", "Focus=CapsLock+Mouse4"]);
        assert!(!controls("Enabled = 0\nHorn = N\n").0);
        // A larp build's controls.ini: lower-case names, upper-case keys, no Enabled line
        let text = "profile = classic\nsensitivity = 1.0\nkeyboard_driving = 1\nmove_up = W\nsprint = SPACE\ncover = Q, MOUSE3\ninteract = none\ndpad_up = UP, T\nmenu = ESC\n";
        let (on, bound) = controls(text);
        assert!(on, "without an Enabled line the controls are on");
        assert_eq!(pairs(&bound), ["move_up=W", "sprint=Space", "cover=Q+Mouse3", "dpad_up=Up+T", "menu=Esc"]);
    }

    #[test]
    fn lmb_keys_come_from_its_launchers_settings_and_are_only_shown() {
        let (_t, exe) = runner::tests::lmb_fixture();
        let home = exe.parent().unwrap().parent().unwrap().to_path_buf();
        let own = |f: &Found| f.keys.iter().filter(|k| !k.built_in).map(|k| format!("{}={}", k.action, k.key)).collect::<Vec<_>>();
        let look = || runner::inspect(&exe, None, None).unwrap();
        std::fs::write(home.join("bindings.ini"), "Sensitivity = 1.000\nHorn = N\n").unwrap();
        let f = list(&look());
        assert_eq!((own(&f), f.locked, controls_file(&look())), (vec!["Horn=N".to_string()], false, Some(home.join("bindings.ini"))));
        assert!(f.keys.iter().any(|k| k.built_in && k.key == "F10"));
        std::fs::write(home.join("lmb.toml"), "[controls]\nkbm_enabled = true\n[controls.bindings]\njump = \"Space\"\ncover = 'Q, Mouse3'\n").unwrap();
        let f = list(&look());
        assert_eq!((own(&f), f.locked), (vec!["jump=Space".to_string(), "cover=Q".into(), "cover=Mouse3".into()], true));
        assert_eq!(controls_file(&look()), None, "Palm never writes lmb.toml");
        std::fs::write(home.join("lmb.toml"), "[controls]\nkbm_enabled = false\n[controls.bindings]\njump = \"Space\"\n").unwrap();
        assert!(list(&look()).idle);
    }

    #[test]
    fn suspects_own_keys_are_known_and_follow_its_settings() {
        let (_t, exe, _) = runner::tests::suspect_fixture();
        let keys = || list(&runner::inspect(&exe, None, None).unwrap()).keys.into_iter().filter(|k| k.built_in).map(|k| format!("{} {} {}", k.key, k.action, k.off)).collect::<Vec<_>>();
        assert_eq!(keys(), ["F10 Settings menu false", "F9 Performance overlay false", "F3 Compare settings false"]);
        let toml = runner::suspect_home(exe.parent().unwrap()).join("data/suspect.toml");
        std::fs::create_dir_all(toml.parent().unwrap()).unwrap();
        std::fs::write(&toml, "[suspect]\nmenu_key = \"Insert\"\ncompare_key = \"off\"\n").unwrap();
        assert_eq!(keys(), ["Insert Settings menu false", "F9 Performance overlay false", "F3 Compare settings true"]);
    }

    #[test]
    fn the_runners_settings_switch_its_keys_off_or_move_them() {
        let look = |text: &str| {
            let mut keys: Vec<_> = VODKA.iter().map(|(k, a, _)| RunnerKey { key: (*k).into(), action: (*a).into(), built_in: true, off: false }).collect();
            chosen(&mut keys, text);
            [2, 4].map(|i| format!("{} {}", keys[i].key, keys[i].off))
        };
        assert_eq!(look("; first_person: F7 toggles it\nfirst_person = off\npanel_key = f9\n"), ["F7 true", "F9 false"]);
        assert_eq!(look("first_person = on\npanel_key = insert\n"), ["F7 false", "Insert false"]);
        assert_eq!(look("panel_key = off\n"), ["F7 false", "F9 true"]);
    }

    #[test]
    fn a_larp_readme_names_its_built_in_keys() {
        let text = "INTRO\n-----\nF1 is not here.\n\nCONTROLS\n--------\n- F9  performance panel,  F10  settings menu,  F7  first-person view\n- Keyboard + mouse work out of the box.\n\nREPORTING\n";
        assert_eq!(from_readme(text), [("F9".to_string(), "Performance panel".to_string()), ("F10".into(), "Settings menu".into()), ("F7".into(), "First-person view".into())]);
        assert!(from_readme("no such section").is_empty());
    }
}
