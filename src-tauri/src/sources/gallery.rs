//! Every picture an author shows of a mod, for the gallery on its page: from the mod sites that
//! list it, or from its README and repository.

use std::sync::LazyLock;

use futures_util::StreamExt;
use regex::Regex;
use sha2::{Digest, Sha256};

use super::{ModInfo, aviary, boards, facts, forge, gta6mods, gta6modsfr};
use crate::net::Net;

const MOST: usize = 30;
const PAGE_TTL: u64 = 6 * 3600;
const PICTURE_TTL: u64 = 7 * 86_400;

pub async fn pictures(net: &Net, m: &ModInfo) -> Vec<String> {
    let mut site: Vec<String> = vec![];
    for page in std::iter::once(&m.page).chain(&m.also) {
        let found = on_site(net, page).await;
        // One set only: authors upload the same screenshots everywhere.
        if found.len() > site.len() {
            site = found;
        }
    }
    let cover = m.image.clone().filter(|c| !site.iter().any(|p| same_place(c, p)));
    let mut shown = good(net, site).await;
    if shown.len() < 3 && !m.repo.is_empty() {
        let readme = forge::readme(net, m).await.unwrap_or_default();
        let mut own = good(net, facts::pictures(&readme, m)).await;
        if own.len() < 2 && shown.len() < 2 && m.forge == "github" && net.spare() {
            own = good(net, facts::shelf(net, m).await).await;
        }
        if own.len() > shown.len() {
            shown = own;
        }
    }
    let mut all = good(net, cover.into_iter().collect()).await;
    all.append(&mut shown);
    let mut seen = std::collections::HashSet::new();
    all.into_iter().filter(|(_, hash)| seen.insert(*hash)).map(|(url, _)| url).take(MOST).collect()
}

async fn on_site(net: &Net, page: &str) -> Vec<String> {
    if let Some(id) = page.strip_prefix("https://aviary.at/mods/") {
        return aviary::pictures(net, id.trim_end_matches('/')).await;
    }
    if ![gta6mods::PAGES, gta6modsfr::PAGES, boards::LIBERTY_LIST, boards::VICE_LIST].iter().any(|p| page.starts_with(p)) {
        return vec![];
    }
    match net.get(page, PAGE_TTL, 6 << 20, false).await {
        Ok(b) => read(page, &String::from_utf8_lossy(&b.bytes)),
        Err(_) => vec![],
    }
}

/// The mod's own gallery on its page, in the author's order. Other mods on the page show only a cover or a small copy.
fn read(page: &str, html: &str) -> Vec<String> {
    static IO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https://media\.gta6-mods\.io/gallery/[A-Za-z0-9/._-]+").unwrap());
    static FR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https://img\.gta6-mods\.fr/images-mods/[A-Za-z0-9/._-]+/photo-[0-9a-f]+\.[a-z]+").unwrap());
    static LIBERTY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https://files\.libertycity\.net/download/[A-Za-z0-9/._-]+/fulls/[A-Za-z0-9/._-]+").unwrap());
    static VICE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https://vicemods\.net/storage/mods/screenshots/[A-Za-z0-9._-]+").unwrap());
    let kind: &Regex = match page {
        p if p.starts_with(gta6mods::PAGES) => &IO,
        p if p.starts_with(gta6modsfr::PAGES) => &FR,
        p if p.starts_with(boards::LIBERTY_LIST) => &LIBERTY,
        _ => &VICE,
    };
    // Some stand in a script, with their slashes escaped.
    let html = html.replace("\\u0022", "\"").replace('\\', "");
    let mut out: Vec<String> = vec![];
    for u in kind.find_iter(&html).map(|x| x.as_str()) {
        if !out.iter().any(|o| o == u) {
            out.push(u.into());
        }
    }
    let folder = |u: &str| u.rsplit_once('/').map(|(f, _)| f.to_owned());
    if page.starts_with(gta6modsfr::PAGES) && let Some(first) = out.first().and_then(|u| folder(u)) {
        out.retain(|u| folder(u).as_ref() == Some(&first));
    }
    out
}

/// These two sites take the cover from the gallery itself, as another size.
fn same_place(cover: &str, picture: &str) -> bool {
    ["https://img.gta6-mods.fr/", "https://files.libertycity.net/"].iter().any(|h| cover.starts_with(h) && picture.starts_with(h))
}

