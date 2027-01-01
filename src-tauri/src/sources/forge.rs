//! Releases and READMEs from a mod's own repository, through each host's documented API.

use std::sync::LazyLock;

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

use super::{ModInfo, github, gta6modsfr::keys, gtahub};
use crate::{net::Net, runner::names_own};

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub tag: String,
    pub notes: String,
    pub at: Option<String>,
    pub prerelease: bool,
    pub assets: Vec<Asset>,
    /// How often its files were downloaded, where the host counts that.
    #[serde(skip)]
    pub(crate) downloads: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: Option<String>,
    /// Why Palm cannot install it, if so.
    pub unusable: Option<String>,
    pub recommended: bool,
    #[serde(skip)]
    pub(crate) score: i32,
}

static OTHER_GAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"gta[-_ ]?(?:v|5|iv|4)(?:[^a-z0-9]|$)|rdr2").unwrap());

/// Said about a file that belongs over an older version. In place of that version it would remove the rest of the mod.
pub const UPDATE_ONLY: &str = "Only an update for an older version, not the whole mod";

pub fn update_only(name: &str) -> bool {
    static ONLY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[-_. ])(?:(?:update|upgrade|patch|hotfix)[-_. ]*(?:only|(?:part|pt)[-_. ]*\d)|only[-_. ]*(?:update|upgrade|patch|hotfix))(?:[^a-z]|$)").unwrap());
    ONLY.is_match(name)
}

/// `Mod-1.2-hotfix.zip` may be the whole mod or a few files of it, so the plain file goes first when there is one.
static PARTIAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[-_. ](?:update|upgrade|patch|hotfix)\d*(?:[-_. ]|$)").unwrap());

/// Judge a release file by name: can Palm open it, and is it meant for Vodka on Windows?
const INSTALLER: &str = "Installer program. Palm never runs these.";

/// With the blocking off, programs can be downloaded too. One is only the first choice when no release has a mod file.
pub fn allow_programs(all: &mut [Release]) {
    let none = best(all).is_none();
    for r in all {
        let mut first = none;
        for a in r.assets.iter_mut().filter(|a| a.unusable.as_deref() == Some(INSTALLER) && crate::policy::is_program(&a.name)) {
            (a.unusable, a.recommended) = (None, first);
            first = false;
        }
    }
}

/// With the mod installed, a file that only updates an older version can be added to it.
pub fn allow_updates(all: &mut [Release]) {
    for a in all.iter_mut().flat_map(|r| &mut r.assets).filter(|a| a.unusable.as_deref() == Some(UPDATE_ONLY)) {
        a.unusable = None;
    }
}

fn judge(name: &str) -> (Option<String>, i32) {
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    let ext = n.rsplit('.').next().unwrap_or_default();
    if has(&["sha256", "checksum"]) || matches!(ext, "sig" | "asc" | "txt" | "md" | "json" | "png" | "jpg" | "pdb") {
        return (Some("Not a mod file".into()), -100);
    }
    if matches!(ext, "exe" | "msi" | "cmd" | "bat" | "ps1") {
        return (Some(INSTALLER.into()), -50);
    }
    if has(&["linux", "macos", "darwin", "android", "ps5", "steamdeck"]) || matches!(ext, "elf" | "so" | "pkg" | "dmg" | "deb" | "appimage" | "gz" | "xz" | "tar") {
        return (Some("Not for Windows".into()), -60);
    }
    if OTHER_GAME.is_match(&n) {
        return (Some("For a different game".into()), -75);
    }
    if has(&["-sdk", "_sdk", "source", "-src", "symbols", "developer", "build-assets", "build_assets"]) {
        return (Some("For mod makers".into()), -70);
    }
    if n.starts_with("vise-manager") {
        return (Some("A separate program, not the mod".into()), -70);
    }
    if !matches!(ext, "zip" | "7z" | "rar" | "asi" | "dll" | "luau" | "rpf") {
        return (Some("File type Palm cannot open".into()), -80);
    }
    if update_only(&n) {
        return (Some(UPDATE_ONLY.into()), -65);
    }
    let mut score = 10;
    if PARTIAL.is_match(&n) {
        score -= 40;
    }
    if has(&["vodka"]) {
        score += 20;
    } else if has(&["larp"]) {
        score += 8;
    } else if has(&["victory", "darner", "foxhound", "revictory", "vesper", "kelvaroq"]) {
        score -= 8;
    }
    if has(&["x64", "win64", "windows"]) {
        score += 3;
    }
    if has(&["importer"]) {
        score -= 8; // a program for making content, beside the mod itself
    }
    if matches!(ext, "zip" | "7z" | "rar") {
        score += 2; // archives carry the files a bare library may need
    }
    (None, score)
}

