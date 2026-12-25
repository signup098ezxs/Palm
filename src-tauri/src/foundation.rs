//! VISE and ViceHook, the loaders mods run on. Palm shows each one as a single package with all
//! its files, whether Palm installed it or not, and names the installed mods that need it.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::{
    library::Record,
    runner::{self, Runner},
    sources::ModInfo,
};

pub const VISE: &str = "github:letilav0/vise";
pub const VICEHOOK: &str = "github:0x000null/vicehook";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Foundation {
    /// `vise` or `vicehook`, as in a record's `needs`.
    pub id: &'static str,
    pub uid: &'static str,
    pub name: &'static str,
    pub present: bool,
    pub enabled: bool,
    pub version: Option<String>,
    /// The record, when Palm installed it.
    pub record: Option<String>,
    pub files: Vec<PathBuf>,
    /// Installed mods in this runner that need it.
    pub needed_by: Vec<String>,
    /// ViceHook only: VISE brings its own copy, so mods that need ViceHook still load.
    pub via_vise: bool,
    /// The runner's launcher brings and switches it: Palm only shows it.
    pub fixed: bool,
    /// VISE in Suspect only: what is wrong with it. Empty: Palm looked and found nothing.
    pub checks: Option<Vec<crate::suspect::Check>>,
    /// The in-game menus and keys this loader brings.
    pub menus: Vec<Menu>,
}

/// A menu or key a loader brings into the game.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Menu {
    pub name: &'static str,
    /// Its file, on or parked. `None` for a key that has no file of its own, such as plugin reload.
    pub file: Option<PathBuf>,
    pub enabled: bool,
    /// The key that opens it, such as `F4`.
    pub key: String,
    /// The key was read from the menu's own settings; otherwise it is the author's default.
    pub chosen: bool,
}

/// A Windows virtual-key number as the name on the key.
fn key_name(vk: u64) -> String {
    match vk {
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "Page Up".into(),
        0x22 => "Page Down".into(),
        0x91 => "Scroll Lock".into(),
        0x13 => "Pause".into(),
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        _ => u32::try_from(vk).ok().and_then(crate::keys::pressed).unwrap_or_else(|| format!("key {vk}")),
    }
}

/// A key as written in a settings file: a name, or a number in decimal or hex.
fn key_text(v: &str) -> String {
    let v = v.trim();
    let n = v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")).map(|h| u64::from_str_radix(h, 16)).unwrap_or_else(|| v.parse());
    n.map(key_name).unwrap_or_else(|_| match v.to_ascii_uppercase().as_str() {
        "INSERT" => "Insert".into(),
        "DELETE" => "Delete".into(),
        "HOME" => "Home".into(),
        "END" => "End".into(),
        "PRIOR" | "PAGEUP" => "Page Up".into(),
        "NEXT" | "PAGEDOWN" => "Page Down".into(),
        u if u.starts_with("NUMPAD") => format!("Num {}", &u[6..]),
        u if u.len() <= 3 => u.to_string(), // F4, A, 7
        _ => v.to_string(),
    })
}

