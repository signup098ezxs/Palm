//! aVIary's registry (MIT licence): one signed file on GitHub that lists reviewed mods with the
//! address, size and SHA-256 of every release file. Palm reads only that file.

use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use serde::Deserialize;

use super::{Listing, ModInfo, Source, SourceInfo, forge::{self, Release}, gta6modsfr::Page};
use crate::{net::Net, plan};

pub const ID: &str = "aviary";
const FILE: &str = "https://raw.githubusercontent.com/CrumbleCode/aVIary-registry/published/index.json";
const TTL: u64 = 6 * 3600;

pub struct Aviary;

#[derive(Deserialize)]
struct File {
    mods: Vec<Entry>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Text {
    en: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Entry {
    id: String,
    name: String,
    author: String,
    homepage: String,
    license: Option<String>,
    kind: String,
    category: Vec<String>,
    summary: Text,
    description: Text,
    how_to_use: Text,
    images: Vec<String>,
    versions: Vec<Version>,
    downloads: Option<u32>,
    stars: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Version {
    version: String,
    released: String,
    asset: File1,
    changelog: Text,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct File1 {
    url: String,
    sha256: String,
    size: u64,
}

impl Entry {
    /// The registry keeps versions in no fixed order. Newest first.
    fn sorted(&self) -> Vec<&Version> {
        // The number is read once each: `first_version` is slow.
        let mut all: Vec<_> = self.versions.iter().filter(|v| v.asset.url.starts_with("https://")).map(|v| (plan::first_version(&v.version), v)).collect();
        all.sort_by(|(x, a), (y, b)| {
            let number = match (x, y) {
                (Some(x), Some(y)) => plan::cmp_version(y, x),
                _ => std::cmp::Ordering::Equal,
            };
            number.then_with(|| b.released.cmp(&a.released))
        });
        all.into_iter().map(|(_, v)| v).collect()
    }
    /// `owner/name` on GitHub.
    fn repo(&self) -> Option<String> {
        let rest = self.versions.first()?.asset.url.strip_prefix("https://github.com/")?;
        Some(rest.split('/').take(2).collect::<Vec<_>>().join("/"))
    }
}

fn category(e: &Entry) -> &'static str {
    let has = |w: &str| e.category.iter().any(|c| c == w);
    match () {
        () if e.kind == "framework" => "hooks",
        () if has("coop") => "multiplayer",
        () if has("menus") => "menus",
        () if has("vehicles") => "vehicles",
        () if has("music") => "audio",
        () if has("characters") => "characters",
        () => "fun",
    }
}

fn convert(all: &[Entry]) -> Vec<ModInfo> {
    let repos: Vec<_> = all.iter().map(|e| e.repo().map(|r| r.to_lowercase())).collect();
    let mut out = vec![];
    for (e, repo) in all.iter().zip(&repos) {
        let id_ok = !e.id.is_empty() && e.id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
        let versions = e.sorted();
        let Some(newest) = versions.first().filter(|_| id_ok && !e.name.is_empty()) else { continue };
        // A repository that holds several mods cannot say which file is this one, the registry can.
        let own = repo.is_some() && repos.iter().filter(|r| *r == repo).count() == 1;
        let repo = e.repo().filter(|_| own).unwrap_or_default();
        let image = e.images.iter().find(|u| u.starts_with("https://")).cloned();
        out.push(ModInfo {
            uid: if own { format!("github:{}", repo.to_lowercase()) } else { format!("{ID}:{}", e.id) },
            source: ID.into(),
            name: e.name.clone(),
            summary: e.summary.en.clone(),
            author: e.author.clone(),
            category: category(e).into(),
            version: Some(newest.version.clone()),
            updated: Some(newest.released.clone()),
            listed: versions.last().map(|v| v.released.clone()),
            stars: e.stars.unwrap_or(0),
            downloads: e.downloads.unwrap_or(0),
            licence: e.license.clone(),
            spare: image.clone(),
            image,
            page: format!("https://aviary.at/mods/{}/", e.id),
            repo_url: if own { format!("https://github.com/{repo}") } else { e.homepage.clone() },
            forge: if own { "github".into() } else { String::new() },
            repo,
            ..Default::default()
        });
    }
    out
}

async fn entry(net: &Net, m: &ModInfo, fresh: bool) -> Result<Entry> {
    let id = m.uid.strip_prefix(ID).and_then(|r| r.strip_prefix(':')).context("Not a mod from aVIary")?;
    let (file, _) = net.json::<File>(FILE, TTL, fresh).await?;
    file.mods.into_iter().find(|e| e.id == id).context("aVIary no longer lists this mod.")
}

/// The pictures the registry has of a mod.
pub async fn pictures(net: &Net, id: &str) -> Vec<String> {
    let Ok((file, _)) = net.json::<File>(FILE, TTL, false).await else { return vec![] };
    file.mods.into_iter().find(|e| e.id == id).map(|e| e.images).unwrap_or_default()
}

/// The files the registry itself names, for a mod without a repository of its own.
pub async fn versions(net: &Net, m: &ModInfo, fresh: bool) -> Result<Vec<Release>> {
    let e = entry(net, m, fresh).await?;
    Ok(e.sorted().into_iter().map(release).collect())
}

fn release(v: &Version) -> Release {
    let (name, sha) = (v.asset.url.rsplit('/').next().unwrap_or_default().replace("%20", " "), v.asset.sha256.to_lowercase());
    forge::listed(&v.version, &v.released, &v.changelog.en, &name, &v.asset.url, v.asset.size, Some(sha).filter(|s| s.len() == 64))
}

pub async fn page(net: &Net, m: &ModInfo, fresh: bool) -> Result<Page> {
    let e = entry(net, m, fresh).await?;
    let about = [&e.summary.en, &e.description.en, &e.how_to_use.en].map(|t| t.trim()).into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    Ok(Page { version: m.version.clone(), about, home: None })
}

impl Source for Aviary {
    fn info(&self) -> SourceInfo {
        SourceInfo {
            id: ID,
            name: "aVIary",
            home: "https://aviary.at/mods/",
            access: "Off until you turn it on. Reads aVIary's public registry file on GitHub, whose mods are reviewed by its curators. Downloads come from each mod's own repository.",
            browsable: true,
            checked: "2026-12-23T12:00:00Z",
            optional: true,
        }
    }
    fn list<'a>(&'a self, net: &'a Net, fresh: bool) -> BoxFuture<'a, Result<Listing>> {
        Box::pin(async move {
            let (file, body) = net.json::<File>(FILE, TTL, fresh).await?;
            Ok(Listing { mods: convert(&file.mods), fetched_at: body.fetched_at, stale: body.stale })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_repository_leaves_the_file_to_the_registry() {
        let one = |id: &str, repo: &str| format!(r#"{{"id":"{id}","name":"{id}","homepage":"https://github.com/{repo}","kind":"mod","category":["vehicles"],"summary":{{"en":"Fast","nl":"Snel"}},"description":{{}},"images":["https://x.y/a.png"],"downloads":3,
            "versions":[{{"version":"1.9.0","released":"2026-12-01","asset":{{"url":"https://github.com/{repo}/releases/download/a/{id}-old.zip","sha256":"","size":1}}}},
                        {{"version":"1.10.0","released":"2026-12-02","asset":{{"url":"https://github.com/{repo}/releases/download/b/{id}%20new.zip","sha256":"{}","size":2}}}}]}}"#, "AB".repeat(32));
        let f: File = serde_json::from_str(&format!(r#"{{"mods":[{},{},{}]}}"#, one("solo", "Ann/Solo"), one("x", "bob/all"), one("y", "Bob/All"))).unwrap();
        let m = convert(&f.mods);
        assert_eq!(m.iter().map(|m| m.uid.as_str()).collect::<Vec<_>>(), ["github:ann/solo", "aviary:x", "aviary:y"]);
        assert_eq!((m[0].repo.as_str(), m[0].version.as_deref(), m[0].category.as_str()), ("Ann/Solo", Some("1.10.0"), "vehicles"));
        assert!(m[1].repo.is_empty() && m[1].forge.is_empty());
        let r = release(f.mods[1].sorted()[0]);
        assert_eq!((r.tag.as_str(), r.assets[0].name.as_str(), r.assets[0].recommended), ("1.10.0", "x new.zip", true));
        assert_eq!(r.assets[0].sha256.as_deref(), Some("ab".repeat(32).as_str()));
    }
}
