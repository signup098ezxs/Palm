//! "Report a problem": collects what helps to find a bug, takes out what is private, and sends it to Palm's
//! report inbox once the user says so. What is sent is what the user could review, cleaned once more.

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tauri::State as Tauri;

use crate::{
    app::{self, App, Res, lock, say, text},
    compat::Level,
    downloads, fsx, runner, saves,
};

/// The address of Palm's report inbox (`reports/` in the repository). Empty until one is running:
/// Palm then offers to save the report as a file instead. An address is no secret, and no key belongs here.
const INBOX: &str = "https://palm-reports.palm-mods.workers.dev";

/// PALM_REPORTS_URL points a debug build at an inbox on this PC.
fn inbox() -> String {
    let test = if cfg!(debug_assertions) { std::env::var("PALM_REPORTS_URL").ok() } else { None };
    test.unwrap_or_else(|| INBOX.into())
}

/// The longest text of one file. The end is kept: that is where it went wrong.
const FILE_MOST: usize = 120_000;
/// How long a crash report stays of interest.
const FRESH: u64 = 7 * 86_400;

/// What the user filled in, and what went wrong when Palm offered the report itself.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Draft {
    /// Made once for each report, so the inbox stores one sent twice only once.
    pub key: String,
    pub title: String,
    pub category: String,
    pub description: String,
    pub steps: String,
    pub expected: String,
    pub actual: String,
    pub frequency: String,
    pub error: String,
}

/// A finished report, as the review shows it and the inbox takes it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Made {
    #[serde(flatten)]
    pub draft: Draft,
    pub version: String,
    pub build: String,
    pub os: String,
    pub runner: String,
    /// The same for the same error, whatever its paths and numbers. Empty without one.
    pub fingerprint: String,
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sent {
    pub key: String,
    /// Given by the inbox; empty while it waits to be sent.
    pub id: String,
    pub at: String,
    pub title: String,
    pub version: String,
    pub fingerprint: String,
}

/// What Palm's developer and the user wrote to each other about one report.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Chat {
    pub key: String,
    pub id: String,
    pub status: String,
    pub fixed_in: String,
    /// The user asked to open it again and has no answer yet.
    pub reopen: bool,
    pub messages: Vec<Message>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    n: u64,
    at: String,
    /// From Palm's developer.
    dev: bool,
    text: String,
    /// When the other side opened it; empty until then.
    seen: String,
    /// It asks to open the closed report again.
    reopen: bool,
}

#[derive(Debug, Serialize)]
pub struct Mail {
    /// Newest first.
    sent: Vec<Sent>,
    chats: Vec<Chat>,
    /// Why there are no chats.
    error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reports {
    /// An inbox is set up for this Palm.
    ready: bool,
    /// Newest first.
    sent: Vec<Sent>,
    waiting: Vec<Sent>,
    /// The error Palm itself stopped at last time.
    crash: Option<String>,
}

// ---- Taking out what is private

fn re(p: &str) -> Regex {
    Regex::new(p).expect("a valid pattern")
}

/// Pattern and what takes its place, in this order.
static PRIVATE: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
    vec![
        (re(r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|\z)"), "<removed>"),
        // Someone who has the address of a webhook can post with it.
        (re(r"(?i)(/api/webhooks/)[^\s\x22']+"), "$1<removed>"),
        // An address keeps its site and path. A login in it and everything after "?" go: both carry keys.
        (re(r"(?i)\b([a-z][a-z0-9+.-]*://)[^\s/@\x22']+@"), "$1"),
        (re(r"(?i)\b(https?://[^\s?#\x22'<>]+)[?#][^\s\x22'<>]+"), "$1?<removed>"),
        // A header of cookies or a sign-in: the rest of the line belongs to it.
        (re(r"(?i)\b((?:set-)?cookie|(?:proxy-)?authorization)(\x22?\s*[:=]\s*)[^\r\n]+"), "$1$2<removed>"),
        (re(r"(?i)\b(bearer|basic)\s+[a-z0-9._~+/=-]{8,}"), "$1 <removed>"),
        (re(r"(?i)([\w-]*(?:password|passwd|passwort|secret|token|api[_-]?key|access[_-]?key|private[_-]?key|session[_-]?id|credential)[\w-]*\x22?\s*[:=]\s*)(?:\x22[^\x22\r\n]*\x22|'[^'\r\n]*'|[^\s\x22',;&}]+)"), "$1<removed>"),
        (re(r"\b(?:gh[a-z]_[A-Za-z0-9]{20,}|github_pat_\w{20,}|sk-[\w-]{16,}|xox[a-z]-[\w-]{10,}|A(?:KIA|SIA)[A-Z0-9]{16}|AIza[\w-]{30,}|eyJ[\w-]{8,}\.[\w-]{8,}(?:\.[\w-]*)?)"), "<removed>"),
        (re(r"(Signed in to GitHub as )\S+"), "$1<removed>"),
        (re(r"(?i)\b[\w.+-]+@[\w-]+(?:\.[\w-]+)+\b"), "<email>"),
        (re(r"\bS-1-5-21(?:-\d+)+"), "<account>"),
        // Every user folder, also one of another account. Two backslashes are how a file in JSON writes one.
        (re(r"(?i)\b([a-z]:[\\/]+users[\\/]+)[^\\/:*?\x22<>|\r\n]+"), "$1<user>"),
        (re(r"(/(?:home|Users)/)[^/\s\x22']+"), "$1<user>"),
    ]
});

