//! Works out where an extracted mod's files belong. It only reads the staging folder;
//! `compat` judges the result and `install` carries it out.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use anyhow::{Result, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    fsx, pe,
    policy::is_program,
    runner::{self, Runner, Slot},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Root {
    /// The folder holding the runner's exe.
    Runner,
    /// The native mod folder (`mods`, or the separate one from Settings).
    Native,
    /// The game's own folder. Only ever replaces an existing .rpf, with the user's consent.
    Game,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedFile {
    pub src: String,
    pub root: Root,
    pub rel: String,
    pub size: u64,
    /// Set when a loader picks the file up by itself, so it can be switched on and off.
    pub slot: Option<Slot>,
    /// A settings file VISE says must survive upgrades: only written when absent.
    pub keep_existing: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    #[default]
    Auto,
    Native,
    Plugin,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Needs {
    pub vise: bool,
    /// `(minimum version, where that was read)`.
    pub vise_min: Option<(String, String)>,
    pub vise_min_firm: bool,
    pub vicehook: bool,
    pub scripthook: bool,
    pub vfs: bool,
    pub luau: bool,
    /// Comes as a VISE package, which only a VISE that lists the feature loads.
    pub packages: bool,
    /// Game builds the author names, with where that was read.
    pub builds: Option<(Vec<String>, String)>,
    pub other_mods: Vec<String>,
    pub conflicts: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub files: Vec<PlannedFile>,
    /// Folders in the archive that are alternatives to each other.
    pub variants: Vec<String>,
    pub variant: Option<String>,
    /// Left out, with the reason.
    pub skipped: Vec<(String, String)>,
    /// Helper programs in the download that the mod runs beside the game and Palm leaves out.
    pub programs: Vec<String>,
    /// The user allows programs, so a mod's own are installed with it.
    #[serde(skip)]
    pub(crate) allowed: bool,
    /// Scripts of pages the mod shows in the game, as `web_files` finds them.
    #[serde(skip)]
    pub(crate) web: BTreeSet<String>,
    /// The download is a program as a whole. It has a folder of its own, and nothing of it goes into the game.
    pub alone: bool,
    pub problems: Vec<String>,
    pub needs: Needs,
    /// `vise` or `vicehook` when the download is that framework itself.
    pub framework: Option<String>,
    pub not_x64: Vec<String>,
    pub unreadable: Vec<String>,
    pub manifest_id: Option<String>,
    /// The mod brings ViceHook, but a copy is already in place and is used instead.
    /// Holds whether the two are identical.
    pub shared_hook: Option<bool>,
    /// Files another mod already brought, identical, so this one uses those.
    pub shared: Vec<String>,
    /// The game's own archives this mod would replace.
    pub game: Vec<String>,
    pub replace_game: Option<bool>,
    /// Why archives in the download cannot be placed: a title and what to do.
    pub game_problem: Option<(String, String)>,
    /// Folders of textures and models the user can leave out.
    pub parts: Vec<Part>,
    /// The folders the user left out, also those this version does not have.
    pub left_out: Vec<String>,
    /// The mod is there and has files this download lacks, so this can go on top of it.
    pub can_add: bool,
    /// The user's answer: put it on top and keep the other files, or replace the whole mod.
    pub add: Option<bool>,
    /// The download says or shows that it is only a fix. Names the file with the whole mod, where known.
    pub fix: Option<String>,
}

/// One folder below mods/stream or mods/textures.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub dir: String,
    pub files: usize,
    pub size: u64,
    pub left: bool,
    /// Was not there when the user last chose.
    pub new: bool,
}

const STREAM: &[&str] = &["zft", "zdr", "ztd", "zcd", "zdd", "zbn", "zmap", "ztyp", "zmt"];
const PROGRAMS: &[&str] = &["exe", "msi", "bat", "cmd", "ps1", "sh", "py", "vbs", "js", "com", "scr", "reg", "lnk", "vbe", "jse", "wsf", "hta", "jar"];
/// System libraries a mod might ship as a stand-in loader.
const PROXIES: &[&str] = &[
    "xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll", "dinput8.dll", "dxgi.dll", "d3d12.dll", "d3d11.dll",
    "winmm.dll", "version.dll", "winhttp.dll", "dsound.dll",
];
const SOURCE: &[&str] = &["c", "cc", "cpp", "h", "hpp", "rs", "cs", "cmake", "gitignore", "gitattributes", "yml", "lib", "pdb"];
const SIDE_DIRS: &[&str] = &[
    "source", "src", "sdk", "docs", "doc", ".github", "tests", "test", "examples", "licenses", "screenshots", "tools",
    "installer", "__macosx", ".git",
];

/// A file named like a system library, in lower case.
pub fn stand_in(name: &str) -> bool {
    PROXIES.contains(&name) || name.ends_with("_proxy.dll")
}

/// A script or a stand-in library: left out of every mod, except beside a program the user allowed.
pub fn left_out(file: &str) -> bool {
    PROGRAMS.contains(&ext(file).as_str()) || stand_in(&base(file))
}

fn ext(p: &str) -> String {
    p.rsplit('/').next().unwrap_or(p).rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}
fn base(p: &str) -> String {
    p.rsplit('/').next().unwrap_or(p).to_ascii_lowercase()
}
fn parent(p: &str) -> &str {
    p.rsplit_once('/').map_or("", |(d, _)| d)
}
/// The part of `p` below folder `dir`, where `""` is the archive's top.
fn under<'a>(p: &'a str, dir: &str) -> Option<&'a str> {
    if dir.is_empty() { Some(p) } else { p.strip_prefix(dir)?.strip_prefix('/') }
}
fn in_side_dir(p: &str) -> bool {
    parent(p).split('/').any(|d| SIDE_DIRS.contains(&d.to_ascii_lowercase().as_str()))
}
fn is_paperwork(p: &str) -> bool {
    let b = base(p);
    let stem = b.split(['.', '-', '_']).next().unwrap_or_default();
    ext(p) == "md"
        || b.ends_with("sums.txt")
        || ["readme", "license", "licence", "licenses", "notice", "notices", "changelog", "install", "credits", "channel", "version", "third"]
            .contains(&stem)
}
/// Text for the reader that no mod needs to work, in whatever folder it lies.
pub fn is_paper(p: &str) -> bool {
    is_paperwork(p) && ["md", "txt", "rst", "html", "pdf", ""].contains(&ext(p).as_str())
}
/// Parts of VISE that some mods pack along. Mixing them with the installed VISE breaks it.
fn is_vise_part(p: &str) -> bool {
    let b = base(p);
    b == "vise_core.dll" || (b.starts_with("vise-") && b.ends_with(".asi"))
}
/// VISE's own release adds nothing but its `vise-` plugins and an examples folder.
fn is_vise_release(files: &[String], root: &str) -> bool {
    let rels: Vec<String> = files.iter().filter_map(|f| under(f, root)).map(str::to_ascii_lowercase).collect();
    files.iter().all(|f| under(f, root).is_some() || !loadable(f))
        && rels.iter().any(|r| r == "vise_core.dll")
        && rels.iter().any(|r| r == "sha256sums.txt")
        && !rels.iter().any(|r| {
            (parent(r) == "plugins" && ext(r) == "asi" && !is_vise_part(r)) || (parent(r) == "scripts" && ext(r) == "luau")
        })
}
fn loadable(p: &str) -> bool {
    matches!(ext(p).as_str(), "asi" | "dll" | "luau")
}

/// How to install a mod's own programs. Given only while the user allows mods that bring some.
#[derive(Clone, Copy)]
pub struct Programs<'a> {
    /// The mod's folder below `programs`, for what has no place among the game's mods.
    pub dir: &'a str,
    /// The mod is known to be a program as a whole, whatever else its download holds.
    pub alone: bool,
}

/// The name of a mod's folder for programs: the same for every version of it.
pub fn program_dir(uid: &str) -> String {
    let id = uid.split_once(':').map_or(uid, |(_, id)| id);
    let name: Vec<&str> = id.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).collect();
    format!("mod-{}", name.join("-").to_lowercase())
}

