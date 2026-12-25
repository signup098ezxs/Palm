//! What Palm has established about each listing: that it is for GTA VI, that it has a file
//! Palm can install, and which real picture its author published. Discover shows a mod
//! only once the first two hold. `seed.json` carries the answers known at release time,
//! so a first start does not have to ask every repository.

use std::{collections::HashMap, path::Path, sync::LazyLock};

use futures_util::StreamExt;
use regex::Regex;
use serde::{Deserialize, Serialize};

use super::{ModInfo, forge, said::{self, Said}};
use crate::{
    fsx,
    net::{Net, unix},
};

const KEEP: u64 = 7 * 86_400;
/// The most to look up in one go. `Net::spare` ends it sooner, to leave questions for the user's own clicks.
const LOOKUPS: usize = 25;
/// Raised when a page is read for more than before, so what is known is looked at once more.
const LOOK: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fact {
    pub at: u64,
    pub version: Option<String>,
    /// The README names GTA VI.
    pub vi: bool,
    pub image: Option<String>,
    /// Whether a release holds a file Palm can install. `None`: not looked up yet.
    pub files: Option<bool>,
    /// A release that turned out, once opened, to hold nothing Palm can install.
    pub bad: Option<String>,
    /// A release that turned out to hold a program.
    pub program: Option<String>,
    /// No file Palm can install, but a program. `None`: not looked up yet.
    pub setup: Option<bool>,
    /// What the README and the file names say about each runner.
    pub said: Vec<Said>,
    /// The `LOOK` its page was read with.
    pub look: u32,
}

impl Fact {
    fn usable(&self, all: &[forge::Release]) -> bool {
        forge::best(all).is_some_and(|(r, _)| self.bad.as_ref() != Some(&r.tag))
    }
    fn settled(&self) -> bool {
        self.files == Some(true) || self.files.is_some() && self.setup.is_some()
    }
}

pub type Facts = HashMap<String, Fact>;

pub const IMAGE_HOSTS: &[&str] = &[
    "raw.githubusercontent.com", "github.com", "user-images.githubusercontent.com",
    "camo.githubusercontent.com", "codeberg.org", "codefloe.com", "gitlab.com", "media.gta6-mods.io",
    "img.gta6-mods.fr", "files.libertycity.net", "vicemods.net", "git.gtahub.st", "repository-images.githubusercontent.com",
];

