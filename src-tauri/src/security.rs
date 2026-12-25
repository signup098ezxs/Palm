//! Security checks: could this download harm the PC, the runner or the game. Whether the mod works is
//! `compat`'s question, and a file Palm merely does not know is no threat.
//!
//! The hard stops happen before a report exists: `defender` (Windows Security), `archive` (paths that
//! leave the folder, links, bombs), the checksum in `prepare_now`, and `plan::refuse`, which never
//! places programs or stand-in system libraries. What is left to say about the files is here.

use std::path::Path;

use crate::{
    compat::{Basis, Candidate, Env, Finding, Integrity, Level, Report},
    plan::Root,
    policy,
    runner::{Runner, same_path},
    sources::{self, ModInfo},
};

fn add<'a>(out: &'a mut Report, level: Level, basis: Basis, title: &str, detail: &str) -> &'a mut Finding {
    let f = out.add(level, basis, title, detail);
    f.security = true;
    f
}

/// Native mods are programs. For one no mod site lists, Palm says that nobody looked at it.
pub fn unreviewed(info: &ModInfo, out: &mut Report) {
    if !sources::is_mod_site(&info.source) {
        add(out, Level::Unknown, Basis::None, "Not reviewed by anyone", "No mod site has looked at this one. Mods run as programs with your account's access, so only install it if you trust its author.");
    }
}

/// A file in the runner's own folder that no mod put there: the runner's exe, a library it needs.
/// A custom folder is no runner, and a loader's release is allowed to update that loader.
pub fn is_runner_part(c: &Candidate, r: &Runner, path: &Path) -> bool {
    !r.custom && c.plan.framework.is_none() && path.parent() == Some(r.dir.as_path())
}

pub fn check(c: &Candidate, r: &Runner, env: &Env, out: &mut Report) {
    let plan = c.plan;
    if let Some(why) = policy::refused(c.info).or_else(|| policy::refused_files(plan.files.iter().map(|f| f.rel.as_str()))) {
        out.add(Level::Block, Basis::Checked, "Palm does not install this kind of mod", why);
    }
    unreviewed(c.info, out);
    match c.integrity {
        Integrity::Verified => {
            add(out, Level::Pass, Basis::Checked, "Download is intact", "It matches the SHA-256 published with the release. That proves it is complete, not that it is safe.");
        }
        Integrity::NoChecksum => {
            add(out, Level::Unknown, Basis::None, "No checksum to compare", "The host publishes no SHA-256 for this file, so Palm cannot confirm it arrived unaltered.");
        }
        Integrity::Local => {
            add(out, Level::Unknown, Basis::None, "File from your PC", "Palm cannot tell where this file came from or whether it was altered.");
        }
    }
    let vital: Vec<String> = plan
        .files
        .iter()
        .zip(c.targets)
        .filter(|(f, to)| f.root != Root::Game && !f.keep_existing && to.exists() && is_runner_part(c, r, to))
        .filter(|(_, to)| !env.records.iter().any(|o| same_path(&o.runner_dir, &r.dir) && o.owns(to)))
        .map(|(f, _)| f.rel.clone())
        .collect();
    if !vital.is_empty() {
        let f = add(out, Level::Block, Basis::Checked, "Would replace part of the runner", "These files belong to the runner itself.");
        f.files = vital;
        f.risk("The runner might stop starting.").advice("Look for a version of this mod made for your runner.");
    }
    if !plan.game.is_empty() && plan.replace_game != Some(false) {
        let level = if plan.replace_game.is_none() { Level::Block } else { Level::Warn };
        let f = add(out, level, Basis::Checked, "Replaces game files", "This mod swaps some of the game's own archives for its own.");
        f.files = plan.game.clone();
        f.risk("If it was made for another game version, the game may not start. A game update can also undo it.")
            .advice("Palm copies the originals first and puts them back when you uninstall the mod.");
    }
    if !plan.skipped.is_empty() && !plan.files.is_empty() {
        let why = if plan.files.iter().any(|f| policy::is_program(&f.rel)) {
            "Palm does not install setup programs, scripts or stand-in system libraries that come with a mod."
        } else {
            "Palm does not install programs, scripts or stand-in system libraries that come with a mod."
        };
        let f = add(out, Level::Pass, Basis::Checked, "Some files are left out", why);
        f.files = plan.skipped.iter().map(|(p, _)| p.clone()).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{compat, library, plan::{self, Place}, runner};
    use std::fs;

    fn run(r: &Runner, stage: &Path, info: &ModInfo) -> Report {
        let plan = plan::build(stage, r, None, Place::Auto, None).unwrap();
        let targets = library::targets(r, &plan, None).unwrap();
        compat::full(&Candidate { info, plan: &plan, stage, targets: &targets, integrity: Integrity::NoChecksum }, &Env::new(Some(r), None, &[], &[]))
    }

    #[test]
    fn the_runners_own_files_are_protected_and_a_custom_folder_has_none() {
        let (t, exe) = runner::tests::fixture();
        let dir = exe.parent().unwrap();
        let stage = t.path().join("s");
        fs::create_dir_all(stage.join("mods")).unwrap();
        fs::write(stage.join("mods/a.asi"), "MZ new").unwrap();
        fs::write(stage.join("engine.dat"), "theirs").unwrap();
        fs::write(dir.join("engine.dat"), "runner").unwrap();
        let r = runner::inspect(&exe, None, None).unwrap();
        let c = |plan: &plan::Plan, to: &[std::path::PathBuf], r: &Runner| {
            let mut out = Report::default();
            let info = ModInfo { source: "gta6mods".into(), ..Default::default() };
            check(&Candidate { info: &info, plan, stage: &stage, targets: to, integrity: Integrity::Verified }, r, &Env::new(Some(r), None, &[], &[]), &mut out);
            out.findings.iter().any(|f| f.security && f.level == Level::Block && f.title == "Would replace part of the runner")
        };
        let file = plan::PlannedFile { src: "engine.dat".into(), root: Root::Runner, rel: "engine.dat".into(), size: 6, slot: None, keep_existing: false };
        let plan = plan::Plan { files: vec![file], ..Default::default() };
        assert!(c(&plan, &[dir.join("engine.dat")], &r));
        let own = t.path().join("own");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("engine.dat"), "older").unwrap();
        assert!(!c(&plan, &[own.join("engine.dat")], &runner::custom(&own).unwrap()));
    }

    #[test]
    fn a_mod_from_a_mod_site_installs_without_a_question() {
        let (t, exe) = runner::tests::fixture();
        let r = runner::inspect(&exe, None, None).unwrap();
        let stage = t.path().join("s");
        fs::create_dir_all(stage.join("mods/a")).unwrap();
        for f in ["mods/a.asi", "mods/a/model.xyz", "mods/a/unknown.bin", "tool.exe", "readme.txt"] {
            fs::write(stage.join(f), "MZ").unwrap();
        }
        let rep = |source: &str| run(&r, &stage, &ModInfo { source: source.into(), ..Default::default() });
        let site = rep("gta6mods");
        assert_eq!(site.verdict, compat::Verdict::Green, "{:#?}", site.findings);
        let says = |r: &Report| r.findings.iter().any(|f| f.title == "Not reviewed by anyone");
        assert!(!says(&site) && says(&rep("github")));
    }
}