pub fn build(stage: &Path, r: &Runner, variant: Option<&str>, place: Place, own: Option<Programs>) -> Result<Plan> {
    let files = fsx::walk(stage)?;
    ensure!(!files.is_empty(), "The archive is empty");
    let mut plan = Plan { allowed: own.is_some(), web: web_files(&files), ..Default::default() };
    read_manifest(stage, &files, &mut plan);

    if let Some(root) = files.iter().find(|f| base(f) == "vise-bundle.json").map(|f| parent(f).to_string())
        && is_vise_release(&files, &root)
    {
        vise_bundle(stage, &files, &root, r, &mut plan)?;
        return Ok(plan);
    }
    if let Some(own) = own.filter(|o| place == Place::Auto && files.iter().any(|f| is_program(f)) && (o.alone || no_mod(stage, &files))) {
        plan.alone = true;
        for f in &files {
            push(stage, &mut plan, f, Root::Runner, program_path(own.dir, &files, f), None);
        }
        return Ok(plan);
    }

    let packed = packages(stage, &files, r, variant, &mut plan);
    // Folder roots that already follow the runner's layout: <root>/{mods,plugins,scripts}/...
    let mut roots: BTreeSet<String> = BTreeSet::new();
    for f in files.iter().filter(|f| !in_side_dir(f) && !is_vise_part(f) && (loadable(f) || STREAM.contains(&ext(f).as_str()) || ext(f) == "meta")) {
        let parts: Vec<_> = f.split('/').collect();
        let hit = parts[..parts.len() - 1]
            .iter()
            .position(|d| ["mods", "plugins", "scripts"].contains(&d.to_ascii_lowercase().as_str()));
        if let Some(i) = hit {
            roots.insert(parts[..i].join("/"));
        }
    }

    if packed {
        // Placed as they are.
    } else if !roots.is_empty() {
        // Some mods keep their own plugin inside the copy of VISE they pack. That folder
        // completes the mod; it is not another version to choose.
        let packs_vise = |root: &String| files.iter().any(|f| under(f, root).is_some_and(|s| s.eq_ignore_ascii_case("vise_core.dll")));
        let (mut packed, mut main): (Vec<String>, Vec<String>) = roots.into_iter().partition(packs_vise);
        if main.is_empty() {
            std::mem::swap(&mut packed, &mut main);
        }
        if let Some(root) = choose(main, Some(r), variant, &mut plan) {
            for root in std::iter::once(&root).chain(&packed) {
                // What the scripts beside those folders say, to know which files they load.
                let beside: String = files.iter().filter(|f| ext(f) == "luau" && parent(f) == root).filter_map(|f| fs::read_to_string(stage.join(f)).ok()).collect();
                for f in &files {
                    let own = |rel: &str| files.iter().any(|o| under(o, root).is_some_and(|o| o.eq_ignore_ascii_case(&format!("scripts/{rel}"))));
                    if under(f, root).is_some_and(|rel| script_beside(rel, &beside) && !own(rel)) && !refuse(f, &mut plan) {
                        script(stage, f, under(f, root).unwrap_or(f), r, &mut plan);
                        continue;
                    }
                    laid_out(stage, f, root, r, &mut plan);
                }
                named_folders(stage, &files, root, r, &mut plan);
            }
            let Plan { files: placed, skipped, .. } = &mut plan;
            skipped.retain(|(s, _)| !placed.iter().any(|p| p.src == *s));
            skipped.sort();
            skipped.dedup();
        }
    } else {
        loose(stage, &files, r, variant, place, &mut plan)?;
    }
    if let Some(own) = own.filter(|_| plan.framework.is_none() && (plan.variants.is_empty() || plan.variant.is_some())) {
        beside(stage, &files, own.dir, &mut plan);
    }
    plan.programs = helper_programs(&files);
    let Plan { files: placed, programs, .. } = &mut plan;
    programs.retain(|p| !placed.iter().any(|f| f.src.rsplit('/').next() == Some(p.as_str())));

    if plan.files.is_empty() && plan.variants.is_empty() && plan.problems.is_empty() {
        plan.problems.push(if files.iter().any(|f| ext(f) == "rpf" && !in_side_dir(f)) {
            return Ok(plan); // `game_archives` decides
        } else if files.iter().any(|f| ["exe", "msi", "cmd", "bat"].contains(&ext(f).as_str())) {
            "This download only holds an installer program. Palm never runs files from a mod. Open the mod's page and follow its author's steps.".into()
        } else {
            "Palm found nothing your runner or VISE can load in this download.".into()
        });
    }
    inspect_libraries(stage, &mut plan);
    read_docs(stage, &files, &mut plan);
    Ok(plan)
}

/// The rules VISE has for a package's name. It becomes a folder, so nothing else may pass.
fn package_id(id: &str) -> bool {
    let low = id.to_ascii_lowercase();
    let stem = low.split('.').next().unwrap_or_default();
    let device = ["con", "prn", "aux", "nul"].contains(&stem) || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    (1..=64).contains(&id.len())
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && !id.ends_with('.')
        && !id.contains("..")
        && !["lib", "examples"].contains(&low.as_str())
        && !device
}

/// Mods made as VISE packages: every folder with a `vise.mod.json` goes to `packages/<id>` as it is. Taken apart
/// they do not work, because their scripts find their own files only there. False when there is none.
fn packages(stage: &Path, files: &[String], r: &Runner, variant: Option<&str>, plan: &mut Plan) -> bool {
    let mut all: Vec<(String, String)> = Vec::new();
    let mut bad = false;
    for f in files.iter().filter(|f| base(f) == runner::PACKAGE && !in_side_dir(f)) {
        let text = fs::read_to_string(stage.join(f)).unwrap_or_default();
        let m: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
        match m["id"].as_str().filter(|id| m["schema"] == "vise.mod.v1" && package_id(id)) {
            Some(id) => all.push((parent(f).to_string(), id.to_string())),
            None => bad = true,
        }
    }
    if all.is_empty() {
        if bad {
            plan.problems.push("The mod's vise.mod.json is not valid, so VISE would not load it. Tell the mod's author.".into());
        }
        return bad;
    }
    // The same package twice: versions to choose from.
    if all.iter().any(|(d, id)| all.iter().any(|(o, x)| o != d && x.eq_ignore_ascii_case(id))) {
        let Some(root) = choose(all.iter().map(|(d, _)| d.clone()).collect(), Some(r), variant, plan) else { return true };
        all.retain(|(d, _)| *d == root);
    }
    let home = runner::packages_beside(r.vise.as_ref().map_or("scripts", |v| v.scripts.as_str()));
    // Beside the `packages` folder a mod may have files for the other folders.
    let beside: BTreeSet<String> = all.iter().map(|(d, _)| parent(d)).filter(|p| base(p) == "packages").map(|p| parent(p).to_string()).collect();
    for f in files {
        let Some((rel, id)) = all.iter().find_map(|(d, id)| Some((under(f, d)?, id))) else {
            if let Some(root) = beside.iter().find(|b| under(f, b).is_some()) {
                laid_out(stage, f, root, r, plan);
            }
            continue;
        };
        if refuse(f, plan) || (is_paperwork(f) && !rel.contains('/')) {
            continue;
        }
        // The manifest stands for the whole folder: with it the package is switched on and off.
        let slot = rel.eq_ignore_ascii_case(runner::PACKAGE).then_some(Slot::Plugin);
        push(stage, plan, f, Root::Runner, format!("{home}/{id}/{rel}"), slot);
        let top = rel.split('/').next().unwrap_or_default().to_ascii_lowercase();
        plan.needs.luau |= ext(f) == "luau";
        plan.needs.vfs |= ["stream", "patches", "overrides", "ranges"].contains(&top.as_str());
    }
    plan.needs.vise = true;
    plan.needs.packages = true;
    true
}

/// The folder a file can be left out with: up to two levels below mods/stream or mods/textures. It depends on
/// that file alone, so a choice still fits when an update adds folders. Code always stays.
fn part_of(f: &PlannedFile) -> Option<String> {
    let rel = match f.root {
        Root::Native => f.rel.as_str(),
        Root::Runner => f.rel.split_once('/').filter(|(top, _)| top.eq_ignore_ascii_case("mods"))?.1,
        Root::Game => return None,
    };
    if f.slot.is_some() || loadable(rel) || left_out(rel) || is_program(rel) || ext(rel) == "lua" {
        return None;
    }
    let dirs: Vec<&str> = parent(rel).split('/').collect();
    let data = ["stream", "textures"].iter().any(|d| dirs[0].eq_ignore_ascii_case(d));
    (data && dirs.len() > 1).then(|| format!("mods/{}", dirs[..dirs.len().min(3)].join("/")))
}

/// Take the folders in `wanted` out of the plan. `known`: the folders there were when the user chose them.
pub fn leave_out(plan: &mut Plan, wanted: &[String], known: &[String]) {
    if plan.framework.is_some() || plan.alone {
        return;
    }
    let has = |list: &[String], dir: &str| list.iter().any(|w| w.eq_ignore_ascii_case(dir));
    let mut parts: BTreeMap<String, Part> = BTreeMap::new();
    plan.files.retain(|f| {
        let Some(dir) = part_of(f) else { return true };
        let left = has(wanted, &dir);
        let new = !left && !known.is_empty() && !has(known, &dir);
        let p = parts.entry(dir.to_lowercase()).or_insert(Part { dir, left, new, ..Default::default() });
        p.files += 1;
        p.size += f.size;
        !left
    });
    plan.parts = parts.into_values().collect();
    plan.left_out = wanted.to_vec();
    if !plan.parts.iter().any(|p| p.left) {
        return;
    }
    // Only these files needed VISE's file overrides, and without code nothing else needs VISE.
    if plan.needs.vfs && !plan.files.iter().any(|f| f.root == Root::Runner && f.rel.to_ascii_lowercase().starts_with("mods/")) {
        plan.needs.vfs = false;
        plan.needs.vise &= plan.files.iter().any(|f| loadable(&f.rel));
    }
    if plan.files.is_empty() && plan.game.is_empty() && plan.game_problem.is_none() {
        plan.game_problem = Some(("Nothing left to install".into(), "You left out every part of this mod. Choose at least one.".into()));
    }
}

