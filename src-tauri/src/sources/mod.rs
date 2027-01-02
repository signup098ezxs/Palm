//! Mod sources. To add one: implement `Source`, then list it in `all()`.
//! Only sites that permit automated reading belong here: check robots.txt and the terms.

pub mod aviary;
pub mod boards;
pub mod facts;
pub mod forge;
pub mod gallery;
mod github;
pub mod gta6mods;
pub mod gta6modsfr;
pub mod gtahub;
mod portwatch;
pub mod said;
mod twins;

use std::{collections::HashMap, sync::LazyLock};

use anyhow::Result;
use futures_util::future::BoxFuture;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::net::Net;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ModInfo {
    /// Stable across refreshes and unique across sources.
    pub uid: String,
    pub source: String,
    pub name: String,
    pub summary: String,
    pub author: String,
    pub category: String,
    pub version: Option<String>,
    pub updated: Option<String>,
    pub listed: Option<String>,
    pub stars: u32,
    pub likes: u32,
    /// Downloads the listing site counted, when it says.
    pub downloads: u32,
    pub licence: Option<String>,
    pub image: Option<String>,
    /// The mod's page on the site that lists it.
    pub page: String,
    pub repo_url: String,
    /// github | codeberg | codefloe | gitlab, when downloads can be looked up.
    pub forge: String,
    pub repo: String,
    pub works: Vec<Works>,
    /// What the author states about each runner.
    pub said: Vec<said::Said>,
    /// The picture of the same mod on another site, for one whose own page shows none.
    pub spare: Option<String>,
    /// Its pages on other sites, which may show more pictures.
    pub also: Vec<String>,
    pub archived: bool,
    /// A program that runs beside the game: the user gets it from its page.
    pub beside: bool,
    /// Its download holds a program, as Palm found out.
    pub program: bool,
    /// What aVIary's reviewers wrote down about it, while that source is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewed: Option<Reviewed>,
}

/// Another mod, as aVIary's list names it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Other {
    pub uid: String,
    pub name: String,
    /// The oldest version that will do.
    pub min: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reviewed {
    pub needs: Vec<Other>,
    pub clashes: Vec<Other>,
    /// Places of files an update leaves alone once the user changed them. A folder ends in `/`.
    pub keep: Vec<String>,
}

impl Other {
    /// By its listing, or by its name when it came from another site.
    pub fn is(&self, m: &ModInfo) -> bool {
        let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        m.uid == self.uid || !plain(&self.name).is_empty() && plain(&m.name) == plain(&self.name)
    }
}

impl Reviewed {
    pub fn keeps(&self, rel: &str) -> bool {
        let rel = format!("/{}", rel.to_lowercase());
        self.keep.iter().any(|k| if k.ends_with('/') { rel.contains(&format!("/{k}")) } else { rel.ends_with(&format!("/{k}")) })
    }
}

impl ModInfo {
    pub fn pages(&self) -> Vec<String> {
        std::iter::once(&self.page).chain(&self.also).cloned().collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Works {
    pub build: String,
    pub name: String,
    pub yes: u32,
    pub n: u32,
    /// One of the answers is the developer's own.
    pub dev: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub home: &'static str,
    /// How Palm reads it, in plain words.
    pub access: &'static str,
    pub browsable: bool,
    /// When someone last opened the site and confirmed the above.
    pub checked: &'static str,
    /// Used only once the user turns it on.
    pub optional: bool,
}

pub struct Listing {
    pub mods: Vec<ModInfo>,
    pub fetched_at: u64,
    pub stale: Option<String>,
}

pub trait Source: Send + Sync {
    fn info(&self) -> SourceInfo;
    fn list<'a>(&'a self, net: &'a Net, fresh: bool) -> BoxFuture<'a, Result<Listing>>;
    /// The mod's own GitHub repository, as its author names it on the mod's page. For sites whose
    /// own files are closed to programs: the same mod is often released there, for everyone.
    fn home<'a>(&'a self, _net: &'a Net, _m: &'a ModInfo) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(async { Ok(None) })
    }
}

pub async fn home(net: &Net, m: &ModInfo) -> Result<Option<String>> {
    match all().into_iter().find(|s| s.info().id == m.source) {
        Some(s) => s.home(net, m).await,
        None => Ok(None),
    }
}

pub fn all() -> Vec<Box<dyn Source>> {
    vec![Box::new(portwatch::PortWatch), Box::new(github::GitHub), Box::new(gta6mods::Gta6Mods), Box::new(gtahub::GtaHub), Box::new(aviary::Aviary), Box::new(gta6modsfr::Gta6ModsFr), Box::new(boards::LibertyCity), Box::new(boards::ViceMods)]
}