/// Names Windows gives, which would say who sent it. Short and everyday ones would take words out of the text.
fn names() -> Vec<Regex> {
    ["USERNAME", "COMPUTERNAME"]
        .iter()
        .filter_map(|n| std::env::var(n).ok())
        .filter(|n| n.chars().count() >= 4 && !["user", "admin", "administrator", "game", "games", "gaming", "palm", "vodka", "windows"].contains(&n.to_lowercase().as_str()))
        .map(|n| re(&format!(r"(?i)(^|[^\w]){}($|[^\w])", regex::escape(&n))))
        .collect()
}

pub fn clean(text: &str) -> String {
    let mut out = text.to_owned();
    for (find, put) in PRIVATE.iter() {
        out = find.replace_all(&out, *put).into_owned();
    }
    for n in names() {
        out = n.replace_all(&out, "$1<user>$2").into_owned();
    }
    out
}

/// Cleaned before it becomes JSON, where quotes and backslashes are written differently.
fn clean_all(v: &mut Value) {
    match v {
        Value::String(t) => *t = clean(t),
        Value::Array(a) => a.iter_mut().for_each(clean_all),
        Value::Object(o) => o.values_mut().for_each(clean_all),
        _ => {}
    }
}

fn page(mut v: Value) -> String {
    clean_all(&mut v);
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// The last part of a text, from the start of a line.
fn end(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    let mut from = text.len() - most;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let rest = &text[from..];
    rest.find('\n').map_or(rest, |i| &rest[i + 1..])
}

fn cut(text: &str, most: usize) -> String {
    text.trim().chars().take(most).collect()
}

fn fingerprint(error: &str) -> String {
    static PARTS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| vec![(re(r"https?://\S+"), "url"), (re(r"[a-z]:[\\/][^\x22'\r\n]*?(?:\.\w+|$|[\x22'\r\n])"), "path"), (re(r"\b[0-9a-f]{8,}\b"), "#"), (re(r"\d+"), "#"), (re(r"\s+"), " ")]);
    let first = error.trim().lines().next().unwrap_or_default().to_lowercase();
    if first.is_empty() {
        return String::new();
    }
    let same = PARTS.iter().fold(first, |t, (find, put)| find.replace_all(&t, *put).into_owned());
    hex::encode(&Sha256::digest(same)[..8])
}

// ---- Collecting

