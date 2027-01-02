//! aVIary's registry (MIT licence): one signed file on GitHub that lists reviewed mods with the
//! address, size and SHA-256 of every release file. Palm reads only that file.

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};

use super::{Listing, ModInfo, Other, Reviewed, Source, SourceInfo, forge::{self, Release}, gta6modsfr::Page};
use crate::{net::Net, plan, streamdeck::unpacked};

pub const ID: &str = "aviary";
pub(super) const PAGES: &str = "https://aviary.at/mods/";
const FILE: &str = "https://raw.githubusercontent.com/CrumbleCode/aVIary-registry/published/index.json";
const SIGNATURE: &str = "https://raw.githubusercontent.com/CrumbleCode/aVIary-registry/published/index.json.sig";
/// aVIary's public key, as its own app has it.
const KEY: &str = "KKw72u6HhVBbzhwQ3R2Joe+0QqtFpDpha4jct1qmIPM=";
const TTL: u64 = 6 * 3600;
const GOOD: &str = "aviary";

pub struct Aviary;

#[derive(Deserialize)]
struct File {
    mods: Vec<Entry>,
}

/// The last list whose signature was right.
#[derive(Serialize, Deserialize, Default)]
struct Good {
    list: String,
    signature: String,
    at: u64,
}

fn signed(key: &str, list: &[u8], signature: &str) -> bool {
    let (Some(key), Some(signature)) = (unpacked(key), unpacked(signature.trim())) else { return false };
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(list, &signature).is_ok()
}