/// Save editors and converters.
pub const SAVES: &str = "saves";
/// Programs and kits for people who make mods.
pub const TOOLS: &str = "tools";

/// `SAVES`, `TOOLS` or neither, from the mod's own words. What players need
/// for other mods to run, such as VISE, ViceHook or Keywright, is a loader and not a tool.
pub fn tool(m: &ModInfo) -> Option<&'static str> {
    static SAVE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)save[ -]?editor|\bsave (?:garage|forge|lab|sync|to anything)|garlictransfer").unwrap());
    static SAVE_ABOUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bsave[ -]editor (?:for|source)").unwrap());
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)\bsdk\b|\brpf|ttpf|mp3 builder|hot ?reload",
            r"|kaynex mod studio|city-studio|viceline studio|vinylstudio|plonk explorer|percystar|vehicle forge|project oasis|openrage|\bshadcn",
            r"|agents for making mods|^awesome gta|^(?:xmp|gta6x|opensix|openvi|vicerpf|sixng|rageforge)\b",
        ))
        .unwrap()
    });
    static ABOUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\bopeniv[ -](?:style|alternative)|modding toolkit|mod creation toolkit|modding tools for|\bmod sdk for|\brpf9? archive explorer").unwrap()
    });
    // A trainer that also has an SDK is still a trainer.
    if m.category == "menus" {
        return None;
    }
    if SAVE.is_match(&m.name) || SAVE_ABOUT.is_match(&m.summary) {
        return Some(SAVES);
    }
    (m.category == TOOLS || NAME.is_match(&m.name) || ABOUT.is_match(&m.summary)).then_some(TOOLS)
}

/// A site with GTA VI mod pages of its own. GitHub search finds any repository, and a pasted link anything.
pub fn is_mod_site(id: &str) -> bool {
    ["portwatch", "gta6mods", "gta6modsfr", aviary::ID, boards::LIBERTY, boards::VICE].contains(&id)
}

/// Whether `page` is where the site lists the mod with this uid. For sites whose uids are not a repository.
pub fn is_page_of(uid: &str, page: &str) -> bool {
    let Some((id, name)) = uid.split_once(':').filter(|(_, n)| !n.is_empty()) else { return false };
    match id {
        gta6mods::ID => page.strip_prefix(gta6mods::PAGES) == Some(name),
        gta6modsfr::ID => page.strip_prefix(gta6modsfr::PAGES).and_then(|p| p.strip_suffix('/')) == Some(name),
        aviary::ID => page.strip_prefix(aviary::PAGES).and_then(|p| p.strip_suffix('/')) == Some(name),
        // Its addresses go on with the mod's name, which can change.
        boards::LIBERTY => page.strip_prefix(boards::LIBERTY_LIST).and_then(|p| p.split_once('-')).is_some_and(|(n, _)| n == name),
        boards::VICE => page.strip_prefix(boards::VICE_LIST).and_then(|p| p.strip_prefix('/')) == Some(name),
        _ => false,
    }
}

/// Lists its mods without a repository; only a person may download the files there.
pub fn by_hand(id: &str) -> bool {
    [gta6mods::ID, gta6modsfr::ID, boards::LIBERTY, boards::VICE].contains(&id)
}

/// What the page of a mod without a repository says, for the sites whose description is there.
pub async fn page(net: &Net, m: &ModInfo, fresh: bool) -> Option<Result<gta6modsfr::Page>> {
    match m.source.as_str() {
        _ if !m.repo.is_empty() => None,
        gta6modsfr::ID => Some(gta6modsfr::page(net, m, fresh).await),
        boards::LIBERTY | boards::VICE => Some(boards::page(net, m, fresh).await),
        aviary::ID => Some(aviary::page(net, m, fresh).await),
        _ => None,
    }
}

/// Mods that come as a program the user runs: their downloads hold nothing for Palm to install, or only
/// parts of that program. Checked by their release files and the author's steps on 2026-12-25.
const RUN_BY_HAND: &[&str] = &[
    "github:slopcitymods/radioimportervi",
    "github:thiagotodeschini/radio-swap-vi",
    "github:thyaguster/gta-vi-controller-icons-mod",
    "github:robin00795/gta6-real-car-logos",
    "github:franforloic93-code/vodka-rdna-xefg-x4x6",
    "github:fafladino2745/sporting-cp-26-27-jerseys-gtavi",
    "github:bwcon/vice-real-phone",
    "github:jimokulou2-ops/gamesub-overlay",
    "github:matotoru/lootgoblintracker",
    "codeberg:schnitzel/schnitzel-garage",
    "vicemods:gta6-extract",
];