/// Match .rpf files in the download to the game's own archives. They are placed only once
/// the user has said yes (`replace`), because this changes the game itself.
pub fn game_archives(plan: &mut Plan, stage: &Path, game: Option<&Path>, wanted: Option<&str>, replace: Option<bool>) -> Result<()> {
    if plan.framework.is_some() || plan.alone || (!plan.variants.is_empty() && plan.variant.is_none()) {
        return Ok(());
    }
    // Inside a `mods` folder a loader reads the archive itself, so the game stays as it is.
    let for_loader = |f: &str| parent(f).split('/').any(|d| ["mods", "plugins", "scripts", "packages"].contains(&d.to_ascii_lowercase().as_str()));
    let mut found: Vec<String> =
        fsx::walk(stage)?.into_iter().filter(|f| ext(f) == "rpf" && !in_side_dir(f) && !for_loader(f)).collect();
    if let Some(v) = &plan.variant {
        found.retain(|f| under(f, v).is_some() || !plan.variants.iter().any(|o| under(f, o).is_some()));
    }
    if found.is_empty() {
        return Ok(());
    }
    let own: Vec<String> = match game {
        Some(g) => fsx::walk(g)?.into_iter().filter(|f| ext(f) == "rpf").collect(),
        None => vec![],
    };
    let mut hits: Vec<(String, String)> = Vec::new();
    let mut lost = Vec::new();
    for f in found {
        match same_archive(&f, &own) {
            Some(g) => hits.push((f, g)),
            None => lost.push(f),
        }
    }
    // The same archive in several folders means alternatives, such as "High" and "Low".
    let twice = |g: &String| hits.iter().filter(|(_, o)| o == g).count() > 1;
    if hits.iter().any(|(_, g)| twice(g)) {
        let dirs: BTreeSet<String> = hits.iter().filter(|(_, g)| twice(g)).map(|(f, _)| parent(f).to_string()).collect();
        let Some(dir) = choose(dirs.iter().cloned().collect(), None, wanted, plan) else { return Ok(()) };
        hits.retain(|(f, _)| parent(f) == dir || !dirs.contains(parent(f)));
    }
    plan.files.retain(|p| !hits.iter().any(|(f, _)| *f == p.src));
    if hits.is_empty() {
        let placed = |f: &String| plan.files.iter().any(|p| p.src == *f);
        lost.retain(|f| !placed(f));
        if !lost.is_empty() {
            plan.game_problem = Some(if game.is_none() {
                ("Set your game folder first".into(), "This mod replaces the game's own archives, and Palm does not know where your game is. Set the game folder in Settings.".into())
            } else {
                ("No matching game file".into(), format!("Your game has no file that matches {}, so Palm cannot tell where it belongs. Check the mod's page.", lost.join(", ")))
            });
        }
        return Ok(());
    }
    plan.game = hits.iter().map(|(_, g)| g.clone()).collect();
    plan.replace_game = replace;
    for (f, g) in hits {
        if replace == Some(true) {
            push(stage, plan, &f, Root::Game, g, None);
        } else {
            plan.skipped.push((f, "Would replace one of the game's own archives.".into()));
        }
    }
    Ok(())
}

/// The game archive with the same name and the longest matching folder path. A tie is no match.
fn same_archive(f: &str, own: &[String]) -> Option<String> {
    let shared = |g: &str| f.rsplit('/').zip(g.rsplit('/')).take_while(|(a, b)| a.eq_ignore_ascii_case(b)).count();
    let best = own.iter().map(|g| shared(g)).max().filter(|n| *n > 0)?;
    let mut at = own.iter().filter(|g| shared(g) == best);
    at.next().filter(|_| at.next().is_none()).cloned()
}

/// One alternative: use it. Several: take the user's choice, else the one naming the runner:
/// LMB, Suspect, Vodka Continued or Tequila when that is the runner, otherwise Vodka, which the others are built on.
fn choose(options: Vec<String>, r: Option<&Runner>, wanted: Option<&str>, plan: &mut Plan) -> Option<String> {
    if options.len() == 1 {
        return options.into_iter().next();
    }
    let own = options.iter().filter(|o| r.is_some_and(|r| runner::names_own(&r.name, o))).cloned().collect::<Vec<_>>();
    let vodka = options.iter().filter(|o| o.to_ascii_lowercase().contains("vodka") && !runner::names_own(runner::CONTINUED, o)).cloned().collect::<Vec<_>>();
    let named = if own.is_empty() { vodka } else { own };
    let pick = wanted
        .and_then(|w| options.iter().find(|o| *o == w).cloned())
        .or_else(|| (named.len() == 1).then(|| named[0].clone()));
    plan.variants = options;
    plan.variant = pick.clone();
    pick
}

fn push(stage: &Path, plan: &mut Plan, src: &str, root: Root, rel: String, slot: Option<Slot>) {
    let size = fs::metadata(stage.join(src)).map(|m| m.len()).unwrap_or(0);
    plan.files.push(PlannedFile { src: src.into(), root, rel, size, slot, keep_existing: false });
}

const SETUP: &str = "A setup program. Palm puts the mod's files in place itself, so it is not needed.";

/// Installers go by any name with one of these in it, such as ExtendedShops-Setup-1.2.1.exe.
pub(crate) fn is_setup(f: &str) -> bool {
    is_program(f) && ["setup", "install", "unins", "redist", "dotnet"].iter().any(|p| base(f).contains(p))
}

/// Nothing in here is for the game: the download is a program with what it needs.
pub(crate) fn no_mod(stage: &Path, files: &[String]) -> bool {
    !files.iter().filter(|f| !in_side_dir(f)).any(|f| match ext(f).as_str() {
        "asi" | "luau" | "rpf" | "meta" => true,
        // A program brings libraries too. One for the game lies in a loader's folder or names a loader.
        "dll" => {
            let dir = parent(f).rsplit('/').next().unwrap_or_default().to_ascii_lowercase();
            let lib = pe::inspect(&stage.join(f)).unwrap_or_default();
            ["mods", "plugins", "scripts"].contains(&dir.as_str())
                || base(f) == "vicehook.dll"
                || lib.exports("vise_plugin_init")
                || lib.imports_from("vicehook.dll")
                || lib.imports.iter().any(|i| i.to_ascii_lowercase().starts_with("scripthook"))
        }
        e => STREAM.contains(&e),
    })
}

/// Where a file goes in the mod's own folder. A single top folder is left out: it often carries the
/// version, and the program would lose its settings with every update.
fn program_path(dir: &str, files: &[String], f: &str) -> String {
    let top = f.split_once('/').map(|(t, _)| t).filter(|t| files.iter().all(|o| under(o, t).is_some()));
    format!("programs/{dir}/{}", top.and_then(|t| under(f, t)).unwrap_or(f))
}

/// A mod's own programs that lie outside its folders for the game, each with the files around it.
fn beside(stage: &Path, files: &[String], dir: &str, plan: &mut Plan) {
    let free: Vec<&String> = files
        .iter()
        .filter(|f| !plan.files.iter().any(|p| p.src == **f))
        .filter(|f| plan.variant.as_ref().is_none_or(|v| under(f, v).is_some() || !plan.variants.iter().any(|o| under(f, o).is_some())))
        .collect();
    let homes: BTreeSet<&str> = free.iter().filter(|f| is_program(f) && !is_setup(f)).map(|f| parent(f)).collect();
    let for_game = |f: &str| {
        parent(f).split('/').any(|d| ["mods", "plugins", "scripts"].contains(&d.to_ascii_lowercase().as_str()))
            || ["asi", "luau", "rpf"].contains(&ext(f).as_str())
            || is_vise_part(f)
            || PROXIES.contains(&base(f).as_str())
    };
    for f in free {
        if is_setup(f) {
            plan.skipped.push((f.clone(), SETUP.into()));
        } else if !for_game(f) && homes.iter().any(|h| under(f, h).is_some_and(|rel| !in_side_dir(rel))) {
            push(stage, plan, f, Root::Runner, program_path(dir, files, f), None);
        }
    }
    let Plan { files: placed, skipped, .. } = plan;
    skipped.retain(|(s, _)| !placed.iter().any(|p| p.src == *s));
    skipped.sort();
    skipped.dedup_by(|a, b| a.0 == b.0);
}

/// The `.js` files of web pages a mod shows in the game, such as an app on the phone. Only those in the mod's own
/// folder below `mods`, `plugins`, `scripts` or `packages`, and only when that folder holds a page too.
pub fn web_files(files: &[String]) -> BTreeSet<String> {
    let home = |f: &str| {
        let dirs: Vec<&str> = parent(f).split('/').collect();
        let i = dirs.iter().position(|d| ["mods", "plugins", "scripts", "packages"].contains(&d.to_ascii_lowercase().as_str()))?;
        (dirs.len() > i + 1).then(|| dirs[..i + 2].join("/").to_ascii_lowercase())
    };
    let pages: BTreeSet<String> = files.iter().filter(|f| ext(f) == "html" && !is_paper(f)).filter_map(|f| home(f)).collect();
    files.iter().filter(|f| ext(f) == "js" && home(f).is_some_and(|h| pages.contains(&h))).cloned().collect()
}