/// The value of `name` in the section `[section]` of an ini text. A comment is a whole line.
fn ini_value(text: &str, section: &str, name: &str) -> Option<String> {
    let mut here = false;
    for line in text.lines().map(str::trim) {
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            here = s.trim().eq_ignore_ascii_case(section);
        } else if here && !line.starts_with([';', '#']) {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim().eq_ignore_ascii_case(name) && !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

/// VISE Menu: `plugins/vise-menu.asi`, Insert unless its settings name another key.
fn vise_menus(r: &Runner) -> Vec<Menu> {
    let Some(v) = &r.vise else { return vec![] };
    let plugins = r.dir.join(&v.plugins);
    let Some(file) = forms(&plugins, "vise-menu.asi").into_iter().next() else { return vec![] };
    let set: Option<serde_json::Value> = crate::fsx::read_json(&plugins.join("vise-menu-settings.json")).ok();
    let vk = set.as_ref().and_then(|s| s["ui"]["toggle_vk"].as_u64().or_else(|| s["toggle_vk"].as_u64()));
    let enabled = v.enabled && file.parent().is_some_and(|d| runner::same_path(d, &plugins)) && file.extension().is_some_and(|e| e.eq_ignore_ascii_case("asi"));
    vec![Menu { name: "VISE Menu", file: Some(file), enabled, key: vk.map(key_name).unwrap_or_else(|| "Insert".into()), chosen: vk.is_some() }]
}

/// The keys ViceHook takes for itself, with their lines in `ViceHook.ini`.
const OWN: [(&str, &str); 2] = [("Plugin reload", "reload_key"), ("Console", "console_key")];
/// The key a line had before Palm switched it off, kept in the file as a comment.
const KEPT: &str = "; before Palm switched it off: ";

fn kept(text: &str, name: &str) -> Option<String> {
    text.lines().filter_map(|l| l.trim().strip_prefix(KEPT)?.split_once('=')).find(|(n, _)| *n == name).map(|(_, v)| v.to_string())
}

fn is_none(key: &str) -> bool {
    key.eq_ignore_ascii_case("none") || key == "0"
}

/// `ViceHook.ini` with one key set, or left to ViceHook when `value` is `None`. Every other line stays.
fn with_own(text: &str, name: &str, value: Option<&str>) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let (mut out, mut here, mut done): (Vec<String>, bool, bool) = (vec![], false, value.is_none());
    for line in text.lines() {
        let l = line.trim();
        let ours = |l: &str| l.split_once('=').is_some_and(|(n, _)| n.trim().eq_ignore_ascii_case(name));
        if l.strip_prefix(KEPT).is_some_and(ours) || here && ours(l) {
            continue;
        }
        out.push(line.to_string());
        if let Some(s) = l.trim_start_matches('\u{feff}').strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            here = s.trim().eq_ignore_ascii_case("keys");
            if let Some(v) = value.filter(|_| here && !done) {
                out.push(format!("{name}={v}").replace('\n', nl));
                done = true;
            }
        }
    }
    if let Some(v) = value.filter(|_| !done) {
        out.extend(["[keys]".to_string(), format!("{name}={v}").replace('\n', nl)]);
    }
    out.join(nl) + nl
}

/// Switch one of ViceHook's own keys, by its line in the file, off and on again, back to the key it had.
fn switched(text: &str, on: bool, name: &str) -> String {
    let now = ini_value(text, "keys", name).filter(|v| !is_none(v));
    match (on, now) {
        (true, Some(_)) => text.to_string(),
        (true, None) => with_own(text, name, kept(text, name).as_deref()),
        (false, Some(v)) => with_own(text, name, Some(&format!("none\n{KEPT}{name}={v}"))),
        (false, None) => {
            let had = kept(text, name).map(|v| format!("\n{KEPT}{name}={v}")).unwrap_or_default();
            with_own(text, name, Some(&format!("none{had}")))
        }
    }
}

/// What to do with ViceHook's own keys.
pub enum OwnKeys<'a> {
    /// One of them, by its menu name, off or on.
    Switch(&'a str, bool),
    /// One of them, by its menu name, on another key code.
    One(&'a str, u32),
}

/// Write it to the `ViceHook.ini` beside each `ViceHook.dll` the runner loads. ViceHook reads it when the game starts.
pub fn set_own(r: &Runner, what: &OwnKeys) -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    let (OwnKeys::Switch(menu, _) | OwnKeys::One(menu, _)) = what;
    let (_, name) = OWN.iter().find(|(m, _)| m == menu).context("ViceHook has no such key")?;
    for d in r.native_dirs.iter().filter(|d| d.join("ViceHook.dll").is_file()) {
        let file = d.join("ViceHook.ini");
        let text = if file.exists() { std::fs::read_to_string(&file).with_context(|| format!("Reading {}", file.display()))? } else { "; ViceHook.ini, beside ViceHook.dll\n".into() };
        let now = match what {
            OwnKeys::Switch(_, on) => switched(&text, *on, name),
            OwnKeys::One(_, vk) => {
                ensure!(*vk <= 0xFF && crate::keys::pressed(*vk).is_some(), "ViceHook takes one key here, without Ctrl, Shift or Alt.");
                with_own(&text, name, Some(&crate::keys::from_code(*vk).unwrap_or_else(|| format!("0x{vk:02X}"))))
            }
        };
        if now != text {
            crate::fsx::write_atomic(&file, now.as_bytes())?;
        }
    }
    Ok(())
}

