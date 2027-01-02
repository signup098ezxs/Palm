//! Sites that show their mods only as numbered pages, newest first: LibertyCity and ViceMods.
//! Their robots.txt allow programs these pages, but neither offers a list as data, and LibertyCity
//! asks not to be crawled. So Palm reads the GTA VI section once, keeps it, and after that only the
//! first pages, until it meets what it knows. The sites' own files are left to the user; a mod
//! whose page names its GitHub repository is downloaded from there.

use std::{collections::{HashMap, HashSet}, sync::LazyLock};

use anyhow::{Result, ensure};
use futures_util::{StreamExt, TryStreamExt, future::BoxFuture};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Listing, ModInfo, Source, SourceInfo, forge, github, gta6modsfr::{Page, markdown, unescape}};
use crate::net::{Net, unix};

pub const LIBERTY: &str = "libertycity";
pub const VICE: &str = "vicemods";
pub(super) const LIBERTY_LIST: &str = "https://libertycity.net/files/gta-6/";
pub(super) const VICE_LIST: &str = "https://vicemods.net/mods";

/// How long the first pages count as current, and how long until everything is read again, which
/// also drops what the site has removed.
const TTL: u64 = 6 * 3600;
const ALL_AGAIN: u64 = 14 * 86_400;
/// shortcut: 3000 mods at LibertyCity, raise it when the section outgrows this.
const MOST_PAGES: usize = 300;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    read_at: u64,
    mods: Vec<ModInfo>,
}

const CHANGED: &str = "The site changed its mod list";

/// The mods on one page, and the number of the last page it links to.
type Read = fn(&str) -> (Vec<ModInfo>, usize);

fn known(kept: &Kept, page: &[ModInfo]) -> bool {
    page.iter().all(|m| kept.mods.iter().any(|k| k.uid == m.uid))
}

/// `new` goes in front, in its order, and replaces an older entry for the same mod.
fn merge(new: Vec<ModInfo>, old: Vec<ModInfo>) -> Vec<ModInfo> {
    let mut seen = HashSet::new();
    new.into_iter().chain(old).filter(|m| seen.insert(m.uid.clone())).collect()
}

async fn walk(net: &Net, id: &str, at: fn(usize) -> String, read: Read, fresh: bool) -> Result<Listing> {
    let mut kept: Kept = net.recall(id);
    let page = async |n: usize, ttl: u64, fresh: bool| -> Result<_> {
        let body = net.get(&at(n), ttl, 4 << 20, fresh).await?;
        let found = read(&String::from_utf8_lossy(&body.bytes));
        Ok((found, body.fetched_at, body.stale))
    };
    let ((first, last), fetched_at, mut stale) = page(1, TTL, fresh).await?;
    if first.is_empty() {
        ensure!(!kept.mods.is_empty(), CHANGED);
        return Ok(Listing { mods: kept.mods, fetched_at: kept.read_at, stale: Some(CHANGED.into()) });
    }
    let last = last.min(MOST_PAGES);
    let all = kept.mods.is_empty() || unix().saturating_sub(kept.read_at) > ALL_AGAIN;
    if stale.is_none() && all {
        let rest: Result<Vec<_>> = futures_util::stream::iter(2..=last).map(|n| page(n, 86_400, false)).buffered(4).try_collect().await;
        match rest {
            Ok(rest) => {
                let found: Vec<_> = first.into_iter().chain(rest.into_iter().flat_map(|((mods, _), ..)| mods)).collect();
                // Half of them gone at once means that Palm no longer sees all pages, not that the site removed them.
                let old = if found.len() * 2 < kept.mods.len() { kept.mods } else { vec![] };
                kept = Kept { read_at: unix(), mods: merge(found, old) };
                net.keep(id, &kept)?;
            }
            Err(e) if kept.mods.is_empty() => return Err(e),
            Err(e) => stale = Some(format!("{e:#}")),
        }
    } else if stale.is_none() {
        // An updated mod moves to the front too, so one page of known mods does not prove the end.
        let mut quiet = usize::from(known(&kept, &first));
        let mut new = first;
        for n in 2..=last {
            if quiet == 2 {
                break;
            }
            let ((mods, _), _, old) = page(n, TTL, fresh).await?;
            stale = stale.or(old);
            quiet = if known(&kept, &mods) { quiet + 1 } else { 0 };
            new.extend(mods);
        }
        kept.mods = merge(new, kept.mods);
        net.keep(id, &kept)?;
    }
    Ok(Listing { mods: kept.mods, fetched_at, stale })
}

