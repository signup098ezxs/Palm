//! The same mod by the same author on two sites, under titles that need not be equal: "Auto Drive —
//! Autopilot With Normal Camera" is "VI AUTO DRIVE". Without the author, shared words prove nothing.

use std::{collections::HashSet, sync::LazyLock};

use regex::Regex;

use super::ModInfo;

/// Words that say nothing about which mod it is.
const NOISE: &[&str] = &[
    "a", "the", "and", "of", "for", "in", "with", "to", "on", "by", "gta", "gtavi", "gta6", "vi", "6", "mod", "mods", "vodka", "vise", "vicehook", "larp", "pc", "beta",
    "wip", "version", "edition", "plugin", "addon", "simple", "native", "standalone", "pengvin", "w", "i", "p",
];

struct Name {
    /// The words before the first dash, bar, colon or bracket.
    head: HashSet<String>,
    /// The same as one word.
    title: String,
    all: HashSet<String>,
    /// Everything, brackets too, as one word: what two entries of one site must share.
    whole: String,
    joined: String,
    /// It joins two mods, which may be listed alone as well.
    bundle: bool,
}

fn words(text: &str) -> Vec<String> {
    static CAMEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([a-z])([A-Z])").unwrap());
    static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bv?\s?\d+(?:\.\d+)+\S*").unwrap());
    let text = VERSION.replace_all(text, " ");
    let text = text.replace("PengVIn", "pengvin").replace('+', " plus ").replace("'s", "s").replace("’s", "s");
    let text = CAMEL.replace_all(&text, "$1 $2").to_lowercase();
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !NOISE.contains(w)).map(one).collect()
}

/// "Smokers" and "Smoker" are one word.
fn one(word: &str) -> String {
    word.strip_suffix('s').filter(|w| w.chars().count() > 3).unwrap_or(word).into()
}

/// Letters to add, drop or swap to turn one into the other: sites copy titles with typos.
fn typos(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let next = (corner + usize::from(x != *y)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

fn read(name: &str) -> Name {
    static BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[[^\]]*\]|\([^)]*\)").unwrap());
    let open = BRACKETS.replace_all(name, " ");
    let head = open.trim().split(['–', '—', '|', ':']).next().unwrap_or_default().split(" - ").next().unwrap_or_default();
    let all = words(&open);
    let first = words(head);
    Name { title: first.concat(), head: first.into_iter().collect(), whole: words(name).concat(), joined: all.concat(), all: all.into_iter().collect(), bundle: head.contains(" + ") }
}

fn alike(a: &Name, b: &Name) -> bool {
    let within = |a: &Name, b: &Name| {
        // One short word is not enough to go by, nor is one word that may turn up in a long title.
        let long = a.head.iter().map(|w| w.chars().count()).sum::<usize>() >= 6;
        !a.head.is_empty() && long && (a.head.is_subset(&b.head) || a.head.len() > 1 && a.head.is_subset(&b.all))
    };
    let (s, l) = if a.joined.len() < b.joined.len() { (a, b) } else { (b, a) };
    let misspelt = a.title.len().min(b.title.len()) >= 12 && a.title.len().abs_diff(b.title.len()) <= 2 && typos(&a.title, &b.title) <= 2;
    a.bundle == b.bundle && (misspelt || !a.head.is_empty() && a.head == b.head || within(a, b) || within(b, a) || s.joined.len() >= 8 && l.joined.contains(&s.joined))
}

