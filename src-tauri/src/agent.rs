//! For AI agents and scripts. `palm --mcp` speaks the Model Context Protocol over stdin and
//! stdout (JSON-RPC 2.0, one message per line); `palm --json <tool> [name=value ...]` runs one
//! tool and prints its answer. Both use the table below, and every change goes through the
//! same checks, Defender scan, journal and backups as the buttons in the window.
//!
//! Only protocol messages go to stdout; anything else goes to stderr or Palm's log.

use std::{
    io::{BufRead, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use crate::{
    app::{self, App, From},
    compat::{self, Level, Report, Status},
    downloads::State,
    sources::ModInfo,
};

/// Said to every tool call until the user lets agents connect.
const CLOSED: &str = "AI agents may not connect to Palm right now. The user can allow it in Palm: Settings, AI agents, \"Let AI agents connect\".";

/// Said when a change tool is called while the user has not allowed it.
const OFF: &str = "AI agents may not change mods right now. The user can allow it in Palm: Settings, AI agents, \"AI agents may change mods\". Reading works without it.";

/// Protocol versions this server speaks, newest first.
const VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

type Run = for<'a> fn(&'a App, Value) -> BoxFuture<'a, Result<Value>>;

struct Tool {
    name: &'static str,
    about: &'static str,
    /// JSON schema of the arguments.
    args: &'static str,
    /// Changes mods, so it needs the user's permission in Settings.
    change: bool,
    run: Run,
}

const NONE: &str = r#"{"type":"object","properties":{}}"#;
const UID: &str = r#"{"type":"object","properties":{"uid":{"type":"string","description":"The mod's uid, from search_mods or installed_mods"}},"required":["uid"]}"#;

const TOOLS: &[Tool] = &[
    Tool { name: "status", about: "Palm's version, the runner (such as Shadder) with its version and folders, the game build, whether the game is running, and whether agents may change mods.", args: NONE, change: false, run: |s, _| Box::pin(async move { Ok(app::status_now(s)) }) },
    Tool {
        name: "search_mods",
        about: "Search the GTA VI mods Palm lists in Discover, by words in the name, summary, author or category.",
        args: r#"{"type":"object","properties":{"query":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":50,"default":10}},"required":["query"]}"#,
        change: false,
        run: |s, a| Box::pin(search(s, a)),
    },
    Tool { name: "mod_details", about: "One mod: its listing, recent versions with their files, and its description.", args: UID, change: false, run: |s, a| Box::pin(details(s, a)) },
    Tool {
        name: "check_mod",
        about: "The compatibility check Palm shows on a mod's page before it is downloaded: tester results, the game version, what it needs, known conflicts.",
        args: UID,
        change: false,
        run: |s, a| Box::pin(async move { Ok(report(&s.precheck(&known(s, &arg(&a, "uid")?).await?.uid)?)) }),
    },
    Tool { name: "installed_mods", about: "Mods installed in the current runner, with their version, state (on, off, partly, fixed, damaged) and health check.", args: NONE, change: false, run: |s, _| Box::pin(installed(s)) },
    Tool {
        name: "foundations",
        about: "VISE and ViceHook in the current runner: whether they are there and on, their version, their files, and which installed mods need them.",
        args: NONE,
        change: false,
        run: |s, _| Box::pin(async move { Ok(json!(app::foundations_now(s)?)) }),
    },
    Tool {
        name: "files_by_hand",
        about: "Loadable files in the runner's folders that Palm does not manage, each with the mod Palm recognised it as by file name and checksum: exact means it matches a release, otherwise it was changed or self-built. stated is the version the file itself names.",
        args: NONE,
        change: false,
        run: |s, _| Box::pin(async move { Ok(json!(app::mod_files_now(s)?.into_iter().filter(|l| l.owner.is_none()).collect::<Vec<_>>())) }),
    },
    Tool {
        name: "folder_check",
        about: "Palm's standing check of the runner's folders: a file that loads twice (mods and plugins), and one that lies where nothing loads it (plugins or scripts without VISE). Each finding names the fix Palm offers.",
        args: NONE,
        change: false,
        run: |s, _| Box::pin(async move { Ok(json!(app::place_check_now(s)?)) }),
    },
    Tool { name: "check_updates", about: "Newer versions of the installed mods. Asks each mod's source, so call it rarely.", args: NONE, change: false, run: |s, _| Box::pin(updates(s)) },
    Tool {
        name: "problems",
        about: "The last install problems (errors and check findings), the end of Palm's log and its diagnostics text, for working out why something failed.",
        args: NONE,
        change: false,
        run: |s, _| Box::pin(async move {
            Ok(json!({ "problems": s.problems(), "log": s.log_tail(40), "diagnostics": app::diagnostics_now(s) }))
        }),
    },
    Tool {
        name: "install_mod",
        about: "Install a mod into the current runner, with the same checks, virus scan, backups and undo as Palm's Install button. Give uid to download it, file for a mod file on this PC, or both when the user downloaded a listed mod by hand. Refuses while the game runs and never installs past a conflict.",
        args: r#"{"type":"object","properties":{"uid":{"type":"string"},"version":{"type":"string","description":"A release tag from mod_details; the newest when left out"},"release_file":{"type":"string","description":"Which file of that version to install, by its name in mod_details; only together with version"},"file":{"type":"string","description":"Full path of a mod file (zip, rar, 7z, asi, dll, luau, rpf) on this PC"},"accept_warnings":{"type":"boolean","default":false,"description":"Only after the user has read the warnings and still wants the mod"},"add_to_installed":{"type":"boolean","default":false,"description":"The file is only a fix: put it on top of the installed mod and keep that mod's other files. Ask the user first"}}}"#,
        change: true,
        run: |s, a| Box::pin(install(s, a)),
    },
    Tool { name: "update_mod", about: "Update an installed mod to its newest version, the same way as install_mod. A mod set to keep its version, or whose files were changed, comes back with needsConfirmation: ask the user first.", args: r#"{"type":"object","properties":{"uid":{"type":"string"},"accept_warnings":{"type":"boolean","default":false}},"required":["uid"]}"#, change: true, run: |s, a| Box::pin(update(s, a)) },
    Tool {
        name: "set_mod_enabled",
        about: "Switch an installed mod on or off without uninstalling it.",
        args: r#"{"type":"object","properties":{"uid":{"type":"string"},"on":{"type":"boolean"}},"required":["uid","on"]}"#,
        change: true,
        run: |s, a| Box::pin(switch(s, a)),
    },
    Tool {
        name: "uninstall_mod",
        about: "Uninstall a mod and put back the files it replaced. Files changed since install are kept unless remove_changed is true.",
        args: r#"{"type":"object","properties":{"uid":{"type":"string"},"remove_changed":{"type":"boolean","default":false}},"required":["uid"]}"#,
        change: true,
        run: |s, a| Box::pin(uninstall(s, a)),
    },
];

/// Runs when Palm was started with `--mcp` or `--json`; returns the exit code. `None`: start the window.
pub fn main(identifier: &str) -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A website wrote the link, so nothing beside it is obeyed.
    if args.iter().any(|a| crate::link::is_link(a)) {
        return None;
    }
    let mode = args.first().filter(|a| *a == "--mcp" || *a == "--json")?.clone();
    attach_console();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("a runtime");
    let opened = app::data_dir(|| Ok(PathBuf::from(std::env::var_os("APPDATA").context("Windows did not say where APPDATA is")?).join(identifier)))
        .and_then(|data| rt.block_on(async { App::open(data, true, &|| Box::new(|_| {})) }));
    let s = match opened {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Palm could not start: {e:#}");
            return Some(2);
        }
    };
    Some(if mode == "--mcp" { serve(&rt, &s) } else { once(&rt, &s, &args[1..]) })
}

/// A release build has the windows subsystem, so it gets no console. An MCP client's pipes are
/// inherited all the same; only a terminal without redirection needs the parent's console.
#[cfg(windows)]
fn attach_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE};
    // SAFETY: plain calls without pointers.
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
#[cfg(not(windows))]
fn attach_console() {}