fn or_nothing(path: &Path) -> String {
    fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

fn age(path: &Path) -> Option<u64> {
    fs::metadata(path).ok()?.modified().ok()?.elapsed().ok().map(|d| d.as_secs())
}

fn runner_name(r: Option<&runner::Runner>) -> String {
    r.map(|r| format!("{} {}", r.name, r.version.as_deref().unwrap_or_default()).trim().to_owned()).unwrap_or_default()
}

/// Everything a report holds. `window`: errors the interface noted.
pub fn make(s: &App, draft: Draft, window: &[String]) -> Made {
    let current = s.runner();
    let os = sysinfo::System::long_os_version().unwrap_or_default();
    // A suggested feature: the form promises that no logs or lists go with it.
    if draft.category == "idea" {
        let runner = runner_name(current.as_ref().ok().and_then(Option::as_ref));
        return tidy(Made { draft, version: env!("CARGO_PKG_VERSION").into(), build: env!("PALM_COMMIT").into(), os, runner, ..Default::default() });
    }
    let set = s.settings();
    let targets = s.targets();
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let mut add = |name: &str, text: &str| {
        let text = clean(end(text, FILE_MOST));
        if !text.trim().is_empty() {
            files.insert(name.into(), text);
        }
    };
    let (old, log) = (or_nothing(&s.data.join("palm.old.log")), or_nothing(&s.data.join("palm.log")));
    add("application.log", &if log.len() < 20_000 { format!("{}{log}", end(&old, 20_000)) } else { log });
    add("frontend.log", &window.join("\n"));
    let crashes = ["crash.old.log", "crash.log"].map(|n| s.data.join(n)).into_iter().filter(|p| age(p).is_some_and(|a| a < FRESH)).map(|p| or_nothing(&p)).collect::<String>();
    add("crash.log", &crashes);
    // What the game and VISE wrote says nothing about Palm's own window or a download.
    if !["ui", "download"].contains(&draft.category.as_str())
        && let Ok(Some(r)) = &current
    {
        if let Some((_, text)) = saves::last_crash_text(&s.titles(r)).filter(|(at, _)| crate::net::unix().saturating_sub(*at) < FRESH) {
            add("game-crash.log", &text);
        }
        add("vise.log", end(&or_nothing(&r.dir.join("vise.log")), 40_000));
    }

    let memory = sysinfo::System::new_with_specifics(sysinfo::RefreshKind::nothing().with_memory(sysinfo::MemoryRefreshKind::nothing().with_ram())).map(|x| x.total_memory() >> 20).ok();
    let game = set.game_dir.as_deref().map(|d| (d, runner::validate_game(d).err().map(text)));
    let failed: Vec<_> = s.downloads.list().into_iter().filter(|i| i.state == downloads::State::Failed).map(|i| json!({"mod": i.info.name, "uid": i.info.uid, "source": i.info.source, "version": i.version, "file": i.file, "from": i.url, "added": i.added, "received": i.received, "size": i.size, "error": i.error})).collect();
    files.insert("diagnostics.json".into(), page(json!({
        "made": chrono::Utc::now().to_rfc3339(),
        "palm": {"version": env!("CARGO_PKG_VERSION"), "commit": env!("PALM_COMMIT"), "repository": env!("PALM_REPO"), "installed": app::is_installed(), "debug": cfg!(debug_assertions)},
        "system": {"os": os, "architecture": std::env::consts::ARCH, "memoryMb": memory},
        "game": {"chosen": game.is_some(), "folder": game.as_ref().map(|g| g.0), "error": game.as_ref().and_then(|g| g.1.clone()), "build": s.game_build()},
        "modsFolder": set.mods_dir,
        "settings": {"language": set.language, "classicLayout": set.classic_layout, "reduceMotion": set.reduce_motion, "autoUpdate": set.auto_update, "sourcesOn": set.sources_on, "sourcesOff": set.sources_off, "saveCopies": set.save_copies, "fetchLoaders": set.fetch_loaders, "loadersByHand": set.loaders_by_hand, "keysInGame": set.keys_in_game, "agentsOn": set.agents_on},
        "installProblems": s.problems(),
        "failedDownloads": failed,
    })));

    let of = |t: &app::TargetInfo| json!({"name": t.name, "version": t.version, "test": t.test, "current": t.current, "running": t.running, "mods": t.mods, "error": t.error, "warnings": t.warnings});
    let kinds: serde_json::Map<String, Value> = ["Vodka", "Shadder", "LMB", runner::SUSPECT].iter().map(|k| ((*k).into(), json!(targets.iter().any(|t| runner::kind(&t.exe) == Some(k))))).collect();
    files.insert("runner-info.json".into(), page(json!({
        "setUp": kinds,
        "all": targets.iter().map(of).collect::<Vec<_>>(),
        "current": match &current {
            Ok(Some(r)) => json!({"name": r.name, "version": r.version, "test": r.test, "custom": r.custom, "running": r.running, "folder": r.dir, "modsFolders": r.native_dirs, "modsOff": r.native_disabled, "vise": r.vise, "vicehook": r.vicehook_native, "warnings": r.warnings}),
            Ok(None) => Value::Null,
            Err(e) => json!({"error": format!("{e:#}")}),
        },
    })));

    let here = current.as_ref().ok().and_then(Option::as_ref);
    let (records, broken) = match s.library.load() {
        Ok(all) => (all, None),
        Err(e) => (vec![], Some(format!("{e:#}"))),
    };
    let mods: Vec<_> = records.iter().filter(|r| here.is_none_or(|h| runner::same_path(&h.dir, &r.runner_dir))).map(|r| {
        let found: Vec<_> = r.report.iter().flat_map(|x| &x.findings).filter(|f| f.level >= Level::Warn).map(|f| format!("{}: {}", f.title, f.detail)).collect();
        json!({"name": r.info.name, "uid": r.info.uid, "source": r.info.source, "version": r.version, "state": r.state(), "installed": r.installed_at, "updated": r.updated_at, "files": r.files.len(), "needs": r.needs, "keptVersion": r.keep, "changedByUser": r.self_built, "addedByHand": r.adopted, "warnings": found})
    }).collect();
    let loose: Vec<_> = here.map(runner::scan).unwrap_or_default().into_iter().filter(|f| !records.iter().any(|r| r.owns(&f.path))).map(|f| json!({"name": f.name, "slot": f.slot, "on": f.enabled})).collect();
    files.insert("mod-info.json".into(), page(json!({"error": broken, "mods": mods, "filesPutThereByHand": loose})));

    tidy(Made { fingerprint: fingerprint(&draft.error), draft, version: env!("CARGO_PKG_VERSION").into(), build: env!("PALM_COMMIT").into(), os, runner: runner_name(here), files })
}

/// The user's own words are cleaned too, and `report.json` says the same as the fields.
fn tidy(mut m: Made) -> Made {
    let d = &mut m.draft;
    for (t, most) in [(&mut d.title, 140), (&mut d.description, 4000), (&mut d.steps, 4000), (&mut d.expected, 2000), (&mut d.actual, 2000), (&mut d.error, 4000)] {
        *t = cut(&clean(t), most);
    }
    for t in m.files.values_mut() {
        *t = clean(t);
    }
    m.files.remove("report.json");
    let mut own = serde_json::to_value(&m).unwrap_or_default();
    if let Some(o) = own.as_object_mut() {
        o.remove("files");
        o.remove("key");
    }
    m.files.insert("report.json".into(), page(own));
    m
}

// ---- Sending, and trying again

/// Why a report was not taken. `again`: it may work later.
struct NotSent {
    why: String,
    again: bool,
}

async fn post(client: &reqwest::Client, url: &str, m: &Made) -> std::result::Result<String, NotSent> {
    let lost = |_| NotSent { why: "The report inbox could not be reached. Palm tries again when it starts.".into(), again: true };
    let r = client.post(format!("{url}/v1/reports")).timeout(Duration::from_secs(30)).json(m).send().await.map_err(lost)?;
    let code = r.status();
    let got: Value = r.json().await.unwrap_or_default();
    match got["id"].as_str() {
        Some(id) if code.is_success() => Ok(id.into()),
        _ if code.is_success() || code.is_server_error() || code.as_u16() == 429 => Err(NotSent { why: "The report inbox is not taking reports right now. Palm tries again when it starts.".into(), again: true }),
        _ => Err(NotSent { why: format!("The report inbox refused this report: {}", got["error"].as_str().unwrap_or(code.as_str())), again: false }),
    }
}

/// The key is part of a file name, so it is checked before every use.
fn outbox(data: &Path, key: &str) -> Result<PathBuf> {
    ensure!((32..=36).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'), "This report has no valid key");
    Ok(data.join("reports").join(format!("{key}.json")))
}

fn sent(data: &Path) -> Vec<Sent> {
    fsx::read_json(&data.join("reports.json")).unwrap_or_default()
}

fn waiting(data: &Path) -> Vec<Made> {
    let Ok(dir) = fs::read_dir(data.join("reports")) else { return vec![] };
    dir.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| fsx::read_json::<Made>(&e.path()).ok()).filter(|m| !m.draft.key.is_empty()).collect()
}

fn brief(m: &Made, id: &str) -> Sent {
    Sent { key: m.draft.key.clone(), id: id.into(), at: chrono::Utc::now().to_rfc3339(), title: m.draft.title.clone(), version: m.version.clone(), fingerprint: m.fingerprint.clone() }
}

/// Kept on disk until the inbox has it, so nothing is lost without a connection.
async fn deliver(s: &App, url: &str, m: &Made) -> Result<Sent> {
    ensure!(!url.is_empty(), "This Palm has no report inbox. Save the report as a file instead.");
    let file = outbox(&s.data, &m.draft.key)?;
    fs::create_dir_all(file.parent().context("No folder")?)?;
    fsx::write_json(&file, m)?;
    match post(&s.net.client, url, m).await {
        Ok(id) => {
            let done = brief(m, &id);
            let mut all = sent(&s.data);
            all.retain(|x| x.key != done.key);
            all.insert(0, done.clone());
            all.truncate(50);
            fsx::write_json(&s.data.join("reports.json"), &all)?;
            let _ = fs::remove_file(&file);
            say(&s.data, &format!("Sent report {id}"));
            Ok(done)
        }
        Err(e) => {
            if !e.again {
                let _ = fs::remove_file(&file);
            }
            say(&s.data, &format!("A report was not sent: {}", e.why));
            bail!(e.why)
        }
    }
}

/// Ask the inbox about the user's own reports. The key of each, made on this PC, opens that one only.
async fn chats(client: &reqwest::Client, url: &str, what: &str, body: Value) -> Result<Vec<Chat>> {
    #[derive(Deserialize)]
    struct Got {
        chats: Vec<Chat>,
    }
    ensure!(!url.is_empty(), "This Palm has no report inbox.");
    let r = client.post(format!("{url}/v1/chats{what}")).timeout(Duration::from_secs(30)).json(&body).send().await.ok().context("The report inbox could not be reached.")?;
    match r.status().as_u16() {
        200 => Ok(r.json::<Got>().await.ok().context("The report inbox is not answering right now.")?.chats),
        404 => bail!("The report inbox no longer has this report."),
        409 if what == "/reopen" => bail!("This report is already open again, or it has too many messages."),
        409 => bail!("This report is closed or has too many messages. Send a new report instead."),
        429 => bail!("Too many messages. Try again in a minute."),
        _ => bail!("The report inbox is not answering right now."),
    }
}

async fn chat(s: &App, what: &str, body: Value) -> Result<Chat> {
    chats(&s.net.client, &inbox(), what, body).await?.pop().context("The report inbox no longer has this report.")
}

async fn mail(s: &App, url: &str) -> Mail {
    let sent = sent(&s.data);
    // Nothing sent, nothing to ask.
    let got = if sent.is_empty() { Ok(vec![]) } else { chats(&s.net.client, url, "", json!({"keys": sent.iter().map(|r| &r.key).collect::<Vec<_>>()})).await };
    let (chats, error) = got.map_or_else(|e| (vec![], Some(format!("{e:#}"))), |c| (c, None));
    Mail { sent, chats, error }
}

/// Send what waits. The user already said yes to each of these.
pub async fn send_waiting(s: &App) -> usize {
    let url = inbox();
    let mut left = 0;
    for m in if url.is_empty() { vec![] } else { waiting(&s.data) } {
        left += usize::from(deliver(s, &url, &m).await.is_err());
    }
    left
}

// ---- Palm's own crashes

/// Note where Palm itself failed, for a report after the next start. Nothing is sent.
pub fn watch(data: PathBuf, tell: impl Fn(String) + Send + Sync + Clone + 'static) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        note_crash(&data, &p.to_string(), &std::backtrace::Backtrace::force_capture().to_string());
        // From a thread of its own: this one may hold a lock that telling needs.
        let (tell, what) = (tell.clone(), clean(&brief_panic(&p.to_string())));
        std::thread::spawn(move || tell(what));
        before(p);
    }));
}