/// The console's key when nobody chose one: the key left of 1. Before 0.31 it was key code 0xC0, which other
/// keyboards have elsewhere.
fn console_key(version: Option<&str>) -> String {
    let mut parts = version.unwrap_or_default().trim_start_matches('v').split('.').map(|p| p.parse::<u32>().ok());
    let old = matches!((parts.next().flatten(), parts.next().flatten()), (Some(0), Some(minor)) if minor < 31);
    if old { crate::keys::pressed(0xC0) } else { crate::keys::left_of_one() }.unwrap_or_else(|| "`".into())
}

/// ViceMenu on F4, and ViceHook's own keys: plugin reload on Insert and the console, unless `ViceHook.ini` moves them.
fn vicehook_menus(r: &Runner, version: Option<&str>) -> Vec<Menu> {
    let mut out = vec![];
    for d in &r.native_dirs {
        if let Some(file) = forms(d, "ViceMenu.asi").into_iter().next() {
            let enabled = r.vicehook_native && file.extension().is_some_and(|e| e.eq_ignore_ascii_case("asi")) && file.parent().is_some_and(|p| runner::same_path(p, d));
            // ViceMenu writes its keys to ViceMenu.ini beside it: `[keys] open=F4`.
            let open = std::fs::read_to_string(d.join("ViceMenu.ini")).ok().and_then(|t| ini_value(&t, "keys", "open")).map(|v| key_text(&v));
            out.push(Menu { name: "ViceMenu", file: Some(file), enabled, chosen: open.is_some(), key: open.unwrap_or_else(|| "F4".into()) });
        }
        if d.join("ViceHook.dll").is_file() {
            let ini = std::fs::read_to_string(d.join("ViceHook.ini")).unwrap_or_default();
            for (menu, name) in OWN {
                let set = ini_value(&ini, "keys", name);
                let off = set.as_deref().is_some_and(is_none);
                let key = set.filter(|_| !off).or_else(|| kept(&ini, name).filter(|_| off)).map(|v| key_text(&v));
                let usual = || if menu == "Console" { console_key(version) } else { "Insert".into() };
                out.push(Menu { name: menu, file: None, enabled: r.vicehook_native && !off, chosen: key.is_some(), key: key.unwrap_or_else(usual) });
            }
        }
    }
    out
}

/// The menus that are on right now, for telling a new menu what it shares the game with.
pub fn active_menus(r: &Runner) -> Vec<Menu> {
    vise_menus(r).into_iter().chain(vicehook_menus(r, None)).filter(|m| m.enabled && m.file.is_some()).collect()
}

/// What Palm knows about a foundation when no source lists it right now.
pub fn info(uid: &str) -> Option<ModInfo> {
    let (name, repo) = match uid {
        VISE => ("VISE", "letilav0/vise"),
        VICEHOOK => ("ViceHook", "0x000NULL/vicehook"),
        _ => return None,
    };
    Some(ModInfo {
        uid: uid.into(),
        source: "github".into(),
        name: name.into(),
        category: "hooks".into(),
        forge: "github".into(),
        repo: repo.into(),
        repo_url: format!("https://github.com/{repo}"),
        page: format!("https://github.com/{repo}"),
        ..Default::default()
    })
}

/// A file and its parked forms (`x.off`, `x.disabled`, `.disabled\x`), where they exist.
fn forms(dir: &Path, name: &str) -> Vec<PathBuf> {
    [dir.join(name), dir.join(format!("{name}.off")), dir.join(format!("{name}.disabled")), dir.join(".disabled").join(name)]
        .into_iter()
        .filter(|p| p.is_file())
        .collect()
}

fn is_vise_plugin(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let n = n.trim_end_matches(".off").trim_end_matches(".disabled");
    n.starts_with("vise-") && n.ends_with(".asi")
}