fn refuse(f: &str, plan: &mut Plan) -> bool {
    let own = plan.allowed && plan.framework.is_none() && is_program(f);
    if own && is_setup(f) {
        plan.skipped.push((f.into(), SETUP.into()));
        return true;
    }
    if !own && PROGRAMS.contains(&ext(f).as_str()) && !plan.web.contains(f) {
        plan.skipped.push((f.into(), "Program or script. Palm does not install or run these.".into()));
        return true;
    }
    if SOURCE.contains(&ext(f).as_str()) {
        plan.skipped.push((f.into(), "Source code, not part of the mod itself.".into()));
        return true;
    }
    if is_vise_part(f) {
        plan.skipped.push((f.into(), "Part of VISE. Palm installs VISE separately, so versions do not mix.".into()));
        plan.needs.vise = true;
        return true;
    }
    if stand_in(&base(f)) {
        plan.skipped.push((f.into(), "Stand-in system library. It would replace the loader your runner uses.".into()));
        return true;
    }
    false
}

/// A script that lies beside the `plugins` or `mods` folder instead of in `scripts`, or a file in a folder there
/// that such a script loads by this path, such as `fonts/bold.ttf`. Only VISE runs scripts, so there is one place for them.
fn script_beside(rel: &str, beside: &str) -> bool {
    match rel.split_once('/') {
        None => ext(rel) == "luau",
        Some((top, _)) => !["mods", "plugins", "scripts"].contains(&top.to_ascii_lowercase().as_str()) && !in_side_dir(rel) && !loadable(rel) && beside.contains(rel),
    }
}

/// Folders beside `plugins` that a plugin there names as a path, such as `menu-sounds` for MenuSounds.asi. It looks
/// for them beside its own folder. A folder no plugin names, such as pictures for the reader, stays out.
fn named_folders(stage: &Path, files: &[String], root: &str, r: &Runner, plan: &mut Plan) {
    let mut free: BTreeMap<&str, Vec<(&String, &str)>> = BTreeMap::new();
    for f in files {
        let Some(rel) = under(f, root).filter(|rel| !in_side_dir(rel) && !loadable(rel) && !is_paper(rel)) else { continue };
        let Some((top, _)) = rel.split_once('/').filter(|(t, _)| !["mods", "plugins", "scripts"].contains(&t.to_ascii_lowercase().as_str())) else { continue };
        if !plan.files.iter().any(|p| p.src == *f) {
            free.entry(top).or_default().push((f, rel));
        }
    }
    if free.is_empty() {
        return;
    }
    let plugins: Vec<Vec<u8>> = plan.files.iter().filter(|p| p.slot == Some(Slot::Plugin) && under(&p.src, root).is_some()).filter_map(|p| fs::read(stage.join(&p.src)).ok()).collect();
    let home = r.vise.as_ref().map_or("", |v| parent(&v.plugins));
    for (top, inside) in free {
        let names = ["\\", "/"].iter().flat_map(|c| [format!("{c}{top}"), format!("{top}{c}")]);
        let forms: Vec<Vec<u8>> = names.flat_map(|n| [n.encode_utf16().flat_map(u16::to_le_bytes).collect(), n.into_bytes()]).collect();
        if !plugins.iter().any(|b| forms.iter().any(|n| b.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n)))) {
            continue;
        }
        for (f, rel) in inside {
            if !refuse(f, plan) {
                push(stage, plan, f, Root::Runner, if home.is_empty() { rel.into() } else { format!("{home}/{rel}") }, None);
            }
        }
    }
}

/// Place a file in VISE's scripts folder.
fn script(stage: &Path, f: &str, rest: &str, r: &Runner, plan: &mut Plan) {
    let slot = (!rest.contains('/') && ext(f) == "luau").then_some(Slot::Script);
    let dir = r.vise.as_ref().map_or("scripts", |v| v.scripts.as_str());
    push(stage, plan, f, Root::Runner, format!("{dir}/{rest}"), slot);
    plan.needs.vise = true;
    plan.needs.luau |= ext(f) == "luau";
}

/// Map one file of an archive that already has `mods`, `plugins` or `scripts` folders.
fn laid_out(stage: &Path, f: &str, root: &str, r: &Runner, plan: &mut Plan) {
    let Some(rel) = under(f, root) else { return };
    let Some((top, rest)) = rel.split_once('/') else {
        if loadable(f) {
            plan.skipped.push((f.into(), "Outside the mod's own folders.".into()));
        }
        return;
    };
    let top = top.to_ascii_lowercase();
    if !["mods", "plugins", "scripts"].contains(&top.as_str()) {
        if loadable(f) && !in_side_dir(f) {
            plan.skipped.push((f.into(), "Outside the mod's own folders.".into()));
        }
        return;
    }
    if refuse(f, plan) || (is_paperwork(f) && !rest.contains('/')) {
        return;
    }
    let direct = !rest.contains('/');
    match top.as_str() {
        "plugins" => {
            let slot = (direct && ext(f) == "asi").then_some(Slot::Plugin);
            push(stage, plan, f, Root::Runner, format!("{}/{rest}", r.vise.as_ref().map_or("plugins", |v| v.plugins.as_str())), slot);
            plan.needs.vise = true;
        }
        "scripts" => script(stage, f, rest, r, plan),
        _ => {
            let first = rest.split('/').next().unwrap_or_default().to_ascii_lowercase();
            if !direct && ["stream", "common", "platform", "g"].contains(&first.as_str()) {
                // VISE's file overrides always live beside the runner, not in a separate folder.
                push(stage, plan, f, Root::Runner, format!("mods/{rest}"), None);
                plan.needs.vise = true;
                plan.needs.vfs = true;
            } else {
                let slot = (direct && matches!(ext(f).as_str(), "asi" | "dll")).then_some(Slot::Native);
                push(stage, plan, f, Root::Native, rest.to_string(), slot);
            }
        }
    }
}

/// Archives (or single files) without a layout: place each library by what it links to.
fn loose(stage: &Path, files: &[String], r: &Runner, variant: Option<&str>, place: Place, plan: &mut Plan) -> Result<()> {
    let usable: Vec<&String> = files.iter().filter(|f| !in_side_dir(f)).collect();
    let mut dirs: BTreeSet<String> = usable.iter().filter(|f| loadable(f)).map(|f| parent(f).to_string()).collect();
    // A folder below another one that has loadable files is part of it, not an alternative.
    let all = dirs.clone();
    dirs.retain(|d| !all.iter().any(|o| o != d && under(d, o).is_some()));

    if dirs.is_empty() {
        for f in usable.iter().filter(|f| STREAM.contains(&ext(f).as_str())) {
            push(stage, plan, f, Root::Runner, format!("mods/stream/{f}"), None);
            plan.needs.vise = true;
            plan.needs.vfs = true;
        }
        return Ok(());
    }
    // ViceHook's own release packs tools in folders beside the loader. The folder with ViceHook.dll
    // is the release; the others are not versions to choose from.
    let hosts: Vec<String> = dirs.iter().filter(|d| usable.iter().any(|f| parent(f) == d.as_str() && base(f) == "vicehook.dll")).cloned().collect();
    if hosts.len() == 1 && dirs.len() > 1 {
        dirs = hosts.into_iter().collect();
    }
    let Some(dir) = choose(dirs.into_iter().collect(), Some(r), variant, plan) else { return Ok(()) };

    // Libraries in one folder travel together: a plugin finds its helper DLLs beside it.
    let libs: Vec<_> = usable
        .iter()
        .filter(|f| parent(f) == dir && matches!(ext(f).as_str(), "asi" | "dll"))
        .map(|f| (base(f), pe::inspect(&stage.join(f)).unwrap_or_default()))
        .collect();
    let has_host = libs.iter().any(|(n, _)| n == "vicehook.dll");
    let is_vise = libs.iter().any(|(_, p)| p.exports("vise_plugin_init"));
    let wants_hook = libs.iter().any(|(_, p)| p.imports_from("vicehook.dll"));
    let vise_hosts_hook = !has_host && !r.vicehook_native && r.vise.as_ref().is_some_and(|v| v.has_vicehook);
    let as_plugin = match place {
        Place::Native => false,
        Place::Plugin => true,
        Place::Auto => is_vise || (wants_hook && vise_hosts_hook),
    };
    if has_host && libs.iter().all(|(n, _)| n.starts_with("vice")) {
        plan.framework = Some("vicehook".into());
    }
    let (plugins, scripts) =
        r.vise.as_ref().map_or(("plugins".into(), "scripts".into()), |v| (v.plugins.clone(), v.scripts.clone()));
    let has_lib = !libs.is_empty();
    for f in usable {
        let Some(rel) = under(f, &dir) else { continue };
        if refuse(f, plan) {
            continue;
        }
        if is_paperwork(f) && !rel.contains('/') {
            continue;
        }
        let direct = !rel.contains('/');
        if ext(f) == "luau" || !has_lib {
            let slot = (direct && ext(f) == "luau").then_some(Slot::Script);
            push(stage, plan, f, Root::Runner, format!("{scripts}/{rel}"), slot);
            plan.needs.vise = true;
            plan.needs.luau = true;
        } else if as_plugin {
            let slot = (direct && ext(f) == "asi").then_some(Slot::Plugin);
            push(stage, plan, f, Root::Runner, format!("{plugins}/{rel}"), slot);
            plan.needs.vise = true;
        } else {
            let slot = (direct && matches!(ext(f).as_str(), "asi" | "dll")).then_some(Slot::Native);
            push(stage, plan, f, Root::Native, rel.to_string(), slot);
        }
    }
    Ok(())
}