/// Mods whose site and words both point to the wrong kind, sorted by hand on 2026-12-27. For new ones, first see
/// whether a rule below should know them.
static SORTED: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let kinds: HashMap<String, Vec<String>> = serde_json::from_str(include_str!("sorted.json")).expect("sorted.json");
    kinds.into_iter().flat_map(|(kind, uids)| uids.into_iter().map(move |uid| (uid, kind.clone()))).collect()
});

/// Sorts mods the sites only call "scripts" or "other" by what they change, from their own
/// words. Trainers, loaders, fixes and multiplayer keep their kind: compat and policy use it.
pub fn genre(m: &mut ModInfo) {
    m.beside = RUN_BY_HAND.contains(&m.uid.as_str());
    if let Some(kind) = SORTED.get(&m.uid) {
        m.category.clone_from(kind);
        return;
    }
    if let Some(kind) = tool(m) {
        m.category = kind.into();
        // Hot reload is a plugin for mod makers and goes into the game like any mod.
        m.beside = !m.name.to_lowercase().replace(' ', "").contains("hotreload");
        return;
    }
    if !["fun", "other", "unsorted"].contains(&m.category.as_str()) {
        return;
    }
    let name = m.name.to_lowercase();
    let about = m.summary.to_lowercase();
    let hits = |text: &str, list: &[&str]| {
        let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        list.iter().filter(|w| if w.contains(' ') { text.contains(*w) } else { words.contains(w) }).count()
    };
    // A word in the name counts double: one passing mention in the description, such as a
    // Discord status that shows your car, is not what the mod is about.
    let score = |list: &[&str]| 2 * hits(&name, list) + hits(&about, list);
    let kinds: [(&str, &[&str]); 7] = [
        ("fixes", &["fix", "fixes", "fps", "performance", "crash", "stutter", "bugfix", "optimization", "optimisation"]),
        ("vehicles", &["vehicle", "vehicles", "car", "cars", "handling", "drift", "bike", "bikes", "motorcycle", "helicopter", "plane", "planes", "boat", "tuning", "livery", "liveries",
            "motorcycles", "helicopters", "truck", "trucks", "driving", "garage", "garages", "wheelie", "wheelies", "headlight", "headlights", "exhaust",
            "speedometer", "speedo", "speedhud", "gearbox", "transmission", "steering wheel", "wheel support", "turn signal", "brake light", "dealership", "dealerships",
            "bmw", "audi", "porsche", "ferrari", "lamborghini", "bugatti", "mercedes", "volkswagen", "peugeot", "lancia", "opel", "seat leon", "toyota", "honda", "nissan",
            "yamaha", "suzuki", "ducati", "harley davidson", "royal enfield", "dodge", "chevrolet", "ford", "tesla model"]),
        ("characters", &["ped", "peds", "outfit", "outfits", "clothing", "clothes", "shirt", "shirts", "jersey", "character", "skin", "skins", "hair", "tattoo", "tattoos", "player model", "appearance",
            "play as", "playable", "wardrobe", "makeup", "hairstyle", "hairstyles", "stockings", "gloves"]),
        ("audio", &["radio", "sound", "sounds", "audio", "music", "voice", "soundtrack", "spotify", "podcast", "podcasts", "playlist"]),
        ("maps", &["map", "interior", "interiors", "mlo", "location", "locations", "building", "buildings", "gps", "safehouse", "safehouses", "map editor"]),
        ("graphics", &["graphics", "visual", "visuals", "reshade", "enb", "lighting", "shader", "shaders", "texture", "textures", "hdr", "weather", "sky", "4k", "ultrawide", "dlss", "vignette", "snow"]),
        ("other", &["translation", "localization", "localisation", "subtitle", "subtitles", "rich presence", "discord", "mod manager", "benchmark"]),
    ];
    // The best match wins, the earlier kind on a tie; it needs two points.
    let best = kinds.iter().map(|(kind, w)| (score(w), *kind)).fold((0, ""), |a, b| if b.0 > a.0 { b } else { a });
    if best.0 >= 2 {
        m.category = best.1.into();
    }
}

