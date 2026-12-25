//! Download queue: two at a time, pause and resume, checksum check, and a list that
//! survives a restart.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::{io::AsyncWriteExt, sync::Semaphore};

use crate::{
    fsx,
    net::{Net, friendly},
    sources::ModInfo,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Queued,
    Active,
    Paused,
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub info: ModInfo,
    pub version: Option<String>,
    pub file: String,
    pub url: String,
    pub path: PathBuf,
    pub sha256: Option<String>,
    pub size: u64,
    pub received: u64,
    pub state: State,
    pub error: Option<String>,
    /// Bytes per second; only meaningful while active.
    #[serde(skip_deserializing, default)]
    pub speed: u64,
    pub etag: Option<String>,
    pub added: String,
}

const RUN: u8 = 0;
const PAUSE: u8 = 1;
const CANCEL: u8 = 2;

/// Seconds to wait before another try after a lost connection.
const PAUSES: [u64; 2] = if cfg!(test) { [0, 0] } else { [2, 6] };
/// Bytes that must arrive for a try to count as getting on.
const PROGRESS: u64 = if cfg!(test) { 1 } else { 1 << 20 };

pub type Notify = Box<dyn Fn(&[Item]) + Send + Sync>;

pub struct Downloads {
    file: PathBuf,
    net: Arc<Net>,
    items: Mutex<Vec<Item>>,
    /// Held while a list is saved and shown, so an older one never replaces a newer one.
    order: Mutex<()>,
    signals: Mutex<HashMap<String, Arc<AtomicU8>>>,
    slots: Semaphore,
    notify: Notify,
}

/// The connection failed, so trying again may help. Anything else will fail the same way.
#[derive(Debug)]
struct Lost(String);
impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Lost {}

enum End {
    Done,
    Stopped(u8),
}

impl Downloads {
    pub fn new(file: PathBuf, net: Arc<Net>, notify: Notify) -> Result<Arc<Self>> {
        let mut items: Vec<Item> = fsx::read_json(&file)?;
        for i in &mut items {
            // Interrupted by the app closing: keep what arrived and let the user resume.
            if matches!(i.state, State::Active | State::Queued) {
                i.state = State::Paused;
            }
            if i.state == State::Paused {
                i.received = std::fs::metadata(part(&i.path)).map(|m| m.len()).unwrap_or(0);
            }
            if i.state == State::Done && !i.path.exists() {
                i.state = State::Failed;
                i.error = Some("The downloaded file was moved or deleted".into());
                i.received = 0;
            }
        }
        Ok(Arc::new(Self { file, net, items: Mutex::new(items), order: Mutex::default(), signals: Mutex::default(), slots: Semaphore::new(2), notify }))
    }

    pub fn list(&self) -> Vec<Item> {
        self.items.lock().unwrap().clone()
    }
    pub fn get(&self, id: &str) -> Result<Item> {
        self.list().into_iter().find(|i| i.id == id).context("This download is no longer in the list")
    }