/// VISE and ViceHook in this runner, VISE first.
pub fn list(r: &Runner, records: &[Record]) -> Vec<Foundation> {
    let here: Vec<&Record> = records.iter().filter(|x| runner::same_path(&x.runner_dir, &r.dir)).collect();
    let needing = |id: &str| here.iter().filter(|x| x.needs.iter().any(|n| n == id)).map(|x| x.info.name.clone()).collect::<Vec<_>>();

    let vise_rec = here.iter().find(|x| x.info.uid == VISE || x.framework.as_deref() == Some("vise"));
    let mut vise_files = vec![];
    if let Some(v) = &r.vise {
        for n in ["xinput1_4.dll", "vise_core.dll", "ViceHook.dll", "vise.ini", "vise-bundle.json"] {
            vise_files.extend(forms(&r.dir, n));
        }
        let plugins = r.dir.join(&v.plugins);
        for dir in [plugins.clone(), plugins.join(".disabled")] {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_file() && is_vise_plugin(&e.file_name().to_string_lossy()) {
                    vise_files.push(e.path());
                }
            }
        }
    }
    let vise = Foundation {
        id: "vise",
        uid: VISE,
        name: "VISE",
        present: r.vise.is_some(),
        enabled: r.vise.as_ref().is_some_and(|v| v.enabled),
        version: r.vise.as_ref().and_then(|v| v.version.clone()).or_else(|| vise_rec.and_then(|x| x.version.clone())),
        record: vise_rec.map(|x| x.id.clone()),
        files: vise_files,
        needed_by: needing("vise"),
        via_vise: false,
        fixed: r.vise.as_ref().is_some_and(|v| v.own),
        checks: (r.name == runner::SUSPECT).then(|| crate::suspect::check(r, &here)),
        menus: vise_menus(r),
    };

    let hook_files: Vec<PathBuf> = r.native_dirs.iter().flat_map(|d| forms(d, "ViceHook.dll")).collect();
    // A copy a mod brought along stays that mod's file; only ViceHook's own release is the package.
    let hook_rec = here.iter().find(|x| x.framework.as_deref() == Some("vicehook"));
    let hook = Foundation {
        id: "vicehook",
        uid: VICEHOOK,
        name: "ViceHook",
        present: !hook_files.is_empty(),
        enabled: r.vicehook_native,
        version: hook_rec.and_then(|x| x.version.clone()),
        record: hook_rec.map(|x| x.id.clone()),
        files: hook_files,
        needed_by: needing("vicehook"),
        via_vise: r.vise.as_ref().is_some_and(|v| v.has_vicehook),
        fixed: false,
        checks: None,
        menus: vicehook_menus(r, hook_rec.and_then(|x| x.version.as_deref())),
    };
    vec![vise, hook]
}