/// Every site in this registry was opened and inspected on this day: it lists real GTA VI
/// mods, and its rules permit how Palm reads it. Sites for
/// older GTA games do not belong here.
const CHECKED: &str = "2026-12-16T12:00:00Z";

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(category: &str, name: &str) -> String {
        let mut m = ModInfo { category: category.into(), name: name.into(), ..Default::default() };
        genre(&mut m);
        m.category
    }

    #[test]
    fn programs_the_user_runs_are_not_installed() {
        for (uid, yes) in [("github:slopcitymods/radioimportervi", true), ("codeberg:schnitzel/schnitzel-garage", true), ("github:a/radio", false)] {
            let mut m = ModInfo { uid: uid.into(), category: "fun".into(), name: "Radio".into(), ..Default::default() };
            genre(&mut m);
            assert_eq!(m.beside, yes, "{uid}");
        }
    }

    #[test]
    #[ignore = "reads a saved list: PALM_LIST=<file>"]
    fn which_of_the_saved_list_are_programs() {
        let all: Vec<ModInfo> = crate::fsx::read_json(std::path::Path::new(&std::env::var("PALM_LIST").unwrap())).unwrap();
        for id in RUN_BY_HAND {
            assert!(all.iter().any(|m| m.uid == *id), "{id} is not listed");
        }
        for mut m in all {
            let before = m.beside;
            genre(&mut m);
            if m.beside != before {
                println!("@@ {} {before} -> {}", m.uid, m.beside);
            }
        }
    }

    #[test]
    fn sorts_by_what_the_mod_changes() {
        assert_eq!(kind("fun", "Real Handling for cars"), "vehicles");
        assert_eq!(kind("other", "Gremio jersey pack"), "characters");
        assert_eq!(kind("fun", "Custom Radio Station"), "audio");
        assert_eq!(kind("other", "Night lighting overhaul"), "graphics");
        assert_eq!(kind("fun", "Character editor"), "characters");
        assert_eq!(kind("fun", "Bounty hunter missions"), "fun");
        // One passing word in the description is not enough.
        let mut m = ModInfo { category: "fun".into(), name: "GTA VI Rich Presence".into(), summary: "Shows your car and area on Discord".into(), ..Default::default() };
        genre(&mut m);
        assert_eq!(m.category, "other");
        assert_eq!(kind("fun", "BMW M5 speedometer"), "vehicles");
        assert_eq!(kind("other", "German translation"), "other");
        let mut m = ModInfo { category: "fun".into(), name: "Persistent Cars".into(), summary: "Keeps your car where you parked it".into(), ..Default::default() };
        genre(&mut m);
        assert_eq!(m.category, "vehicles");
        // Whole words only: "scar" is not a car.
        assert_eq!(kind("other", "Scarface tribute"), "other");
        // Tools for mod makers and saves, but not what players need to run mods.
        for n in ["GTA6 SaveEditor", "Xbox Save Sync", "GTA 6 Save to Anything"] {
            assert_eq!(kind("fun", n), SAVES, "{n}");
        }
        assert_eq!(kind(TOOLS, "Vice Custom - Save Editor"), SAVES);
        for n in ["vicerpf", "KAYNEX MOD SDK", "RPF9 Explorer v1.4", "Hot Reload"] {
            assert_eq!(kind("fun", n), TOOLS, "{n}");
        }
        for n in ["Keywright", "phone kit", "VISE", "Relationship Editor", "Enhanced Save Manager", "s21's CarLoader"] {
            assert!(![SAVES, TOOLS].contains(&kind("hooks", n).as_str()), "{n}");
        }
        assert_eq!(kind("menus", "Nod Menu and ScriptHookVI SDK"), "menus");
        // Kinds other code relies on stay put.
        assert_eq!(kind("menus", "Car spawner trainer"), "menus");
        assert_eq!(kind("graphics", "Car reflections"), "graphics");
    }

    /// Each hand-sorted mod has one known kind, and it wins over what its words say.
    #[test]
    fn the_hand_sorted_list_is_sound() {
        let kinds: HashMap<String, Vec<String>> = serde_json::from_str(include_str!("sorted.json")).unwrap();
        let known = ["fun", "graphics", "vehicles", "characters", "audio", "maps", "menus", "hooks", "fixes", "multiplayer", SAVES, TOOLS, "other"];
        for k in kinds.keys() {
            assert!(known.contains(&k.as_str()), "{k}");
        }
        assert_eq!(SORTED.len(), kinds.values().map(Vec::len).sum::<usize>(), "a mod is listed twice");
        let (uid, kind) = SORTED.iter().find(|(_, k)| *k == "audio").unwrap();
        let mut m = ModInfo { uid: uid.clone(), name: "Car handling".into(), category: "fun".into(), ..Default::default() };
        genre(&mut m);
        assert_eq!(m.category, *kind);
    }
}