    fn edit(&self, id: &str, save: bool, f: impl FnOnce(&mut Item)) {
        let _in_order = self.order.lock().unwrap();
        let snapshot = {
            let mut items = self.items.lock().unwrap();
            if let Some(i) = items.iter_mut().find(|i| i.id == id) {
                f(i);
            }
            items.clone()
        };
        if save {
            // Losing the list is not worth failing a download over; the next change retries.
            let _ = fsx::write_json(&self.file, &snapshot);
        }
        (self.notify)(&snapshot);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add(self: &Arc<Self>, dir: &Path, info: ModInfo, version: Option<String>, file: String, url: String, size: u64, sha256: Option<String>) -> Result<String> {
        ensure!(fsx::safe_name(&file), "The file has an unsafe name: {file}");
        ensure!(url.starts_with("https://"), "Only secure downloads are allowed");
        std::fs::create_dir_all(dir).with_context(|| format!("Cannot use the download folder {}", dir.display()))?;
        // Found, named and added in one go: "Update all" adds several at the same moment, and two
        // with one id or one file would get mixed up.
        let mut items = self.items.lock().unwrap();
        if let Some(i) = items.iter().find(|i| i.url == url && i.sha256 == sha256).cloned() {
            drop(items);
            match i.state {
                State::Failed | State::Paused => self.start(&i.id),
                State::Done if !i.path.exists() => self.start(&i.id),
                _ => {}
            }
            return Ok(i.id);
        }
        let id = format!("{}-{}", chrono::Utc::now().timestamp_millis(), items.len());
        let path = free_name(dir, &file, &items);
        let item = Item {
            id: id.clone(), info, version, file, url, path, sha256, size, received: 0,
            state: State::Queued, error: None, speed: 0, etag: None, added: chrono::Utc::now().to_rfc3339(),
        };
        items.insert(0, item);
        drop(items);
        self.start(&id);
        Ok(id)
    }

    /// Start, resume or retry.
    pub fn start(self: &Arc<Self>, id: &str) {
        let signal = Arc::new(AtomicU8::new(RUN));
        {
            let mut signals = self.signals.lock().unwrap();
            if signals.contains_key(id) {
                return; // already running or waiting
            }
            signals.insert(id.into(), signal.clone());
        }
        self.edit(id, true, |i| {
            i.state = State::Queued;
            i.received = std::fs::metadata(part(&i.path)).map(|m| m.len()).unwrap_or(0);
            i.error = None;
        });
        let (me, id) = (self.clone(), id.to_string());
        tokio::spawn(async move {
            let end = {
                // Paused or cancelled while waiting: give the place up at once.
                let slot = tokio::select! {
                    s = me.slots.acquire() => Some(s),
                    () = stopped(&signal) => None,
                };
                match slot {
                    Some(_held) => {
                        let size = || me.get(&id).ok().and_then(|i| std::fs::metadata(part(&i.path)).ok()).map_or(0, |m| m.len());
                        let (mut tries, mut had) = (0, size());
                        let mut end = me.transfer(&id, &signal).await;
                        while end.as_ref().is_err_and(|e| e.is::<Lost>()) {
                            // A large file over a weak line breaks off often. While more of it arrives, it goes on.
                            let has = size();
                            tries = if has >= had + PROGRESS { 0 } else { tries + 1 };
                            // The most so far: a server that starts over each time must not keep this going for ever.
                            had = had.max(has);
                            let Some(pause) = PAUSES.get(tries.max(1) - 1) else { break };
                            let pause = *pause;
                            tokio::select! {
                                () = tokio::time::sleep(Duration::from_secs(pause)) => {}
                                () = stopped(&signal) => {}
                            }
                            end = me.transfer(&id, &signal).await;
                        }
                        end
                    }
                    None => Ok(End::Stopped(signal.load(Ordering::SeqCst))),
                }
            };
            me.signals.lock().unwrap().remove(&id);
            match end {
                Ok(End::Done) => me.edit(&id, true, |i| i.state = State::Done),
                Ok(End::Stopped(CANCEL)) => me.forget(&id),
                Ok(End::Stopped(_)) => me.edit(&id, true, |i| i.state = State::Paused),
                Err(e) => {
                    let why = crate::fsx::explain(&e);
                    if let Ok(i) = me.get(&id) {
                        me.say(&i, &format!("failed: {why}"));
                    }
                    me.edit(&id, true, |i| {
                        i.state = State::Failed;
                        i.error = Some(why);
                    });
                }
            }
        });
    }

    fn say(&self, i: &Item, what: &str) {
        crate::app::say(self.file.parent().unwrap_or(&self.file), &format!("Download {} ({}) {}: {what}", i.info.uid, i.info.source, i.file));
    }
    fn signal(&self, id: &str, what: u8) -> bool {
        let signals = self.signals.lock().unwrap();
        signals.get(id).inspect(|s| s.store(what, Ordering::SeqCst)).is_some()
    }
    pub fn pause(&self, id: &str) {
        self.signal(id, PAUSE);
    }
    /// Stop and remove, including whatever was downloaded so far.
    pub fn cancel(&self, id: &str) {
        if !self.signal(id, CANCEL) {
            self.forget(id);
        }
    }
    fn forget(&self, id: &str) {
        if let Ok(i) = self.get(id) {
            let _ = std::fs::remove_file(part(&i.path));
        }
        self.items.lock().unwrap().retain(|i| i.id != id);
        self.edit(id, true, |_| {});
    }
    /// Take finished entries off the list. The files stay unless `delete` is set.
    pub fn clear_done(&self, delete: bool) {
        for i in self.list().iter().filter(|i| i.state == State::Done) {
            if delete {
                let _ = std::fs::remove_file(&i.path);
            }
            self.forget(&i.id);
        }
    }

    async fn transfer(&self, id: &str, signal: &AtomicU8) -> Result<End> {
        let item = self.get(id)?;
        let tmp = part(&item.path);
        let host = reqwest::Url::parse(&item.url)?.host_str().unwrap_or_default().to_string();
        if let Some(why) = self.net.waiting(&host) {
            bail!(why);
        }
        let mut have = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
        // Without an ETag there is no telling whether the rest belongs to the same file.
        if item.etag.is_none() || (item.size > 0 && have >= item.size) {
            have = 0;
        }
        let resumed = |req: reqwest::RequestBuilder| match &item.etag {
            Some(tag) if have > 0 => req.header("Range", format!("bytes={have}-")).header("If-Range", tag),
            _ => req,
        };
        let ask = async {
            let e = match resumed(self.net.client.get(&item.url)).send().await {
                Ok(r) => return Ok(r),
                Err(e) => Lost(friendly(&host, &e).to_string()),
            };
            let Some(req) = self.net.through_api(&item.url).await else { return Err(e) };
            self.say(&item, &format!("{e}, so it is asked for through GitHub's API"));
            resumed(req).send().await.ok().filter(|r| r.status().is_success()).ok_or(e)
        };
        self.edit(id, true, |i| i.state = State::Active);
        let resp = tokio::select! {
            r = ask => r?,
            () = stopped(signal) => return Ok(End::Stopped(signal.load(Ordering::SeqCst))),
        };
        // Hosts only: the full address can carry a token.
        let via = resp.url().host_str().filter(|h| *h != host).map(|h| format!(" -> {h}")).unwrap_or_default();
        self.say(&item, &format!("direct from {host}{via}, HTTP {}", resp.status().as_u16()));
        if self.net.limited(&resp) {
            bail!("{host} is limiting downloads right now. Try again later.");
        }
        if resp.status().is_server_error() {
            bail!(Lost(format!("{host} answered with error {}", resp.status().as_u16())));
        }
        ensure!(resp.status().is_success(), "{host} answered with error {}", resp.status().as_u16());
        let page = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("text/html"));
        ensure!(!page, "{host} sent a web page instead of the file. Open the mod's page and download it there.");
        let resuming = resp.status().as_u16() == 206;
        if !resuming {
            have = 0;
        }
        let total = resp.content_length().map_or(item.size, |n| n + have);
        // Weak tags cannot be used to resume.
        let etag = resp.headers().get("etag").and_then(|v| v.to_str().ok()).filter(|t| !t.starts_with("W/")).map(str::to_owned);
        self.edit(id, true, |i| {
            i.size = total;
            i.received = have;
            if !resuming {
                i.etag = etag;
            }
        });
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resuming)
            .truncate(!resuming)
            .open(&tmp)
            .await
            .with_context(|| format!("Cannot write to {}", tmp.display()))?;
        let mut stream = resp.bytes_stream();
        let (mut tick, mut mark) = (Instant::now(), have);
        loop {
            let next = tokio::select! {
                n = stream.next() => n,
                () = stopped(signal) => {
                    file.flush().await?;
                    return Ok(End::Stopped(signal.load(Ordering::SeqCst)));
                }
            };
            let Some(chunk) = next else { break };
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    file.flush().await?; // keep it for a resume
                    bail!(Lost(friendly(&host, &e).to_string()));
                }
            };
            file.write_all(&chunk).await.context("Cannot write the download. Is the disk full?")?;
            have += chunk.len() as u64;
            let dt = tick.elapsed();
            if dt >= Duration::from_millis(300) {
                let speed = ((have - mark) as f64 / dt.as_secs_f64()) as u64;
                (tick, mark) = (Instant::now(), have);
                self.edit(id, false, |i| {
                    i.received = have;
                    i.speed = speed;
                });
            }
        }
        file.sync_all().await?;
        drop(file);
        if total > 0 && have != total {
            bail!(Lost(format!("The download ended early ({have} of {total} bytes). Retry to continue.")));
        }
        if let Some(want) = &item.sha256 {
            let t = tmp.clone();
            let got = tokio::task::spawn_blocking(move || fsx::sha256_file(&t)).await??;
            if !got.eq_ignore_ascii_case(want) {
                let _ = std::fs::remove_file(&tmp);
                self.edit(id, false, |i| i.received = 0);
                bail!("The file does not match its published SHA-256, so Palm deleted it. Retry, or tell the author if it keeps happening.");
            }
        }
        std::fs::rename(&tmp, &item.path).with_context(|| format!("Saving {}", item.path.display()))?;
        self.edit(id, false, |i| {
            i.received = have;
            i.size = have;
        });
        Ok(End::Done)
    }
}

