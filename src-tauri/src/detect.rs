//! Finds candidate game and runner folders. Several installs can exist, so this only
//! suggests: the user picks one, and nothing is assumed from a fixed path.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use serde::Serialize;
use serde_json::Value;

use crate::{
    fsx,
    runner::{self, GAME_EXE},
};

/// How a release the launcher downloaded is named in `found_by`. From launcher 3.5.4 on this is where Vodka runs from.
pub const RELEASE: &str = "AmericasLauncher release";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub path: PathBuf,
    /// Where Palm learned about it, in plain words.
    pub found_by: String,
    /// Game build or runner version, when it can be read.
    pub version: Option<String>,
    /// A runner's test build, such as a release candidate.
    pub test: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct Found {
    pub games: Vec<Candidate>,
    pub runners: Vec<Candidate>,
}

impl Found {
    fn game(&mut self, dir: PathBuf, by: &str) {
        if runner::validate_game(&dir).is_ok() && !self.games.iter().any(|c| runner::same_path(&c.path, &dir)) {
            let version = runner::game_build(&dir);
            self.games.push(Candidate { path: dir, found_by: by.into(), version, test: false });
        }
    }
    fn runner(&mut self, exe: PathBuf, by: &str) {
        if !self.runners.iter().any(|c| runner::same_path(&c.path, &exe))
            && let Ok(r) = runner::inspect(&exe, None, None)
        {
            if r.name == runner::LMB {
                // One LMB, whichever of its engines for different processors was found first.
                let main = r.dir.join("larp.exe");
                if !runner::same_path(&main, &exe) && main.is_file() {
                    return self.runner(main, by);
                }
                if let Some(game) = r.dir.parent().and_then(|home| runner::lmb_config(home).game) {
                    self.game(game, "LMB's launcher");
                }
            }
            if r.name == runner::SUSPECT {
                if self.runners.iter().any(|c| runner::is_suspect_launcher(&c.path)) {
                    return;
                }
                // One Suspect: the engine its launcher starts, whichever was found first.
                let home = runner::suspect_home(&r.dir);
                if let Some(now) = runner::suspect_engine(&home).filter(|now| !runner::same_path(now, &exe)) {
                    return self.runner(now, by);
                }
                if let Some(game) = runner::suspect_config(&home).game {
                    self.game(game, "Suspect's launcher");
                }
            }
            self.runners.push(Candidate { path: exe, found_by: by.into(), version: r.version, test: r.test });
        }
    }
}

/// Suspect's launcher, which can be in any folder. It stands for the engine it starts, so that
/// choosing it also tells Palm what to start the game with.
fn suspect(launcher: PathBuf, local: &Path, found: &mut Found) {
    let Some(engine) = runner::suspect_engine(&runner::suspect_root(local)) else { return };
    found.runner(engine.clone(), "Suspect's launcher");
    if let Some(c) = found.runners.iter_mut().find(|c| runner::same_path(&c.path, &engine)) {
        c.path = launcher;
    }
}

fn skip(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with(['$', '.'])
        || ["windows", "users", "programdata", "system volume information", "recovery", "node_modules", "winsxs"]
            .contains(&n.as_str())
}

/// Bounded search: folder names only, `depth` levels deep, links not followed.
fn sweep(dir: &Path, depth: u8, local: &Path, found: &mut Found) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let Ok(name) = entry.file_name().into_string() else { continue };
        if kind.is_file() {
            if name.eq_ignore_ascii_case(GAME_EXE) {
                found.game(dir.to_path_buf(), "Found on this PC");
            } else if runner::is_runner_name(&name) {
                found.runner(entry.path(), "Found on this PC");
            } else if name.eq_ignore_ascii_case(runner::LMB_LAUNCHER) {
                found.runner(dir.join("bin").join("larp.exe"), "Found on this PC"); // its bin may lie below the depth
            } else if runner::is_suspect_launcher(&entry.path()) && !found.runners.iter().any(|c| runner::is_suspect_launcher(&c.path)) {
                suspect(entry.path(), local, found);
            }
        } else if kind.is_dir() && depth > 0 && !skip(&name) {
            sweep(&entry.path(), depth - 1, local, found);
        }
    }
}

pub fn run(local: &Path, roaming: &Path, roots: &[PathBuf]) -> Found {
    let mut found = Found::default();
    if let Some(l) = runner::launcher_config(roaming) {
        l.runner.into_iter().for_each(|p| found.runner(p, "Vodka's launcher"));
        l.game.into_iter().for_each(|p| found.game(p, "Vodka's launcher"));
    }
    let al = local.join("AmericasLauncher");
    let cfg: Value = fsx::read_json(&al.join("config.json")).unwrap_or_default();
    if let Some(dir) = cfg["GameFolder"].as_str().filter(|s| !s.is_empty()) {
        found.game(dir.into(), "AmericasLauncher");
    }
    let custom = cfg["CustomRunnersDir"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from);
    for base in [Some(al.join("sources")), custom].into_iter().flatten() {
        for entry in fs::read_dir(base).into_iter().flatten().flatten() {
            let release = entry.path().join("target").join("release");
            for exe in ["vodka.exe", "larp.exe"] {
                found.runner(release.join(exe), "AmericasLauncher build");
            }
        }
    }
    // From launcher 3.5.4 on, Vodka is a downloaded release in a folder of its own, or where the user moved it.
    let moved = cfg["VodkaInstallDir"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from);
    for dir in [Some(local.join("vodka")), moved].into_iter().flatten() {
        found.runner(dir.join("vodka.exe"), RELEASE);
    }
    if let Some(dir) = env::var_os("LARP_GAME_DIR").filter(|v| !v.is_empty()) {
        found.game(dir.into(), "LARP_GAME_DIR");
    }
    if let Some(engine) = runner::suspect_engine(&runner::suspect_root(local)) {
        found.runner(engine, "Suspect's launcher");
    }
    for root in roots {
        sweep(root, 3, local, &mut found);
    }
    found
}

