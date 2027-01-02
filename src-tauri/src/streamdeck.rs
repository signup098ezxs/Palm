//! The user's keys on a Stream Deck. Palm finds the deck, keeps what is on each button in `deck.json`, and
//! hands Elgato's app a small plugin that shows it. A button pressed there is a key pressed here: the
//! plugin runs `palm --press`.

use std::{collections::BTreeMap, io::Write as _, path::{Path, PathBuf}};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{fsx, keys, play::{self, Launcher}, runner};

const UUID: &str = "app.palm.streamdeck";
/// Raise it when the plugin's own files change; Palm then offers to update the one on the deck.
const VERSION: &str = "1.3.0.0";
/// Raise it when Palm fills a deck differently; one filled the old way is then filled anew.
const FILLED: u32 = 2;

/// A kind of Stream Deck: Elgato's number for it, its keys, and the model its profiles are made for.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Deck {
    pub name: &'static str,
    #[serde(skip)]
    kind: u8,
    pub cols: u8,
    pub rows: u8,
    #[serde(skip)]
    model: &'static str,
}

pub const DECKS: [Deck; 5] = [
    Deck { name: "Stream Deck", kind: 0, cols: 5, rows: 3, model: "20GAA9901" },
    Deck { name: "Stream Deck Mini", kind: 1, cols: 3, rows: 2, model: "20GAI9901" },
    Deck { name: "Stream Deck XL", kind: 2, cols: 8, rows: 4, model: "20GAT9901" },
    Deck { name: "Stream Deck +", kind: 7, cols: 4, rows: 2, model: "20GBD9901" },
    Deck { name: "Stream Deck Neo", kind: 9, cols: 4, rows: 2, model: "20GBJ9901" },
];

/// The deck with this USB product number. Elgato's cameras and lights share its maker number.
fn deck(product: u32) -> Option<Deck> {
    Some(DECKS[match product {
        0x0060 | 0x006D | 0x0080 | 0x00A5 | 0x00B9 => 0,
        0x0063 | 0x0090 | 0x00B8 => 1,
        0x006C | 0x008F | 0x00BA => 2,
        0x0084 => 3,
        0x009A => 4,
        _ => return None,
    }])
}

fn product(id: &str) -> Option<u32> {
    let id = id.to_ascii_uppercase();
    u32::from_str_radix(id.strip_prefix(r"USB\VID_0FD9&PID_")?.get(..4)?, 16).ok()
}

/// The Stream Decks plugged in now.
#[cfg(windows)]
fn plugged() -> Vec<Deck> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW};
    let filter: Vec<u16> = "USB\0".encode_utf16().collect();
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0;
    // SAFETY: the filter ends in a zero, and the buffer is as long as said.
    let list = unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), flags) != 0 {
            return vec![];
        }
        let mut list = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(filter.as_ptr(), list.as_mut_ptr(), len, flags) != 0 {
            return vec![];
        }
        list
    };
    list.split(|c| *c == 0).filter_map(|id| deck(product(&String::from_utf16_lossy(id))?)).collect()
}
#[cfg(not(windows))]
fn plugged() -> Vec<Deck> {
    vec![]
}

/// One key as it stands on a button.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Face {
    /// The key in Palm's spelling.
    pub key: String,
    /// A picture as a data address.
    pub image: String,
    /// The key for `palm --press`; `None` when Palm cannot press it.
    #[serde(default)]
    pub code: Option<u32>,
    /// A program this button opens instead of pressing a key.
    #[serde(default)]
    pub start: Option<PathBuf>,
}

