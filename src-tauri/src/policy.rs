//! What Palm declines to list or install.

use std::sync::LazyLock;

use regex::Regex;

use crate::sources::ModInfo;

const PAID: &str = "It unlocks GTA+, a paid subscription. Palm does not install mods that get around paying for it.";

static GTA_PLUS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)gta[\s._-]*(?:\+|plus(?:[^h]|$))").unwrap());
static UNLOCKS_IT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:unlock|bypass|free|stub|crack|enable)\w*[^.\n]{0,40}\bgta\s*(?:\+|plus\b)").unwrap()
});
static PAID_CONTENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bentitlement\b|\b(?:ued|vvc)\b|\b(?:ultimate|deluxe) edition\b|\bvice city pack\b").unwrap()
});

const MANAGER: &str = "This is a mod manager or a launcher: a program of its own, not a mod. Palm cannot install it.";

/// Said when a mod is blocked for the program in it. The interface knows it by its words.
pub const PROGRAM: &str = "This mod comes with a program (.exe), so Palm blocked it. Programs can harm your PC.";
/// Said when a tool the user runs by hand was downloaded with the blocking off and holds nothing to install.
pub const KEPT: &str = "Palm saved this program, but never starts it. Programs can harm your PC.";

/// Said when the mod's own script has to build it into the game's archives.
pub const OWN_INSTALLER: &str = "This mod only works with its own installer, which rebuilds the game's files. Palm cannot do that, so it installed nothing. The mod's page says how to install it.";

/// Said when the download asks for a password.
pub const LOCKED: &str = "This download is locked with a password, so Palm cannot open it or check what is in it. Nothing was installed. The mod's page may say how to install it.";

/// Pieces for a game archive (`x.rpf/…`) and a script that packs them. Copied into the game, the rest of the mod
/// would look installed and do nothing. Many mods bring a script Palm can do without, so that alone says nothing,
/// and folders a loader reads may be named like an archive.
pub fn needs_own_installer(files: &[String]) -> bool {
    let script = |f: &str| {
        let name = f.rsplit('/').next().unwrap_or(f);
        name.rsplit_once('.').is_some_and(|(n, e)| ["install", "installer", "setup"].contains(&n) && ["cmd", "bat", "ps1"].contains(&e))
    };
    let piece = |f: &str| {
        let mut dirs = f.rsplit_once('/').map_or("", |(d, _)| d).split('/').take_while(|d| !["mods", "plugins", "scripts"].contains(d));
        dirs.any(|d| d.ends_with(".rpf"))
    };
    let all: Vec<String> = files.iter().map(|f| f.replace('\\', "/").to_lowercase()).collect();
    all.iter().any(|f| script(f)) && all.iter().any(|f| piece(f))
}

/// A file Windows starts as a program.
pub fn is_program(name: &str) -> bool {
    name.trim_end_matches(['.', ' ']).rsplit_once('.').is_some_and(|(_, ext)| ["exe", "msi", "msix", "scr", "com", "pif"].iter().any(|x| ext.eq_ignore_ascii_case(x)))
}

static MANAGER_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:mods?|\bvise|\bvicehook)[\s_-]*manager\b").unwrap());
static MANAGER_ABOUT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(?:[^.!?\n]{0,60}?\bis )?an? [^.:!?\n]{0,70}?\b(?:mod manager|mod update checker|(?:windows|game|gta (?:vi|6)) launcher)\b").unwrap()
});
/// A name that ends in "launcher", with or without a version.
static LAUNCHER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)launcher(?:[\s_-]*(?:v?\d[\w.-]*|\([^)]*\)|\[[^\]]*\]))*\s*$").unwrap());
/// A weapon, or a mod made for a launcher.
static OTHER_LAUNCHER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:rocket|grenade|missile|rpg|flare|fireworks?|harpoon|net|bomb|web|snowball)[\s_-]*launcher|\bfor\b.*launcher").unwrap());
/// Launchers, servers and managers that do not say so in a way a rule could tell.
const PROGRAMS: &[&str] = &["github:dazacode/keystone", "github:vi-mp/vi-mp", "github:jalquezar/scarlettserver", "github:fritix8477/leonida-dispatch"];

/// Another mod manager or a launcher: a program for itself that does nothing among a runner's mods.
fn manager(info: &ModInfo) -> bool {
    let named = |n: &str| MANAGER_NAME.is_match(n) || LAUNCHER.is_match(n) && !OTHER_LAUNCHER.is_match(n);
    PROGRAMS.contains(&info.uid.as_str()) || named(&info.name) || named(info.repo.rsplit('/').next().unwrap_or_default()) || MANAGER_ABOUT.is_match(&info.summary)
}