/// The foundation a file belongs to, if any.
pub fn owner<'a>(path: &Path, all: &'a [Foundation]) -> Option<&'a Foundation> {
    all.iter().find(|f| f.files.iter().any(|p| runner::same_path(p, path)))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::runner::tests::fixture;

    #[test]
    fn vicehooks_ini_keeps_its_other_lines() {
        let text = "; mine\r\n[updates]\r\ncheck=1\r\n\r\n[pipe]\r\non = 1\r\n";
        let off = switched(&switched(text, false, "reload_key"), false, "console_key");
        assert!(off.starts_with(text) && off.contains("[keys]\r\n") && off.contains("reload_key=none") && off.contains("console_key=none"), "{off}");
        assert_eq!(switched(&switched(&off, true, "console_key"), true, "reload_key"), text.to_string() + "[keys]\r\n");
    }

    #[test]
    fn vise_and_vicehook_own_their_files_and_name_who_needs_them() {
        let (_t, exe) = fixture();
        let dir = exe.parent().unwrap();
        fs::write(dir.join("mods/ViceHook.dll"), "MZ hook").unwrap();
        fs::create_dir_all(dir.join("plugins/.disabled")).unwrap();
        fs::write(dir.join("plugins/.disabled/vise-menu.asi"), "MZ").unwrap();
        fs::write(dir.join("plugins/mine.asi"), "MZ").unwrap();
        let r = runner::inspect(&exe, None, None).unwrap();
        let rec: Record = serde_json::from_value(serde_json::json!({
            "id": "1", "change": "1", "info": { "uid": "a", "name": "Trainer" }, "version": null, "asset": "", "runnerDir": r.dir,
            "installedAt": "", "updatedAt": "", "files": [], "dirs": [], "framework": null, "manifestId": null,
            "needs": ["vicehook"], "adopted": false, "report": null
        }))
        .unwrap();
        let all = list(&r, &[rec]);
        let (vise, hook) = (&all[0], &all[1]);
        assert!(vise.present && vise.enabled && vise.version.as_deref() == Some("0.6.2") && vise.needed_by.is_empty());
        for f in ["xinput1_4.dll", "vise_core.dll", "ViceHook.dll", "plugins/vise-luau.asi", "plugins/.disabled/vise-menu.asi"] {
            assert_eq!(owner(&dir.join(f), &all).map(|o| o.id), Some("vise"), "{f}");
        }
        assert!(owner(&dir.join("plugins/mine.asi"), &all).is_none());
        assert!(hook.present && hook.enabled && hook.via_vise && hook.needed_by == ["Trainer"]);
        assert_eq!(owner(&dir.join("mods/ViceHook.dll"), &all).map(|o| o.id), Some("vicehook"));
        // The menus each loader brings, with the key that opens them.
        fs::write(dir.join("mods/ViceMenu.asi"), "MZ").unwrap();
        fs::write(dir.join("plugins/vise-menu.asi"), "MZ").unwrap();
        fs::remove_file(dir.join("plugins/.disabled/vise-menu.asi")).unwrap();
        fs::write(dir.join("plugins/vise-menu-settings.json"), r#"{"version":1,"ui":{"toggle_vk":115}}"#).unwrap();
        fs::write(dir.join("mods/ViceHook.ini"), "[keys]\nreload_key=145\n").unwrap();
        let all = list(&r, &[]);
        let keys = |f: &Foundation| f.menus.iter().map(|m| format!("{} {} {} {}", m.name, m.key, m.enabled, m.chosen)).collect::<Vec<_>>();
        assert_eq!(keys(&all[0]), ["VISE Menu F4 true true"]);
        assert_eq!(keys(&all[1])[..2], ["ViceMenu F4 true false", "Plugin reload Scroll Lock true true"]);
        assert!(keys(&all[1])[2].starts_with("Console ") && keys(&all[1])[2].ends_with(" true false"));
        // Switched off and on again, each key is the one it was; ViceMenu's F4 is another switch.
        let own = |what| {
            set_own(&r, &what).unwrap();
            keys(&list(&r, &[])[1]).into_iter().map(|k| k.replace(&console_key(None), "^")).collect::<Vec<_>>()
        };
        let off = ["ViceMenu F4 true false", "Plugin reload Scroll Lock false true", "Console ^ true false"];
        assert_eq!(own(OwnKeys::Switch("Plugin reload", false)), off);
        assert_eq!(own(OwnKeys::Switch("Plugin reload", false)), off);
        assert_eq!(own(OwnKeys::Switch("Console", false)), ["ViceMenu F4 true false", "Plugin reload Scroll Lock false true", "Console ^ false false"]);
        assert_eq!(own(OwnKeys::Switch("Console", true)), off);
        own(OwnKeys::Switch("Plugin reload", true));
        assert_eq!(fs::read_to_string(dir.join("mods/ViceHook.ini")).unwrap(), "[keys]\nreload_key=145\n");
        assert!(set_own(&r, &OwnKeys::Switch("Nothing", true)).is_err());
        assert_eq!(own(OwnKeys::One("Console", 0x77))[2], "Console F8 true true");
        assert!(set_own(&r, &OwnKeys::One("Console", 0x177)).is_err());
        assert_eq!(active_menus(&r).iter().map(|m| m.name).collect::<Vec<_>>(), ["VISE Menu", "ViceMenu"]);
        // The key the user set on ViceMenu's Keys page; `open` in another section is not it.
        fs::write(dir.join("mods/ViceMenu.ini"), "[menu]\nopen=F9\n; open=F1\n[keys]\nup=NUMPAD8\nopen=HOME\n[hotkeys]\nPRIOR=God mode\n").unwrap();
        assert_eq!(keys(&list(&r, &[])[1])[0], "ViceMenu Home true true");
        fs::write(dir.join("mods/ViceMenu.ini"), "[keys]\nopen=0x77\n").unwrap();
        assert_eq!(keys(&list(&r, &[])[1])[0], "ViceMenu F8 true true");
        fs::remove_file(dir.join("mods/ViceMenu.ini")).unwrap();
        fs::rename(dir.join("plugins/vise-menu.asi"), dir.join("plugins/.disabled/vise-menu.asi")).unwrap();
        fs::remove_file(dir.join("plugins/vise-menu-settings.json")).unwrap();
        let v = &list(&r, &[])[0].menus[0];
        assert!(!v.enabled && v.key == "Insert" && !v.chosen);
        fs::rename(dir.join("mods/ViceHook.dll"), dir.join("mods/ViceHook.dll.disabled")).unwrap();
        let r = runner::inspect(&exe, None, None).unwrap();
        let hook = &list(&r, &[])[1];
        assert!(hook.present && !hook.enabled);
    }
}