static GTA_VI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:\b|_)(?:gta|grand theft auto)[\s_-]*(?:vi|6)(?:\b|[_-])").unwrap());
static IMAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)!\[[^\]]*\]\(\s*<?([^)\s>]+)|<img[^>]*?\ssrc\s*=\s*["']([^"']+)"#).unwrap());

/// "GTA VI" or "GTA 6", but not "GTA Vice City" or "GTA V".
pub fn names_gta_vi(text: &str) -> bool {
    GTA_VI.is_match(text)
}

pub fn load(path: &Path) -> Facts {
    let shipped: Facts = serde_json::from_str(include_str!("seed.json")).expect("seed.json is checked by a test");
    let mut all = shipped.clone();
    for (uid, mut f) in fsx::read_json::<Facts>(path).unwrap_or_default() {
        // An older Palm looked in fewer places. What ships now knows more about the same release.
        if let Some(s) = shipped.get(&uid).filter(|s| s.look > f.look) {
            if s.version == f.version {
                continue;
            }
            f.image = f.image.or_else(|| s.image.clone());
        }
        if all.get(&uid).is_none_or(|s| s.at <= f.at) {
            all.insert(uid, f);
        }
    }
    // The shipped answers say "no file" for every mod that is not on GitHub, also for ones whose
    // releases do hold a file. Such an answer, shipped or saved from the shipped one, is dropped,
    // so Palm asks the forge itself. An answer Palm found later has a time of its own and stays.
    for (uid, f) in all.iter_mut() {
        if !uid.starts_with("github:") && f.files == Some(false) && shipped.get(uid).is_some_and(|s| s.at == f.at) {
            f.files = None;
        }
    }
    all
}

/// Is this listing proven to be a GTA VI mod that can be installed?
pub fn verified(m: &ModInfo, f: Option<&Fact>) -> bool {
    if m.source == "link" {
        return true; // the user's own choice
    }
    if m.source == super::gta6mods::ID {
        return true; // the source itself checks the page's GTA 6 label
    }
    if [super::gta6modsfr::ID, super::boards::LIBERTY, super::boards::VICE, super::aviary::ID, super::gtahub::ID].contains(&m.source.as_str()) {
        return true; // the site, or its section Palm reads, takes GTA 6 mods only, each with a file
    }
    let vi = names_gta_vi(&format!("{} {} {}", m.name, m.summary, m.repo))
        // Testers only report on builds of GTA VI, so a success there proves the game.
        || m.works.iter().any(|w| w.yes > 0)
        || f.is_some_and(|f| f.vi);
    // PortWatch says when a project has never released anything.
    let files = f.and_then(|f| f.files).unwrap_or(m.source != "portwatch" || m.version.is_some());
    // A tool is got from its page, so it needs no file Palm can install.
    vi && (files || super::tool(m).is_some())
}

/// Is it left out only because its author shares a program instead of a mod file?
pub fn only_a_program(m: &ModInfo, f: Option<&Fact>) -> bool {
    f.is_some_and(|f| f.setup == Some(true) && f.files == Some(false) && verified(m, Some(&Fact { files: Some(true), ..f.clone() })))
}

fn fresh(m: &ModInfo, f: Option<&Fact>) -> bool {
    f.is_some_and(|f| f.look == LOOK && f.settled() && f.version == m.version && unix().saturating_sub(f.at) < KEEP)
}

/// Look up what is missing or out of date. Returns only what it learned.
pub async fn learn(net: &Net, mods: &[ModInfo], known: &Facts) -> Facts {
    let mut due: Vec<&ModInfo> = mods.iter().filter(|m| !m.repo.is_empty() && !fresh(m, known.get(&m.uid))).collect();
    due.sort_by_key(|m| std::cmp::Reverse((known.get(&m.uid).is_none(), m.stars)));
    let due: Vec<_> = due.into_iter().enumerate().map(|(n, m)| (n, m.clone(), known.get(&m.uid).cloned().unwrap_or_default())).collect();
    let jobs = futures_util::stream::iter(due).map(|(n, m, old)| async move {
        let m = &m;
        // Pictures and text stay put when only the file question was open.
        let same_release = old.version == m.version;
        let recent = same_release && unix().saturating_sub(old.at) < KEEP;
        let page_known = recent && old.look == LOOK;
        // Only the page is read again: the answer about files keeps its age.
        let files_known = recent && old.settled();
        let mut f = Fact { at: if files_known { old.at } else { unix() }, version: m.version.clone(), look: LOOK, ..old };
        if !page_known {
            let readme = forge::readme(net, m).await.ok()?;
            f.vi = names_gta_vi(&readme);
            let before = f.image.take();
            f.image = picture(net, m, &readme).await;
            f.said = said::read(&readme);
            if f.image.is_none() && m.forge == "github" {
                match net.spare() {
                    true => f.image = best(net, shelf(net, m).await).await,
                    // Asked for again next time. Until then the picture known so far stays.
                    false => (f.image, f.look) = (before, 0),
                }
            }
        }
        if files_known {
            return Some((m.uid.clone(), f));
        }
        let ask = n < LOOKUPS && (m.forge != "github" || net.spare());
        f.files = match ask {
            true => {
                let all = forge::releases(net, m, false).await.ok();
                if let Some(r) = all.as_ref().and_then(|a| a.first()) {
                    let own = said::files(r.assets.iter().filter(|a| a.unusable.is_none()).map(|a| a.name.as_str()));
                    f.said = said::join(std::mem::take(&mut f.said), said::join(said::read(&r.notes), own));
                    if f.image.is_none() {
                        f.image = best(net, pictures(&r.notes, m)).await;
                    }
                }
                f.setup = all.as_ref().map(|r| !f.usable(r) && r.iter().flat_map(|r| &r.assets).any(|a| crate::policy::is_program(&a.name)));
                all.map(|r| f.usable(&r))
            }
            false => f.files.filter(|_| same_release),
        };
        Some((m.uid.clone(), f))
    });
    let found: Vec<Option<(String, Fact)>> = jobs.buffer_unordered(8).collect().await;
    found.into_iter().flatten().collect()
}

/// The author's picture for this mod: from the listing or the README, else the one set as the
/// repository's social preview.
async fn picture(net: &Net, m: &ModInfo, readme: &str) -> Option<String> {
    match best(net, m.image.iter().cloned().chain(pictures(readme, m))).await {
        Some(u) => Some(u),
        None => social(net, m).await,
    }
}

/// The picture GitHub shows when the repository is shared, if the author chose one. The card
/// GitHub draws by itself comes from another host and is no picture of the mod.
async fn social(net: &Net, m: &ModInfo) -> Option<String> {
    if m.forge != "github" {
        return None;
    }
    let page = net.get(&format!("https://github.com/{}", m.repo), KEEP, 4 << 20, false).await.ok()?;
    social_of(&String::from_utf8_lossy(&page.bytes))
}

fn social_of(html: &str) -> Option<String> {
    static OG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"property="og:image" content="(https://repository-images\.githubusercontent\.com/[^"]+)""#).unwrap());
    Some(OG.captures(html)?[1].replace("&amp;", "&"))
}

/// Pictures the author keeps in the repository without showing them in the README. Mod sites ask
/// authors for a banner and a gallery, and those pictures usually lie there.
pub(super) async fn shelf(net: &Net, m: &ModInfo) -> Vec<String> {
    shelved(net, m).await.unwrap_or_default()
}

async fn shelved(net: &Net, m: &ModInfo) -> Option<Vec<String>> {
    let url = format!("https://api.github.com/repos/{}/git/trees/HEAD?recursive=1", m.repo);
    let (tree, _) = net.json::<serde_json::Value>(&url, KEEP, false).await.ok()?;
    let files: Vec<(&str, u64)> = tree["tree"].as_array()?.iter().filter_map(|f| Some((f["path"].as_str()?, f["size"].as_u64()?))).collect();
    let mut base = reqwest::Url::parse(&format!("{}/", forge::raw_base(m)?)).ok()?;
    base.path_segments_mut().ok()?.pop_if_empty();
    let urls = covers(&files).into_iter().map(|p| {
        let mut u = base.clone();
        if let Ok(mut s) = u.path_segments_mut() {
            s.extend(p.split('/'));
        }
        u.into()
    });
    Some(urls.collect())
}

/// The files that look like a cover or a screenshot, by name and place, the likeliest first.
fn covers<'a>(files: &[(&'a str, u64)]) -> Vec<&'a str> {
    static PICTURE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(?:png|jpe?g|webp|gif)$").unwrap());
    static COVER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)banner|cover|header|hero|preview|social|thumb").unwrap());
    static SHOTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|/)(?:docs?|images?|img|media|gallery|screenshots?|screens|pics?|pictures)/|screenshot|gallery").unwrap());
    // Parts of a program, not pictures of it.
    static PART: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)icon|badge|button|sprite|glyph|font|atlas|emoji|mockup|(?:^|/)(?:src|scripts|addon|examples?|tests?|node_modules|target|vendor|third_party|stations|ui)/").unwrap());
    let mut all: Vec<(u8, &str)> = files
        .iter()
        .filter(|(p, size)| *size > 15_000 && PICTURE.is_match(p) && !PART.is_match(p))
        .filter_map(|(p, _)| {
            let rank = if COVER.is_match(p.rsplit('/').next()?) { 0 } else if SHOTS.is_match(p) { 1 } else if !p.contains('/') { 2 } else { return None };
            Some((rank, *p))
        })
        .collect();
    all.sort();
    all.into_iter().map(|(_, p)| p).collect()
}