/// VISE's own release, following its launcher integration guide: check SHA256SUMS, strip
/// the single top folder, keep user settings. Its .cmd installer is never run.
fn vise_bundle(stage: &Path, files: &[String], root: &str, r: &Runner, plan: &mut Plan) -> Result<()> {
    plan.framework = Some("vise".into());
    let at = |rel: &str| if root.is_empty() { rel.to_string() } else { format!("{root}/{rel}") };
    let bundle: Value = fsx::read_json(&stage.join(at("vise-bundle.json")))?;
    ensure!(bundle["schema"] == "vise.bundle_manifest.v1", "Unknown VISE bundle format");
    if bundle["platform"] != "windows-x64" {
        plan.problems.push("This VISE download is not for Windows.".into());
        return Ok(());
    }
    // VISE-Kelvaroq: a script hook for the Kelvaroq runner, with no xinput1_4.dll that Vodka or Shadder would load.
    if bundle["entry_hook"].is_string() && bundle["entry_proxy"].is_null() {
        plan.problems.push("This VISE download is for the Kelvaroq runner. The other runners need VISE-Runner-Bundle.".into());
        return Ok(());
    }
    if let Some(b) = bundle["target_build"].as_str() {
        plan.needs.builds = Some((vec![b.into()], "VISE's bundle file".into()));
    }
    let sums = fs::read_to_string(stage.join(at("SHA256SUMS.txt"))).unwrap_or_default();
    ensure!(!sums.trim().is_empty(), "VISE's SHA256SUMS.txt is missing, so the bundle cannot be checked");
    let mut listed = BTreeSet::new();
    for line in sums.lines().filter(|l| !l.trim().is_empty()) {
        let (hash, name) = line.split_once(char::is_whitespace).unwrap_or_default();
        let name = fsx::safe_rel(name.trim().trim_start_matches('*'))?;
        let real = fsx::sha256_file(&stage.join(at(&name)))?;
        if !real.eq_ignore_ascii_case(hash) {
            return Err(anyhow::anyhow!("{name} does not match VISE's own checksum").context(fsx::TOUCHED));
        }
        listed.insert(name.to_ascii_lowercase());
    }
    let keep: Vec<String> = bundle["preserved_user_files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let off = r.dir.join("xinput1_4.dll.off").exists() && !r.dir.join("xinput1_4.dll").exists();
    for f in files {
        let Some(rel) = under(f, root) else { continue };
        let low = rel.to_ascii_lowercase();
        let top = low.split('/').next().unwrap_or_default();
        let wanted = matches!(top, "profiles" | "plugins" | "scripts" | "mods")
            || ["xinput1_4.dll", "vise_core.dll", "vicehook.dll", "vise.ini", "vise-bundle.json"].contains(&low.as_str());
        if !wanted || PROGRAMS.contains(&ext(f).as_str()) {
            continue;
        }
        ensure!(listed.contains(&low), "{rel} is not covered by VISE's checksum list");
        // Upgrading while VISE is switched off must not switch it back on.
        // Nor may it switch a plugin of VISE back on that the user parked, such as its menu.
        let forms = if top == "plugins" { runner::plugin_forms(Path::new(rel)) } else { vec![] };
        let parked = forms.iter().skip(1).find(|p| r.dir.join(p).is_file()).map(|p| p.to_string_lossy().replace('\\', "/"));
        let dest = if low == "xinput1_4.dll" && off {
            "xinput1_4.dll.off".into()
        } else if low == "plugins/vise-mnk.asi" && crate::runnerkeys::lmb_kbm(r) {
            // Beside LMB's own keyboard and mouse support it doubles input, and LMB warns. Off the way LMB does it.
            parked.unwrap_or_else(|| format!("{rel}.disabled"))
        } else if let Some(p) = parked.filter(|_| !r.dir.join(rel).exists()) {
            p
        } else {
            rel.to_string()
        };
        push(stage, plan, f, Root::Runner, dest, None);
        let last = plan.files.last_mut().expect("just pushed");
        last.keep_existing = top == "mods" || keep.iter().any(|k| low == *k || (k.ends_with('/') && low.starts_with(k)));
    }
    Ok(())
}

/// Keystone's `mod.json`, or GTA6-Mods.io's `6mods.json`.
fn read_manifest(stage: &Path, files: &[String], plan: &mut Plan) {
    read_6mods(stage, files, plan);
    let Some(f) = files.iter().filter(|f| base(f) == "mod.json" && !in_side_dir(f)).min_by_key(|f| f.len()) else { return };
    let Ok(m) = fsx::read_json::<Value>(&stage.join(f)) else { return };
    if m["spec"] != 1 {
        return;
    }
    let from = "the mod's mod.json".to_string();
    plan.manifest_id = m["id"].as_str().map(str::to_owned);
    let list = |v: &Value| -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|b| b.as_str().map(str::to_owned)).collect() };
    let builds = list(&m["builds"]);
    if !builds.is_empty() && !builds.iter().any(|b| b == "*") {
        plan.needs.builds = Some((builds.iter().map(|b| b.trim_start_matches("xbox-").to_string()).collect(), from.clone()));
    }
    plan.needs.conflicts = list(&m["conflicts"]);
    plan.needs.other_mods = m["requires"].as_object().into_iter().flatten().map(|(k, _)| k.clone()).collect();
    match m["framework"]["id"].as_str() {
        Some("vise") => {
            plan.needs.vise = true;
            let min = m["framework"]["version"].as_str().and_then(first_version);
            plan.needs.vise_min_firm = min.is_some();
            plan.needs.vise_min = min.map(|v| (v, from));
        }
        Some("vicehook") => plan.needs.vicehook = true,
        Some("scripthook-vi") => plan.needs.scripthook = true,
        _ => {}
    }
}

/// GTA6-Mods.io's `6mods.json`: other mods it needs, such as SixCore, and the game versions it names.
fn read_6mods(stage: &Path, files: &[String], plan: &mut Plan) {
    let Some(f) = files.iter().filter(|f| base(f) == "6mods.json" && !in_side_dir(f)).min_by_key(|f| f.len()) else { return };
    let Ok(m) = fsx::read_json::<Value>(&stage.join(f)) else { return };
    let list = |v: &Value| -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|b| b.as_str().map(str::to_owned)).collect() };
    plan.needs.other_mods.extend(list(&m["requires"]));
    let builds = list(&m["gameBuilds"]);
    if !builds.is_empty() {
        plan.needs.builds = Some((builds, "the mod's 6mods.json".into()));
    }
}

/// Programs that come with a mod and do part of its work, as opposed to its installer.
fn helper_programs(files: &[String]) -> Vec<String> {
    let mut out: Vec<String> = files
        .iter()
        .filter(|f| !in_side_dir(f))
        .filter_map(|f| f.rsplit('/').next())
        .filter(|n| n.to_ascii_lowercase().ends_with(".exe"))
        .filter(|n| !is_setup(n))
        .map(str::to_owned)
        .collect();
    out.sort();
    out.dedup();
    out
}

pub fn first_version(s: &str) -> Option<String> {
    Regex::new(r"\d+(?:\.\d+)+").unwrap().find(s).map(|m| m.as_str().to_string())
}

fn inspect_libraries(stage: &Path, plan: &mut Plan) {
    for f in plan.files.iter().filter(|f| matches!(ext(&f.src).as_str(), "asi" | "dll")) {
        match pe::inspect(&stage.join(&f.src)) {
            Some(p) => {
                // Helpers no loader touches, such as .NET libraries, may be built differently.
                if !p.x64 && (f.slot.is_some() || (plan.needs.packages && ext(&f.src) == "asi")) {
                    plan.not_x64.push(f.rel.clone());
                }
                plan.needs.vicehook |= p.imports_from("vicehook.dll");
                plan.needs.scripthook |= p.imports.iter().any(|i| i.starts_with("scripthook"));
            }
            None => plan.unreadable.push(f.rel.clone()),
        }
    }
    if plan.framework.as_deref() == Some("vicehook") {
        plan.needs.vicehook = false;
    }
}

/// Version needs written in prose. Useful, but only ever a warning: wording can mislead.
pub fn read_text_needs(text: &str, from: &str, needs: &mut Needs) {
    if needs.vise_min.is_none() {
        let re = Regex::new(
            r"(?i)(?:requires?|needs?|minimum|at least|built for|>=)[^\n]{0,40}?\bVISE\b[^\d\n]{0,14}(\d+\.\d+(?:\.\d+)?)|\bVISE\b[^\d\n]{0,6}(\d+\.\d+(?:\.\d+)?)\s*(?:\+|or (?:newer|later|higher|above))",
        )
        .unwrap();
        let mut found: Vec<String> =
            re.captures_iter(text).filter_map(|c| c.get(1).or(c.get(2)).map(|m| m.as_str().to_string())).collect();
        found.sort_by(|a, b| cmp_version(a, b));
        needs.vise_min = found.pop().map(|v| (v, from.to_string()));
    }
    if needs.builds.is_none() {
        let re = Regex::new(r"\b1\.0\.\d{1,2}\.\d{1,2}\b").unwrap();
        let builds: BTreeSet<String> = re.find_iter(text).map(|m| m.as_str().to_string()).collect();
        if !builds.is_empty() {
            needs.builds = Some((builds.into_iter().collect(), from.to_string()));
        }
    }
}

