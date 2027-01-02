//! gta6-mods.fr. Its robots.txt allows every page, and its terms set no rule for automated
//! reading. The site's public WordPress data lists all mods in a few small answers. A mod's
//! own page weighs over a megabyte, so Palm reads one only when the user opens or installs
//! that mod. Nothing says programs may download, so the site's files are left to the user;
//! a mod whose description names its GitHub repository is downloaded from there.

use std::{collections::HashSet, sync::LazyLock};

use anyhow::{Context, Result, ensure};
use futures_util::future::BoxFuture;
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;

use super::{Listing, ModInfo, Source, SourceInfo, forge::{self, Release}, twins};
use crate::net::Net;

pub const ID: &str = "gta6modsfr";
const LIST: &str = "https://gta6-mods.fr/wp-json/wp/v2/mods?per_page=100&_embed=author,wp:featuredmedia&_fields=slug,date_gmt,modified_gmt,title,class_list,_links,_embedded&page=";
/// The English pages. The site itself is French and translates them.
pub(super) const PAGES: &str = "https://gta6-mods.fr/en/";
const EACH: usize = 100;
/// shortcut: 1000 mods, raise it when the site outgrows this.
const MOST_PAGES: usize = 10;

static FILLER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:(?:gta|grand theft auto)[\s_-]*(?:vi|6)|mod)\b").unwrap());

pub struct Gta6ModsFr;

#[derive(Deserialize)]
struct Post {
    slug: String,
    date_gmt: String,
    modified_gmt: String,
    title: Value,
    #[serde(default)]
    class_list: Vec<String>,
    #[serde(default, rename = "_embedded")]
    embedded: Value,
}

/// HTML character references, as the site writes them.
pub(super) fn unescape(s: &str) -> String {
    let re = Regex::new(r"&(#x[0-9a-fA-F]{1,6}|#[0-9]{1,7}|[a-z]+);").unwrap();
    re.replace_all(s, |c: &regex::Captures| {
        let name = &c[1];
        let number = match name.strip_prefix("#x") {
            Some(h) => u32::from_str_radix(h, 16).ok(),
            None => name.strip_prefix('#').and_then(|d| d.parse().ok()),
        };
        let known = match name {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "apos" => "'",
            "nbsp" => " ",
            "rsquo" | "lsquo" => "’",
            "ldquo" | "rdquo" => "\"",
            "ndash" => "–",
            "mdash" => "—",
            "hellip" => "…",
            "eacute" => "é",
            "egrave" => "è",
            "agrave" => "à",
            _ => "",
        };
        match number.and_then(char::from_u32) {
            Some(ch) => ch.to_string(),
            None if known.is_empty() => c[0].to_string(),
            None => known.to_string(),
        }
    })
    .into_owned()
}

fn category(classes: &[String]) -> &'static str {
    let has = |w: &str| classes.iter().any(|c| c.contains(w));
    if has("-trainer") {
        "menus"
    } else if has("graphi") {
        "graphics"
    } else if has("multijoueur") || has("multiplayer") {
        "multiplayer"
    } else if has("scripts-script-hook") {
        "hooks"
    } else if has("divers-sons") || has("armes-son") || has("vehicules-son") {
        "audio"
    } else if has("mod_category-vehicules") || has("script-vehicules") || has("mod_category-peintures") {
        "vehicles"
    } else if has("mod_category-joueur") {
        "characters"
    } else if has("mod_category-maps") {
        "maps"
    } else if ["mod_category-scripts", "mod_category-armes", "divers-telephone", "divers-animations"].iter().any(|w| has(w)) {
        "fun"
    } else {
        "other"
    }
}

fn convert(p: Post) -> Option<ModInfo> {
    let name = unescape(p.title["rendered"].as_str()?).trim().to_string();
    let slug_ok = !p.slug.is_empty() && p.slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    // Saves are not mods.
    if name.is_empty() || !slug_ok || p.class_list.iter().any(|c| c.contains("sauvegarde")) {
        return None;
    }
    let media = &p.embedded["wp:featuredmedia"][0];
    let image = [&media["media_details"]["sizes"]["gta-mod-960"]["source_url"], &media["source_url"]];
    Some(ModInfo {
        uid: format!("{ID}:{}", p.slug),
        source: ID.into(),
        name,
        author: unescape(p.embedded["author"][0]["name"].as_str().unwrap_or_default()),
        category: category(&p.class_list).into(),
        updated: Some(format!("{}Z", p.modified_gmt)),
        listed: Some(format!("{}Z", p.date_gmt)),
        image: image.iter().filter_map(|u| u.as_str()).find(|u| u.starts_with("https://img.gta6-mods.fr/")).map(Into::into),
        page: format!("{PAGES}{}/", p.slug),
        ..Default::default()
    })
}