/// What is on the deck. The plugin reads this file too.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Layout {
    /// One entry per button, over all pages: a key's id, or nothing.
    pub slots: Vec<Option<String>>,
    /// Keys the user took off; new keys come by themselves, these stay away.
    pub removed: Vec<String>,
    pub faces: BTreeMap<String, Face>,
    /// At least this many pages, also when the last ones are empty.
    pub pages: u32,
    /// Keys of mods that are off stay on the deck, greyed out, instead of leaving their button empty.
    pub dim: bool,
    /// The picture of the button that turns the page.
    pub more: Option<String>,
    /// The picture of the one that turns it back.
    pub back: Option<String>,
    /// `FILLED` when it was saved.
    pub filled: u32,
    pub palm: PathBuf,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Elgato's app is on this PC.
    pub app: bool,
    pub found: Vec<Deck>,
    pub decks: [Deck; 5],
    /// The plugin is on the deck: `old` when Palm brings a newer one.
    pub plugin: Option<&'static str>,
    pub slots: Option<Vec<Option<String>>>,
    pub removed: Vec<String>,
    pub pages: u32,
    pub dim: bool,
    pub launchers: Vec<Launcher>,
    /// The profile is on the deck and belongs to the runner in use: Elgato's app then switches to it with the game's window.
    /// `None` while there is no profile, also when the user deleted it and kept the plugin.
    pub linked: Option<bool>,
}

fn elgato() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| Path::new(&a).join("Elgato").join("StreamDeck")).filter(|d| d.is_dir())
}

fn file(data: &Path) -> PathBuf {
    data.join("streamdeck").join("deck.json")
}

pub fn status(data: &Path, launchers: Vec<Launcher>, runner: Option<&Path>) -> Status {
    let app = elgato();
    let has = app.as_ref().and_then(|d| fsx::read_json::<serde_json::Value>(&d.join("Plugins").join(format!("{UUID}.sdPlugin")).join("manifest.json")).ok());
    let plugin = has.as_ref().and_then(|m| m["Version"].as_str()).map(|v| if v == VERSION { "here" } else { "old" });
    let had = file(data).is_file().then(|| fsx::read_json::<Layout>(&file(data)).ok()).flatten().filter(|l| l.filled == FILLED);
    let (slots, removed, pages, dim) = had.map_or((None, vec![], 1, false), |l| (Some(l.slots), l.removed, l.pages.max(1), l.dim));
    let profiles = app.as_deref().map(profiles).unwrap_or_default();
    let linked = (!profiles.is_empty()).then(|| runner.is_some_and(|r| profiles.iter().all(|(_, m)| m["AppIdentifier"].as_str().is_some_and(|a| runner::same_path(Path::new(a), r)))));
    Status { app: app.is_some(), found: plugged(), decks: DECKS, plugin, slots, removed, pages, dim, launchers, linked }
}

/// The profiles in Elgato's app that came with Palm's plugin.
fn profiles(app: &Path) -> Vec<(PathBuf, serde_json::Value)> {
    let dirs = std::fs::read_dir(app.join("ProfilesV3")).into_iter().flatten().flatten();
    dirs.map(|d| d.path().join("manifest.json")).filter_map(|p| Some((p.clone(), fsx::read_json::<serde_json::Value>(&p).ok()?))).filter(|(_, m)| m["InstalledByPluginUUID"] == UUID).collect()
}

/// Write the program into the profiles, as choosing it in Elgato's settings does. Nothing else in them changes.
fn mark(app: &Path, exe: &Path) -> Result<()> {
    let all = profiles(app);
    ensure!(!all.is_empty(), "The profile is not on the Stream Deck yet. Put it there first.");
    for (file, mut m) in all {
        m["AppIdentifier"] = json!(exe);
        fsx::write_json(&file, &m)?;
    }
    Ok(())
}