fn read_docs(stage: &Path, files: &[String], plan: &mut Plan) {
    let mut by_depth: BTreeMap<usize, Vec<&String>> = BTreeMap::new();
    for f in files.iter().filter(|f| base(f).starts_with("readme") || base(f).starts_with("install.")) {
        if matches!(ext(f).as_str(), "md" | "txt") {
            by_depth.entry(f.matches('/').count()).or_default().push(f);
        }
    }
    for f in by_depth.into_iter().next().map(|(_, v)| v).unwrap_or_default() {
        if fs::metadata(stage.join(f)).is_ok_and(|m| m.len() < 1 << 20)
            && let Ok(bytes) = fs::read(stage.join(f))
        {
            read_text_needs(&String::from_utf8_lossy(&bytes), &format!("the mod's {}", base(f)), &mut plan.needs);
        }
    }
}

/// Compare dotted versions number by number, ignoring a leading `v` and any suffix.
pub fn cmp_version(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |s: &str| -> Vec<u64> {
        let core = s.trim_start_matches(['v', 'V']).split(['-', '+', ' ']).next().unwrap_or_default().to_string();
        let mut v: Vec<u64> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        while v.last() == Some(&0) {
            v.pop();
        }
        v
    };
    parts(a).cmp(&parts(b))
}

/// Is `tag` a later release than `have`? With the same number a test version comes before the finished one.
pub fn later(tag: &str, have: &str) -> bool {
    let (Some(a), Some(b)) = (first_version(tag), first_version(have)) else { return false };
    cmp_version(&a, &b).then_with(|| stage(tag).cmp(&stage(have))).is_gt()
}

