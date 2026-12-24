//! Recognises files Palm finds but does not manage: by file name, confirmed by checksum.
//! `sources/known_files.json` ships the names known at release time; every install Palm does
//! adds its own files to `known-files.json` in the data folder. Recognising never adopts a file:
//! the user does that with one click.

use std::{collections::BTreeMap, path::Path};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{fsx, library::Record, sources::ModInfo};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    pub uid: String,
    pub name: String,
    pub version: Option<String>,
    pub sha256: String,
}

/// Lower-case file name to the releases that ship a file of that name.
pub type Table = BTreeMap<String, Vec<Known>>;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub uid: String,
    pub name: String,
    /// Known only when the checksum matches a release.
    pub version: Option<String>,
    /// The checksum matches a release. Otherwise the file was changed or built by someone else.
    pub exact: bool,
}

const LOCAL: &str = "known-files.json";

fn add(table: &mut Table, name: &str, k: Known) {
    let list = table.entry(name.to_lowercase()).or_default();
    if !list.iter().any(|o| o.uid == k.uid && o.sha256 == k.sha256) {
        list.push(k);
    }
}

/// The shipped table with what this PC learned on top.
pub fn load(data: &Path) -> Table {
    let mut all: Table = serde_json::from_str(include_str!("sources/known_files.json")).expect("known_files.json is checked by a test");
    let mine: Table = fsx::read_json(&data.join(LOCAL)).unwrap_or_default();
    for (name, list) in mine {
        for k in list {
            add(&mut all, &name, k);
        }
    }
    all
}

/// Remember the loadable files of a mod Palm just installed.
pub fn learn(data: &Path, rec: &Record) -> Result<()> {
    let path = data.join(LOCAL);
    let mut mine: Table = fsx::read_json(&path).unwrap_or_default();
    for f in rec.files.iter().filter(|f| f.slot.is_some()) {
        let Some(name) = f.path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        add(&mut mine, &name, Known { uid: rec.info.uid.clone(), name: rec.info.name.clone(), version: rec.version.clone(), sha256: f.sha256.clone() });
    }
    fsx::write_json(&path, &mine)
}

/// Which mod a file belongs to. A name that several mods use is only a hit when the checksum decides.
pub fn recognise(path: &Path, name: &str, table: &Table) -> Option<Hit> {
    let list = table.get(&name.to_lowercase())?;
    let sum = fsx::sha256_file(path).ok();
    if let Some(k) = list.iter().find(|k| sum.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&k.sha256))) {
        return Some(Hit { uid: k.uid.clone(), name: k.name.clone(), version: k.version.clone(), exact: true });
    }
    let first = list.first()?;
    list.iter()
        .all(|k| k.uid == first.uid)
        .then(|| Hit { uid: first.uid.clone(), name: first.name.clone(), version: None, exact: false })
}