/// Elgato's app holds its profiles in memory and writes them back, so it is closed for this moment and then started again.
pub fn link(exe: &Path) -> Result<()> {
    let app = elgato().context("Elgato's Stream Deck app is not on this PC. Install it first, then try again.")?;
    let program = std::env::var_os("ProgramFiles").map(|p| Path::new(&p).join("Elgato").join("StreamDeck").join("StreamDeck.exe")).filter(|p| p.is_file()).context("Palm cannot find Elgato's Stream Deck app. Choose the game yourself in its settings, under Profiles.")?;
    let was = runner::is_running(&program, false);
    if was {
        std::process::Command::new(&program).arg("--quit").spawn().context("Palm could not close the Stream Deck app")?;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while runner::is_running(&program, false) {
            ensure!(std::time::Instant::now() < until, "The Stream Deck app did not close. Quit it from its icon beside the clock, then try again.");
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
    let done = mark(&app, exe);
    // Whatever happened, the deck comes back as it was.
    if was {
        std::process::Command::new(&program).arg("--runinbk").spawn().context("Palm could not start the Stream Deck app again")?;
    }
    done
}

/// Keep what is on the deck. The plugin sees the file change; a write that changes nothing is left out.
pub fn save(data: &Path, mut now: Layout) -> Result<()> {
    for f in now.faces.values_mut() {
        f.code = code_of(&f.key);
    }
    now.palm = std::env::current_exe()?;
    now.filled = FILLED;
    if fsx::read_json::<Layout>(&file(data)).is_ok_and(|old| old == now) { Ok(()) } else { fsx::write_json(&file(data), &now) }
}

/// The key code of a key in Palm's spelling, with 0x100, 0x200 and 0x400 for Ctrl, Shift and Alt, as `keys::pressed` reads it.
pub fn code_of(key: &str) -> Option<u32> {
    // `+` may be the key itself, as in `Num +`.
    let (held, last) = key.char_indices().rev().skip(1).find(|(_, c)| *c == '+').map_or(("", key), |(at, _)| (&key[..at], &key[at + 1..]));
    let (held, last) = if key.starts_with("Num ") { ("", key) } else { (held, last) };
    let mut code = 0;
    for h in held.split('+').filter(|h| !h.is_empty()) {
        code |= match h {
            "Ctrl" => keys::CTRL,
            "Shift" => keys::SHIFT,
            "Alt" => keys::ALT,
            _ => return None,
        };
    }
    let vk = match last {
        "Shift" => 0x10,
        "Ctrl" => 0x11,
        "Alt" => 0x12,
        "Caps Lock" => 0x14,
        "Esc" => 0x1B,
        "Scroll Lock" => 0x91,
        // The plain keys first, then the signs Shift gives, such as `?`.
        _ => (1..0xFF).chain(keys::SHIFT + 1..keys::SHIFT + 0xFF).find(|c| keys::pressed(*c).as_deref() == Some(last))?,
    };
    Some(code | vk)
}

/// Make the plugin with its profiles, and hand it to Elgato's app, which asks the user before it takes it.
pub fn install(data: &Path, games: &[String], exe: Option<&Path>) -> Result<()> {
    ensure!(elgato().is_some(), "Elgato's Stream Deck app is not on this PC. Install it first, then try again.");
    let out = data.join("streamdeck").join("Palm.streamDeckPlugin");
    fsx::write_atomic(&out, &pack(&file(data), games, exe)?)?;
    std::process::Command::new("rundll32.exe").arg("url.dll,FileProtocolHandler").arg(&out).spawn().context("Windows could not open the plugin")?;
    Ok(())
}

fn zipped(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for (name, bytes) in files {
        z.start_file(name.as_str(), zip::write::SimpleFileOptions::default())?;
        z.write_all(bytes)?;
    }
    Ok(z.finish()?.into_inner())
}

/// `exe`: the runner, which the profiles belong to from the start.
fn pack(deck: &Path, games: &[String], exe: Option<&Path>) -> Result<Vec<u8>> {
    let action = format!("{UUID}.key");
    let name = |d: &Deck| format!("profiles/gta-vi-{}", d.model);
    let manifest = json!({
        "Name": "GTA VI - Palm",
        "Version": VERSION,
        "Author": "Palm Mod Manager",
        "Description": "The keys of your GTA VI mods, kept up to date by Palm.",
        "Category": "GTA VI - Palm",
        "CategoryIcon": "icon",
        "Icon": "icon",
        "URL": "https://github.com/signup098ezxs/Palm",
        "CodePath": "plugin.js",
        "SDKVersion": 3,
        "UUID": UUID,
        "Software": { "MinimumVersion": "7.1" },
        "OS": [{ "Platform": "windows", "MinimumVersion": "10" }],
        "Nodejs": { "Version": "24" },
        "ApplicationsToMonitor": { "windows": games },
        "Actions": [{
            "Name": "Palm key",
            "UUID": action,
            "Icon": "icon",
            "Tooltip": "The key Palm puts on this button",
            "Controllers": ["Keypad"],
            "PropertyInspectorPath": "inspector.html",
            "SupportedInMultiActions": false,
            "UserTitleEnabled": false,
            "States": [{ "Image": "icon", "ShowTitle": false }]
        }],
        "Profiles": DECKS.iter().map(|d| json!({ "Name": name(d), "DeviceType": d.kind, "Readonly": false, "DontAutoSwitchWhenInstalled": true })).collect::<Vec<_>>()
    });
    let config = json!({ "deck": deck, "profiles": DECKS.iter().map(|d| (d.kind.to_string(), name(d))).collect::<BTreeMap<_, _>>() });
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("manifest.json".into(), serde_json::to_vec_pretty(&manifest)?),
        ("config.json".into(), serde_json::to_vec_pretty(&config)?),
        ("package.json".into(), br#"{ "type": "module" }"#.to_vec()),
        ("plugin.js".into(), include_bytes!("../streamdeck/plugin.js").to_vec()),
        ("pages.js".into(), include_bytes!("../streamdeck/pages.js").to_vec()),
        ("inspector.html".into(), include_bytes!("../streamdeck/inspector.html").to_vec()),
        ("icon.png".into(), include_bytes!("../icons/128x128.png").to_vec()),
        ("icon@2x.png".into(), include_bytes!("../icons/128x128@2x.png").to_vec()),
    ];
    for (n, d) in DECKS.iter().enumerate() {
        let actions: BTreeMap<String, _> = (0..d.rows)
            .flat_map(|y| (0..d.cols).map(move |x| format!("{x},{y}")))
            .map(|at| (at, json!({ "Name": "Palm key", "Settings": {}, "State": 0, "States": [{ "Title": "" }], "UUID": action })))
            .collect();
        let mut profile = json!({ "Actions": actions, "DeviceModel": d.model, "Name": "GTA VI (Palm)", "Version": "1.0" });
        if let Some(exe) = exe {
            profile["AppIdentifier"] = json!(exe);
        }
        files.push((format!("{}.streamDeckProfile", name(d)), zipped(&[(format!("5A1D0C6E-7B1F-4E57-9D3A-50414C4D000{n}.sdProfile/manifest.json"), serde_json::to_vec(&profile)?)])?));
    }
    zipped(&files.into_iter().map(|(n, b)| (format!("{UUID}.sdPlugin/{n}"), b)).collect::<Vec<_>>())
}

/// The number Elgato's app shows a key by: Qt's, which is the letter itself or one of these.
fn qt(vk: u32) -> u32 {
    match vk {
        0x1B => 0x0100_0000,
        0x09 => 0x0100_0001,
        0x08 => 0x0100_0003,
        0x0D => 0x0100_0004,
        0x2D => 0x0100_0006,
        0x2E => 0x0100_0007,
        0x13 => 0x0100_0008,
        0x2C => 0x0100_0009,
        0x24 => 0x0100_0010,
        0x23 => 0x0100_0011,
        0x25..=0x28 => 0x0100_0012 + vk - 0x25,
        0x21 => 0x0100_0016,
        0x22 => 0x0100_0017,
        0x10 => 0x0100_0020,
        0x11 => 0x0100_0021,
        0x12 => 0x0100_0023,
        0x14 => 0x0100_0024,
        0x90 => 0x0100_0025,
        0x91 => 0x0100_0026,
        0x70..=0x87 => 0x0100_0030 + vk - 0x70,
        0x20 | 0x30..=0x39 | 0x41..=0x5A => vk,
        0x60..=0x69 => vk - 0x30,
        0x6A..=0x6F => vk - 0x40,
        _ => keys::pressed(vk).and_then(|k| k.chars().next()).map_or(0, |c| {
            // `ß` has no single capital letter and stays as it is.
            let mut up = c.to_uppercase();
            u32::from(if up.len() == 1 { up.next().unwrap_or(c) } else { c })
        }),
    }
}

/// A profile file for Elgato's app with the same buttons as ordinary ones: hotkeys, programs and page buttons that can be edited
/// there and need no plugin. It belongs to `exe`, the runner. `pages`: what is on each button, a key's id, "more" or "back".
pub fn export(data: &Path, name: &str, pages: &[Vec<Option<String>>], exe: Option<&Path>, to: &Path) -> Result<PathBuf> {
    use sha2::{Digest, Sha256};
    let deck = DECKS.iter().find(|d| d.name == name).context("Unknown Stream Deck")?;
    let layout: Layout = fsx::read_json(&file(data))?;
    let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
    let mut n = 0u32;
    // A new number every time, so a second download does not replace a profile that was edited since.
    let mut id = || {
        n += 1;
        let h: String = Sha256::digest(format!("{start} {n}")).iter().take(16).map(|b| format!("{b:02x}")).collect();
        format!("{}-{}-4{}-8{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..])
    };
    let root = format!("Profiles/{}.sdProfile", id().to_uppercase());
    let page = |id: &str, file: &str| format!("{root}/Profiles/{}/{file}", id.to_uppercase());
    let sheet = |actions: serde_json::Value| serde_json::to_vec(&json!({ "Controllers": [{ "Actions": actions, "Type": "Keypad" }], "Icon": "", "Name": "" }));
    let mut files: Vec<(String, Vec<u8>)> = vec![];
    let mut ids = vec![];
    for on in pages {
        let this = id();
        let mut actions = serde_json::Map::new();
        for (at, what) in on.iter().enumerate() {
            let Some(what) = what else { continue };
            let face = layout.faces.get(what);
            let (kind, of, label, settings, image) = match (what.as_str(), face) {
                ("more", _) => ("com.elgato.streamdeck.page.next", "com.elgato.streamdeck.page", "Next Page", json!({}), layout.more.as_deref()),
                ("back", _) => ("com.elgato.streamdeck.page.previous", "com.elgato.streamdeck.page", "Previous Page", json!({}), layout.back.as_deref()),
                (_, Some(Face { start: Some(path), image, .. })) => ("com.elgato.streamdeck.system.open", "com.elgato.streamdeck.system.open", "Open", json!({ "path": format!("\"{}\"", path.display()) }), Some(image.as_str())),
                (_, Some(Face { code: Some(code), image, .. })) => {
                    let (shift, ctrl, alt, vk) = (code & keys::SHIFT != 0, code & keys::CTRL != 0, code & keys::ALT != 0, code & 0xFF);
                    let key = json!({ "KeyCmd": false, "KeyCtrl": ctrl, "KeyModifiers": u8::from(shift) + 2 * u8::from(ctrl) + 4 * u8::from(alt), "KeyOption": alt, "KeyShift": shift, "NativeCode": vk, "QTKeyCode": qt(vk), "VKeyCode": vk });
                    let none = json!({ "KeyCmd": false, "KeyCtrl": false, "KeyModifiers": 0, "KeyOption": false, "KeyShift": false, "NativeCode": 146, "QTKeyCode": 33554431, "VKeyCode": -1 });
                    ("com.elgato.streamdeck.system.hotkey", "com.elgato.streamdeck.system.hotkey", "Hotkey", json!({ "Coalesce": true, "Hotkeys": [key, none] }), Some(image.as_str()))
                }
                _ => continue,
            };
            let mut state = json!({ "ShowTitle": false, "Title": "" });
            if let Some(png) = image.and_then(|i| i.strip_prefix("data:image/png;base64,")).and_then(unpacked) {
                let name = format!("Images/PALM{at:02}.png");
                files.push((page(&this, &name), png));
                state["Image"] = json!(name);
            }
            let at = at as u8;
            actions.insert(
                format!("{},{}", at % deck.cols, at / deck.cols),
                json!({ "ActionID": id(), "LinkedTitle": false, "Name": label, "Plugin": { "Name": label, "UUID": of, "Version": "1.0" }, "Resources": null, "Settings": settings, "State": 0, "States": [state], "UUID": kind }),
            );
        }
        files.push((page(&this, "manifest.json"), sheet(actions.into())?));
        ids.push(this);
    }
    // Elgato's own files carry an empty page beside the ones in use.
    let spare = id();
    files.push((page(&spare, "manifest.json"), sheet(json!({}))?));
    // No page was open last, as in Elgato's own files; the app gives the pages new ids and would look for the old one.
    let mut top = json!({ "Device": { "Model": deck.model, "UUID": "" }, "Name": "GTA VI", "Pages": { "Current": "00000000-0000-0000-0000-000000000000", "Default": spare, "Pages": ids }, "Version": "3.0" });
    if let Some(exe) = exe {
        top["AppIdentifier"] = json!(exe);
    }
    files.push((format!("{root}/manifest.json"), serde_json::to_vec(&top)?));
    let needs = ["com.elgato.streamdeck.system.hotkey", "com.elgato.streamdeck.system.open", "com.elgato.streamdeck.page"];
    files.insert(0, ("package.json".into(), serde_json::to_vec(&json!({ "AppVersion": "7.1.0.0", "DeviceModel": deck.model, "DeviceSettings": null, "FormatVersion": 1, "OSType": "Windows", "OSVersion": "10.0.19045", "RequiredPlugins": needs }))?));
    std::fs::create_dir_all(to)?;
    let out = to.join(format!("GTA VI - {}.streamDeckProfile", deck.name));
    fsx::write_atomic(&out, &zipped(&files)?)?;
    Ok(out)
}

/// The bytes of base64 text.
pub(crate) fn unpacked(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut held, mut bits) = (vec![], 0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        held = held << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Some(out)
}

/// Runs when Palm was started with `--press`: presses and lets go of the keys named on stdin, `down 634` and `up 634`, and opens a launcher, `start C:\\x.exe`.
pub fn main() -> Option<i32> {
    std::env::args().nth(1).filter(|a| a == "--press")?;
    let mut held: Vec<(u32, std::time::Instant)> = vec![];
    for line in std::io::stdin().lines().map_while(Result::ok) {
        if let Some(path) = line.trim().strip_prefix("start ").map(PathBuf::from) {
            let _ = play::validate(&path).and_then(|()| play::start(&Launcher { name: String::new(), path, direct: false }));
            continue;
        }
        let Some((what, Ok(code))) = line.trim().split_once(' ').map(|(w, c)| (w, c.parse::<u32>())) else { continue };
        let at = held.iter().position(|(c, _)| *c == code);
        match (what, at) {
            ("down", None) => {
                send(code, true);
                held.push((code, std::time::Instant::now()));
            }
            ("up", Some(at)) => {
                // Mods that only look now and then would miss a very short press.
                std::thread::sleep(std::time::Duration::from_millis(50).saturating_sub(held.remove(at).1.elapsed()));
                send(code, false);
            }
            _ => {}
        }
    }
    // The plugin is gone: no key may stay down.
    held.iter().for_each(|(c, _)| send(*c, false));
    Some(0)
}

/// The keys to touch for a code, in order: what is held with it first, and last when letting go.
fn strokes(code: u32, down: bool) -> Vec<u16> {
    let mut all: Vec<u16> = [(keys::CTRL, 0x11), (keys::SHIFT, 0x10), (keys::ALT, 0x12)].iter().filter(|(on, _)| code & on != 0).map(|(_, vk)| *vk).collect();
    all.push((code & 0xFF) as u16);
    if !down {
        all.reverse();
    }
    all
}

#[cfg(windows)]
fn send(code: u32, down: bool) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC_EX, MapVirtualKeyExW, SendInput};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: plain calls; the list is as long as said. Games read the place of a key, which depends on the layout the game runs with.
    unsafe {
        let layout = GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut()));
        let list: Vec<INPUT> = strokes(code, down)
            .into_iter()
            .map(|vk| {
                let scan = MapVirtualKeyExW(vk.into(), MAPVK_VK_TO_VSC_EX, layout);
                let mut flags = if down { 0 } else { KEYEVENTF_KEYUP };
                if scan != 0 {
                    flags |= KEYEVENTF_SCANCODE;
                }
                if scan & 0xFF00 == 0xE000 {
                    flags |= KEYEVENTF_EXTENDEDKEY;
                }
                INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: (scan & 0xFF) as u16, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
            })
            .collect();
        SendInput(list.len() as u32, list.as_ptr(), size_of::<INPUT>() as i32);
    }
}
#[cfg(not(windows))]
fn send(_: u32, _: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deck_is_known_by_its_usb_number() {
        let at = |id| product(id).and_then(deck).map(|d| (d.cols, d.rows));
        assert_eq!(at(r"USB\VID_0FD9&PID_0060\AL123"), Some((5, 3)));
        assert_eq!(at(r"usb\vid_0fd9&pid_006c\x"), Some((8, 4)));
        assert_eq!(at(r"USB\VID_0FD9&PID_0066\x"), None);
        assert_eq!(at(r"USB\VID_046D&PID_0060\x"), None);
    }

    #[test]
    fn a_key_is_pressed_as_it_is_written() {
        for (key, code) in [("F4", 0x73), ("Shift+F1", 0x270), ("Ctrl+Alt+K", 0x54B), ("Num +", 0x6B), ("Num 5", 0x65), ("Insert", 0x2D), ("Shift+2", 0x232), ("Caps Lock", 0x14), ("Alt", 0x12)] {
            assert_eq!(code_of(key), Some(code), "{key}");
        }
        assert_eq!((code_of("Mouse1"), code_of("Win+K")), (None, None));
        assert_eq!((strokes(0x270, true), strokes(0x270, false)), (vec![0x10, 0x70], vec![0x70, 0x10]));
        // Signs differ between keyboards; whatever the name of one is, it leads back to it.
        #[cfg(windows)]
        for sign in ["?", ","] {
            assert_eq!(keys::pressed(code_of(sign).unwrap()).as_deref(), Some(sign));
        }
    }

    #[test]
    fn the_plugin_has_every_file_it_names() {
        let bytes = pack(Path::new("C:/x/deck.json"), &["vodka.exe".into()], Some(Path::new("C:/v/vodka.exe"))).unwrap();
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut json = |n: &str| -> serde_json::Value { serde_json::from_reader(z.by_name(&format!("{UUID}.sdPlugin/{n}")).unwrap()).unwrap() };
        let m = json("manifest.json");
        assert_eq!(json("config.json")["profiles"]["0"], m["Profiles"][0]["Name"]);
        for p in m["Profiles"].as_array().unwrap() {
            assert!(z.by_name(&format!("{UUID}.sdPlugin/{}.streamDeckProfile", p["Name"].as_str().unwrap())).is_ok());
        }
        if let Some(to) = std::env::var_os("PALM_PLUGIN_OUT") {
            std::fs::write(to, pack(Path::new(&std::env::var_os("PALM_DECK").unwrap()), &["vodka.exe".into()], Some(Path::new("C:/v/vodka.exe"))).unwrap()).unwrap();
        }
        // A real deck as a profile file, to look at.
        if let Some(from) = std::env::var_os("PALM_EXPORT") {
            let from = PathBuf::from(from);
            let pages: Vec<Vec<Option<String>>> = fsx::read_json(&from.join("pages.json")).unwrap();
            export(&from, "Stream Deck", &pages, None, &from).unwrap();
        }
        println!("{:?}", plugged());
    }

    #[test]
    fn a_downloaded_profile_has_ordinary_buttons() {
        let d = tempfile::tempdir().unwrap();
        let png = |b: &str| format!("data:image/png;base64,{b}");
        let face = |key: &str, start: Option<&str>| Face { key: key.into(), image: png("iVBORw=="), code: None, start: start.map(Into::into) };
        let faces = [("a".into(), face("Shift+F1", None)), ("b".into(), face("", Some("C:/v/x.exe"))), ("off".into(), face("", None))].into();
        save(d.path(), Layout { faces, more: Some(png("iVBORw==")), back: Some(png("iVBORw==")), ..Default::default() }).unwrap();
        let on = |l: &[&str]| l.iter().map(|s| (!s.is_empty()).then(|| s.to_string())).collect::<Vec<_>>();
        let out = export(d.path(), "Stream Deck Mini", &[on(&["a", "", "off", "", "", "more"]), on(&["b", "", "", "back"])], Some(Path::new("C:/v/vodka.exe")), &d.path().join("dl")).unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let names: Vec<String> = z.file_names().map(|n| n.unwrap().into_owned()).collect();
        let top = names.iter().find(|n| n.matches('/').count() == 2 && n.ends_with("/manifest.json")).unwrap().clone();
        let mut json = |n: &str| -> serde_json::Value { serde_json::from_reader(z.by_name(n).unwrap()).unwrap() };
        let m = json(&top);
        assert_eq!(m["AppIdentifier"], "C:/v/vodka.exe");
        let sheets: Vec<_> = m["Pages"]["Pages"].as_array().unwrap().iter().map(|p| top.replace("manifest.json", &format!("Profiles/{}/manifest.json", p.as_str().unwrap().to_uppercase()))).collect();
        let (one, two) = (json(&sheets[0])["Controllers"][0]["Actions"].clone(), json(&sheets[1])["Controllers"][0]["Actions"].clone());
        assert_eq!(one.as_object().unwrap().keys().collect::<Vec<_>>(), ["0,0", "2,1"]);
        let key = &one["0,0"]["Settings"]["Hotkeys"][0];
        assert_eq!((key["VKeyCode"].as_u64(), key["QTKeyCode"].as_u64(), key["KeyModifiers"].as_u64()), (Some(0x70), Some(0x0100_0030), Some(1)));
        assert_eq!((two["0,0"]["Settings"]["path"].as_str(), two["0,1"]["UUID"].as_str()), (Some("\"C:/v/x.exe\""), Some("com.elgato.streamdeck.page.previous")));
        let mut b = vec![];
        std::io::Read::read_to_end(&mut z.by_name(&sheets[0].replace("manifest.json", one["0,0"]["States"][0]["Image"].as_str().unwrap())).unwrap(), &mut b).unwrap();
        assert_eq!(b, [0x89, b'P', b'N', b'G']);
    }

    #[test]
    fn only_palms_profile_is_tied_to_the_game() {
        let d = tempfile::tempdir().unwrap();
        assert!(mark(d.path(), Path::new("C:/x/vodka.exe")).is_err());
        let at = |n: &str| d.path().join("ProfilesV3").join(n).join("manifest.json");
        let mine = json!({ "Name": "GTA VI (Palm)", "InstalledByPluginUUID": UUID, "Pages": { "Current": "a" }, "Version": "3.0" });
        fsx::write_json(&at("A.sdProfile"), &mine).unwrap();
        fsx::write_json(&at("B.sdProfile"), &json!({ "Name": "Moba", "AppIdentifier": "C:/m.exe" })).unwrap();
        mark(d.path(), Path::new("C:/x/vodka.exe")).unwrap();
        let read = |n: &str| fsx::read_json::<serde_json::Value>(&at(n)).unwrap();
        let mut now = mine.clone();
        now["AppIdentifier"] = json!("C:/x/vodka.exe");
        assert_eq!((read("A.sdProfile"), read("B.sdProfile")["AppIdentifier"].as_str()), (now, Some("C:/m.exe")));
    }

    #[test]
    fn what_is_on_the_deck_is_kept_with_its_key_codes() {
        let d = tempfile::tempdir().unwrap();
        assert!(status(d.path(), vec![], None).slots.is_none());
        let face = Face { key: "F6".into(), image: "data:,".into(), code: None, start: None };
        save(d.path(), Layout { slots: vec![None, Some("a|key".into())], removed: vec!["b|key".into()], dim: true, faces: [("a|key".into(), face)].into(), ..Default::default() }).unwrap();
        let s = status(d.path(), vec![], None);
        assert_eq!((s.slots.unwrap().len(), s.removed, s.dim), (2, vec!["b|key".to_string()], true));
        assert_eq!(fsx::read_json::<Layout>(&file(d.path())).unwrap().faces["a|key"].code, Some(0x75));
    }
}