async fn stopped(signal: &AtomicU8) {
    while signal.load(Ordering::SeqCst) == RUN {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn part(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.part", path.display()))
}

/// `name.zip`, or `name (2).zip` when that is taken on disk or in the queue.
pub fn free_name(dir: &Path, file: &str, items: &[Item]) -> PathBuf {
    let (stem, ext) = file.rsplit_once('.').map_or((file, String::new()), |(s, e)| (s, format!(".{e}")));
    (1..)
        .map(|n| dir.join(if n == 1 { file.to_string() } else { format!("{stem} ({n}){ext}") }))
        .find(|p| !p.exists() && !items.iter().any(|i| i.path == *p))
        .expect("unbounded")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_never_collide() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("a.zip"), "").unwrap();
        assert_eq!(free_name(t.path(), "a.zip", &[]), t.path().join("a (2).zip"));
        assert_eq!(free_name(t.path(), "b.zip", &[]), t.path().join("b.zip"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_release_file_comes_through_the_api_when_github_does_not_answer() {
        use crate::net::tests::{ok, stand_in};
        let t = tempfile::tempdir().unwrap();
        let url = "https://127.0.0.1:1/ann/mod/releases/download/v1/mod.zip";
        let release = |api: &str| ok(&format!(r#"{{"assets":[{{"browser_download_url":"https://127.0.0.1:1/other","url":"http://{api}/no"}},{{"browser_download_url":"{url}","url":"http://{api}/file"}}]}}"#));
        // The file is on a stand-in of its own, as its address must be known before the release names it.
        let (files, asked) = stand_in(vec![ok("the mod")]);
        let (api, looked) = stand_in(vec![release(&files)]);
        let net = Net::new(t.path().join("cache"), None).unwrap().pointed("https://127.0.0.1:1", &format!("http://{api}"));
        let all = Downloads::new(t.path().join("downloads.json"), Arc::new(net), Box::new(|_| {})).unwrap();
        let id = all.add(t.path(), ModInfo::default(), None, "mod.zip".into(), url.into(), 0, Some(hex::encode(<sha2::Sha256 as sha2::Digest>::digest("the mod")))).unwrap();
        for _ in 0..200 {
            if !matches!(all.get(&id).unwrap().state, State::Queued | State::Active) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let got = all.get(&id).unwrap();
        assert_eq!((got.state, got.error), (State::Done, None));
        assert_eq!(std::fs::read_to_string(got.path).unwrap(), "the mod");
        assert!(looked.recv().unwrap().starts_with("get /repos/ann/mod/releases/tags/v1 "));
        assert!(asked.recv().unwrap().contains("accept: application/octet-stream"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_line_that_keeps_breaking_still_gets_the_whole_file() {
        use crate::net::tests::stand_in;
        let run = async |replies: Vec<String>| {
            let t = tempfile::tempdir().unwrap();
            let (host, asked) = stand_in(replies);
            let net = Net::new(t.path().join("cache"), None).unwrap();
            let all = Downloads::new(t.path().join("downloads.json"), Arc::new(net), Box::new(|_| {})).unwrap();
            // Put in the list by hand: only a secure address may be added.
            let id = "1".to_string();
            all.items.lock().unwrap().push(Item {
                id: id.clone(), info: ModInfo::default(), version: None, file: "mod.zip".into(), url: format!("http://{host}/mod.zip"), path: t.path().join("mod.zip"),
                sha256: None, size: 0, received: 0, state: State::Queued, error: None, speed: 0, etag: None, added: String::new(),
            });
            all.start(&id);
            for _ in 0..200 {
                if !matches!(all.get(&id).unwrap().state, State::Queued | State::Active) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let got = all.get(&id).unwrap();
            (got.state, std::fs::read_to_string(got.path).unwrap_or_default(), asked.try_iter().count())
        };
        // Each answer promises the rest and breaks off after one letter.
        let rest = |n: usize, status: &str, sent: &str| format!("HTTP/1.1 {status}\r\nETag: \"a\"\r\nContent-Length: {n}\r\nConnection: close\r\n\r\n{sent}");
        let mut replies = vec![rest(6, "200 OK", "p")];
        replies.extend(["a", "l", "m", "e"].iter().enumerate().map(|(i, c)| rest(5 - i, "206 Partial Content", c)));
        replies.push(rest(1, "206 Partial Content", "r"));
        assert_eq!(run(replies).await, (State::Done, "palmer".into(), 6));
        // A server that starts over each time gets nowhere, so Palm gives up.
        let (state, _, asked) = run((0..9).map(|_| rest(6, "200 OK", "pa")).collect()).await;
        assert!(state == State::Failed && asked < 9, "{asked} tries");
    }

    #[tokio::test]
    #[ignore = "gets a small file from the real GitHub"]
    async fn the_real_api_gives_the_same_file() {
        let t = tempfile::tempdir().unwrap();
        let net = Net::new(t.path().join("cache"), None).unwrap();
        let url = "https://github.com/c4k3ss/GTA-VI-Spotify-Radio/releases/download/v0.3.4/SHA256SUMS.txt";
        let direct = net.client.get(url).send().await.unwrap().text().await.unwrap();
        let r = net.through_api(url).await.unwrap().send().await.unwrap();
        assert!(r.status().is_success() && r.url().host_str() != Some("github.com"), "{}", r.url());
        assert_eq!(r.text().await.unwrap(), direct);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn downloads_added_at_the_same_moment_stay_apart() {
        let t = tempfile::tempdir().unwrap();
        let net = Arc::new(Net::new(t.path().join("cache"), None).unwrap());
        let all = Downloads::new(t.path().join("downloads.json"), net, Box::new(|_| {})).unwrap();
        let rt = tokio::runtime::Handle::current();
        let go = std::sync::Barrier::new(8);
        std::thread::scope(|s| {
            for n in 0..8 {
                let (all, rt, go, dir) = (&all, &rt, &go, t.path());
                s.spawn(move || {
                    let _in = rt.enter();
                    go.wait();
                    // Nothing answers there; only the list matters.
                    all.add(dir, ModInfo::default(), None, "mod.zip".into(), format!("https://127.0.0.1:1/{n}"), 0, None).unwrap();
                });
            }
        });
        let list = all.list();
        let ids: std::collections::HashSet<_> = list.iter().map(|i| &i.id).collect();
        let paths: std::collections::HashSet<_> = list.iter().map(|i| &i.path).collect();
        assert_eq!((list.len(), ids.len(), paths.len()), (8, 8, 8));
    }
}