/// Letters and digits only, so `SprintIndoorsHotelFastTravel` and `Sprint Indoors & Hotel Fast Travel` are one name.
fn plain(text: &str) -> String {
    text.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// Listed mods that go by the name of a file or of an own mod. A guess for the user to confirm,
/// never acted on by itself: a name is not a checksum. Mods with a repository come first.
pub fn guess(names: &[String], listed: &[ModInfo]) -> Vec<ModInfo> {
    let mine: Vec<String> = names.iter().map(|n| plain(n.rsplit_once('.').map_or(n.as_str(), |(stem, _)| stem))).filter(|n| n.len() >= 6).collect();
    let mut out: Vec<ModInfo> = listed
        .iter()
        .filter(|m| {
            let (name, repo) = (plain(&m.name), plain(m.repo.rsplit('/').next().unwrap_or_default()));
            // A repository often carries the game or the PC in front: gta6-sprint-indoors. Nothing looser than
            // that counts, or "Travel" would be taken for "Fast Travel".
            let bare = ["gta6", "gtavi", "gta", "pc"].iter().find_map(|g| repo.strip_prefix(g)).unwrap_or(&repo);
            mine.iter().any(|n| *n == name || (!repo.is_empty() && (repo == *n || bare == n.as_str())))
        })
        .cloned()
        .collect();
    out.sort_by_key(|m| m.repo.is_empty());
    out
}

/// A listing to manage a recognised mod under when no source lists it right now.
pub fn info(h: &Hit) -> ModInfo {
    let (source, repo) = h.uid.split_once(':').unwrap_or(("file", h.uid.as_str()));
    let forge = ["github", "codeberg", "codefloe", "gitlab", "gtahub"].contains(&source).then(|| source.to_string()).unwrap_or_default();
    let host = match source {
        "github" => "github.com",
        "codeberg" => "codeberg.org",
        "codefloe" => "codefloe.com",
        "gitlab" => "gitlab.com",
        "gtahub" => "git.gtahub.st",
        _ => "",
    };
    ModInfo {
        uid: h.uid.clone(),
        source: source.into(),
        name: h.name.clone(),
        category: "unsorted".into(),
        repo_url: if forge.is_empty() { String::new() } else { format!("https://{host}/{repo}") },
        repo: if forge.is_empty() { String::new() } else { repo.into() },
        forge,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_shipped_table_is_readable() {
        let t = tempfile::tempdir().unwrap();
        let all = load(t.path());
        assert!(!all.is_empty() && all.keys().all(|k| *k == k.to_lowercase()));
        assert!(all.values().flatten().all(|k| k.sha256.len() == 64 && k.uid.contains(':')));
    }

    #[test]
    fn a_name_is_confirmed_by_its_checksum() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("Radio.asi");
        fs::write(&file, "MZ radio 1").unwrap();
        let sum = fsx::sha256_file(&file).unwrap();
        let mut table = Table::new();
        add(&mut table, "radio.asi", Known { uid: "github:a/radio".into(), name: "Radio".into(), version: Some("v1".into()), sha256: sum });
        let hit = recognise(&file, "Radio.asi", &table).unwrap();
        assert!(hit.exact && hit.version.as_deref() == Some("v1"));
        fs::write(&file, "MZ radio, translated").unwrap();
        let hit = recognise(&file, "Radio.asi", &table).unwrap();
        assert!(!hit.exact && hit.version.is_none() && hit.uid == "github:a/radio");
        // Two mods with a file of the same name: without a checksum match, Palm does not guess.
        add(&mut table, "radio.asi", Known { uid: "github:b/other".into(), name: "Other".into(), version: None, sha256: "x".into() });
        assert!(recognise(&file, "radio.asi", &table).is_none());
        assert!(recognise(&file, "unknown.asi", &table).is_none());
        let i = info(&Hit { uid: "github:a/radio".into(), name: "Radio".into(), version: None, exact: false });
        assert_eq!((i.forge.as_str(), i.repo.as_str(), i.repo_url.as_str()), ("github", "a/radio", "https://github.com/a/radio"));
    }

    #[test]
    fn a_listed_mod_is_guessed_from_a_files_name() {
        let listed = [
            ModInfo { uid: "fr:x".into(), name: "Sprint Indoors & Hotel Fast Travel".into(), ..Default::default() },
            ModInfo { uid: "gitlab:d/gta6-sprint-indoors-hotel-fast-travel".into(), name: "Sprint Indoors".into(), repo: "d/gta6-sprint-indoors-hotel-fast-travel".into(), ..Default::default() },
            ModInfo { uid: "github:a/travel".into(), name: "Travel".into(), repo: "a/travel".into(), ..Default::default() },
        ];
        let hits = guess(&["SprintIndoorsHotelFastTravel.asi".into()], &listed);
        assert_eq!(hits.iter().map(|m| m.uid.as_str()).collect::<Vec<_>>(), ["gitlab:d/gta6-sprint-indoors-hotel-fast-travel", "fr:x"], "the one with a repository first");
        assert!(guess(&["a.asi".into(), "Travel.asi".into()], &listed).iter().all(|m| m.uid == "github:a/travel"), "short names are no basis for a guess");
        assert!(guess(&["hello.asi".into()], &listed).is_empty());
        let pc = ModInfo { uid: "github:c/pc-free-radio-fm".into(), name: "pc free radio fm".into(), repo: "c/pc-free-radio-fm".into(), ..Default::default() };
        assert_eq!(guess(&["FreeRadioFM.asi".into()], &[pc]).len(), 1);
    }

    #[test]
    fn an_install_teaches_its_file_names() {
        let t = tempfile::tempdir().unwrap();
        let rec: Record = serde_json::from_value(serde_json::json!({
            "id": "1", "change": "1", "info": { "uid": "github:a/radio", "name": "Radio" }, "version": "v2", "asset": "", "runnerDir": "C:\\r",
            "installedAt": "", "updatedAt": "", "dirs": [], "framework": null, "manifestId": null, "needs": [], "adopted": false, "report": null,
            "files": [{ "path": "C:\\r\\mods\\Radio.asi", "sha256": "abc", "slot": "native", "backup": null },
                      { "path": "C:\\r\\mods\\Radio.ini", "sha256": "def", "slot": null, "backup": null }]
        }))
        .unwrap();
        learn(t.path(), &rec).unwrap();
        learn(t.path(), &rec).unwrap();
        let all = load(t.path());
        assert_eq!(all["radio.asi"], [Known { uid: "github:a/radio".into(), name: "Radio".into(), version: Some("v2".into()), sha256: "abc".into() }]);
        assert!(!all.contains_key("radio.ini"));
    }
}