fn last_page(html: &str, links: &Regex) -> usize {
    links.captures_iter(html).filter_map(|c| c[1].parse().ok()).max().unwrap_or(1)
}

fn json_blocks(html: &str) -> impl Iterator<Item = Value> {
    static LD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<script[^>]+application/ld\+json[^>]*>(.*?)</script>"#).unwrap());
    LD.captures_iter(html).filter_map(|c| serde_json::from_str(&c[1].replace(|c: char| c.is_control(), " ")).ok())
}

fn text(v: &Value) -> String {
    unescape(v.as_str().unwrap_or_default()).trim().to_string()
}

/// The site's own section when it says something, otherwise the author's words.
fn category(section: &str, name: &str, about: &str) -> String {
    let s = section.to_lowercase();
    let has = |w: &str| s.contains(w);
    match github::category(name, about) {
        // Save editors and archive programs.
        _ if (has("parameter editing") || has("resource tools")) && !name.contains("CarLoader") => super::TOOLS,
        // Loaders, menus and multiplayer keep their kind: compat and policy use it.
        c @ ("hooks" | "menus" | "multiplayer") => c,
        _ if has("trainer") => "menus",
        _ if has("vehicle") || has("cars") => "vehicles",
        _ if has("skin") || has("clothes") || has("player") => "characters",
        _ if has("sound") => "audio",
        _ if has("map") => "maps",
        _ if has("graphic") => "graphics",
        // `genre` sorts the rest by whole words.
        _ => "fun",
    }
    .into()
}

fn liberty_at(n: usize) -> String {
    if n == 1 { LIBERTY_LIST.into() } else { format!("{LIBERTY_LIST}page{n}/") }
}

fn liberty_read(html: &str) -> (Vec<ModInfo>, usize) {
    static LINKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/files/gta-6/page(\d{1,4})/").unwrap());
    // The counts stand beside the titles, not in the data block.
    static COUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^(\d+)-[^"]*"[\s\S]*?fa-download1"[^>]*></i>\s*(\d[\d\s.,]*)"#).unwrap());
    let counts: HashMap<String, u32> = html
        .split(&format!(r#"class="a_title pjx" href="{LIBERTY_LIST}"#))
        .skip(1)
        .filter_map(|b| COUNT.captures(b).map(|c| (format!("{LIBERTY}:{}", &c[1]), c[2].chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0))))
        .collect();
    let items = json_blocks(html).filter_map(|v| v["hasPart"].as_array().cloned()).flatten();
    let mods = items.filter_map(|v| liberty_mod(&v)).map(|m| ModInfo { downloads: counts.get(&m.uid).copied().unwrap_or(0), ..m });
    (mods.collect(), last_page(html, &LINKS))
}

fn liberty_mod(v: &Value) -> Option<ModInfo> {
    static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bv?(\d+(?:\.\d+)+)\b").unwrap());
    static CONSOLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bps[45]\b").unwrap());
    static PC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:pc|vodka|larp|vise|vicehook|controller|buttons?|icons?|style)\b").unwrap());
    let (name, section, page) = (text(&v["name"]), text(&v["category"]), text(&v["downloadUrl"]));
    let number = page.strip_prefix(LIBERTY_LIST)?.split('-').next().filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))?;
    // Saves, wallpapers, and trailers are not mods, nor is what runs on a console.
    let s = section.to_lowercase();
    let mods = ["/ mods", "/ skins", "/ programs", "translations"].iter().any(|w| s.contains(w));
    if name.is_empty() || !mods || CONSOLE.is_match(&name) && !PC.is_match(&name) {
        return None;
    }
    // The site puts a short and a longer beginning of the same text one after the other.
    let about = text(&v["description"]);
    let summary = match about.split_once("...") {
        Some((a, b)) if b.trim().starts_with(a.trim().chars().take(20).collect::<String>().as_str()) => b.trim().to_string(),
        _ => about,
    };
    let date = v["datePublished"].as_str().map(Into::into);
    Some(ModInfo {
        uid: format!("{LIBERTY}:{number}"),
        source: LIBERTY.into(),
        category: category(&section, &name, &summary),
        // The game's own version is often in the name.
        version: VERSION.captures_iter(&name).map(|c| c[1].to_string()).find(|v| v != "1.0.2.1"),
        name,
        summary,
        author: text(&v["author"]["name"]),
        updated: date.clone(),
        listed: date,
        image: v["image"].as_str().filter(|u| u.starts_with("https://files.libertycity.net/")).map(Into::into),
        page,
        ..Default::default()
    })
}