fn finish(mut assets: Vec<Asset>) -> Vec<Asset> {
    for a in &mut assets {
        (a.unusable, a.score) = judge(&a.name);
        if !a.url.starts_with("https://") {
            a.unusable = Some("Not a secure download".into());
        }
    }
    assets.sort_by_key(|a| -a.score);
    if let Some(a) = assets.first_mut().filter(|a| a.unusable.is_none()) {
        a.recommended = true;
    }
    assets
}

/// A release another list names with its one file.
pub(super) fn listed(tag: &str, at: &str, notes: &str, name: &str, url: &str, size: u64, sha256: Option<String>) -> Release {
    let asset = Asset { name: name.into(), url: url.into(), size, sha256, unusable: None, recommended: false, score: 0 };
    Release { tag: tag.into(), notes: notes.into(), at: Some(at.into()), prerelease: false, assets: finish(vec![asset]), downloads: 0 }
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn repo_path(repo: &str) -> Result<()> {
    let ok = repo.split('/').count() >= 2
        && repo.split('/').all(|p| !p.is_empty() && p != ".." && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)));
    ensure!(ok, "Unusual repository name: {repo}");
    Ok(())
}

pub async fn releases(net: &Net, m: &ModInfo, fresh: bool) -> Result<Vec<Release>> {
    releases_or_old(net, m, fresh).await.map(|(list, _)| list)
}

/// The releases, and why they are only an earlier answer when the source could not be asked now.
pub async fn releases_or_old(net: &Net, m: &ModInfo, fresh: bool) -> Result<(Vec<Release>, Option<String>)> {
    repo_path(&m.repo)?;
    let url = match m.forge.as_str() {
        "github" => format!("https://api.github.com/repos/{}/releases?per_page=10", m.repo),
        "codeberg" => format!("https://codeberg.org/api/v1/repos/{}/releases?limit=10", m.repo),
        "codefloe" => format!("https://codefloe.com/api/v1/repos/{}/releases?limit=10", m.repo),
        gtahub::ID => format!("https://git.gtahub.st/api/v1/repos/{}/releases?limit=10", m.repo),
        "gitlab" => format!("https://gitlab.com/api/v4/projects/{}/releases?per_page=10", m.repo.replace('/', "%2F")),
        other => bail!("Palm cannot look up downloads on {other}. Open the mod's page instead."),
    };
    let (json, body) = match net.json::<Value>(&url, 1800, fresh).await {
        Ok(x) => x,
        // Nothing saved and the API's limit is used up. If the website does not help, the limit is the reason to show.
        Err(e) if m.forge == "github" && net.waiting("api.github.com").is_some() => return latest_page(net, m, fresh).await.map(|r| (vec![r], None)).map_err(|_| e),
        Err(e) => return Err(e),
    };
    let list = json.as_array().context("Unexpected release list")?;
    Ok((list.iter().filter(|r| r["draft"] != true).map(|r| read_release(r, m.forge == "gitlab")).collect(), body.stale))
}

/// The newest full release, or without one the newest test version, as GitHub's website shows it, which does not count against the API's limit.
async fn latest_page(net: &Net, m: &ModInfo, fresh: bool) -> Result<Release> {
    let base = format!("https://github.com/{}/releases", m.repo);
    let page = |url: String| async move { net.get(&url, 1800, 4 << 20, fresh).await.map(|b| String::from_utf8_lossy(&b.bytes).into_owned()) };
    let latest = page(format!("{base}/latest")).await?;
    let full = page_tag(&latest);
    let prerelease = full.is_none();
    let tag = full.or_else(|| list_tag(&latest)).context("No release")?;
    let assets = page_assets(&page(format!("{base}/expanded_assets/{tag}")).await?);
    ensure!(assets.iter().any(|a| a.recommended), "No file Palm can install");
    Ok(Release { tag, prerelease, assets, ..Default::default() })
}