/// `palm --json` lists the tools; `palm --json <tool> name=value ...` or `palm --json <tool> '{...}'` runs one.
fn once(rt: &tokio::runtime::Runtime, s: &App, args: &[String]) -> i32 {
    let Some(name) = args.first() else {
        println!("{}", json!({ "tools": TOOLS.iter().map(|t| json!({ "name": t.name, "description": t.about, "changesMods": t.change })).collect::<Vec<_>>() }));
        return 0;
    };
    let got = parse_args(&args[1..]).and_then(|a| rt.block_on(call(s, name, a)));
    match got {
        Ok(v) => {
            println!("{v}");
            0
        }
        Err(e) => {
            println!("{}", json!({ "error": format!("{e:#}") }));
            1
        }
    }
}

fn parse_args(args: &[String]) -> Result<Value> {
    if let [one] = args
        && one.trim_start().starts_with('{')
    {
        return serde_json::from_str(one).context("The arguments are not valid JSON");
    }
    let mut out = serde_json::Map::new();
    for a in args {
        let (k, v) = a.split_once('=').with_context(|| format!("Write arguments as name=value, not {a}"))?;
        // Numbers and true/false keep their type; anything else is text.
        let v = serde_json::from_str::<Value>(v).ok().filter(|v| !v.is_string() && !v.is_object() && !v.is_array()).unwrap_or_else(|| v.into());
        out.insert(k.into(), v);
    }
    Ok(out.into())
}