/// Where it failed and why, the same right away and after the next start.
fn brief_panic(text: &str) -> String {
    text.lines().take(2).collect::<Vec<_>>().join(" ").trim().to_owned()
}

fn note_crash(data: &Path, what: &str, trace: &str) {
    let path = data.join("crash.log");
    // A failure that repeats says nothing new.
    if fs::metadata(&path).is_ok_and(|m| m.len() > 200_000) {
        return;
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "== {} Palm {} {}\n{what}\n{}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), env!("CARGO_PKG_VERSION"), env!("PALM_COMMIT"), trace.lines().take(80).collect::<Vec<_>>().join("\n"));
    }
}

/// The error Palm stopped at since the last start. Asking moves it aside, so it is offered once.
pub fn crashed(data: &Path) -> Option<String> {
    let text = or_nothing(&data.join("crash.log"));
    let last = text.rsplit("== ").next()?.split_once('\n')?.1;
    fs::rename(data.join("crash.log"), data.join("crash.old.log")).ok()?;
    Some(clean(&brief_panic(last))).filter(|t| !t.is_empty())
}

// ---- What the interface calls

#[tauri::command(async)]
pub fn report_state(s: Tauri<App>) -> Reports {
    Reports { ready: !inbox().is_empty(), sent: sent(&s.data), waiting: waiting(&s.data).iter().map(|m| brief(m, "")).collect(), crash: lock(&s.crashed).take() }
}