/// The tag a "latest release" page is about. Without a full release GitHub shows the list instead.
fn page_tag(html: &str) -> Option<String> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"property="og:url" content="[^"]*/releases/tag/([^"%&]+)""#).unwrap());
    Some(TAG.captures(html)?[1].to_string())
}

/// The newest release on that list. With no full release, each is a test version.
fn list_tag(html: &str) -> Option<String> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"href="/[^/"]+/[^/"]+/releases/tag/([^"%&?#]+)""#).unwrap());
    Some(TAG.captures(html)?[1].to_string())
}

/// The files on a release's list of assets. It rounds their sizes, so those stay unknown.
fn page_assets(html: &str) -> Vec<Asset> {
    static FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"href="(/[^"]+/releases/download/[^"]+/([^"/%&]+))""#).unwrap());
    static SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"sha256:([0-9a-f]{64})").unwrap());
    let read = |row: &str| {
        let c = FILE.captures(row)?;
        let sha256 = SHA.captures(row).map(|c| c[1].to_string());
        Some(Asset { name: c[2].into(), url: format!("https://github.com{}", &c[1]), size: 0, sha256, unusable: None, recommended: false, score: 0 })
    };
    finish(html.split("<li").filter_map(read).collect())
}

fn read_release(r: &Value, gitlab: bool) -> Release {
    let raw = if gitlab { &r["assets"]["links"] } else { &r["assets"] };
    let downloads = raw.as_array().into_iter().flatten().filter_map(|a| a["download_count"].as_u64()).sum();
    let assets = raw
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| Asset {
            name: s(&a["name"]),
            url: if gitlab { s(&a["direct_asset_url"]) } else { s(&a["browser_download_url"]) },
            size: a["size"].as_u64().unwrap_or(0),
            sha256: a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(str::to_lowercase),
            unusable: None,
            recommended: false,
            score: 0,
        })
        .collect();
    Release {
        tag: s(&r["tag_name"]),
        notes: s(if gitlab { &r["description"] } else { &r["body"] }),
        at: r["published_at"].as_str().or(r["released_at"].as_str()).map(str::to_owned),
        prerelease: r["prerelease"] == true,
        assets: finish(assets),
        downloads,
    }
}

/// A mod's own build for LMB (or for larp, which it is built on), Suspect, Vodka Continued or Tequila comes before the one for Vodka there.
pub fn prefer(all: &mut [Release], runner: &str) {
    for r in all {
        for a in r.assets.iter_mut().filter(|a| a.unusable.is_none() && names_own(runner, &a.name)) {
            a.score += 30;
        }
        r.assets.sort_by_key(|a| -a.score);
        for (i, a) in r.assets.iter_mut().enumerate() {
            a.recommended = i == 0 && a.unusable.is_none();
        }
    }
}

/// The file a plain "Install" should fetch: from the newest full release that has one,
/// otherwise from the newest test version.
pub fn best(all: &[Release]) -> Option<(&Release, &Asset)> {
    let pick = |pre: bool| all.iter().filter(|r| r.prerelease == pre).find_map(|r| r.assets.iter().find(|a| a.recommended).map(|a| (r, a)));
    pick(false).or_else(|| pick(true))
}

/// A file's name without its version, so the same one is found again in another release. Plain
/// numbers stay: "2K" and "4K" are two versions of a mod.
fn variant(name: &str) -> String {
    static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"v?\d+(?:\.\d+)+|(?:^|[^a-z])v\d+|\(\d+\)|[-_. ](?:alpha|beta|rc|pre)[-_.]?\d*\b").unwrap());
    VERSION.replace_all(&name.to_lowercase(), "-").chars().filter(|c| c.is_alphanumeric()).collect()
}