fn vice_at(n: usize) -> String {
    if n == 1 { VICE_LIST.into() } else { format!("{VICE_LIST}?page={n}") }
}

fn vice_read(html: &str) -> (Vec<ModInfo>, usize) {
    static LINKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"/mods\?(?:[^"\s]*[&;])?page=(\d{1,4})\b"#).unwrap());
    let cards = html.split(r#"<article class="card"#).skip(1);
    (cards.filter_map(|c| vice_mod(c.split("</article>").next()?)).collect(), last_page(html, &LINKS))
}

fn vice_mod(card: &str) -> Option<ModInfo> {
    static REPO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9-]+/([\w.-]+)$").unwrap());
    let get = |re: &str| Regex::new(re).unwrap().captures(card).map(|c| unescape(c[1].trim())).filter(|t| !t.is_empty());
    let slug = get(r#"class="titlelink" href="https://vicemods\.net/mods/([a-z0-9-]+)""#)?;
    // Keywright under its former name; GTAHub lists it.
    if slug == "mod-sdk" {
        return None;
    }
    let title = get(r#"(?s)class="titlelink"[^>]*>(.*?)</a>"#)?;
    let summary = get(r#"(?s)<p class="desc">(.*?)</p>"#).unwrap_or_default();
    // Mods the site's team brought over from GitHub are titled `owner/repository`.
    let (name, repo_url) = match REPO.captures(&title) {
        Some(c) => (c[1].to_string(), format!("https://github.com/{title}")),
        None => (title, String::new()),
    };
    static PROGRAM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)launcher\)?$|\bmod manager\b").unwrap());
    static WEAPON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)rocket|grenade|missile").unwrap());
    let section = get(r#"(?s)<span class="badge"[^>]*>.*?</svg>([^<]*)</span>"#).unwrap_or_default();
    let author = get(r#"(?s)<span class="trunc">(.*?)</span>"#).unwrap_or_default();
    // Launchers are no mods, and VIper mods only come through VIper's own launcher.
    if author.eq_ignore_ascii_case("viper-mods") || PROGRAM.is_match(&name) && !WEAPON.is_match(&name) {
        return None;
    }
    Some(ModInfo {
        uid: format!("{VICE}:{slug}"),
        source: VICE.into(),
        category: category(&section, &name, &summary),
        name,
        summary,
        author,
        downloads: get(r"Downloads:</span>\s*([\d.,]+K?)").map_or(0, |n| match n.strip_suffix('K') {
            Some(k) => (k.parse::<f32>().unwrap_or(0.0) * 1000.0) as u32,
            None => n.replace([',', '.'], "").parse().unwrap_or(0),
        }),
        image: get(r#"<img\s+src="(https://vicemods\.net/storage/[^"]+)""#),
        page: format!("{VICE_LIST}/{slug}"),
        repo_url,
        ..Default::default()
    })
}

/// The author's text on a mod's own page.
fn read_page(m: &ModInfo, html: &str) -> Page {
    static LIBERTY_TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<div class="article_block[^"]*">(.*?)</div>"#).unwrap());
    static VICE_TEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<div class="(?:[^"]*\s)?markdown(?:\s[^"]*)?">(.*?)</div>"#).unwrap());
    let blocks = if m.source == LIBERTY {
        let from = html.find(r#"itemprop="description""#).map_or("", |i| &html[i..]);
        LIBERTY_TEXT.captures_iter(from).map(|c| c[1].to_string()).collect::<Vec<_>>().join("\n")
    } else {
        VICE_TEXT.captures(html).map(|c| c[1].to_string()).unwrap_or_default()
    };
    let named = json_blocks(html).find_map(|v| v["isBasedOn"].as_str().map(str::to_owned)).or_else(|| Some(m.repo_url.clone()));
    Page { version: m.version.clone(), about: markdown(&blocks), home: named.as_deref().and_then(github_repo) }
}

/// `owner/name` from a link to a repository's front page.
fn github_repo(url: &str) -> Option<String> {
    static REPO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^https://github\.com/([A-Za-z0-9-]+/[\w.-]+?)(?:\.git)?/?$").unwrap());
    REPO.captures(url).map(|c| c[1].to_string())
}

fn ours(m: &ModInfo) -> bool {
    m.page.starts_with(LIBERTY_LIST) || m.page.starts_with(&format!("{VICE_LIST}/"))
}

pub async fn page(net: &Net, m: &ModInfo, fresh: bool) -> Result<Page> {
    ensure!(ours(m), "Unusual page address: {}", m.page);
    let body = net.get(&m.page, TTL, 4 << 20, fresh).await?;
    Ok(read_page(m, &String::from_utf8_lossy(&body.bytes)))
}

/// The page as an earlier look left it in the cache. Asks nobody.
pub fn seen(net: &Net, m: &ModInfo) -> Option<Page> {
    let body = net.peek(&m.page).filter(|_| ours(m))?;
    Some(read_page(m, &String::from_utf8_lossy(&body)))
}

/// The file with the whole mod, when its LibertyCity page lists one at least ten times the size of
/// this download. Reads the page from the cache and asks nobody.
pub fn whole(net: &Net, m: &ModInfo, size: u64) -> Option<String> {
    let body = net.peek(&m.page).filter(|_| m.source == LIBERTY && ours(m))?;
    let p = pick(&String::from_utf8_lossy(&body))?;
    (p.whole.bytes > size.saturating_mul(10)).then(|| format!("{} ({})", p.whole.file, p.whole.size))
}

/// A file on a mod's page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub file: String,
    /// The version it is, in the author's words. Often empty.
    pub version: String,
    pub size: String,
    #[serde(skip)]
    bytes: u64,
}

/// Which of the files on a mod's page is the newest whole mod, and the newer ones that look like
/// fixes for it. The site puts the newest file on top, whatever it is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pick {
    pub whole: Listed,
    pub fixes: Vec<Listed>,
}