/// Every drive, plus the user's Desktop, Downloads and Documents, which the drive sweep skips.
pub fn drives() -> Vec<PathBuf> {
    let home = env::var_os("USERPROFILE").map(PathBuf::from);
    let mine = home.iter().flat_map(|h| ["Desktop", "Downloads", "Documents"].map(|d| h.join(d)));
    ('C'..='Z').map(|c| PathBuf::from(format!("{c}:\\"))).chain(mine).filter(|p| p.is_dir()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_lmb_once_and_takes_the_game_its_launcher_knows() {
        let (t, exe) = runner::tests::lmb_fixture();
        let home = exe.parent().unwrap().parent().unwrap();
        let game = t.path().join("$hidden").join("game"); // the sweep skips this
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), "MZ").unwrap();
        fs::write(home.join("lmb.toml"), format!("[meta]\ngame_dir = '{}'\n", game.display())).unwrap();
        for root in [t.path(), home] {
            let f = run(&t.path().join("local"), &t.path().join("roaming"), &[root.to_path_buf()]);
            assert_eq!(f.runners.iter().map(|r| (r.path.clone(), r.version.as_deref())).collect::<Vec<_>>(), [(exe.clone(), Some("0.8.1"))]);
            assert_eq!(f.games.iter().map(|g| g.path.clone()).collect::<Vec<_>>(), [game.clone()]);
        }
    }

    #[test]
    fn suspect_is_found_by_its_launcher_wherever_that_is() {
        let (t, exe, launcher) = runner::tests::suspect_fixture();
        let game = t.path().join("$hidden").join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), "MZ").unwrap();
        let home = t.path().join("VIctorySuspect");
        fs::create_dir_all(home.join("launcher")).unwrap();
        fs::write(home.join("launcher/config.json"), serde_json::json!({ "game_dir": game }).to_string()).unwrap();
        runner::tests::suspect_install(&home, "v2.1.0", "suspect.toml", 900);
        let look = |roots: &[PathBuf]| run(t.path(), &t.path().join("roaming"), roots);
        let paths = |f: &Found| f.runners.iter().map(|r| (r.path.clone(), r.version.clone().unwrap())).collect::<Vec<_>>();
        assert_eq!(paths(&look(&[])), [(exe.clone(), "2.2.1".to_string())]);
        let f = look(&[t.path().to_path_buf()]);
        assert_eq!(paths(&f), [(launcher.clone(), "2.2.1".to_string())]);
        assert_eq!(f.games.iter().map(|g| g.path.clone()).collect::<Vec<_>>(), [game]);
        assert_eq!(runner::picked(launcher.clone(), t.path()).unwrap(), (exe.clone(), Some(launcher.clone())));
        assert_eq!(runner::picked(exe.clone(), t.path()).unwrap(), (exe, None));
        assert!(runner::picked(launcher, &t.path().join("empty")).unwrap_err().to_string().contains("no engine yet"));
    }

    #[test]
    fn lists_every_install_once_and_reads_the_build() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("drive/Games/VI/game");
        let vodka = t.path().join("drive/Games/Vodka");
        let built = t.path().join("local/AmericasLauncher/sources/vodka/target/release");
        for d in [&game, &vodka, &built] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(game.join(GAME_EXE), "MZ").unwrap();
        fs::write(game.join("MicrosoftGame.Config"), r#"<Identity Name="x" Version="1.0.2.1" />"#).unwrap();
        fs::write(vodka.join("vodka.exe"), "MZ").unwrap();
        fs::write(vodka.join("vodka-launcher.exe"), "MZ").unwrap();
        fs::write(vodka.join("CHANGELOG.md"), "# Changelog\n\n## 0.7.5 - notes").unwrap();
        fs::write(built.join("vodka.exe"), "MZ").unwrap();
        // The release the launcher downloads from 3.5.4 on, with the tag it noted
        let release = t.path().join("local/vodka");
        fs::create_dir_all(&release).unwrap();
        fs::write(release.join("vodka.exe"), "MZ").unwrap();
        fs::write(release.join(".al-release.txt"), "tag=v0.9.0-rc.4\nexe=vodka.exe\nprerelease=1\n").unwrap();
        let cfg = serde_json::json!({ "GameFolder": game });
        fs::write(t.path().join("local/AmericasLauncher/config.json"), cfg.to_string()).unwrap();
        let f = run(&t.path().join("local"), &t.path().join("roaming"), &[t.path().join("drive")]);
        assert_eq!(f.games.len(), 1);
        assert_eq!(f.games[0].version.as_deref(), Some("1.0.2.1"));
        assert_eq!(f.runners.len(), 3, "{:?}", f.runners);
        assert!(f.runners.iter().any(|r| r.version.as_deref() == Some("0.9.0-rc.4") && r.test), "{:?}", f.runners);
        assert!(f.runners.iter().any(|r| r.version.as_deref() == Some("0.7.5")));
    }
}