/// What a mod's own page adds to the listing.
#[derive(Debug, Default, PartialEq)]
pub struct Page {
    pub version: Option<String>,
    /// The description and the install steps, as Markdown.
    pub about: String,
    /// The mod's own GitHub repository, where the page has a field for it.
    pub home: Option<String>,
}

/// The author's formatted text as Markdown. Anything else in it is dropped.
pub(super) fn markdown(html: &str) -> String {
    let mut s = html.replace(['\n', '\r'], " ");
    for (from, to) in [
        (r#"(?i)<a\s[^>]*href="(https://[^"\s)]+)"[^>]*>(.*?)</a>"#, "[$2]($1)"),
        (r"(?i)<h[1-6][^>]*>", "\n\n## "),
        (r"(?i)</?(?:strong|b)>", "**"),
        (r"(?i)<li[^>]*>(?:\s*<p>)?", "\n- "),
        (r"(?i)<br\s*/?>", "  \n"),
        (r"(?i)</?(?:p|ul|ol|h[1-6]|blockquote)(?:\s[^>]*)?>", "\n\n"),
        (r"<[^>]*>", ""),
        (r"[ \t]*\n[ \t]*\n\s*", "\n\n"),
    ] {
        s = Regex::new(from).unwrap().replace_all(&s, to).into_owned();
    }
    unescape(s.trim())
}

fn read(html: &str) -> Page {
    let field = |name: &str| {
        let start = Regex::new(&format!(r#"<div[^>]*cdt-translated-content-{name}\b[^>]*>"#)).unwrap();
        let rest = &html[start.find(html)?.end()..];
        Some(markdown(&rest[..rest.find("</div>")?])).filter(|t| !t.is_empty())
    };
    let version = Regex::new(r#"(?s)<div[^>]*\bversion1\b[^>]*>\s*<div[^>]*>([^<]{1,40})</div>"#).unwrap();
    let about = [field("description"), field("installation").map(|t| format!("## Installation\n\n{t}"))];
    Page {
        version: version.captures(html).map(|c| unescape(c[1].trim())).filter(|v| !v.is_empty()),
        about: about.into_iter().flatten().collect::<Vec<_>>().join("\n\n"),
        home: None,
    }
}

pub async fn page(net: &Net, m: &ModInfo, fresh: bool) -> Result<Page> {
    ensure!(m.page.starts_with(PAGES), "Unusual page address: {}", m.page);
    let body = net.get(&m.page, 6 * 3600, 6 << 20, fresh).await?;
    Ok(read(&String::from_utf8_lossy(&body.bytes)))
}

/// The description as an earlier look at the mod's page left it in the cache. Asks nobody.
pub fn about_seen(net: &Net, m: &ModInfo) -> Option<String> {
    let body = net.peek(&m.page).filter(|_| m.page.starts_with(PAGES))?;
    Some(read(&String::from_utf8_lossy(&body)).about).filter(|t| !t.is_empty())
}

/// The page names only the newest version.
pub async fn versions(net: &Net, m: &ModInfo, fresh: bool) -> Result<Vec<Release>> {
    let tag = page(net, m, fresh).await?.version;
    Ok(tag.map(|tag| Release { tag, notes: String::new(), at: m.updated.clone(), prerelease: false, ..Default::default() }).into_iter().collect())
}

/// A name as letters only, whole and up to its first dash, bar, colon or bracket. "GTA VI" and
/// "mod" are left out: some sites add them.
pub(super) fn keys(name: &str) -> (String, String) {
    let plain = |s: &str| FILLER.replace_all(s, "").chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let head = name.split(['–', '—', '|', ':', '(', '[']).next().unwrap_or_default();
    (plain(name), plain(head.split(" - ").next().unwrap_or_default()))
}

/// Leaves out what one of these sites lists and an earlier source too: the earlier wins. Most do
/// not link repositories in their lists, so the names decide: equal, or one continues the other.
/// What is installed (`mine`) stays, or its mod would be offered again under another entry.
pub fn drop_known(mods: &mut Vec<ModInfo>, mine: &HashSet<String>) {
    for id in [super::aviary::ID, ID, super::boards::LIBERTY, super::boards::VICE] {
        drop_from(mods, id, mine);
    }
    twins::drop(mods, mine);
}

fn drop_from(mods: &mut Vec<ModInfo>, id: &str, mine: &HashSet<String>) {
    const ORDER: [&str; 4] = [super::aviary::ID, ID, super::boards::LIBERTY, super::boards::VICE];
    let rank = |s: &str| ORDER.iter().position(|o| *o == s).map_or(0, |i| i + 1);
    let earlier = |m: &ModInfo| rank(&m.source) < rank(id) || m.source != id && mine.contains(&m.uid);
    // aVIary's entries name their files, so only the very same name leaves one out.
    let strict = id == super::aviary::ID;
    let repo = |m: &ModInfo| Some(m.repo_url.to_lowercase()).filter(|u| u.starts_with("https://github.com/") && u.split('/').count() == 5);
    let repos: std::collections::HashMap<String, String> = mods.iter().filter(|m| earlier(m)).filter_map(|m| Some((repo(m)?, m.uid.clone()))).collect();
    let others: Vec<_> = mods
        .iter()
        .filter(|m| earlier(m))
        .flat_map(|m| [keys(&m.name), keys(m.repo.rsplit('/').next().unwrap_or_default())].map(|k| (m.uid.clone(), k, twins::owner(m))))
        .filter(|(_, (whole, _), _)| !whole.is_empty())
        .collect();
    let mut spares = vec![];
    mods.retain(|m| {
        let (a, head) = if m.source == id && !mine.contains(&m.uid) { keys(&m.name) } else { return true };
        let owner = twins::owner(m);
        // aVIary lists the mods of a shared repository one by one.
        let same_repo = repo(m).filter(|_| !strict).and_then(|r| repos.get(&r)).map(|uid| (uid, ()));
        let twin = others.iter().find(|(_, (b, b_head), theirs)| {
            // Two people's repositories are two mods, though both may be called "Radio Subtitles".
            if theirs.is_some() && owner.is_some() && *theirs != owner {
                return false;
            }
            if a.is_empty() || strict {
                return !a.is_empty() && a == *b;
            }
            let continues = a.len().min(b.len()) >= 8 && (a.starts_with(b.as_str()) || b.starts_with(&a));
            a == *b || continues || head.len() >= 4 && head == *b_head
        });
        let twin = twin.map(|(uid, ..)| (uid, ())).or(same_repo);
        if let Some((uid, ())) = twin {
            spares.push((uid.clone(), m.image.clone(), m.pages(), m.reviewed.clone()));
        }
        twin.is_none()
    });
    for (uid, image, pages, reviewed) in spares {
        if let Some(m) = mods.iter_mut().find(|m| m.uid == uid) {
            m.spare = m.spare.take().or(image);
            m.also.extend(pages);
            m.reviewed = m.reviewed.take().or(reviewed);
        }
    }
}

impl Source for Gta6ModsFr {
    fn info(&self) -> SourceInfo {
        SourceInfo {
            id: ID,
            name: "GTA6-Mods.fr",
            home: "https://gta6-mods.fr/en/",
            access: "Off until you turn it on. Reads the site's public mod list. Many texts are in French. Mods that another source has too are shown from there. Downloads come from the mod's own GitHub repository when its page names one. Otherwise you press Download on the page and Palm does the rest.",
            browsable: true,
            checked: "2026-12-19T12:00:00Z",
            optional: true,
        }
    }
    fn home<'a>(&'a self, net: &'a Net, m: &'a ModInfo) -> BoxFuture<'a, Result<Option<String>>> {
        // The site has its own user names, so the author's name says nothing about GitHub.
        Box::pin(async move { Ok(forge::own_repo(&m.name, "", &page(net, m, false).await?.about)) })
    }
    fn list<'a>(&'a self, net: &'a Net, fresh: bool) -> BoxFuture<'a, Result<Listing>> {
        Box::pin(async move {
            let mut out = Listing { mods: vec![], fetched_at: u64::MAX, stale: None };
            for n in 1..=MOST_PAGES {
                let body = match net.get(&format!("{LIST}{n}"), 6 * 3600, 8 << 20, fresh).await {
                    Ok(b) => b,
                    // Asking past the last page is an error; it happens when that one is exactly full.
                    Err(_) if n > 1 => break,
                    Err(e) => return Err(e),
                };
                let posts: Vec<Post> = serde_json::from_slice(&body.bytes).context("gta6-mods.fr changed its mod list")?;
                let last = posts.len() < EACH;
                out.mods.extend(posts.into_iter().filter_map(convert));
                out.fetched_at = out.fetched_at.min(body.fetched_at);
                out.stale = out.stale.or(body.stale);
                if last {
                    break;
                }
            }
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list() {
        let post = |title: &str, class: &str| -> Option<ModInfo> {
            convert(serde_json::from_value(serde_json::json!({
                "slug": "fbx-tools", "date_gmt": "2026-12-18T15:55:42", "modified_gmt": "2026-12-19T16:02:20",
                "title": { "rendered": title }, "class_list": ["mods", class],
                "_embedded": { "author": [{ "name": "ann" }], "wp:featuredmedia": [{ "source_url": "https://img.gta6-mods.fr/a.webp" }] }
            })).unwrap())
        };
        let m = post("FBX &#8211; Drift &amp; Co&rsquo;s", "mod_category-scripts").unwrap();
        assert_eq!((m.name.as_str(), m.author.as_str(), m.category.as_str()), ("FBX – Drift & Co’s", "ann", "fun"));
        assert_eq!((m.uid.as_str(), m.page.as_str()), ("gta6modsfr:fbx-tools", "https://gta6-mods.fr/en/fbx-tools/"));
        assert_eq!(m.updated.as_deref(), Some("2026-12-19T16:02:20Z"));
        assert_eq!(m.image.as_deref(), Some("https://img.gta6-mods.fr/a.webp"));
        assert!(post("100 %", "sous-categories-divers-sauvegardes").is_none() && post(" ", "x").is_none());
        // Something not embedded, such as a deleted author, must not lose the mod.
        let bare = serde_json::from_str::<Post>(r#"{"slug":"a","date_gmt":"","modified_gmt":"","title":{"rendered":"A"}}"#).unwrap();
        assert!(convert(bare).is_some_and(|m| m.image.is_none()));
    }

    #[test]
    fn reads_a_page() {
        let html = r#"<div class="x version1 y" data-a="b"><div class="t">1.3.0</div></div>
            <div class="cdt-translated-content cdt-translated-content-description" data-cdt-content data-cdt-field="description"><p><strong>Fly</strong> it&rsquo;s fun<br>now</p><ul><li>One</li><li><a href="https://a.b/c" rel="x">Two</a></li></ul><script>bad</script></div>
            <div class="cdt-translated-content cdt-translated-content-installation" data-cdt-content><ol><li>Copy</li></ol></div>"#;
        let p = read(html);
        assert_eq!(p.version.as_deref(), Some("1.3.0"));
        assert!(p.about.starts_with("**Fly** it’s fun  \nnow\n\n- One\n- [Two](https://a.b/c)"), "{}", p.about);
        assert!(p.about.ends_with("## Installation\n\n- Copy") && !p.about.contains('<'), "{}", p.about);
        assert_eq!(read("<html></html>"), Page::default());
    }

    #[test]
    fn the_other_sources_win() {
        let known = |name: &str, other: &str, repo: &str| {
            let here = ModInfo { source: ID.into(), name: name.into(), ..Default::default() };
            let there = ModInfo { source: "github".into(), name: other.into(), repo: repo.into(), ..Default::default() };
            let mut all = vec![here.clone(), here, there];
            drop_known(&mut all, &HashSet::new());
            assert_eq!(all.last().unwrap().source, "github");
            all.len() == 1
        };
        assert!(known("JF PC Native Controls & Phone", "x", "jfmmm/jf-pc-native-controls"));
        assert!(known("Vice City FPV", "Vice City FPV", ""));
        assert!(known("x3GPS – GPS routes that make sense", "x3GPS", "Alexr03/x3GPS"));
        assert!(known("GTA 6 Driving Overhaul", "Driving Overhaul", ""));
        assert!(!known("VI: Multiplayer", "VI: Radio", ""));
        assert!(!known("Radio Wheel", "Radio", "ann/radio"));
        assert!(!known("приватные", "", ""));
    }
}