/// The ones that are real pictures and large enough to show something, with what tells two alike.
async fn good(net: &Net, urls: Vec<String>) -> Vec<(String, [u8; 32])> {
    let look = |url: String| async move {
        let host = reqwest::Url::parse(&url).ok().filter(|u| u.scheme() == "https")?.host_str()?.to_owned();
        if !facts::IMAGE_HOSTS.contains(&host.as_str()) {
            return None;
        }
        let b = net.get(&url, PICTURE_TTL, 12 << 20, false).await.ok()?.bytes;
        let d = imagesize::blob_size(&b).ok()?;
        large(d.width, d.height).then(|| (url, Sha256::digest(&b).into()))
    };
    let all: Vec<_> = futures_util::stream::iter(urls.into_iter().take(MOST).map(look)).buffered(6).collect().await;
    all.into_iter().flatten().collect()
}

/// Leaves out icons, buttons and long banners. A mod's menu is often tall and narrow.
fn large(w: usize, h: usize) -> bool {
    w.min(h) >= 180 && w * h >= 100_000 && w <= h * 4 && h <= w * 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_gives_its_own_gallery_only() {
        let io = r#"<img src="https://media.gta6-mods.io/covers/m_1/a.webp"><img src="https://media.gta6-mods.io/gallery/m_1/b-c.webp" alt=""><script>"https:\/\/media.gta6-mods.io\/gallery\/m_1\/d.webp","https://media.gta6-mods.io/gallery/m_1/b-c.webp"</script>"#;
        assert_eq!(read("https://gta6-mods.io/mods/x", io), ["https://media.gta6-mods.io/gallery/m_1/b-c.webp", "https://media.gta6-mods.io/gallery/m_1/d.webp"]);
        let f = "https://img.gta6-mods.fr/images-mods/2026/user-1";
        let fr = format!("{f}/gallery-aa/photo-01.webp {f}/gallery-aa/photo-01-960x540.webp {f}/gallery-aa/photo-02.webp {f}/gallery-bb/photo-03-480x270.webp {f}/gallery-bb/photo-04.webp");
        assert_eq!(read("https://gta6-mods.fr/en/x/", &fr), [format!("{f}/gallery-aa/photo-01.webp"), format!("{f}/gallery-aa/photo-02.webp")]);
        let l = "https://files.libertycity.net/download/gta6_diff";
        let html = format!(r#"<a href="{l}/thumbs/2026-12/other.webp"><a data-src="{l}/fulls/2026-12/mine_1.webp"><img src="{l}/thumbs/2026-12/mine_1.webp">"#);
        assert_eq!(read("https://libertycity.net/files/gta-6/1-x.html", &html), [format!("{l}/fulls/2026-12/mine_1.webp")]);
        let v = r"\u0022https:\\\/\\\/vicemods.net\\\/storage\\\/mods\\\/screenshots\\\/1a-2b.jpg\u0022 https://vicemods.net/storage/mods/thumbnails/9.jpg";
        assert_eq!(read("https://vicemods.net/mods/x", v), ["https://vicemods.net/storage/mods/screenshots/1a-2b.jpg"]);
    }

    #[test]
    fn icons_and_banners_are_no_screenshots() {
        for (w, h, yes) in [(1920, 1080, true), (320, 700, true), (128, 128, false), (1200, 200, false), (900, 60, false)] {
            assert_eq!(large(w, h), yes, "{w}x{h}");
        }
    }

    #[tokio::test]
    #[ignore = "reads real mod pages: PALM_LIST=<saved list>"]
    async fn real_mods_have_pictures() {
        let t = tempfile::tempdir().unwrap();
        let net = Net::new(t.path().into(), None).unwrap();
        let all: Vec<ModInfo> = crate::fsx::read_json(std::path::Path::new(&std::env::var("PALM_LIST").unwrap())).unwrap();
        for source in ["portwatch", "github", "gta6mods", "gta6modsfr"] {
            for m in all.iter().filter(|m| m.source == source && m.image.is_some()).step_by(9).take(5) {
                let at = std::time::Instant::now();
                let p = pictures(&net, m).await;
                println!("{source} {} -> {} in {:.1} s {:?}", m.name, p.len(), at.elapsed().as_secs_f32(), p.iter().take(2).collect::<Vec<_>>());
            }
        }
    }
}