fn serve(rt: &tokio::runtime::Runtime, s: &App) -> i32 {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => rt.block_on(answer(s, &msg)),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("Parse error: {e}") } })),
        };
        if let Some(r) = reply
            && (writeln!(out, "{r}").is_err() || out.flush().is_err())
        {
            break;
        }
    }
    0
}

/// One JSON-RPC message in, at most one out. Notifications get no answer.
async fn answer(s: &App, msg: &Value) -> Option<Value> {
    let id = msg.get("id").filter(|i| !i.is_null()).cloned();
    let method = msg["method"].as_str().unwrap_or_default();
    let result = match method {
        "initialize" => {
            let asked = msg["params"]["protocolVersion"].as_str().unwrap_or_default();
            Ok(json!({
                "protocolVersion": VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "palm", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Palm manages GTA VI mods for PC runners such as Shadder. The user turns the connection on in Palm's Settings, AI agents, and allows changing mods there separately. Palm never installs past a conflict or a mod that unlocks paid content. When a site only lets people download, ask the user to download the file and pass it to install_mod.",
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": TOOLS.iter().map(describe).collect::<Vec<_>>() })),
        "tools/call" => {
            let name = msg["params"]["name"].as_str().unwrap_or_default();
            let args = msg["params"].get("arguments").cloned().unwrap_or_else(|| json!({}));
            Ok(match call(s, name, args).await {
                Ok(v) => json!({ "content": [{ "type": "text", "text": v.to_string() }], "isError": false }),
                Err(e) => json!({ "content": [{ "type": "text", "text": format!("{e:#}") }], "isError": true }),
            })
        }
        _ if id.is_none() => return None,
        _ => Err(json!({ "code": -32601, "message": format!("Method not found: {method}") })),
    };
    let id = id?;
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
    })
}

fn describe(t: &Tool) -> Value {
    json!({
        "name": t.name,
        "description": t.about,
        "inputSchema": serde_json::from_str::<Value>(t.args).expect("tool schemas are checked by a test"),
        "annotations": { "readOnlyHint": !t.change, "destructiveHint": t.change, "openWorldHint": true },
    })
}

/// Run a tool by name. Settings are read again first: the user may have changed them in the window.
pub async fn call(s: &App, name: &str, args: Value) -> Result<Value> {
    let tool = TOOLS.iter().find(|t| t.name == name).with_context(|| format!("Palm has no tool named {name}"))?;
    s.reread();
    if !s.settings_now().agents_on {
        bail!(CLOSED);
    }
    if tool.change && !s.settings_now().agents_may_change {
        bail!(OFF);
    }
    let mut v = (tool.run)(s, args).await?;
    scrub(&mut v);
    Ok(v)
}

/// The user's folder name stays out of every answer, as in the diagnostics text.
fn scrub(v: &mut Value) {
    match v {
        Value::String(t) => *t = app::scrub(t),
        Value::Array(a) => a.iter_mut().for_each(scrub),
        Value::Object(o) => o.values_mut().for_each(scrub),
        _ => {}
    }
}

fn arg(a: &Value, k: &str) -> Result<String> {
    a[k].as_str().filter(|v| !v.trim().is_empty()).map(str::to_owned).with_context(|| format!("{k} is missing"))
}

fn cut(t: &str, n: usize) -> String {
    if t.chars().count() <= n { t.into() } else { format!("{}...", t.chars().take(n).collect::<String>()) }
}

/// A listed mod; the catalogue is read the first time one is asked for.
async fn known(s: &App, uid: &str) -> Result<ModInfo> {
    if let Ok(m) = s.find(uid) {
        return Ok(m);
    }
    app::catalogue_now(s, false).await;
    s.find(uid).with_context(|| format!("Palm does not list {uid}. Use search_mods to find its uid."))
}

fn brief(m: &ModInfo) -> Value {
    json!({
        "uid": m.uid, "name": m.name, "author": m.author, "source": m.source, "category": m.category,
        "version": m.version, "updated": m.updated, "summary": cut(&m.summary, 300), "page": m.page,
    })
}

fn report(r: &Report) -> Value {
    let f: Vec<Value> = r
        .findings
        .iter()
        .map(|f| {
            let mut o = json!({ "level": f.level, "title": f.title, "detail": f.detail });
            for (k, v) in [("risk", &f.risk), ("advice", &f.advice)] {
                if !v.is_empty() {
                    o[k] = v.as_str().into();
                }
            }
            if !f.mods.is_empty() {
                o["mods"] = json!(f.mods);
            }
            o
        })
        .collect();
    json!({ "verdict": r.verdict, "findings": f })
}

/// What is known about the mod on each runner. "unknown" is not "no".
fn runners(words: &[compat::Word]) -> Value {
    json!(words.iter().map(|w| json!({ "runner": w.runner, "works": w.status, "why": w.text })).collect::<Vec<_>>())
}

async fn search(s: &App, a: Value) -> Result<Value> {
    let words: Vec<String> = arg(&a, "query")?.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let limit = a["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
    let cat = app::catalogue_now(s, false).await;
    let hits: Vec<&app::Listed> = cat
        .mods
        .iter()
        .filter(|l| {
            let m = &l.info;
            let all = format!("{} {} {} {}", m.name, m.summary, m.author, m.category).to_lowercase();
            words.iter().all(|w| all.contains(w))
        })
        .collect();
    Ok(json!({
        "total": hits.len(),
        "mods": hits.iter().take(limit).map(|l| { let mut b = brief(&l.info); b["runners"] = runners(&l.runners); b }).collect::<Vec<_>>(),
        "sourceErrors": cat.sources.iter().filter_map(|x| x.error.as_ref().map(|e| json!({ "source": x.id, "error": e }))).collect::<Vec<_>>(),
    }))
}

async fn details(s: &App, a: Value) -> Result<Value> {
    let m = known(s, &arg(&a, "uid")?).await?;
    let mut info = brief(&m);
    info["runners"] = runners(&compat::words(&m));
    info["licence"] = json!(m.licence);
    info["stars"] = json!(m.stars);
    info["archived"] = json!(m.archived);
    let versions = match app::releases_now(s, &m.uid, false).await {
        Ok(list) => json!(list.iter().take(8).map(|r| json!({
            "tag": r.tag, "at": r.at, "prerelease": r.prerelease,
            "files": r.assets.iter().map(|f| json!({ "name": f.name, "size": f.size, "unusable": f.unusable })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>()),
        Err(e) => json!({ "error": format!("{e:#}") }),
    };
    let description = app::readme_now(s, &m.uid).await.map_or_else(|e| format!("(not available: {e:#})"), |t| cut(&t, 6000));
    Ok(json!({ "mod": info, "versions": versions, "description": description }))
}

async fn installed(s: &App) -> Result<Value> {
    let list = app::installed_now(s)?;
    Ok(json!(list.iter().map(|i| json!({
        "uid": i.record.info.uid, "name": i.record.info.name, "version": i.record.version, "source": i.record.info.source,
        "state": i.state, "health": report(&i.health),
        "keepVersion": i.record.keep, "changedOrSelfBuilt": i.record.self_built,
        "updatesFrom": i.record.update_from.as_ref().map(|f| &f.repo_url),
    })).collect::<Vec<_>>()))
}

async fn updates(s: &App) -> Result<Value> {
    let u = app::updates_now(s, false).await?;
    let recs = s.library.load()?;
    let named = |id: &str| recs.iter().find(|r| r.id == id);
    Ok(json!({
        "updates": u.updates.iter().filter_map(|(id, x)| named(id).map(|r| json!({ "uid": r.info.uid, "name": r.info.name, "have": r.version, "newest": x.tag, "keepVersion": x.kept }))).collect::<Vec<_>>(),
        "errors": u.errors,
    }))
}

/// An installed mod in the current runner, by uid.
fn record(s: &App, uid: &str) -> Result<crate::library::Record> {
    app::installed_now(s)?
        .into_iter()
        .map(|i| i.record)
        .find(|r| r.info.uid == uid || r.id == uid)
        .with_context(|| format!("{uid} is not installed in the current runner. installed_mods lists what is."))
}

async fn install(s: &App, a: Value) -> Result<Value> {
    let accept = a["accept_warnings"].as_bool().unwrap_or(false);
    let (uid, file) = (arg(&a, "uid").ok(), arg(&a, "file").ok().map(PathBuf::from));
    // Asked first, so nothing is downloaded for nothing.
    let runner = s.idle_runner()?;
    // The same question the window asks before an install.
    if let (Some(uid), false, false) = (&uid, accept, runner.custom)
        && record(s, uid).is_err()
        && let Some(w) = compat::words(&known(s, uid).await?).into_iter().find(|w| w.runner == runner.name && !matches!(w.status, Status::Yes))
    {
        return Ok(json!({
            "installed": false, "needsConfirmation": true, "runners": runners(&[w]),
            "next": "This mod is not confirmed on the user's runner; runners says what is known. Tell the user; if they still want it, call install_mod again with accept_warnings true.",
        }));
    }
    let from = match (uid, file) {
        (Some(uid), Some(path)) => {
            known(s, &uid).await?;
            From::Page { uid, path }
        }
        (None, Some(path)) => From::File(path),
        (Some(uid), None) => {
            let m = known(s, &uid).await?;
            let started = app::download_now(s, uid, arg(&a, "version").ok(), arg(&a, "release_file").ok()).await.map_err(|e| anyhow!(e))?;
            if !started.choices.is_empty() {
                return Ok(json!({
                    "installed": false, "version": started.tag, "files": started.choices.iter().map(|f| json!({ "name": f.name, "size": f.size })).collect::<Vec<_>>(),
                    "next": "This release holds several versions of the mod. Ask the user which one they want, then call install_mod with uid, this version and release_file set to its name.",
                }));
            }
            let Some(id) = started.id else {
                return Ok(json!({
                    "installed": false, "page": m.page, "why": started.manual,
                    "next": "Palm cannot download this one. Ask the user to download it from the page, then call install_mod again with uid and file set to the downloaded file.",
                }));
            };
            arrived(s, &id).await?;
            From::Download(id)
        }
        (None, None) => bail!("Give uid, file or both"),
    };
    // Held from the check to the end, so the window cannot change mods in between.
    let _held = s.claim(false)?;
    let mut review = s.prepare_now(from).inspect_err(|e| s.say(&format!("An agent's install failed: {e:#}")))?;
    if a["add_to_installed"].as_bool().unwrap_or(false) {
        review = s.add_to_mod(&review.token).inspect_err(|_| s.drop_stage(&review.token))?;
    }
    let got = (|| -> Result<Value> {
        if let Some(b) = review.report.findings.iter().find(|f| f.level == Level::Block) {
            return Ok(json!({
                "installed": false, "refused": format!("{}. {}", b.title, b.detail), "check": report(&review.report),
                "next": "Palm does not install past a conflict. Tell the user what the check found. A choice of version or replacing game files can be settled in Palm's window.",
            }));
        }
        if !accept && review.report.findings.iter().any(|f| f.level == Level::Warn) {
            return Ok(json!({
                "installed": false, "needsConfirmation": true, "check": report(&review.report),
                "next": "The check found possible problems. Show them to the user; if they still want the mod, call install_mod again with accept_warnings true.",
            }));
        }
        let rec = s.install_now(&review.token, accept, &|_, _, _| {})?;
        Ok(json!({
            "installed": true, "uid": rec.info.uid, "name": rec.info.name, "version": rec.version, "files": rec.files.len(),
            "programsLeftOut": review.ask.iter().map(|p| &p.file).collect::<Vec<_>>(),
            "undo": "Palm backed up every file it replaced. Uninstall puts them back; Settings, Backups can undo this change.",
        }))
    })();
    s.drop_stage(&review.token);
    got.inspect_err(|e: &anyhow::Error| s.say(&format!("An agent's install failed: {e:#}")))
}

/// Wait for a download this process started. The agent's process ends with the client, and so would it.
async fn arrived(s: &App, id: &str) -> Result<()> {
    let start = Instant::now();
    loop {
        let i = s.downloads.get(id)?;
        match i.state {
            State::Done => return Ok(()),
            State::Failed => bail!(i.error.unwrap_or_else(|| "The download failed".into())),
            _ if start.elapsed() > Duration::from_secs(20 * 60) => bail!("The download took longer than 20 minutes, so Palm stopped waiting"),
            _ => tokio::time::sleep(Duration::from_millis(250)).await,
        }
    }
}

async fn update(s: &App, mut a: Value) -> Result<Value> {
    let rec = record(s, &arg(&a, "uid")?)?;
    let Some(u) = app::newer_for(s, &rec, false).await? else {
        return Ok(json!({ "updated": false, "why": format!("{} {} is the newest version Palm knows of", rec.info.name, rec.version.unwrap_or_default()) }));
    };
    a["uid"] = rec.info.uid.into();
    a["version"] = u.tag.clone().into();
    install(s, a).await
}

async fn switch(s: &App, a: Value) -> Result<Value> {
    let rec = record(s, &arg(&a, "uid")?)?;
    let on = a["on"].as_bool().context("on is missing")?;
    s.change("Switching the mod for an agent", |s| s.set_enabled_now(&rec.id, on))?;
    Ok(json!({ "uid": rec.info.uid, "name": rec.info.name, "on": on }))
}

async fn uninstall(s: &App, a: Value) -> Result<Value> {
    let rec = record(s, &arg(&a, "uid")?)?;
    let all = a["remove_changed"].as_bool().unwrap_or(false);
    let before = s.library.preview_uninstall(&rec.id)?;
    let kept = s.change("Uninstall for an agent", |s| s.uninstall_now(&rec.id, all, &|_, _, _| {}))?;
    Ok(json!({ "uninstalled": true, "name": rec.info.name, "putBack": before.restore.len(), "keptChanged": kept, "usedBy": before.dependents }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_valid_schema_and_a_unique_name() {
        for (i, t) in TOOLS.iter().enumerate() {
            let d = describe(t);
            assert_eq!(d["inputSchema"]["type"], "object", "{}", t.name);
            assert!(TOOLS[..i].iter().all(|o| o.name != t.name), "{}", t.name);
        }
        let change: Vec<_> = TOOLS.iter().filter(|t| t.change).map(|t| t.name).collect();
        assert_eq!(change, ["install_mod", "update_mod", "set_mod_enabled", "uninstall_mod"]);
    }

    #[test]
    fn command_line_arguments_keep_their_types() {
        let a = parse_args(&["query=gta 6".into(), "limit=5".into(), "on=true".into(), "uid=github:a/b".into()]).unwrap();
        assert_eq!(a, json!({ "query": "gta 6", "limit": 5, "on": true, "uid": "github:a/b" }));
        assert_eq!(parse_args(&[r#"{"uid":"x"}"#.into()]).unwrap(), json!({ "uid": "x" }));
        assert!(parse_args(&["oops".into()]).is_err());
    }

    fn opened() -> (tempfile::TempDir, App) {
        let t = tempfile::tempdir().unwrap();
        let s = App::open(t.path().into(), true, &|| Box::new(|_| {})).unwrap();
        (t, s)
    }

    #[tokio::test]
    async fn the_protocol_answers_requests_and_ignores_notifications() {
        let (_t, s) = opened();
        let init = answer(&s, &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } })).await.unwrap();
        assert_eq!((init["id"].as_i64(), init["result"]["protocolVersion"].as_str()), (Some(1), Some("2025-03-26")));
        assert!(answer(&s, &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await.is_none());
        let list = answer(&s, &json!({ "jsonrpc": "2.0", "id": "a", "method": "tools/list" })).await.unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), TOOLS.len());
        let nope = answer(&s, &json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/list" })).await.unwrap();
        assert_eq!(nope["error"]["code"], -32601);
    }

    #[tokio::test]
    async fn changes_wait_for_the_users_permission() {
        let (_t, s) = opened();
        // Off until the user turns it on: not even reading works.
        assert!(call(&s, "status", json!({})).await.unwrap_err().to_string().contains("may not connect"));
        assert!(!s.settings_now().agents_on);
        crate::fsx::write_json(&s.data.join("settings.json"), &json!({ "agentsOn": true })).unwrap();
        let r = answer(&s, &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "uninstall_mod", "arguments": { "uid": "x" } } })).await.unwrap();
        assert_eq!(r["result"]["isError"], true);
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("AI agents may change mods"));
        // Reading works once agents may connect.
        let st = call(&s, "status", json!({})).await.unwrap();
        assert_eq!((st["agentsMayChange"].as_bool(), st["gameRunning"].as_bool()), (Some(false), Some(false)));
    }

    #[test]
    fn a_change_elsewhere_makes_palm_busy() {
        let (_t, s) = opened();
        let other = App::open(s.data.clone(), true, &|| Box::new(|_| {})).unwrap();
        let held = other.claim(false).unwrap();
        assert_eq!(s.claim(false).err().unwrap().to_string(), app::BUSY);
        drop(held);
        assert!(s.claim(false).is_ok());
    }
}