/// Why this mod cannot be installed, if so.
pub fn refused(info: &ModInfo) -> Option<&'static str> {
    if manager(info) {
        return Some(MANAGER);
    }
    (GTA_PLUS.is_match(&info.name) || UNLOCKS_IT.is_match(&info.summary)).then_some(PAID)
}

/// Files that are, or are named as, GTA+ unlockers. Catches downloads picked from disk.
pub fn refused_files<'a>(mut files: impl Iterator<Item = &'a str>) -> Option<&'static str> {
    files
        .any(|f| f.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case("storewatch.dll") || GTA_PLUS.is_match(n)))
        .then_some(PAID)
}

/// Left out of Discover: unlockers for paid content, and runners, launchers and mod managers, which are not mods.
pub fn unlisted(info: &ModInfo) -> bool {
    info.category == "launchers"
        || refused(info).is_some()
        || PAID_CONTENT.is_match(&info.name)
        || PAID_CONTENT.is_match(&info.summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(name: &str, summary: &str) -> ModInfo {
        ModInfo { name: name.into(), summary: summary.into(), ..Default::default() }
    }

    // Real listings.
    #[test]
    fn other_managers_and_launchers_are_no_mods() {
        for (n, s) in [
            ("GTA 6 Mod Manager", ""),
            ("Aviary Mod Manager", ""),
            ("VIse Manager", ""),
            ("viper mod manager", ""),
            ("GTA6ModManager", ""),
            ("Audacity 6 Launcher", ""),
            ("Leonida Launcher v1.2 (beta)", ""),
            ("ManGrove Release", "A small, good-looking mod manager for GTA VI story mode: about 1,000 mods from five sites"),
            ("VItal by Proper", "A lightweight, standalone GTA VI mod update checker for Windows. Automatically discovers installed mods"),
        ] {
            assert_eq!(refused(&m(n, s)), Some(MANAGER), "{n}");
        }
        assert!(unlisted(&ModInfo { uid: "github:vi-mp/vi-mp".into(), name: "VI:MP".into(), ..Default::default() }));
        for (n, s) in [
            ("Outfit & Body Manager", "a community made outfit/body manager"),
            ("Enhanced Save Manager & Silent Autosaver", ""),
            ("GTA 6 Hotkey Manager v1.1", ""),
            ("GTA6 Mods", "Open-source GTA VI Story Mode quality-of-life .asi plugins and cross-launcher NightShift Mod Manager for Vodka"),
            ("Better Rocket Launcher", ""),
            ("Radio fix for the Vodka launcher", ""),
            ("s21's CarLoader", "Add-on car loader for the Vodka and LarpMoreBetter launchers"),
            ("YT Playlist Radio - VODKA Edition", "VODKA Launcher (ViceHook) compatibility shim"),
            ("Mods Folder Loader", ""),
        ] {
            assert!(!unlisted(&m(n, s)), "{n}");
        }
    }

    #[test]
    #[ignore = "reads a saved mod list: PALM_LIST=<file>"]
    fn what_the_saved_list_loses() {
        let all: Vec<ModInfo> = crate::fsx::read_json(std::path::Path::new(&std::env::var("PALM_LIST").unwrap())).unwrap();
        for x in all.iter().filter(|x| unlisted(x)) {
            println!("OUT {} <{}> {}", x.name, x.uid, x.summary);
        }
        println!("of {}", all.len());
    }

    #[test]
    fn catches_unlockers_without_hitting_ordinary_mods() {
        assert!(refused(&m("Ultimate edition | GTA+", "")).is_some());
        assert!(refused(&m("Shop", "Unlocks every GTA+ reward")).is_some());
        for n in ["GTAPlusUnlocker", "free_gta-plus", "gtaplus", "GTA+Free"] {
            assert!(refused(&m(n, "")).is_some(), "{n}");
        }
        assert!(refused_files(["mods/GTAPlusUnlocker.asi"].into_iter()).is_some());
        assert!(refused_files(["mods/GTA Plush Toys.asi"].into_iter()).is_none());
        for (n, s) in [
            ("ExtendedShops", "It unlocks over 5,000 styles."),
            ("Local Achievements", "unlock notices with sound"),
            ("Taxi Leonida", "Story-mode taxi missions for GTA VI"),
            ("Rich Presence", "Does not touch GTA Online or GTA 5"),
        ] {
            assert!(!unlisted(&m(n, s)), "{n}");
        }
    }
}