/// Width and height of a drawing, from its own first tag.
fn drawing(bytes: &[u8]) -> Option<(f32, f32)> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<svg\b[^>]*>").unwrap());
    static BOX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\bviewBox\s*=\s*["'][\d.+-]+[\s,]+[\d.+-]+[\s,]+([\d.]+)[\s,]+([\d.]+)"#).unwrap());
    static SIDES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\s(width|height)\s*=\s*["']([\d.]+)(?:px)?["']"#).unwrap());
    let head = String::from_utf8_lossy(bytes.get(..bytes.len().min(4096))?).into_owned();
    let tag = TAG.find(&head)?.as_str();
    if let Some(c) = BOX.captures(tag) {
        return Some((c[1].parse().ok()?, c[2].parse().ok()?));
    }
    let side = |n: &str| SIDES.captures_iter(tag).find(|c| &c[1] == n).and_then(|c| c[2].parse().ok());
    Some((side("width")?, side("height")?))
}

/// The first published picture that is large enough to be a preview. A wide banner or a drawing
/// will do when there is no such picture.
async fn best(net: &Net, urls: impl IntoIterator<Item = String>) -> Option<String> {
    let (mut fallback, mut banner) = (None, None);
    for url in urls.into_iter().take(8) {
        let Ok(b) = net.get(&url, KEEP, 12 << 20, false).await else { continue };
        if let Some((w, h)) = drawing(&b.bytes) {
            // Small ones are icons and buttons.
            if banner.is_none() && w >= 300.0 && h >= 80.0 && w / h <= 8.0 {
                banner = Some(url);
            }
            continue;
        }
        let Ok(d) = imagesize::blob_size(&b.bytes) else { continue };
        let shape = d.width as f32 / d.height.max(1) as f32;
        if d.width >= 480 && (1.2..=2.6).contains(&shape) {
            return Some(url);
        }
        if fallback.is_none() && d.width >= 200 && d.height >= 120 && shape < 4.0 {
            fallback = Some(url);
        } else if banner.is_none() && d.width >= 480 && d.height >= 100 && shape <= 8.0 {
            banner = Some(url);
        }
    }
    fallback.or(banner)
}

/// Pictures in a README, as full addresses. Leaves out badges.
pub(super) fn pictures(readme: &str, m: &ModInfo) -> Vec<String> {
    let Some(base) = forge::raw_base(m).and_then(|b| reqwest::Url::parse(&format!("{b}/")).ok()) else { return vec![] };
    let mut out: Vec<String> = vec![];
    for c in IMAGE.captures_iter(readme) {
        let Some(src) = c.get(1).or(c.get(2)) else { continue };
        let Ok(mut u) = base.join(&src.as_str().replace("&amp;", "&")) else { continue };
        if u.host_str() == Some("github.com") && u.path().contains("/blob/") {
            u = match reqwest::Url::parse(&u.as_str().replacen("/blob/", "/raw/", 1)) {
                Ok(u) => u,
                Err(_) => continue,
            };
        }
        let low = u.path().to_lowercase();
        let shown = u.scheme() == "https"
            && u.host_str().is_some_and(|h| IMAGE_HOSTS.contains(&h))
            && !["badge", "/actions/workflows/"].iter().any(|w| low.contains(w));
        if shown && !out.contains(&u.to_string()) {
            out.push(u.into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::Works;

    #[test]
    fn only_gta_vi_counts() {
        for t in ["A mod for GTA VI.", "gta6-mods", "GTA 6 trainer", "Grand Theft Auto VI", "my_gta-vi_mod", "qub3d2/gta6-radio-wheel"] {
            assert!(names_gta_vi(t), "{t}");
        }
        for t in ["GTA Vice City", "GTA V trainer", "GTA IV", "Vice City for GTA 5", "GTA 64"] {
            assert!(!names_gta_vi(t), "{t}");
        }
    }

    #[test]
    fn a_listing_needs_proof_and_a_file() {
        let m = ModInfo { source: "portwatch".into(), name: "Trainer".into(), version: Some("v1".into()), ..Default::default() };
        assert!(!verified(&m, None));
        assert!(verified(&m, Some(&Fact { vi: true, ..Default::default() })));
        assert!(!verified(&m, Some(&Fact { vi: true, files: Some(false), ..Default::default() })));
        // What ships with Palm never rules out a mod on another forge: Palm looks there itself.
        let t = tempfile::tempdir().unwrap();
        let shipped = load(&t.path().join("none.json"));
        assert!(shipped.iter().all(|(uid, f)| uid.starts_with("github:") || f.files != Some(false)));
        assert!(shipped.iter().any(|(uid, f)| uid.starts_with("github:") && f.files == Some(false)), "GitHub answers stay");
        // The same answer saved to the PC from the shipped one is dropped too; one Palm found later stays.
        let seed: Facts = serde_json::from_str(include_str!("seed.json")).unwrap();
        let (uid, old) = seed.iter().find(|(uid, f)| !uid.starts_with("github:") && f.files == Some(false)).unwrap();
        let file = t.path().join("facts.json");
        fsx::write_json(&file, &Facts::from([(uid.clone(), old.clone())])).unwrap();
        assert_eq!(load(&file)[uid].files, None);
        fsx::write_json(&file, &Facts::from([(uid.clone(), Fact { at: old.at + 60, ..old.clone() })])).unwrap();
        assert_eq!(load(&file)[uid].files, Some(false));
        let tested = ModInfo { works: vec![Works { yes: 1, n: 1, ..Default::default() }], ..m.clone() };
        assert!(verified(&tested, None));
        assert!(!verified(&ModInfo { version: None, ..tested }, None));
        assert!(verified(&ModInfo { source: "link".into(), ..Default::default() }, None));
    }

    #[test]
    fn a_mod_that_is_only_a_program_is_told_apart() {
        let m = ModInfo { source: "github".into(), name: "GTA VI Radio".into(), ..Default::default() };
        let f = |files, setup| Fact { files: Some(files), setup, ..Default::default() };
        assert!(only_a_program(&m, Some(&f(false, Some(true)))) && !verified(&m, Some(&f(false, Some(true)))));
        assert!(!only_a_program(&m, Some(&f(false, Some(false)))) && !only_a_program(&m, Some(&f(true, Some(false)))));
        assert!(!only_a_program(&ModInfo { name: "Radio".into(), ..m }, Some(&f(false, Some(true)))), "still needs proof of GTA VI");
    }

    #[test]
    fn finds_real_pictures_and_skips_badges() {
        let m = ModInfo { forge: "github".into(), repo: "o/r".into(), ..Default::default() };
        let readme = "![b](https://img.shields.io/x.png) ![ci](https://github.com/o/r/actions/workflows/a/badge.svg)\n\
            <img width=\"9\" src=\"docs/shot.png\"> ![logo](logo.svg) ![two](https://github.com/o/r/blob/main/two.jpg \"t\") ![x](http://a/b.png)";
        let raw = "https://raw.githubusercontent.com/o/r/HEAD";
        assert_eq!(pictures(readme, &m), [format!("{raw}/docs/shot.png"), format!("{raw}/logo.svg"), "https://github.com/o/r/raw/main/two.jpg".into()]);
    }

    #[test]
    fn finds_the_cover_among_a_repositorys_files() {
        let files = [
            ("README.md", 90_000), ("assets/icon.png", 90_000), ("scripts/hud/banner.png", 90_000), ("docs/images/shot 1.png", 90_000),
            ("assets/banner.png", 90_000), ("assets/dial.png", 90_000), ("main.jpeg", 90_000), ("media/tiny.png", 900),
        ];
        assert_eq!(covers(&files), ["assets/banner.png", "docs/images/shot 1.png", "main.jpeg"]);
    }

    #[test]
    fn knows_a_chosen_preview_and_a_drawings_size() {
        let page = |u: &str| format!(r#"<meta property="og:image" content="{u}" />"#);
        assert_eq!(social_of(&page("https://repository-images.githubusercontent.com/1/a?x=1&amp;y=2")).as_deref(), Some("https://repository-images.githubusercontent.com/1/a?x=1&y=2"));
        assert_eq!(social_of(&page("https://opengraph.githubassets.com/abc/o/r")), None);
        assert_eq!(drawing(br#"<?xml version="1.0"?><svg xmlns="x" viewBox="0 0 1200 300" width="100%">"#), Some((1200.0, 300.0)));
        assert_eq!(drawing(br#"<svg width="88px" height='20'>"#), Some((88.0, 20.0)));
        assert_eq!(drawing(b"\x89PNG"), None);
    }

    /// Brings `seed.json` up to date before a release. PALM_FACTS is a facts.json whose answers about
    /// files are still good, so GitHub is asked little. `cargo test refresh_seed -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "reads every listed repository's README"]
    async fn refresh_seed() {
        let var = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("set {n}"));
        let net = Net::new(var("PALM_CACHE").into(), None).unwrap();
        let mut mods = vec![];
        for s in crate::sources::all().iter().filter(|s| ["portwatch", "github"].contains(&s.info().id)) {
            mods.extend(s.list(&net, false).await.unwrap().mods);
        }
        let mut all = load(Path::new(&var("PALM_FACTS")));
        all.extend(learn(&net, &mods, &all).await);
        all.retain(|uid, _| mods.iter().any(|m| m.uid == *uid) || !uid.starts_with("github:"));
        let sorted: std::collections::BTreeMap<_, _> = all.iter().collect();
        fsx::write_json(Path::new(&var("PALM_SEED")), &sorted).unwrap();
        println!("{} answers", sorted.len());
    }

    #[test]
    fn the_shipped_seed_is_readable() {
        assert!(load(Path::new("missing")).values().all(|f| f.at > 0));
    }

    #[test]
    fn a_shipped_answer_read_more_closely_wins() {
        let seed: Facts = serde_json::from_str(include_str!("seed.json")).unwrap();
        let (uid, s) = seed.iter().find(|(u, f)| u.starts_with("github:") && f.look == LOOK && f.image.is_some()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("facts.json");
        let load_with = |f: Fact| {
            fsx::write_json(&path, &Facts::from([(uid.clone(), f)])).unwrap();
            load(&path).remove(uid).unwrap()
        };
        // Saved later by an older Palm that found no picture.
        let plain = Fact { at: s.at + 9, image: None, look: 0, ..s.clone() };
        assert_eq!(load_with(plain.clone()).image, s.image);
        // The release it knows is newer: only the picture is taken over.
        let newer = load_with(Fact { version: Some("v999".into()), ..plain.clone() });
        assert_eq!((newer.version.as_deref(), &newer.image), (Some("v999"), &s.image));
        // Read as closely and later: Palm's own answer stays.
        assert_eq!(load_with(Fact { look: LOOK, ..plain }).image, None);
    }
}