#[tauri::command(async)]
pub fn report_make(s: Tauri<App>, draft: Draft, window: Vec<String>) -> Made {
    make(&s, draft, &window)
}

#[tauri::command]
pub async fn report_send(s: Tauri<'_, App>, report: Made) -> Res<Sent> {
    deliver(&s, &inbox(), &tidy(report)).await.map_err(text)
}

#[tauri::command]
pub async fn report_mail(s: Tauri<'_, App>) -> Res<Mail> {
    Ok(mail(&s, &inbox()).await)
}

#[tauri::command]
pub async fn report_answer(s: Tauri<'_, App>, key: String, text: String) -> Res<Chat> {
    chat(&s, "/send", json!({"key": key, "text": cut(&clean(&text), 2000)})).await.map_err(app::text)
}

/// Ask to open a closed report again. The reason becomes a message about it.
#[tauri::command]
pub async fn report_reopen(s: Tauri<'_, App>, key: String, text: String) -> Res<Chat> {
    chat(&s, "/reopen", json!({"key": key, "text": cut(&clean(&text), 2000)})).await.map_err(app::text)
}

#[tauri::command]
pub async fn report_seen(s: Tauri<'_, App>, key: String, upto: u64) -> Res<Chat> {
    chat(&s, "/seen", json!({"key": key, "upto": upto})).await.map_err(app::text)
}