/// How far a version is from finished, from the word right behind its number: `v1.2-rc.3`, `1.2.0beta2`.
fn stage(v: &str) -> (usize, u64) {
    let re = Regex::new(r"(?i)\d+(?:\.\d+)+[-_. ]?(alpha|beta|preview|pre|rc)(?:[-_. ]?(\d+))?(?:[^a-z\d]|$)").unwrap();
    let Some(c) = re.captures(v) else { return (usize::MAX, 0) };
    let word = c[1].to_lowercase();
    let rank = ["alpha", "beta", "pre", "preview", "rc"].iter().position(|w| *w == word).unwrap_or(0);
    (rank, c.get(2).and_then(|n| n.as_str().parse().ok()).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::{self, tests::fixture};

    fn plan_for(files: &[(&str, &str)], variant: Option<&str>) -> Plan {
        let (t, exe) = fixture();
        let stage = t.path().join("stage");
        for (f, body) in files {
            let p = stage.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        }
        let r = runner::inspect(&exe, None, None).unwrap();
        build(&stage, &r, variant, Place::Auto, None).unwrap()
    }
    fn allowed(files: &[(&str, &str)], alone: bool) -> Plan {
        let (t, exe) = fixture();
        let stage = t.path().join("stage");
        for (f, body) in files {
            let p = stage.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        }
        let r = runner::inspect(&exe, None, None).unwrap();
        build(&stage, &r, None, Place::Auto, Some(Programs { dir: "mod-x", alone })).unwrap()
    }
    fn rels(p: &Plan) -> Vec<String> {
        p.files.iter().map(|f| format!("{:?}:{}", f.root, f.rel)).collect()
    }

    const SHOP: &str = r#"{"schema": "vise.mod.v1", "id": "better_shopping", "entry": "scripts/main.luau", "plugins": ["plugins/better-shopping.asi"]}"#;

    // As Better Shopping 1.1.0 is packed.
    #[test]
    fn a_vise_package_stays_in_one_folder() {
        let p = plan_for(&[
            ("packages/better_shopping/vise.mod.json", SHOP),
            ("packages/better_shopping/plugins/better-shopping.asi", "MZ"),
            ("packages/better_shopping/scripts/main.luau", ""),
            ("packages/better_shopping/scripts/lib/stores.luau", ""),
            ("packages/better_shopping/assets/check.png", ""),
            ("packages/better_shopping/README.md", "x"),
            ("packages/better_shopping/setup.exe", "MZ"),
        ], None);
        let at = |f: &str| format!("Runner:packages/better_shopping/{f}");
        assert_eq!(rels(&p).into_iter().collect::<BTreeSet<_>>(), ["assets/check.png", "plugins/better-shopping.asi", "scripts/lib/stores.luau", "scripts/main.luau", "vise.mod.json"].map(at).into());
        assert!(p.files.iter().all(|f| f.slot.is_some() == f.rel.ends_with("vise.mod.json")));
        assert!(p.needs.vise && p.needs.luau && p.needs.packages && !p.needs.vfs);
        // The folder in the download may have any name; VISE wants the id.
        let p = plan_for(&[("Shop-1.1/vise.mod.json", SHOP), ("Shop-1.1/scripts/main.luau", ""), ("Shop-1.1/stream/a.zft", "")], None);
        assert!(rels(&p).contains(&at("scripts/main.luau")) && p.needs.vfs);
        // Files for the other folders come along, and two versions are a choice.
        let p = plan_for(&[("packages/better_shopping/vise.mod.json", SHOP), ("mods/hook.asi", "MZ")], None);
        assert!(rels(&p).contains(&"Native:hook.asi".to_string()));
        let p = plan_for(&[("a/vise.mod.json", SHOP), ("b/vise.mod.json", SHOP)], None);
        assert_eq!((p.variants.len(), p.files.len()), (2, 0));
    }

    #[test]
    fn a_package_cannot_name_a_folder_elsewhere() {
        for id in ["../x", "a/b", "", ".disabled", "con", "com1.x", "a..b", "a.", "lib"] {
            let p = plan_for(&[("p/vise.mod.json", &SHOP.replace("better_shopping", id)), ("p/scripts/main.luau", "")], None);
            assert!(p.files.is_empty() && p.problems.len() == 1, "{id}");
        }
        assert!(package_id("vise_trailer") && package_id("comet") && package_id("a.b-1"));
    }

    // Layouts below copy real releases: Pool+, Radio Wheel, Palmshift, MKTrainerVI, Kerosene.
    #[test]
    fn runner_shaped_archives_keep_their_layout() {
        let p = plan_for(&[("plugins/PoolPlus.asi", "MZ"), ("plugins/PoolPlus.ini", ""), ("scripts/hud.luau", ""), ("README.md", "Requires VISE 0.5.0 or newer")], None);
        assert_eq!(rels(&p), ["Runner:plugins/PoolPlus.asi", "Runner:plugins/PoolPlus.ini", "Runner:scripts/hud.luau"]);
        assert!(p.needs.vise && p.needs.luau);
        assert_eq!(p.needs.vise_min.unwrap().0, "0.5.0");
    }

    // Vice City menu sounds: its plugin reads the folder beside `plugins`, which was dropped without a word.
    #[test]
    fn a_folder_the_plugin_names_comes_along() {
        let wide: String = "MZ..\\menu-sounds\0".chars().flat_map(|c| [c, '\0']).collect();
        let files = |asi| [("V/plugins/M.asi", asi), ("V/menu-sounds/hover.wav", "x"), ("V/menu-sounds/README.txt", "x"), ("V/menu-sounds/run.bat", "x"), ("V/menu-sounds/src/m.cpp", ""), ("V/pictures/a.png", "x")];
        for asi in [wide.as_str(), "MZ..menu-sounds/hover.wav"] {
            assert_eq!(rels(&plan_for(&files(asi), None)), ["Runner:plugins/M.asi", "Runner:menu-sounds/hover.wav"]);
        }
        assert_eq!(rels(&plan_for(&files("MZ menu-sounds"), None)), ["Runner:plugins/M.asi"], "only a path counts");
    }

    // Radio Subtitles keeps its script and the font it loads beside `plugins`; its own installer puts both in `scripts`.
    #[test]
    fn a_script_beside_the_plugins_folder_goes_to_scripts() {
        let p = plan_for(&[("R/mod/plugins/r.asi", "MZ"), ("R/mod/r.luau", "font = \"fonts/bold.ttf\""), ("R/mod/fonts/bold.ttf", ""), ("R/mod/fonts/other.ttf", ""), ("R/mod/setup.ps1", ""), ("R/scripts/install.ps1", "")], None);
        assert_eq!(rels(&p), ["Runner:scripts/fonts/bold.ttf", "Runner:plugins/r.asi", "Runner:scripts/r.luau"]);
        assert!(p.needs.luau && p.files.iter().filter(|f| f.slot.is_some()).count() == 2);
        // A copy of a script that is in `scripts` already stays out.
        let p = plan_for(&[("scripts/a.luau", ""), ("a.luau", "")], None);
        assert_eq!(rels(&p), ["Runner:scripts/a.luau"]);
    }

    #[test]
    fn nested_plugins_folder_inside_mods_is_not_a_root() {
        let p = plan_for(&[("mods/RadioWheel.asi", "MZ"), ("mods/menyooStuff/plugins/Menu.dll", "MZ"), ("mods/RadioWheel/off.png", "")], None);
        assert!(p.variants.is_empty());
        assert_eq!(rels(&p), ["Native:menyooStuff/plugins/Menu.dll", "Native:RadioWheel.asi", "Native:RadioWheel/off.png"]);
        assert_eq!(p.files.iter().filter(|f| f.slot.is_some()).count(), 1);
    }

    #[test]
    fn keywrights_loader_sits_beside_its_folder() {
        let p = plan_for(&[("keywright.dll", "MZ"), ("keywright/natives.tsv", "")], None);
        assert!(p.variants.is_empty());
        assert_eq!(rels(&p), ["Native:keywright.dll", "Native:keywright/natives.tsv"]);
    }

    #[test]
    fn source_folders_and_installers_are_left_out() {
        let p = plan_for(&[("bin/scripts/app.luau", ""), ("source/src/scripts/app.luau", ""), ("source/tests/test.luau", ""), ("Install.ps1", "")], None);
        assert_eq!(rels(&p), ["Runner:scripts/app.luau"]);
    }

    #[test]
    fn proxies_and_programs_are_never_placed() {
        let p = plan_for(&[("bin/xinput1_4.dll", "MZ"), ("mods/Kerosene.asi", "MZ"), ("mods/Kerosene/update.bat", ""), ("mods/Kerosene/a.HTA", ""), ("mods/Kerosene/b.jar", ""), ("sdl3/SDL3.dll", "MZ")], None);
        assert_eq!(rels(&p), ["Native:Kerosene.asi"]);
        assert!(p.skipped.iter().any(|(f, _)| f.ends_with("xinput1_4.dll")));
        assert!(p.skipped.iter().any(|(f, _)| f.ends_with("update.bat")));
    }

    // As Real Garages VI 0.35.0 is packed.
    #[test]
    fn the_scripts_of_an_in_game_page_come_along() {
        let app = "mod/scripts/garages_phone";
        let (page, sdk, lang) = (format!("{app}/apps/sun/index.html"), format!("{app}/sdk/phone.js"), format!("{app}/apps/sun/lang/es.js"));
        let bat = format!("{app}/apps/sun/start.bat");
        let p = plan_for(&[("mod/scripts/garages_phone.luau", ""), (&page, ""), (&sdk, ""), (&lang, ""), (&bat, ""), ("mod/scripts/loose.js", ""), ("mod/scripts/other/tool.js", ""), ("mod/scripts/other/readme.html", "")], None);
        let got = rels(&p);
        for f in ["sdk/phone.js", "apps/sun/lang/es.js", "apps/sun/index.html"] {
            assert!(got.contains(&format!("Runner:scripts/garages_phone/{f}")), "{f} {got:?}");
        }
        assert!(!got.iter().any(|f| f.ends_with("loose.js") || f.ends_with("tool.js") || f.ends_with(".bat")), "{got:?}");
        assert!(p.skipped.iter().any(|(f, _)| f.ends_with("tool.js")) && !p.skipped.iter().any(|(f, _)| f.ends_with("phone.js")));
    }

    // ExtendedShops 1.3.2.
    #[test]
    fn a_mods_own_programs_are_placed_where_it_looks_for_them() {
        let files = [
            ("ES-1.3.2/ES-Setup-1.3.2.exe", "MZ"), ("ES-1.3.2/README.md", ""), ("ES-1.3.2/bin/plugins/ES.asi", "MZ"), ("ES-1.3.2/bin/plugins/ES/converter/esconvert.exe", "MZ"),
            ("ES-1.3.2/bin/plugins/ES/converter/ES Converter.exe", "MZ"), ("ES-1.3.2/bin/plugins/ES/update.bat", ""), ("ES-1.3.2/bin/scripts/ES.luau", ""),
        ];
        let p = allowed(&files, false);
        assert_eq!(rels(&p), ["Runner:plugins/ES.asi", "Runner:plugins/ES/converter/ES Converter.exe", "Runner:plugins/ES/converter/esconvert.exe", "Runner:scripts/ES.luau"]);
        assert!(!p.alone && p.programs.is_empty(), "{:?}", p.programs);
        assert_eq!(p.skipped.iter().map(|(f, _)| f.rsplit('/').next().unwrap()).collect::<Vec<_>>(), ["ES-Setup-1.3.2.exe", "update.bat"]);
        assert_eq!(rels(&plan_for(&files, None)), ["Runner:plugins/ES.asi", "Runner:scripts/ES.luau"], "not unless the user allows it");
    }

    #[test]
    fn a_program_outside_the_mods_folders_gets_its_own() {
        let p = allowed(&[("Mod-2/plugins/Radio.asi", "MZ"), ("Mod-2/app/Radio.exe", "MZ"), ("Mod-2/app/data/list.db", ""), ("Mod-2/docs/a.png", ""), ("Mod-2/xinput1_4.dll", "MZ")], false);
        assert_eq!(rels(&p), ["Runner:plugins/Radio.asi", "Runner:programs/mod-x/app/data/list.db", "Runner:programs/mod-x/app/Radio.exe"]);
        let hook = allowed(&[("bin/ViceHook.dll", "MZ"), ("bin/ViceMenu.asi", "MZ"), ("vicerpf/vicerpf.exe", "MZ")], false);
        assert_eq!(rels(&hook), ["Native:ViceHook.dll", "Native:ViceMenu.asi"], "a loader's tools stay out");
    }

    #[test]
    fn a_mod_that_is_only_a_program_stays_out_of_the_game() {
        // The top folder carries the version, so the program would lose its settings.
        let p = allowed(&[("Tool-1.2/Tool.exe", "MZ"), ("Tool-1.2/helper.dll", "MZ"), ("Tool-1.2/plugins/platforms/qwindows.dll", "MZ"), ("Tool-1.2/tool.ini", "")], false);
        assert_eq!(rels(&p), ["Runner:programs/mod-x/helper.dll", "Runner:programs/mod-x/plugins/platforms/qwindows.dll", "Runner:programs/mod-x/Tool.exe", "Runner:programs/mod-x/tool.ini"]);
        assert!(p.alone && p.files.iter().all(|f| f.slot.is_none()));
        assert_eq!(rels(&allowed(&[("Setup.exe", "MZ")], false)), ["Runner:programs/mod-x/Setup.exe"]);
        // A mod for the game stays one, unless the user is known to run it by hand.
        let kit = [("Kit.exe", "MZ"), ("sample/plugins/A.asi", "MZ")];
        assert!(!allowed(&kit, false).alone && allowed(&kit, true).alone);
        assert!(!allowed(&[("mods/Radio.dll", "MZ"), ("Radio.exe", "MZ")], false).alone);
        assert_eq!((program_dir("github:A/B.c"), program_dir("file:con")), ("mod-a-b-c".into(), "mod-con".into()));
    }

    // As Enhanced Gore 1.5.1, whose README wants it in plugins with VISE and in mods with ViceHook.
    #[test]
    fn a_mod_that_loads_vicehook_late_goes_where_vicehook_is() {
        let (t, exe) = runner::tests::fixture();
        let dir = exe.parent().unwrap();
        let stage = t.path().join("gore");
        fs::create_dir_all(&stage).unwrap();
        pe::tests::delays_vicehook(&stage.join("EnhancedGore.asi"));
        let place = || rels(&build(&stage, &runner::inspect(&exe, None, None).unwrap(), None, Place::Auto, None).unwrap());
        fs::write(dir.join("ViceHook.dll"), "MZ").unwrap();
        assert_eq!(place(), ["Runner:plugins/EnhancedGore.asi"]);
        fs::write(dir.join("mods/ViceHook.dll"), "MZ").unwrap();
        assert_eq!(place(), ["Native:EnhancedGore.asi"]);
    }

    #[test]
    fn loose_library_skips_paperwork() {
        let p = plan_for(&[("mk.dll", "MZ"), ("CHANNEL.txt", ""), ("LICENSE", ""), ("README.txt", ""), ("Setup.cmd", ""), ("themes/a.json", "")], None);
        assert_eq!(rels(&p), ["Native:mk.dll", "Native:themes/a.json"]);
    }

    #[test]
    fn alternatives_need_a_choice_but_vodka_is_recognised() {
        let files = [("LarpCity/x.asi", "MZ"), ("VIctory/x.asi", "MZ")];
        let p = plan_for(&files, None);
        assert!(p.files.is_empty() && p.variants.len() == 2 && p.variant.is_none());
        assert_eq!(rels(&plan_for(&files, Some("VIctory"))), ["Native:x.asi"]);
        let p = plan_for(&[("LarpCity/x.asi", "MZ"), ("Vodka/x.asi", "MZ")], None);
        assert_eq!(p.variant.as_deref(), Some("Vodka"));
    }

    #[test]
    fn vise_keeps_its_plugins_off_and_its_keyboard_support_out_of_lmbs_way() {
        let (t, exe) = runner::tests::lmb_fixture();
        let bin = exe.parent().unwrap().to_path_buf();
        let stage = t.path().join("vise-stage");
        let files = ["vise_core.dll", "xinput1_4.dll", "plugins/vise-mnk.asi", "plugins/vise-menu.asi"];
        fs::create_dir_all(stage.join("plugins")).unwrap();
        fs::write(stage.join("vise-bundle.json"), r#"{"schema":"vise.bundle_manifest.v1","platform":"windows-x64","entry_proxy":"xinput1_4.dll"}"#).unwrap();
        let mut sums = String::new();
        for f in files {
            fs::write(stage.join(f), "MZ").unwrap();
        }
        for f in files.iter().chain(&["vise-bundle.json"]) {
            sums += &format!("{}  {f}\n", fsx::sha256_file(&stage.join(f)).unwrap());
        }
        fs::write(stage.join("SHA256SUMS.txt"), sums).unwrap();
        let plugins = || {
            let p = build(&stage, &runner::inspect(&exe, None, None).unwrap(), None, Place::Auto, None).unwrap();
            let mut v: Vec<_> = p.files.iter().map(|f| f.rel.clone()).filter(|d| d.starts_with("plugins/")).collect();
            v.sort();
            v
        };
        let at = |f: &str| bin.join("plugins").join(f);
        fs::create_dir_all(at(".disabled")).unwrap();
        assert_eq!(plugins(), ["plugins/vise-menu.asi", "plugins/vise-mnk.asi.disabled"]);
        // Switched on by an earlier Palm, it goes off too.
        fs::write(at("vise-mnk.asi"), "MZ").unwrap();
        assert_eq!(plugins(), ["plugins/vise-menu.asi", "plugins/vise-mnk.asi.disabled"]);
        // LMB's own support is off, so VISE's is wanted.
        let toml = bin.parent().unwrap().join("lmb.toml");
        fs::write(&toml, "[controls]\nkbm_enabled = false\n").unwrap();
        assert_eq!(plugins(), ["plugins/vise-menu.asi", "plugins/vise-mnk.asi"]);
        // Whoever parked a plugin, it stays off.
        fs::rename(at("vise-mnk.asi"), at("vise-mnk.asi.disabled")).unwrap();
        fs::write(at(".disabled/vise-menu.asi"), "MZ").unwrap();
        assert_eq!(plugins(), ["plugins/.disabled/vise-menu.asi", "plugins/vise-mnk.asi.disabled"]);
    }

    #[test]
    fn a_vise_bundle_for_another_launcher_is_refused() {
        let bundle = r#"{"schema":"vise.bundle_manifest.v1","platform":"windows-x64","entry_hook":"vise_kelvaroq_hook.dll"}"#;
        let files = [("V/vise-bundle.json", bundle), ("V/vise_core.dll", "MZ"), ("V/vise_kelvaroq_hook.dll", "MZ"), ("V/plugins/vise-luau.asi", "MZ"), ("V/SHA256SUMS.txt", "x")];
        let p = plan_for(&files, None);
        assert!(p.files.is_empty() && p.problems[0].contains("Kelvaroq"), "{:?}", p.problems);
    }

    #[test]
    fn vicehooks_release_installs_without_a_question() {
        let files = [("bin/ViceHook.dll", "MZ"), ("bin/ViceMenu.asi", "MZ"), ("vicerpf/vicerpf_mods.dll", "MZ"), ("vicerpf/vicerpf.exe", "MZ"), ("install.bat", "x")];
        let p = plan_for(&files, None);
        assert!(p.variants.is_empty(), "{:?}", p.variants);
        assert_eq!(p.framework.as_deref(), Some("vicehook"));
        assert_eq!(rels(&p), ["Native:ViceHook.dll", "Native:ViceMenu.asi"]);
    }

    #[test]
    fn unsupported_contents_explain_themselves() {
        assert!(plan_for(&[("Setup.exe", "MZ")], None).problems[0].contains("installer"));
    }

    fn with_game(files: &[(&str, &str)], own: Option<&[&str]>, wanted: Option<&str>, replace: Option<bool>) -> Plan {
        let t = tempfile::tempdir().unwrap();
        let (stage, game) = (t.path().join("s"), t.path().join("g"));
        let write = |p: std::path::PathBuf| {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        };
        files.iter().for_each(|(f, _)| write(stage.join(f)));
        own.into_iter().flatten().for_each(|f| write(game.join(f)));
        let mut p = plan_for(files, wanted);
        game_archives(&mut p, &stage, own.map(|_| game.as_path()), wanted, replace).unwrap();
        p
    }

    #[test]
    fn game_archives_wait_for_a_yes() {
        let own: &[&str] = &["data.rpf", "x/pack.rpf", "y/pack.rpf"];
        let files = [("My Mod/DATA.rpf", ""), ("My Mod/mod.asi", "MZ")];
        let p = with_game(&files, Some(own), None, None);
        assert_eq!((rels(&p), p.game.clone()), (vec!["Native:mod.asi".to_string()], vec!["data.rpf".to_string()]));
        assert_eq!(rels(&with_game(&files, Some(own), None, Some(false))), ["Native:mod.asi"]);
        assert_eq!(rels(&with_game(&files, Some(own), None, Some(true))), ["Native:mod.asi", "Game:data.rpf"]);
        // The folder settles which one; without it Palm does not guess.
        assert_eq!(with_game(&[("y/pack.rpf", "")], Some(own), None, Some(true)).game, ["y/pack.rpf"]);
        assert!(with_game(&[("pack.rpf", "")], Some(own), None, Some(true)).game_problem.is_some());
        assert!(with_game(&[("new.rpf", "")], Some(own), None, Some(true)).files.is_empty());
        assert!(with_game(&[("data.rpf", "")], None, None, Some(true)).game_problem.unwrap().0.contains("game folder"));
    }

    #[test]
    fn versions_of_a_game_archive_need_a_choice() {
        let files = [("High/data.rpf", ""), ("Low/data.rpf", "")];
        let p = with_game(&files, Some(&["data.rpf"]), None, Some(true));
        assert!(p.files.is_empty() && p.variants == ["High", "Low"] && p.variant.is_none());
        let p = with_game(&files, Some(&["data.rpf"]), Some("Low"), Some(true));
        assert_eq!((p.files.len(), p.files[0].src.as_str()), (1, "Low/data.rpf"));
    }

    #[test]
    fn overrides_go_beside_the_runner_and_need_vfs() {
        let p = plan_for(&[("mods/stream/car.zft", ""), ("mods/common/data/handling.meta", "")], None);
        assert_eq!(rels(&p), ["Runner:mods/common/data/handling.meta", "Runner:mods/stream/car.zft"]);
        assert!(p.needs.vfs);
    }

    // As packed by Mimi's Police Overhaul, Modmee and Leonida Exchange.
    #[test]
    fn mods_that_pack_vise_along_get_only_their_own_files() {
        let files = [
            ("payload/editor/plugins/modmee.asi", "MZ"),
            ("payload/runtime/plugins/vise-luau.asi", "MZ"),
            ("payload/runtime/vise_core.dll", "MZ"),
            ("payload/runtime/vise-bundle.json", "{}"),
            ("payload/runtime/SHA256SUMS.txt", "x"),
        ];
        let p = plan_for(&files, None);
        assert_eq!(rels(&p), ["Runner:plugins/modmee.asi"]);
        assert!(p.variants.is_empty() && p.framework.is_none() && p.needs.vise);
        let p = plan_for(&[("plugins/M.asi", "MZ"), ("plugins/vise-luau.asi", "MZ"), ("vise_core.dll", "MZ"), ("vise-bundle.json", "{}"), ("SHA256SUMS.txt", "x")], None);
        assert_eq!(rels(&p), ["Runner:plugins/M.asi"]);
        let p = plan_for(&[("L/scripts/l.luau", ""), ("L/runtime/plugins/L.asi", "MZ"), ("L/runtime/plugins/vise-vfs.asi", "MZ"), ("L/runtime/vise_core.dll", "MZ")], None);
        assert_eq!(rels(&p), ["Runner:scripts/l.luau", "Runner:plugins/L.asi"]);
        assert!(p.variants.is_empty() && !p.skipped.iter().any(|(f, _)| f.ends_with("L.asi")));
    }

    #[test]
    fn source_code_beside_a_mod_is_left_out() {
        let p = plan_for(&[("F.dll", "MZ"), ("F.ini", ""), ("radio.cpp", ""), (".gitignore", ""), ("a_proxy.dll", "MZ")], None);
        assert_eq!(rels(&p), ["Native:F.dll", "Native:F.ini"]);
    }

    #[test]
    fn versions_compare_by_number() {
        use std::cmp::Ordering::*;
        assert_eq!(cmp_version("v0.10.1", "0.9.9"), Greater);
        assert_eq!(cmp_version("1.0", "1.0.0"), Equal);
        assert_eq!(cmp_version("0.4.0-beta", "0.5"), Less);
        for (new, old) in [("v0.3.4", "v0.3.4-rc.1"), ("v0.3.4-rc.10", "v0.3.4-rc.9"), ("1.2-rc1", "1.2-beta3"), ("1.2.0beta2", "1.2.0beta"), ("0.3.5-rc.1", "0.3.4")] {
            assert!(later(new, old) && !later(old, new), "{new} comes after {old}");
        }
        for (a, b) in [("v1.0.3-vodka", "v1.0.3"), ("1.0.3-preset", "1.0.3"), ("1.0", "v1.0.0"), ("nightly-b", "nightly-a")] {
            assert!(!later(a, b) && !later(b, a), "{a} and {b} are not told apart");
        }
    }
}