/// The list, and only as aVIary signed it.
async fn read(net: &Net, fresh: bool) -> Result<(File, u64, Option<String>)> {
    let ask = async |fresh| -> Result<_> {
        let (list, sig) = futures_util::future::join(net.get(FILE, TTL, 32 << 20, fresh), net.get(SIGNATURE, TTL, 1 << 10, fresh)).await;
        let (list, sig) = (list?, sig?);
        let sig = String::from_utf8_lossy(&sig.bytes).into_owned();
        Ok((signed(KEY, &list.bytes, &sig), list, sig))
    };
    let mut got = ask(fresh).await?;
    // Just after a change, GitHub may serve the new list with the old signature for some minutes.
    if !got.0 {
        got = ask(true).await?;
    }
    let (good, list, signature) = got;
    let parse = |b: &[u8]| serde_json::from_slice::<File>(b).context("aVIary changed its mod list");
    if good {
        let file = parse(&list.bytes)?;
        if net.recall::<Good>(GOOD).signature != signature {
            net.keep(GOOD, &Good { list: String::from_utf8_lossy(&list.bytes).into(), signature, at: list.fetched_at })?;
        }
        return Ok((file, list.fetched_at, list.stale));
    }
    let last: Good = net.recall(GOOD);
    ensure!(signed(KEY, last.list.as_bytes(), &last.signature), "aVIary's mod list does not carry aVIary's signature, so Palm does not use it. Try again later.");
    Ok((parse(last.list.as_bytes())?, last.at, Some("The newest list does not carry aVIary's signature".into())))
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
    requires: Vec<Need>,
    conflicts: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Need {
    id: String,
    min: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Version {
    version: String,
    released: String,
    asset: File1,
    changelog: Text,
    keep_on_update: Vec<String>,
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
    // A repository that holds several mods cannot say which file is this one, the registry can.
    let alone = |repo: &Option<String>| repo.is_some() && repos.iter().filter(|r| *r == repo).count() == 1;
    let uids: HashMap<&str, (String, &str)> =
        all.iter().zip(&repos).map(|(e, repo)| (e.id.as_str(), (if alone(repo) { format!("github:{}", repo.as_deref().unwrap_or_default()) } else { format!("{ID}:{}", e.id) }, e.name.as_str()))).collect();
    let other = |id: &str, min: Option<String>| uids.get(id).map(|(uid, name)| Other { uid: uid.clone(), name: (*name).into(), min });
    let mut out = vec![];
    for (e, repo) in all.iter().zip(&repos) {
        let id_ok = !e.id.is_empty() && e.id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
        let versions = e.sorted();
        let Some(newest) = versions.first().filter(|_| id_ok && !e.name.is_empty()) else { continue };
        let own = alone(repo);
        let repo = e.repo().filter(|_| own).unwrap_or_default();
        let image = e.images.iter().find(|u| u.starts_with("https://")).cloned();
        out.push(ModInfo {
            uid: uids[e.id.as_str()].0.clone(),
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
            page: format!("{PAGES}{}/", e.id),
            repo_url: if own { format!("https://github.com/{repo}") } else { e.homepage.clone() },
            forge: if own { "github".into() } else { String::new() },
            repo,
            reviewed: Some(Reviewed {
                needs: e.requires.iter().filter_map(|n| other(&n.id, n.min.clone())).collect(),
                clashes: e.conflicts.iter().filter_map(|id| other(id, None)).collect(),
                // `{mods}/Name/Name.ini`: which folder that is differs by runner, so only the rest counts.
                keep: newest.keep_on_update.iter().filter_map(|k| k.split_once("}/")).map(|(_, k)| k.trim_end_matches('*').to_lowercase()).filter(|k| !k.is_empty() && !k.contains('*')).collect(),
            })
            .filter(|r| *r != Reviewed::default()),
            ..Default::default()
        });
    }
    out
}

async fn entry(net: &Net, m: &ModInfo, fresh: bool) -> Result<Entry> {
    let id = m.uid.strip_prefix(ID).and_then(|r| r.strip_prefix(':')).context("Not a mod from aVIary")?;
    let (file, ..) = read(net, fresh).await?;
    file.mods.into_iter().find(|e| e.id == id).context("aVIary no longer lists this mod.")
}

/// The pictures the registry has of a mod.
pub async fn pictures(net: &Net, id: &str) -> Vec<String> {
    let Ok((file, ..)) = read(net, false).await else { return vec![] };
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
            let (file, fetched_at, stale) = read(net, fresh).await?;
            Ok(Listing { mods: convert(&file.mods), fetched_at, stale })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_list_as_it_was_signed_counts() {
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let k = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let (key, sig) = (base64(k.public_key().as_ref()), base64(k.sign(b"{}").as_ref()));
        assert!(signed(&key, b"{}", &format!("{sig}\n")));
        assert!(!signed(&key, b"{ }", &sig) && !signed(KEY, b"{}", &sig) && !signed(&key, b"{}", "") && !signed(&key, b"{}", "junk"));
        assert_eq!(unpacked(KEY).unwrap().len(), 32);
    }

    fn base64(b: &[u8]) -> String {
        const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        b.chunks(3)
            .map(|c| {
                let n = c.iter().chain([&0, &0]).take(3).fold(0u32, |n, b| n << 8 | u32::from(*b));
                (0..4).map(|i| if i <= c.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }).collect::<String>()
            })
            .collect()
    }

    #[test]
    fn what_the_reviewers_wrote_points_at_palms_mods() {
        let one = |id: &str, repo: &str, more: &str, keep: &str| format!(r#"{{"id":"{id}","name":"{id} Mod"{more},"versions":[{{"version":"1.0","released":"2026-12-01","keep_on_update":[{keep}],"asset":{{"url":"https://github.com/{repo}/releases/download/a/a.zip"}}}}]}}"#);
        let a = one("a", "Ann/A", r#","requires":[{"id":"b","min":"0.9"},{"id":"gone"}],"conflicts":["c","gone"]"#, r#""{mods}/A/Config.luau","{exe}/plugins/a/music/","{mods}/*.txt""#);
        let f: File = serde_json::from_str(&format!(r#"{{"mods":[{a},{},{}]}}"#, one("b", "Bob/B", "", ""), one("c", "Bob/All", "", ""))).unwrap();
        let m = convert(&f.mods);
        let r = m[0].reviewed.as_ref().unwrap();
        assert_eq!(r.needs, [Other { uid: "github:bob/b".into(), name: "b Mod".into(), min: Some("0.9".into()) }]);
        assert_eq!(r.clashes[0].uid, "github:bob/all");
        assert!(r.keeps("mods/A/config.luau") && r.keeps("plugins/a/music/x/y.ogg"));
        assert!(!r.keeps("mods/BA/xconfig.luau") && !r.keeps("mods/read.txt"));
        assert!(m[1].reviewed.is_none());
        assert!(r.needs[0].is(&ModInfo { uid: "gta6mods:b".into(), name: "B-mod".into(), ..Default::default() }));
    }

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