fn plain(author: &str) -> String {
    author.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

/// Sites do not spell an author alike: "WorldSmithVI" and "worldsmithh", "WindStudios" and "Auteur WindStudios".
fn same_author(a: &str, b: &str) -> bool {
    let (s, l) = if a.len() < b.len() { (a, b) } else { (b, a) };
    !s.is_empty() && (s == l || s.len() >= 4 && l.contains(s) || s.chars().zip(l.chars()).take_while(|(a, b)| a == b).count() >= 8)
}

/// Who owns the mod's GitHub repository, when the listing names a repository.
pub(super) fn owner(m: &ModInfo) -> Option<String> {
    let mut path = m.repo_url.strip_prefix("https://github.com/")?.trim_end_matches('/').split('/');
    let owner = path.next()?;
    path.next().map(|_| owner.to_lowercase())
}

/// Leaves one entry per mod: the installed one (`mine`), then the one Palm can download by itself,
/// otherwise the earlier.
pub fn drop(mods: &mut Vec<ModInfo>, mine: &HashSet<String>) {
    let read: Vec<(Name, String)> = mods.iter().map(|m| (read(&m.name), plain(&m.author))).collect();
    let direct = |m: &ModInfo| !m.repo.is_empty() || m.source == super::aviary::ID;
    // GTA6-Mods.fr names "Github" as the author of what it took over from there.
    let imported = |i: usize, j: usize| read[i].1 == "github" && !mods[j].repo.is_empty();
    let mut gone: Vec<Option<usize>> = vec![None; mods.len()];
    for i in 0..mods.len() {
        for j in 0..i {
            if gone[i].is_some() {
                break;
            }
            let (a, b) = (&mods[i], &mods[j]);
            // Two repositories are two mods, whatever they are called.
            if gone[j].is_some() || mine.contains(&a.uid) && mine.contains(&b.uid) || direct(a) && direct(b) || !(same_author(&read[i].1, &read[j].1) || imported(i, j) || imported(j, i)) {
                continue;
            }
            let same = if a.source == b.source { !read[i].0.whole.is_empty() && read[i].0.whole == read[j].0.whole } else { alike(&read[i].0, &read[j].0) };
            if same {
                let worth = |m: &ModInfo| (mine.contains(&m.uid), direct(m));
                let (keep, out) = if worth(a) > worth(b) { (i, j) } else { (j, i) };
                gone[out] = Some(keep);
            }
        }
    }
    for i in 0..mods.len() {
        if let Some(keep) = gone[i] {
            let (image, pages, downloads) = (mods[i].image.clone(), mods[i].pages(), mods[i].downloads);
            let reviewed = mods[i].reviewed.take();
            let m = &mut mods[keep];
            m.spare = m.spare.take().or(image);
            m.also.extend(pages);
            m.reviewed = m.reviewed.take().or(reviewed);
            // Not added up: one site may have taken over the other's count.
            m.downloads = m.downloads.max(downloads);
        }
    }
    let mut out = gone.iter();
    mods.retain(|_| out.next().unwrap().is_none());
}

#[cfg(test)]
mod tests {
    use super::*;

    // Real listings.
    #[test]
    fn one_entry_stays_for_a_mod_on_two_sites() {
        let m = |source: &str, name: &str, author: &str, repo: &str| ModInfo { uid: format!("{source}:{name}"), source: source.into(), name: name.into(), author: author.into(), repo: repo.into(), ..Default::default() };
        let left = |list: Vec<ModInfo>| {
            let mut list = list;
            drop(&mut list, &HashSet::new());
            list.into_iter().map(|m| m.name).collect::<Vec<_>>()
        };
        for (a, b) in [
            (m("gta6modsfr", "VI AUTO DRIVE", "Brunex-Coder", ""), m("libertycity", "Auto Drive — Autopilot With Normal Camera and Traffic Light Fix", "Brunex-Coder", "")),
            (m("portwatch", "FlyingCarsGTAVI", "iMex6K", "iMex6K/f"), m("gta6mods", "Flying Cars for GTA VI", "iMex6K", "")),
            (m("portwatch", "ViceMon", "PEVsufferer", "PEVsufferer/ViceMon"), m("gta6modsfr", "ViceMon performance overlay", "Github", "")),
            (m("gta6mods", "Achievement Pop-up for PengVIn", "StrawberryEggRoll", ""), m("gta6modsfr", "PengVIn Achievement-popup", "StrawberryEggRoll", "")),
            (m("portwatch", "vicki-mod", "Sweet-Victory", "Sweet-Victory/vicki-mod"), m("vicemods", "The Vicki Mod", "Sweet-Victory", "")),
            (m("portwatch", "WorldSmith Trainer VI", "WorldSmithVI", "W/w"), m("libertycity", "WorldSmith — mod menu and trainer (F8)", "worldsmithh", "")),
            (m("libertycity", "Enhanced Exhaust SFX", "PXRPLEXUS", ""), m("libertycity", "Enhanced Exhaust SFX (W.I.P)", "PXRPLEXUS", "")),
            (m("gta6modsfr", "CIgarrete in Mouth", "DaviStevie0203", ""), m("libertycity", "Cigarette in Mouth — Hands Free Smoking", "DaviStevie0203", "")),
            (m("gta6modsfr", "Fath’s Speedometer", "AndrewFathMods", ""), m("libertycity", "Fath Speedometer — Digital Sunset Dashboard", "AndrewFathMods", "")),
            (m("gta6modsfr", "[FIXED!!!] NPCTalk for GTA VI", "WindStudios", ""), m("libertycity", "NPCTalk — Talk to NPCs Using Your Microphone", "Auteur WindStudios", "")),
            (m("portwatch", "GTA-6-Webshooters-PengVIn", "rairay91", "rairay91/g"), m("vicemods", "Spider-Man Web Shooters — PengVIn native package", "rairay91", "")),
        ] {
            assert_eq!(left(vec![a.clone(), b]), [a.name]);
        }
        let mut list = vec![ModInfo { downloads: 9, ..m("portwatch", "ViceMon", "PEVsufferer", "PEVsufferer/ViceMon") }, ModInfo { downloads: 500, ..m("vicemods", "ViceMon", "PEVsufferer", "") }];
        drop(&mut list, &HashSet::new());
        assert_eq!(list.iter().map(|m| (m.source.as_str(), m.downloads)).collect::<Vec<_>>(), [("portwatch", 500)], "the larger count stays");
        // The one Palm can download wins, though it comes later.
        assert_eq!(left(vec![m("gta6mods", "The Contractor", "ZazaTsar", ""), m("aviary", "The Contractor by ZazaTsar", "ZazaTsar", "")]), ["The Contractor by ZazaTsar"]);
        // What is installed wins over both.
        let mut list = vec![m("aviary", "JF PC Native Controls", "jfmmm", ""), m("gta6modsfr", "JF PC Native Controls & Phone Touchscreen Emulation", "jfmmm", "")];
        let mine = HashSet::from([list[1].uid.clone()]);
        drop(&mut list, &mine);
        assert_eq!(list.iter().map(|m| &m.source).collect::<Vec<_>>(), ["gta6modsfr"]);
        for (a, b) in [
            (m("gta6modsfr", "Ragdoll", "GhuttaGlo", ""), m("libertycity", "Simple Ragdoll — Mid-Air Ragdoll", "markozph", "")),
            (m("portwatch", "Kerosene", "ACDevkit", "ACDevkit/Kerosene"), m("github", "Kerosene Installer", "ACDevkit", "ACDevkit/Kerosene-Installer")),
            (m("gta6modsfr", "Viscord – Discord Rich Presence (English)", "zMngo", ""), m("gta6modsfr", "Viscord – Discord Rich Presence (Spanish)", "zMngo", "")),
            (m("gta6modsfr", "Fath’s Muzzle Blast", "AndrewFathMods", ""), m("libertycity", "Fath Speedometer — Digital Sunset Dashboard", "AndrewFathMods", "")),
            (m("gta6modsfr", "GoreVI + Brutal Fistfights", "Ridz", ""), m("libertycity", "GoreVI — enhanced dismemberment", "Ridz", "")),
            (m("portwatch", "Evail's DriveHUD", "evaildev", "e/d"), m("gta6mods", "Evail Speedometer", "evaildev", "")),
        ] {
            assert_eq!(left(vec![a, b]).len(), 2);
        }
    }
}