#[tauri::command]
pub async fn report_retry(s: Tauri<'_, App>) -> Res<usize> {
    Ok(send_waiting(&s).await)
}

/// Throw away a report that still waits.
#[tauri::command(async)]
pub fn report_drop(s: Tauri<App>, key: String) -> Res<()> {
    outbox(&s.data, &key).and_then(|f| Ok(fs::remove_file(f)?)).map_err(text)
}

/// The same report as a zip on this PC, to look at or to send some other way.
#[tauri::command(async)]
pub fn report_save(s: Tauri<App>, report: Made) -> Res<PathBuf> {
    save(&s.data, &tidy(report)).map_err(text)
}

fn save(data: &Path, m: &Made) -> Result<PathBuf> {
    outbox(data, &m.draft.key)?;
    let path = data.join("reports").join(format!("palm-report-{}.zip", &m.draft.key[..8]));
    fs::create_dir_all(data.join("reports"))?;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for (name, text) in &m.files {
        ensure!(fsx::safe_name(name), "Unknown file {name}");
        z.start_file(name, zip::write::SimpleFileOptions::default())?;
        z.write_all(text.as_bytes())?;
    }
    fsx::write_atomic(&path, &z.finish()?.into_inner())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn private_things_are_taken_out_and_the_rest_stays() {
        for (from, to) in [
            (r"C:\Users\Jane Doe\AppData\Local\Vodka\mods\a.asi is missing", r"C:\Users\<user>\AppData\Local\Vodka\mods\a.asi is missing"),
            (r#"{"p":"d:\\users\\jane\\x"}"#, r#"{"p":"d:\\users\\<user>\\x"}"#),
            ("/home/jane/.wine/x", "/home/<user>/.wine/x"),
            ("https://jane:pw@site.com/a?token=1&b=2 failed", "https://site.com/a?<removed> failed"),
            ("https://discord.com/api/webhooks/12/abC-d", "https://discord.com/api/webhooks/<removed>"),
            ("Cookie: a=b; session=c", "Cookie: <removed>"),
            ("authorization: Bearer abcdefghijkl", "authorization: <removed>"),
            ("sent Bearer abcdefghijkl.mn on", "sent Bearer <removed> on"),
            (r#""api_key": "x y", "n": 1"#, r#""api_key": <removed>, "n": 1"#),
            ("github_token=abc; password = 'a b'", "github_token=<removed>; password = <removed>"),
            ("got ghp_abcdefghijklmnopqrstuvwxyz0123 here", "got <removed> here"),
            ("eyJhbGciOiJI.eyJzdWIiOiIx.abc-d", "<removed>"),
            ("-----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----\nok", "<removed>\nok"),
            ("Signed in to GitHub as jane-d", "Signed in to GitHub as <removed>"),
            ("mail jane.doe+x@mail.example.com now", "mail <email> now"),
            ("Download github:a/b v1.1.zip: direct from github.com, HTTP 200, build 1.0.2.1", "Download github:a/b v1.1.zip: direct from github.com, HTTP 200, build 1.0.2.1"),
        ] {
            assert_eq!(clean(from), to);
            assert_eq!(clean(to), to, "cleaning twice changes nothing more");
        }
    }

    #[test]
    fn the_same_error_has_the_same_fingerprint() {
        let a = fingerprint(r"Could not write C:\Users\<user>\mods\a.asi (os error 5)");
        assert_eq!(a, fingerprint(r"could not write D:\Games\b.asi (os error 32)"));
        assert_eq!(a.len(), 16);
        assert_ne!(a, fingerprint("The download failed"));
        assert_eq!(fingerprint(" \n"), "");
    }

    fn app(t: &Path) -> App {
        App::open(t.join("data"), true, &|| Box::new(|_| {})).unwrap()
    }

    #[test]
    fn a_report_holds_the_logs_and_no_secrets() {
        let t = tempfile::tempdir().unwrap();
        let s = app(t.path());
        say(&s.data, "Download failed: https://x.com/f?key=SECRET1");
        note_crash(&s.data, "panicked at SECRET1@mail.com", "0: here");
        let d = Draft { key: KEY.into(), title: "  Broken \\ api_key=SECRET1 ".into(), category: "install".into(), frequency: "once".into(), error: "It failed (os error 5)".into(), ..Default::default() };
        let m = make(&s, d, &["12:00 token=SECRET1 TypeError".into()]);
        for f in ["application.log", "crash.log", "diagnostics.json", "frontend.log", "mod-info.json", "report.json", "runner-info.json"] {
            assert!(m.files.contains_key(f), "{f} is missing");
        }
        assert!(!serde_json::to_string(&m).unwrap().contains("SECRET1"));
        assert!(m.files.iter().filter(|(n, _)| n.ends_with(".json")).all(|(_, t)| serde_json::from_str::<Value>(t).is_ok()));
        let file = save(&s.data, &m).unwrap();
        assert_eq!(zip::ZipArchive::new(fs::File::open(file).unwrap()).unwrap().len(), m.files.len());
        // The window may leave files out, but what it puts in is cleaned like the rest.
        let mut back = m.clone();
        back.files.remove("mod-info.json");
        back.files.insert("frontend.log".into(), "password=SECRET1".into());
        let again = tidy(back);
        assert!(!again.files.contains_key("mod-info.json") && again.files["frontend.log"] == "password=<removed>");
        assert_eq!(crashed(&s.data).as_deref(), Some("panicked at <email> 0: here"));
        assert_eq!(crashed(&s.data), None, "offered once");
    }

    #[test]
    fn an_idea_holds_no_logs() {
        let t = tempfile::tempdir().unwrap();
        let s = app(t.path());
        say(&s.data, "Something happened");
        let d = Draft { key: KEY.into(), title: "A dark map".into(), category: "idea".into(), frequency: "once".into(), ..Default::default() };
        let m = make(&s, d, &["12:00 TypeError".into()]);
        assert_eq!(m.files.keys().collect::<Vec<_>>(), ["report.json"]);
        assert_eq!((m.draft.title.as_str(), m.version.as_str()), ("A dark map", env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn a_failure_of_palm_is_noted_and_told() {
        let t = tempfile::tempdir().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        watch(t.path().into(), move |w| {
            let _ = tx.send(w);
        });
        let _ = std::thread::spawn(|| panic!("broke at token=SECRET1")).join();
        let told = rx.recv_timeout(Duration::from_secs(20)).unwrap();
        let _ = std::panic::take_hook();
        assert!(told.contains("broke at token=<removed>") && !told.contains('\n'), "{told}");
        assert!(or_nothing(&t.path().join("crash.log")).contains(concat!("Palm ", env!("CARGO_PKG_VERSION"))));
        assert_eq!(crashed(t.path()), Some(told), "the same error now and after the next start");
    }

    /// Answers one request with this status and body.
    fn answer(code: &'static str, body: &'static str) -> String {
        use std::io::Read;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let (mut got, mut buf) = (vec![], [0; 4096]);
            loop {
                let n = c.read(&mut buf).unwrap_or(0);
                got.extend_from_slice(&buf[..n]);
                let t = String::from_utf8_lossy(&got).to_lowercase();
                let whole = t.find("\r\n\r\n").is_some_and(|h| {
                    let len = t.split("content-length: ").nth(1).and_then(|x| x.split("\r\n").next()?.parse::<usize>().ok()).unwrap_or(0);
                    got.len() >= h + 4 + len
                });
                if n == 0 || whole {
                    break;
                }
            }
            let _ = write!(c, "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        });
        url
    }

    #[tokio::test]
    async fn a_report_waits_until_the_inbox_takes_it() {
        let t = tempfile::tempdir().unwrap();
        let s = app(t.path());
        let m = tidy(Made { draft: Draft { key: KEY.into(), title: "T".into(), ..Default::default() }, ..Default::default() });
        assert!(deliver(&s, "", &m).await.is_err() && waiting(&s.data).is_empty(), "no inbox, nothing kept");
        for url in ["http://127.0.0.1:1".to_owned(), answer("503 Busy", "{}"), answer("429 Slow", r#"{"error":"x"}"#), answer("200 OK", "<html>")] {
            assert!(deliver(&s, &url, &m).await.is_err());
            assert_eq!(waiting(&s.data).len(), 1, "kept for later");
        }
        let id = deliver(&s, &answer("201 Created", r#"{"id":"P-22222222"}"#), &waiting(&s.data)[0]).await.unwrap().id;
        assert_eq!((id.as_str(), waiting(&s.data).len(), sent(&s.data).len()), ("P-22222222", 0, 1));
        assert!(deliver(&s, &answer("400 Bad", r#"{"error":"title is missing"}"#), &m).await.unwrap_err().to_string().contains("title is missing"));
        assert!(waiting(&s.data).is_empty(), "one that is refused never works later");
        // Its answers come with it. Without a connection the user still sees what was sent.
        let m = mail(&s, &answer("200 OK", r#"{"chats":[{"key":"k","id":"P-22222222","status":"new","fixedIn":"","messages":[{"n":3,"at":"x","dev":true,"text":"Hi","seen":""}]}]}"#)).await;
        assert_eq!((m.sent.len(), m.chats[0].messages[0].text.as_str(), m.error), (1, "Hi", None));
        for url in ["http://127.0.0.1:1".to_owned(), answer("401 No", "{}"), answer("200 OK", "<html>")] {
            let m = mail(&s, &url).await;
            assert!(m.sent.len() == 1 && m.chats.is_empty() && m.error.is_some());
        }
        assert!(outbox(&s.data, "../../settings").is_err() && outbox(&s.data, &"/".repeat(32)).is_err());
    }
}