/// What a plain "Install" of `r` can mean: one file to take, or several that fit equally well, such
/// as Lite and full, for the user to choose from. `have` is the installed version and its file: an
/// update stays on that one.
pub fn choices<'a>(all: &[Release], r: &'a Release, best: &'a Asset, have: Option<(&str, &str)>) -> Vec<&'a Asset> {
    let usable = || r.assets.iter().filter(|a| a.unusable.is_none());
    if let Some((version, file)) = have {
        let of = |r: &Release| r.assets.iter().find(|a| variant(&a.name) == variant(file)).map(|a| a.score);
        // Palm would have taken another file then, so the user picked this one.
        let picked = all.iter().find(|o| o.tag == version).is_some_and(|o| of(o).is_some_and(|n| o.assets.iter().any(|a| a.recommended && a.score > n)));
        if let Some(same) = usable().find(|a| variant(&a.name) == variant(file) && (a.score == best.score || picked)) {
            return vec![same];
        }
    }
    let archive = |a: &Asset| [".zip", ".7z", ".rar"].iter().any(|e| a.name.to_lowercase().ends_with(e));
    let mut out = vec![best];
    // Single files beside each other are more often parts of one mod than versions of it.
    for a in usable().filter(|a| a.score == best.score && archive(a) && archive(best)) {
        if !out.iter().any(|o| variant(&o.name) == variant(&a.name)) {
            out.push(a);
        }
    }
    out
}

/// Where a repository's own files can be read from.
pub fn raw_base(m: &ModInfo) -> Option<String> {
    Some(match m.forge.as_str() {
        "github" => format!("https://raw.githubusercontent.com/{}/HEAD", m.repo),
        "codeberg" => format!("https://codeberg.org/{}/raw/HEAD", m.repo),
        "codefloe" => format!("https://codefloe.com/{}/raw/HEAD", m.repo),
        gtahub::ID => format!("https://git.gtahub.st/{}/raw/HEAD", m.repo),
        "gitlab" => format!("https://gitlab.com/{}/-/raw/HEAD", m.repo),
        _ => return None,
    })
}