/// From the page as it is now: a fix may be minutes old.
pub async fn to_pick(net: &Net, m: &ModInfo) -> Result<Option<Pick>> {
    if m.source != LIBERTY || !ours(m) {
        return Ok(None);
    }
    let body = net.get(&m.page, 300, 4 << 20, false).await?;
    Ok(pick(&String::from_utf8_lossy(&body.bytes)))
}

fn pick(html: &str) -> Option<Pick> {
    static NOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"class="filenote">([^<]*)<"#).unwrap());
    static SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"title="Download \(([\d.]+) ([KMG])B\)""#).unwrap());
    let mut files: Vec<Listed> = html
        .split(r#"<li class="internal">"#)
        .skip(1)
        .filter_map(|row| {
            let c = SIZE.captures(row)?;
            let unit = match &c[2] { "K" => 1u64 << 10, "M" => 1 << 20, _ => 1 << 30 };
            Some(Listed {
                file: unescape(row.split(r#"class="filename">"#).nth(1)?.split('<').next()?.trim()),
                version: NOTE.captures(row).map(|n| unescape(n[1].trim())).unwrap_or_default(),
                size: format!("{} {}B", &c[1], &c[2]),
                bytes: (c[1].parse::<f64>().ok()? * unit as f64) as u64,
            })
        })
        .collect();
    let most = files.iter().map(|f| f.bytes).max()?;
    // The newest comes first. An older version may be a little larger.
    let at = files.iter().position(|f| f.bytes * 2 >= most)?;
    let whole = files.remove(at);
    files.truncate(at);
    files.retain(|f| f.bytes.saturating_mul(10) < whole.bytes);
    Some(Pick { whole, fixes: files })
}

async fn home(net: &Net, m: &ModInfo) -> Result<Option<String>> {
    let p = page(net, m, false).await?;
    Ok(p.home.or_else(|| forge::own_repo(&m.name, "", &p.about)))
}

pub struct LibertyCity;
pub struct ViceMods;

impl Source for LibertyCity {
    fn info(&self) -> SourceInfo {
        SourceInfo {
            id: LIBERTY,
            name: "LibertyCity",
            home: LIBERTY_LIST,
            access: "Off until you turn it on. LibertyCity asks programs not to read its whole list. If you turn this on, Palm reads the whole GTA 6 section at first and every two weeks, otherwise only its newest pages, and the site may block it for you. Mods that another source has too are shown from there. Downloads come from the mod's own GitHub repository when its page names one. Otherwise you press Download on the page and Palm does the rest.",
            browsable: true,
            checked: "2026-12-23T12:00:00Z",
            optional: true,
        }
    }
    fn home<'a>(&'a self, net: &'a Net, m: &'a ModInfo) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(home(net, m))
    }
    fn list<'a>(&'a self, net: &'a Net, fresh: bool) -> BoxFuture<'a, Result<Listing>> {
        Box::pin(walk(net, LIBERTY, liberty_at, liberty_read, fresh))
    }
}

impl Source for ViceMods {
    fn info(&self) -> SourceInfo {
        SourceInfo {
            id: VICE,
            name: "ViceMods",
            home: VICE_LIST,
            access: "Off until you turn it on. Reads the site's whole mod list at first and every two weeks, otherwise only its newest pages. Mods that another source has too are shown from there. Downloads come from the mod's own GitHub repository when its page names one. Otherwise you press Download on the page and Palm does the rest.",
            browsable: true,
            checked: "2026-12-23T12:00:00Z",
            optional: true,
        }
    }
    fn home<'a>(&'a self, net: &'a Net, m: &'a ModInfo) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(home(net, m))
    }
    fn list<'a>(&'a self, net: &'a Net, fresh: bool) -> BoxFuture<'a, Result<Listing>> {
        Box::pin(walk(net, VICE, vice_at, vice_read, fresh))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fix_is_known_by_the_far_larger_file_beside_it() {
        // The list of files on a real page.
        let row = |name: &str, size: &str| format!(r#"<li class="internal"><div class="filenote">3.4</div><span target="_blank" class="filename">{name}</span><a class="nbut" title="Download ({size})">Download</a></li>"#);
        let page = [row("kziox-real-3-4_2.zip", "0.18 MB"), row("kziox-real-3-4_0.zip", "861.63 MB"), row("kziox-real-3-3-2.zip", "808.54 MB"), row("kziox-real-3-0.zip", "129.08 MB")].join("\n");
        let p = pick(&page).unwrap();
        assert_eq!((p.whole.file.as_str(), p.whole.version.as_str(), p.whole.size.as_str()), ("kziox-real-3-4_0.zip", "3.4", "861.63 MB"));
        // Older files are not named, whatever their size.
        assert_eq!(p.fixes.iter().map(|f| f.file.as_str()).collect::<Vec<_>>(), ["kziox-real-3-4_2.zip"]);
        assert!(pick(&row("a.zip", "200 KB")).unwrap().fixes.is_empty());
        // A newer version that is merely smaller is no fix.
        assert!(pick(&[row("b.zip", "129.08 MB"), row("a.zip", "861.63 MB")].concat()).unwrap().fixes.is_empty());
        assert_eq!(pick("<p>no files</p>"), None);
    }

    #[test]
    fn reads_libertycity() {
        let item = |n: u32, name: &str, section: &str| format!(r#"{{"@type":"SoftwareApplication","name":"{name}","category":"GTA 6 / {section}","author":{{"name":"ann"}},"datePublished":"2026-12-18","downloadUrl":"https://libertycity.net/files/gta-6/{n}-x.html","description":"This mod adds 237 pairs of gl...This mod adds 237 pairs of gloves","image":"https://files.libertycity.net/a.webp"}}"#);
        let html = format!(
            r#"<script type="application/ld+json">{{"@type":"CollectionPage","hasPart":[{}]}}</script><a href="/files/gta-6/page2/#files"><a href="/files/gta-6/page60/#files">"#,
            [item(1, "Gloves (1.2.2) &amp; more [GTA 1.0.2.1]", "Skins / New clothes"), item(2, "Sunset", "Various files / Wallpapers"), item(3, "Save editor for PS5", "Mods / Scripts"), item(4, "PS5 controller icons", "Mods / Scripts"), item(5, "RPF Explorer", "Programs / Resource tools"), item(6, "HotReload", "Programs / Script writing"), item(7, "Arabic", "Various files / Translations and localizations")].join(",")
        );
        let html = html + r#"<a class="a_title pjx" href="https://libertycity.net/files/gta-6/1-x.html">Gloves</a><div class="icons"><i class="fa fa-download1" aria-hidden="true"></i>153</div><a class="a_title pjx" href="https://libertycity.net/files/gta-6/4-x.html">Icons</a>"#;
        let (mods, last) = liberty_read(&html);
        assert_eq!((mods[0].downloads, mods[1].downloads), (153, 0));
        assert_eq!((mods.iter().map(|m| m.uid.as_str()).collect::<Vec<_>>(), last), (vec!["libertycity:1", "libertycity:4", "libertycity:5", "libertycity:6", "libertycity:7"], 60));
        assert_eq!((mods[0].name.as_str(), mods[0].version.as_deref(), mods[0].category.as_str()), ("Gloves (1.2.2) & more [GTA 1.0.2.1]", Some("1.2.2"), "characters"));
        assert_eq!(mods[0].summary, "This mod adds 237 pairs of gloves");
        let p = read_page(&mods[0], r#"<div itemprop="description"><div class="article_block a_text"><p><b>Hi</b></p></div><div class="ad">Buy</div><div class="article_block a_list"><ul><li>One</li></ul></div>"#);
        assert_eq!(p.about, "**Hi**\n\n- One");
    }

    #[test]
    fn reads_vicemods() {
        let card = |slug: &str, title: &str| format!(r#"<article class="card">
    <div class="art"><img  src="https://vicemods.net/storage/a.jpg"   alt="x" width="800"><span class="badge" style="--tint:#beb6d2"><svg class="i"><path d="M2 7"/></svg> Vehicles</span></div>
    <div class="info"><h3><a class="titlelink" href="https://vicemods.net/mods/{slug}" title="{title}">{title}</a></h3><p class="desc">Go &amp; ride</p>
    <div class="author"><span class="avatar"><span aria-hidden="true">CL</span></span><span class="trunc">Claus</span></div>
    <div class="stat"><span title="Downloads"><svg class="i"></svg><span class="sr">Downloads:</span>1.2K</span><span class="views"><span class="sr">Views:</span>124</span></div></div></article>"#);
        let html = format!(r#"{}{}<a href="https://vicemods.net/mods?page=26">26</a>"#, card("claus-gsvicebike", "Claus-GS/ViceBike"), card("sundial", "Sundial"));
        let html = html + &card("ember", "Ember Launcher") + &card("fpv", "FPV Drone").replace("Claus<", "viper-mods<");
        let (mods, last) = vice_read(&html);
        assert_eq!((mods.len(), last), (2, 26));
        assert_eq!(last_page(r#"<a href="https://vicemods.net/mods?sort=new&amp;page=31">"#, &Regex::new(r#"/mods\?(?:[^"\s]*[&;])?page=(\d{1,4})\b"#).unwrap()), 31);
        assert_eq!((mods[0].author.as_str(), mods[0].category.as_str(), mods[0].image.as_deref()), ("Claus", "vehicles", Some("https://vicemods.net/storage/a.jpg")));
        let m = &mods[0];
        assert_eq!((m.name.as_str(), m.repo_url.as_str(), m.summary.as_str(), m.downloads), ("ViceBike", "https://github.com/Claus-GS/ViceBike", "Go & ride", 1200));
        let p = read_page(&mods[1], r#"<script type="application/ld+json">{"isBasedOn":"https://github.com/JGtm/Sundial"}</script><div class="markdown"><p>Long sunsets</p></div>"#);
        assert_eq!((p.about.as_str(), p.home.as_deref()), ("Long sunsets", Some("JGtm/Sundial")));
        assert_eq!(github_repo("https://github.com/JGtm/Sundial/releases"), None);
    }

    #[test]
    fn new_mods_come_first_and_replace_the_old_entry() {
        let m = |uid: &str, name: &str| ModInfo { uid: uid.into(), name: name.into(), ..Default::default() };
        let kept = Kept { read_at: 1, mods: vec![m("a", "old"), m("b", "b")] };
        assert!(known(&kept, &[m("b", "")]) && !known(&kept, &[m("c", ""), m("b", "")]));
        let all = merge(vec![m("c", "c"), m("a", "new")], kept.mods);
        assert_eq!(all.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["c", "new", "b"]);
    }

    /// Reads every source as Palm does and says what each adds. PALM_CACHE is a cache folder.
    #[tokio::test]
    #[ignore = "asks the real sites"]
    async fn what_each_source_adds() {
        let net = Net::new(std::env::var("PALM_CACHE").unwrap().into(), None).unwrap();
        let mut mods: Vec<ModInfo> = vec![];
        for src in super::super::all() {
            let t = std::time::Instant::now();
            match src.list(&net, false).await {
                Ok(l) => {
                    println!("{} {} mods, {:?}, stale {:?}", src.info().id, l.mods.len(), t.elapsed(), l.stale);
                    for m in l.mods {
                        if !crate::policy::unlisted(&m) && !mods.iter().any(|o| o.uid == m.uid || super::super::gta6mods::same(&m, o)) {
                            mods.push(m);
                        }
                    }
                }
                Err(e) => println!("{} FAILED {e:#}", src.info().id),
            }
        }
        if let Ok(to) = std::env::var("PALM_DUMP") {
            std::fs::write(format!("{to}.before"), serde_json::to_string(&mods).unwrap()).unwrap();
        }
        let left = |with: &[&str]| {
            let mut some: Vec<ModInfo> = mods.iter().filter(|m| ["portwatch", "github", "gta6mods", "gta6modsfr"].contains(&m.source.as_str()) || with.contains(&m.source.as_str())).cloned().collect();
            super::super::gta6modsfr::drop_known(&mut some, &Default::default());
            some.len()
        };
        let base = left(&[]);
        let new = ["gtahub", "aviary", LIBERTY, VICE];
        for id in new {
            println!("== {id} alone adds {} to {base}", left(&[id]) - base);
        }
        println!("== together they add {}", left(&new) - base);
        let t = std::time::Instant::now();
        super::super::gta6modsfr::drop_known(&mut mods, &Default::default());
        println!("== left out in {:?}", t.elapsed());
        mods.iter_mut().for_each(super::super::genre);
        if let Ok(to) = std::env::var("PALM_DUMP") {
            std::fs::write(to, serde_json::to_string(&mods).unwrap()).unwrap();
        }
        for src in super::super::all() {
            let id = src.info().id;
            let left: Vec<_> = mods.iter().filter(|m| m.source == id).collect();
            println!("== {id} shows {}", left.len());
            if [LIBERTY, VICE, super::super::aviary::ID].contains(&id) {
                println!("{}", left.iter().map(|m| format!("{} [{}|{}|{}]", m.name, m.category, m.version.as_deref().unwrap_or("-"), if m.image.is_some() { "img" } else { "NO IMG" })).collect::<Vec<_>>().join("; "));
                for m in left.iter().step_by(left.len() / 6 + 1) {
                    let home = src.home(&net, m).await.map_err(|e| e.to_string());
                    let page = super::super::page(&net, m, false).await.map(|p| p.map(|p| p.about.len()).map_err(|e| e.to_string()));
                    println!("   {} -> repo {:?} home {home:?} about {page:?}", m.page, m.repo);
                }
            }
        }
    }
}