/// The README text, or an empty string when there is none. Raw files do not count
/// against GitHub's API limit.
pub async fn readme(net: &Net, m: &ModInfo) -> Result<String> {
    repo_path(&m.repo)?;
    let Some(base) = raw_base(m) else { return Ok(String::new()) };
    match net.get(&format!("{base}/README.md"), 6 * 3600, 2 << 20, false).await {
        Ok(b) => Ok(String::from_utf8_lossy(&b.bytes).into_owned()),
        Err(e) if e.to_string().contains("404") => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// Which of the GitHub repositories an author's description links to is the mod's own: the rest are
/// loaders it needs, runners and thanks. `author` is the author's GitHub name when the site gives
/// it. Unsure means none.
pub fn own_repo(name: &str, author: &str, text: &str) -> Option<String> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https://github\.com/([A-Za-z0-9-]+/[\w.-]+)").unwrap());
    let mut links: Vec<&str> = vec![];
    for c in LINK.captures_iter(text) {
        let r = c.get(1).unwrap().as_str().trim_end_matches('.').trim_end_matches(".git");
        if !links.iter().any(|o| o.eq_ignore_ascii_case(r)) && repo_path(r).is_ok() {
            links.push(r);
        }
    }
    let (whole, head) = keys(name);
    // The same words, or most of them: "Kerosene skin pack" is not Kerosene.
    let alike = |repo: &str| {
        let b = keys(repo).0;
        [&whole, &head].into_iter().any(|a| {
            let (s, l) = if a.len() < b.len() { (a, &b) } else { (&b, a) };
            !s.is_empty() && s == l || s.len() >= 5 && l.contains(s.as_str()) && s.len() * 10 >= l.len() * 6
        })
    };
    fn of(r: &str) -> (&str, &str) {
        r.split_once('/').unwrap_or_default()
    }
    let mine: Vec<&str> = links.iter().copied().filter(|r| of(r).0.eq_ignore_ascii_case(author)).collect();
    let near: Vec<&str> = if mine.is_empty() { &links } else { &mine }.iter().copied().filter(|r| alike(of(r).1)).collect();
    match (near.as_slice(), mine.as_slice()) {
        ([one], _) | ([], [one]) => Some((*one).to_string()),
        _ => None,
    }
}

/// A GitHub repository the user pasted a link to.
pub async fn from_link(net: &Net, link: &str) -> Result<ModInfo> {
    let hub = link.trim().strip_prefix("https://git.gtahub.st/");
    let rest = hub.or(link.trim().strip_prefix("https://github.com/")).context("Paste a link that starts with https://github.com/ or https://git.gtahub.st/")?;
    let repo = rest.split(['?', '#']).next().unwrap_or_default().split('/').take(2).collect::<Vec<_>>().join("/");
    let repo = repo.trim_end_matches(".git");
    repo_path(repo)?;
    if hub.is_some() {
        return Ok(gtahub::repo(net, repo, "link", false).await?.0);
    }
    let (r, _) = net.json::<github::Repo>(&format!("https://api.github.com/repos/{repo}"), 1800, false).await?;
    Ok(github::convert(r, "link"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best(names: &[&str]) -> Option<String> {
        let a = names
            .iter()
            .map(|n| Asset { name: (*n).into(), url: "https://x".into(), size: 0, sha256: None, unusable: None, recommended: false, score: 0 })
            .collect();
        finish(a).into_iter().find(|a| a.recommended).map(|a| a.name)
    }

    // Real release file lists.
    #[test]
    fn several_versions_of_a_mod_are_a_choice_and_an_update_stays_on_it() {
        let rel = |tag: &str, names: &[&str]| Release {
            tag: tag.into(),
            assets: finish(names.iter().map(|n| Asset { name: (*n).into(), url: "https://x".into(), size: 0, sha256: None, unusable: None, recommended: false, score: 0 }).collect()),
            ..Default::default()
        };
        let ask = |all: &[Release], have: Option<(&str, &str)>| {
            let (r, a) = super::best(all).unwrap();
            choices(all, r, a, have).iter().map(|a| a.name.clone()).collect::<Vec<_>>()
        };
        let new = |names: &[&str]| ask(&[rel("v2", names)], None);
        let (lite, full) = ("Real-Florida-Overhaul-Lite-v3.2.5.zip", "Real-Florida-Overhaul-v3.2.5.zip");
        let florida = [rel("v3.2.5", &[lite, full]), rel("v3.2.4", &["Real-Florida-Overhaul-Lite-v3.2.4.zip", "Real-Florida-Overhaul-v3.2.4.zip"])];
        assert_eq!(ask(&florida, None), [lite, full]);
        assert_eq!(ask(&florida, Some(("v3.2.4", "Real-Florida-Overhaul-Lite-v3.2.4.zip"))), [lite]);
        assert_eq!(ask(&florida, Some(("v3.2.4", "Real-Florida-Overhaul-v3.2.4 (2).zip"))), [full]);
        // Its author renamed the files: ask again.
        assert_eq!(ask(&florida, Some(("v3.2.4", "RFO.zip"))).len(), 2);
        assert_eq!(new(&["Skin-2K.zip", "Skin-4K.zip"]).len(), 2);
        assert_eq!(new(&["LeonidaVoices-v1.13.0-NVIDIA.zip", "LeonidaVoices-v1.13.0-other-cards-AMD.zip"]).len(), 2);
        // One file is plainly the one to take, or both are the same.
        assert_eq!(new(&["TrueDeath-v0.2.0-windows-x64.zip", "TrueDeath.asi"]).len(), 1);
        assert_eq!(new(&["Riptide-1.26.3-larp.zip", "Riptide-1.26.3-vodka.zip"]), ["Riptide-1.26.3-vodka.zip"]);
        assert_eq!(new(&["PROJECT-OASIS-1.1.2-Windows-x64.zip", "PROJECT-OASIS-Windows-x64.zip"]).len(), 1);
        assert_eq!(new(&["GTA6CustomRadio.asi", "vicerpf_mods.dll"]).len(), 1);
        // Picked by hand over the better match: kept. Taken because there was nothing better: not kept.
        let files: &[&str] = &["Mod-larp.zip", "Mod-vodka.zip"];
        assert_eq!(ask(&[rel("v2", files), rel("v1", files)], Some(("v1", "Mod-larp.zip"))), ["Mod-larp.zip"]);
        assert_eq!(ask(&[rel("v2", files), rel("v1", &files[..1])], Some(("v1", "Mod-larp.zip"))), ["Mod-vodka.zip"]);
        assert_eq!(variant("Mod-1.2.0-beta.2.zip"), variant("Mod-v1.3.0.zip"));
    }

    #[test]
    fn lmb_gets_its_own_build_before_vodkas() {
        let asset = |n: &str| Asset { name: n.into(), url: "https://x".into(), size: 0, sha256: None, unusable: None, recommended: false, score: 0 };
        let pick = |names: &[&str], runner: &str| {
            let mut all = [Release { assets: finish(names.iter().map(|n| asset(n)).collect()), ..Default::default() }];
            prefer(&mut all, runner);
            super::best(&all).map(|(_, a)| a.name.clone())
        };
        let top = |names: &[&str]| pick(names, crate::runner::LMB);
        assert_eq!(pick(&["Mod-vodka.zip", "Mod-vodka-continued.zip", "Mod-larp.zip"], crate::runner::CONTINUED).as_deref(), Some("Mod-vodka-continued.zip"));
        assert_eq!(pick(&["Mod-vodka.zip", "Mod-tequila.zip"], crate::runner::TEQUILA).as_deref(), Some("Mod-tequila.zip"));
        assert_eq!(pick(&["Mod-vodka.zip", "Mod-larp.zip"], crate::runner::CONTINUED).as_deref(), Some("Mod-vodka.zip"));
        assert_eq!(top(&["Mod-vodka.zip", "Mod-larp.zip"]).as_deref(), Some("Mod-larp.zip"));
        assert_eq!(top(&["Mod-vodka.zip", "Mod-LarpCity.zip"]).as_deref(), Some("Mod-vodka.zip"));
        assert_eq!(top(&["larp-setup.exe"]), None);
    }

    #[test]
    fn a_program_is_offered_only_with_the_blocking_off() {
        let rel = |names: &[&str]| Release { assets: finish(names.iter().map(|n| Asset { name: (*n).into(), url: "https://x".into(), size: 0, sha256: None, unusable: None, recommended: false, score: 0 }).collect()), ..Default::default() };
        let top = |all: &[Release]| super::best(all).map(|(_, a)| a.name.clone());
        let mut only = [rel(&["Setup.exe", "install.bat", "notes.txt"])];
        assert_eq!(top(&only), None);
        allow_programs(&mut only);
        assert_eq!(top(&only).as_deref(), Some("Setup.exe"));
        assert!(only[0].assets.iter().all(|a| a.unusable.is_none() == (a.name == "Setup.exe")));
        let mut both = [rel(&["Setup.exe"]), rel(&["Mod.zip", "Setup.exe"])];
        allow_programs(&mut both);
        assert_eq!(top(&both).as_deref(), Some("Mod.zip"));
    }

    #[test]
    fn an_update_for_an_older_version_is_never_taken_for_the_mod() {
        assert_eq!(best(&["Redline-1.0.3-update-part1.zip", "Redline-1.0.3-update-part2.zip"]), None);
        assert_eq!(best(&["Redline-1.0.2-update-only.zip"]), None);
        assert_eq!(best(&["VI-Emotes-v2.0.1-hotfix.zip", "VI-Emotes-v2.0.1.zip"]).as_deref(), Some("VI-Emotes-v2.0.1.zip"));
        assert_eq!(best(&["VI-Emotes-v1.2-update.zip", "VI-Emotes-v1.2.zip"]).as_deref(), Some("VI-Emotes-v1.2.zip"));
        // Alone it may well be the whole mod, and these are only names.
        for n in ["Villain-Wear-v0.2.3-hotfix.zip", "v0.3.5-hotfix3.zip", "VicePatch.zip", "Patchbay-0.69.1.zip", "Update-Partner.zip"] {
            assert_eq!(best(&[n]).as_deref(), Some(n));
        }
    }

    #[test]
    fn an_importer_comes_after_the_mod_itself() {
        assert_eq!(best(&["VicePeds-Importer-1.0.6.zip", "VicePeds-1.0.6.zip"]).as_deref(), Some("VicePeds-1.0.6.zip"));
    }

    // Real release file lists.
    #[test]
    fn picks_the_file_meant_for_vodka_on_windows() {
        assert_eq!(
            best(&["Kerosene-0.12.1-alpha-victory-darner.zip", "Kerosene-0.12.1-alpha-SHA256SUMS.txt", "Kerosene-0.12.1-alpha-larp.zip"]).unwrap(),
            "Kerosene-0.12.1-alpha-larp.zip"
        );
        assert_eq!(
            best(&["VISE-Developer-SDK-0.6.2-windows-x64.zip", "VISE-Linux-Runner-Bundle-0.6.2-linux-x64.tar.gz", "VISE-Runner-Bundle-0.6.2-windows-x64.zip", "SHA256SUMS.txt"]).unwrap(),
            "VISE-Runner-Bundle-0.6.2-windows-x64.zip"
        );
        assert_eq!(
            best(&["SHA256SUMS.txt", "VISE-Developer-SDK-0.9.1-windows-x64.zip", "VISE-Kelvaroq-0.9.1-windows-x64.zip", "VISE-Linux-Runner-Bundle-0.9.1-linux-x64.tar.gz", "VISE-Runner-Bundle-0.9.1-windows-x64.zip"]).unwrap(),
            "VISE-Runner-Bundle-0.9.1-windows-x64.zip"
        );
        assert_eq!(
            best(&["SHA256SUMS.txt", "VISE-Developer-SDK-1.0.0-windows-x64.zip", "VISE-Kelvaroq-1.0.0-windows-x64.zip", "VISE-Linux-Runner-Bundle-1.0.0-linux-x64.tar.gz", "VISE-Manager-1.0.0-windows-x64.zip", "VISE-Runner-Bundle-1.0.0-windows-x64.zip"]).unwrap(),
            "VISE-Runner-Bundle-1.0.0-windows-x64.zip"
        );
        assert_eq!(best(&["mktrainervi.dll", "MKTrainerV0.1.1.zip"]).unwrap(), "MKTrainerV0.1.1.zip");
        assert_eq!(best(&["PandaMart-v8-build-assets.zip", "PandaMart-v8.zip"]).unwrap(), "PandaMart-v8.zip");
        assert_eq!(best(&["LeonidaPatrolLauncher.exe"]), None);
        assert_eq!(best(&["OpenSix-ASI-Loader-GTAV-0.3.0.zip"]), None);
        assert!(best(&["gtavi-tools.zip"]).is_some());
    }

    // Real pages.
    #[test]
    fn finds_the_mods_own_repository() {
        let own = |name: &str, author: &str, links: &[&str]| own_repo(name, author, &links.iter().map(|l| format!("see https://github.com/{l}. ")).collect::<String>());
        assert_eq!(own("x3GPS", "Alexr03", &["Alexr03/x3GPS"]).as_deref(), Some("Alexr03/x3GPS"));
        assert_eq!(own("No Honor", "noburuboer", &["letilav0/VISE", "noburuboer/gta6-honor-editor", "noburuboer/gta6-no-honor"]).as_deref(), Some("noburuboer/gta6-no-honor"));
        assert_eq!(own("Fight Club", "KingofKFCJamal", &["KingofKFCJamal/Fight-Club-GTA6"]).as_deref(), Some("KingofKFCJamal/Fight-Club-GTA6"));
        // Uploaded under a site name, so only the names can tell.
        assert_eq!(own("Driving Overhaul", "", &["atef1995/gta6-driving-overhaul", "atef1995/gta6-driving-overhaul.git"]).as_deref(), Some("atef1995/gta6-driving-overhaul"));
        assert_eq!(own("Enhanced Triggers (DualSense)", "", &["0x000NULL/vicehook", "kGierek/enhanced-triggers"]).as_deref(), Some("kGierek/enhanced-triggers"));
        // What it needs or builds on is not the mod.
        assert_eq!(own("PSG Jordan Collection", "", &["0x000NULL/vicerpf", "0x000NULL/vicerpf-modloader"]), None);
        assert_eq!(own("Kerosene skin pack", "", &["ACDevkit/Kerosene"]), None);
        assert_eq!(own("Radio Wheel", "ann", &["ann/one", "ann/two"]), None);
        assert_eq!(own("Radio", "", &["a/radio", "b/radio"]), None, "two that fit are a guess");
        assert_eq!(own("Radio", "", &[]), None);
    }

    // Cut from VISE's real pages.
    #[test]
    fn reads_a_release_from_its_page() {
        let page = |path: &str| page_tag(&format!(r#"<meta property="og:url" content="{path}" />"#));
        assert_eq!(page("/letilav0/VISE/releases/tag/v0.9.10").as_deref(), Some("v0.9.10"));
        assert_eq!(page("/letilav0/VISE/releases"), None, "a list, which may hold only test versions");
        let list = r#"<a href="/U/m/releases">Releases</a><a href="/U/m/releases/tag/v1.0.0-alpha.2" class="Link">x</a><a href="/U/m/releases/tag/v1.0.0-alpha.1">y</a>"#;
        assert_eq!((list_tag(list).as_deref(), list_tag("no releases")), (Some("v1.0.0-alpha.2"), None));
        let row = |file: &str, sha: &str| format!(r#"<li data-view-component="true" class="Box-row"><a href="/letilav0/VISE/{file}" rel="nofollow"><span class="text-bold">Any title</span></a>{sha}<span>17 MB</span></li>"#);
        let sha = "41347f3544e188437c1a8f82ca8f8cfaa033301bb4f0f22086ae75ad530d2468";
        let all = page_assets(&[
            row("releases/download/v0.9.10/VISE-Developer-SDK-0.9.10-windows-x64.zip", ""),
            row("releases/download/v0.9.10/VISE-Runner-Bundle-0.9.10-windows-x64.zip", &format!("<span>sha256:{sha}</span>")),
            row("archive/refs/tags/v0.9.10.zip", ""),
        ].concat());
        let seen: Vec<_> = all.iter().map(|a| (a.name.as_str(), a.sha256.as_deref(), a.recommended)).collect();
        assert_eq!(seen, [("VISE-Runner-Bundle-0.9.10-windows-x64.zip", Some(sha), true), ("VISE-Developer-SDK-0.9.10-windows-x64.zip", None, false)]);
        assert_eq!(all[0].url, "https://github.com/letilav0/VISE/releases/download/v0.9.10/VISE-Runner-Bundle-0.9.10-windows-x64.zip");
        assert_eq!(all[0].size, 0, "17 MB is rounded");
    }

    #[tokio::test]
    #[ignore = "reads VISE's release pages on github.com"]
    async fn a_used_up_limit_does_not_stop_an_install() {
        let t = tempfile::tempdir().unwrap();
        let net = Net::new(t.path().join("cache"), None).unwrap();
        net.hold("api.github.com");
        let m = |repo: &str| ModInfo { forge: "github".into(), repo: repo.into(), ..Default::default() };
        let all = releases(&net, &m("letilav0/VISE"), false).await.unwrap();
        let (r, a) = super::best(&all).unwrap();
        println!("{} {} {:?}", r.tag, a.url, a.sha256);
        assert!(a.name.contains("Runner-Bundle") && a.sha256.is_some());
        // Only a test version so far.
        let all = releases(&net, &m("UpitoYT/extreme-weather"), false).await.unwrap();
        println!("{} {} {:?}", all[0].tag, all[0].prerelease, super::best(&all).map(|(_, a)| &a.name));
        assert!(super::best(&all).is_some());
        // No releases there: the reason stays the limit.
        let e = releases(&net, &m("torvalds/linux"), false).await.unwrap_err();
        assert!(e.to_string().starts_with("api.github.com limits"), "{e}");
    }

    #[test]
    fn adds_up_the_downloads_of_a_release() {
        let r = serde_json::json!({"tag_name": "v1", "assets": [{"name": "a.zip", "browser_download_url": "https://x/a.zip", "download_count": 40}, {"name": "a.txt", "download_count": 2}]});
        assert_eq!(read_release(&r, false).downloads, 42);
    }

    #[test]
    fn odd_repository_names_are_refused() {
        assert!(repo_path("a/../b").is_err() && repo_path("a/b?x").is_err() && repo_path("a").is_err());
        assert!(repo_path("Some-One/mod.name_1").is_ok());
    }
}
