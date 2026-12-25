//! HTTPS with an on-disk cache. Repeats are answered locally until they expire, then
//! revalidated with ETags, and a host that says "slow down" is left alone until it is ready.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    fsx,
    signin::{self, Auth, Device, Step, Vault},
};

/// Identifies the program and nothing about the person using it.
const AGENT: &str = concat!("PalmModManager/", env!("CARGO_PKG_VERSION"));

pub struct Net {
    pub client: reqwest::Client,
    dir: PathBuf,
    /// Host -> unix time before which it must not be asked again.
    wait: Mutex<HashMap<String, u64>>,
    /// Questions GitHub's API still answers, and the unix time that count starts over.
    left: Mutex<Option<(u64, u64)>>,
    /// GitHub's API and its sign-in pages. Only a test or a debug build points them elsewhere.
    api: String,
    login_page: String,
    auth: Mutex<Option<Auth>>,
    vault: Option<Vault>,
    /// GitHub turned the saved sign-in down and Palm signed out by itself.
    pub dropped: AtomicBool,
}

/// Of GitHub's 60 anonymous questions an hour, those background work leaves for the user's own clicks.
const RESERVE: u64 = 40;

/// Said when GitHub answers 401 to a signed-in request.
pub const DROPPED: &str = "GitHub no longer accepts your sign-in, so Palm signed you out. Sign in again in Settings, Mod sources.";

#[derive(Serialize, Deserialize, Default)]
struct Meta {
    url: String,
    etag: Option<String>,
    at: u64,
}

pub struct Body {
    pub bytes: Vec<u8>,
    pub fetched_at: u64,
    /// Served from cache because the source could not be reached; holds the reason.
    pub stale: Option<String>,
}

pub fn unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Net {
    /// `vault` holds a GitHub sign-in, if the user made one.
    pub fn new(dir: PathBuf, vault: Option<Vault>) -> Result<Self> {
        // PALM_GITHUB_API points a debug build at a local stand-in, for testing the sign-in.
        let stand_in = std::env::var("PALM_GITHUB_API").ok().filter(|_| cfg!(debug_assertions));
        // The same for the report inbox: see `report::inbox`.
        let reports = cfg!(debug_assertions) && std::env::var_os("PALM_REPORTS_URL").is_some();
        let client = reqwest::Client::builder()
            .user_agent(AGENT)
            .https_only(stand_in.is_none() && !reports && !cfg!(test))
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30));
        // Tests talk to local stand-ins, which a system proxy must not intercept.
        let client = if cfg!(test) { client.no_proxy() } else { client }.build()?;
        let auth = Mutex::new(vault.as_ref().and_then(Vault::read));
        let (api, login_page) = match stand_in {
            Some(a) => (a.clone(), a),
            None => ("https://api.github.com".into(), "https://github.com".into()),
        };
        Ok(Self { client, dir, wait: Mutex::default(), left: Mutex::default(), api, login_page, auth, vault, dropped: AtomicBool::new(false) })
    }

    /// Error text when `host` asked us to wait.
    pub fn waiting(&self, host: &str) -> Option<String> {
        let until = *self.wait.lock().unwrap().get(host)?;
        let left = until.checked_sub(unix()).filter(|s| *s > 0)?;
        let hint = if self.is_api(host) && self.login().is_none() { " Signing in to GitHub in Settings raises the limit." } else { "" };
        Some(format!("{host} limits how often it can be asked. Try again in {} min.{hint}", left.div_ceil(60)))
    }

    #[cfg(test)]
    pub fn pointed(mut self, github: &str, api: &str) -> Self {
        (self.login_page, self.api) = (github.into(), api.into());
        self
    }

    #[cfg(test)]
    pub fn hold(&self, host: &str) {
        self.wait.lock().unwrap().insert(host.into(), unix() + 600);
    }

    fn is_api(&self, host: &str) -> bool {
        reqwest::Url::parse(&self.api).is_ok_and(|u| u.host_str() == Some(host))
    }

    /// The GitHub account Palm is signed in with.
    pub fn login(&self) -> Option<String> {
        self.auth.lock().unwrap().as_ref().map(|a| a.login.clone())
    }

    /// The token goes to GitHub's API and nowhere else: only an exact host match gets it.
    /// reqwest drops the header itself when a redirect leads to another host.
    fn token_for(&self, url: &reqwest::Url) -> Option<String> {
        let a = self.auth.lock().unwrap().as_ref()?.token.clone();
        (url.scheme() == "https" || cfg!(debug_assertions)).then_some(())?;
        let api = reqwest::Url::parse(&self.api).ok()?;
        (url.host_str() == api.host_str() && url.port_or_known_default() == api.port_or_known_default()).then_some(a)
    }

    /// Check a token with GitHub, then keep it. Returns the account's login.
    pub async fn sign_in(&self, token: &str) -> Result<String> {
        let token = token.trim();
        ensure!(!token.is_empty() && token.chars().all(|c| c.is_ascii_graphic()), "That does not look like a GitHub token.");
        let resp = self
            .client
            .get(format!("{}/user", self.api))
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| friendly("GitHub", &e))?;
        match resp.status().as_u16() {
            401 => bail!("GitHub did not accept this token. Check that it was copied whole and has not expired."),
            s if s >= 400 => bail!("GitHub answered with error {s}"),
            _ => {}
        }
        let me: serde_json::Value = resp.json().await.context("Unexpected answer from GitHub")?;
        let login = me["login"].as_str().filter(|l| !l.is_empty()).context("Unexpected answer from GitHub")?.to_string();
        let auth = Auth { login: login.clone(), token: token.into() };
        if let Some(v) = &self.vault {
            v.write(&auth)?;
        }
        *self.auth.lock().unwrap() = Some(auth);
        self.dropped.store(false, Ordering::SeqCst);
        // A wait from the anonymous limit does not apply to the new one.
        *self.left.lock().unwrap() = None;
        if let Some(h) = reqwest::Url::parse(&self.api).ok().and_then(|u| u.host_str().map(str::to_owned)) {
            self.wait.lock().unwrap().remove(&h);
        }
        Ok(login)
    }

    pub fn sign_out(&self) -> Result<()> {
        *self.auth.lock().unwrap() = None;
        self.vault.as_ref().map_or(Ok(()), Vault::delete)
    }

    /// Start GitHub's device flow: the user types the returned code on GitHub's page.
    pub async fn device_start(&self) -> Result<Device> {
        ensure!(!signin::GITHUB_CLIENT_ID.is_empty(), "Sign in with a token instead.");
        let resp = self
            .client
            .post(format!("{}/login/device/code", self.login_page))
            .header("Accept", "application/json")
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(signin::device_request(signin::GITHUB_CLIENT_ID))
            .send()
            .await
            .map_err(|e| friendly("GitHub", &e))?;
        ensure!(resp.status().is_success(), "GitHub answered with error {}", resp.status().as_u16());
        resp.json().await.context("Unexpected answer from GitHub")
    }

    /// Ask for the token at GitHub's pace until the user has entered the code, then sign in with it.
    pub async fn device_wait(&self, d: &Device, cancelled: impl Fn() -> bool) -> Result<String> {
        let deadline = unix() + d.expires_in;
        let mut every = d.interval.max(1);
        loop {
            tokio::time::sleep(Duration::from_secs(every)).await;
            ensure!(!cancelled(), "The sign-in was cancelled.");
            ensure!(unix() < deadline, "The code expired before it was entered. Start the sign-in again.");
            let answer: serde_json::Value = self
                .client
                .post(format!("{}/login/oauth/access_token", self.login_page))
                .header("Accept", "application/json")
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(signin::token_request(signin::GITHUB_CLIENT_ID, &d.device_code))
                .send()
                .await
                .map_err(|e| friendly("GitHub", &e))?
                .json()
                .await
                .context("Unexpected answer from GitHub")?;
            match signin::step(&answer, &mut every) {
                Step::Done(token) => return self.sign_in(&token).await,
                Step::Wait(_) => {}
                Step::Fail(why) => bail!(why),
            }
        }
    }

    /// May work the user did not ask for put a question to GitHub's API now?
    pub fn spare(&self) -> bool {
        let used_up = self.left.lock().unwrap().is_some_and(|(n, reset)| n <= RESERVE && unix() < reset);
        !used_up && reqwest::Url::parse(&self.api).is_ok_and(|u| self.waiting(u.host_str().unwrap_or_default()).is_none())
    }

    /// Note a rate-limit answer. Returns true when the response was one.
    pub fn limited(&self, resp: &reqwest::Response) -> bool {
        let h = |n: &str| resp.headers().get(n).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
        // Searches have a count of their own.
        let core = resp.headers().get("x-ratelimit-resource").is_none_or(|v| v == "core");
        if let (true, Some(n), Some(reset)) = (core && resp.url().host_str().is_some_and(|x| self.is_api(x)), h("x-ratelimit-remaining"), h("x-ratelimit-reset")) {
            *self.left.lock().unwrap() = Some((n, reset));
        }
        let code = resp.status().as_u16();
        if code != 429 && !(code == 403 && (h("x-ratelimit-remaining") == Some(0) || h("retry-after").is_some())) {
            return false;
        }
        let until = h("retry-after").map(|s| unix() + s).or(h("x-ratelimit-reset")).unwrap_or(unix() + 300);
        let host = resp.url().host_str().unwrap_or_default().to_string();
        self.wait.lock().unwrap().insert(host, until.min(unix() + 86_400));
        true
    }

    /// Fetch at most `max` bytes, at most once per `ttl` seconds.
    ///
    /// Answers are cached by address alone, signed in or not. Sharing them between accounts is
    /// harmless: the sign-in Palm asks for carries no permission, so GitHub answers with the same
    /// public data it gives everyone.
    pub async fn get(&self, url: &str, ttl: u64, max: usize, fresh: bool) -> Result<Body> {
        let key = hex::encode(Sha256::digest(url.as_bytes()));
        let (body, meta_path) = (self.dir.join(&key), self.dir.join(format!("{key}.json")));
        let meta: Meta = fsx::read_json(&meta_path).unwrap_or_default();
        let cached = std::fs::read(&body).ok().filter(|_| meta.url == url);
        // Even "refresh" will not ask for the same thing twice within a minute.
        let ttl = if fresh { 60 } else { ttl };
        if let Some(bytes) = &cached
            && unix().saturating_sub(meta.at) < ttl
        {
            return Ok(Body { bytes: bytes.clone(), fetched_at: meta.at, stale: None });
        }
        match self.fetch(url, cached.is_some().then_some(meta.etag.as_deref()).flatten(), max).await {
            Ok(Some((bytes, etag))) => {
                let at = unix();
                fsx::write_atomic(&body, &bytes)?;
                fsx::write_json(&meta_path, &Meta { url: url.into(), etag, at })?;
                Ok(Body { bytes, fetched_at: at, stale: None })
            }
            Ok(None) => {
                let at = unix();
                fsx::write_json(&meta_path, &Meta { at, ..meta })?;
                Ok(Body { bytes: cached.context("Cache is missing")?, fetched_at: at, stale: None })
            }
            Err(e) => match cached {
                Some(bytes) => Ok(Body { bytes, fetched_at: meta.at, stale: Some(format!("{e:#}")) }),
                None => Err(e),
            },
        }
    }

    /// What an earlier `get` left in the cache, however old. Asks nobody.
    pub fn peek(&self, url: &str) -> Option<Vec<u8>> {
        let key = hex::encode(Sha256::digest(url.as_bytes()));
        let meta: Meta = fsx::read_json(&self.dir.join(format!("{key}.json"))).ok()?;
        std::fs::read(self.dir.join(&key)).ok().filter(|_| meta.url == url)
    }

    /// Was this address asked within `ttl` seconds? Reads only the note, not the answer.
    pub fn recent(&self, url: &str, ttl: u64) -> bool {
        let key = hex::encode(Sha256::digest(url.as_bytes()));
        fsx::read_json::<Meta>(&self.dir.join(format!("{key}.json"))).is_ok_and(|m| m.url == url && unix().saturating_sub(m.at) < ttl)
    }

    /// Where the small copy of a saved picture belongs, and whether it is there and as new as the picture.
    pub fn small_copy(&self, url: &str, width: u32) -> (PathBuf, bool) {
        let body = self.dir.join(hex::encode(Sha256::digest(url.as_bytes())));
        let copy = body.with_extension(crate::small::ending(width));
        let at = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let good = at(&copy).zip(at(&body)).is_some_and(|(c, b)| c >= b);
        (copy, good)
    }

    /// `None` means "not modified".
    async fn fetch(&self, url: &str, etag: Option<&str>, max: usize) -> Result<Option<(Vec<u8>, Option<String>)>> {
        let host = reqwest::Url::parse(url)?.host_str().unwrap_or_default().to_string();
        if let Some(why) = self.waiting(&host) {
            bail!(why);
        }
        let mut req = self.client.get(url);
        if let Some(t) = etag {
            req = req.header("If-None-Match", t);
        }
        let token = self.token_for(&reqwest::Url::parse(url)?);
        if let Some(t) = &token {
            req = req.bearer_auth(t);
        }
        let resp = req.send().await.map_err(|e| friendly(&host, &e))?;
        if resp.status().as_u16() == 401 && token.is_some() {
            // The token was revoked or expired. Asking again anonymously is left to the next request.
            let _ = self.sign_out();
            self.dropped.store(true, Ordering::SeqCst);
            bail!(DROPPED);
        }
        if self.limited(&resp) {
            bail!(self.waiting(&host).unwrap_or_else(|| format!("{host} limits how often it can be asked.")));
        }
        match resp.status().as_u16() {
            304 => return Ok(None),
            404 => bail!("{host} has no such page (404)"),
            s if s >= 400 => bail!("{host} answered with error {s}"),
            _ => {}
        }
        let etag = resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_owned);
        let mut bytes = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(part) = stream.next().await {
            bytes.extend_from_slice(&part.map_err(|e| friendly(&host, &e))?);
            ensure!(bytes.len() <= max, "{host} sent more data than expected");
        }
        Ok(Some((bytes, etag)))
    }

    pub async fn json<T: serde::de::DeserializeOwned>(&self, url: &str, ttl: u64, fresh: bool) -> Result<(T, Body)> {
        let body = self.get(url, ttl, 32 << 20, fresh).await?;
        let value = serde_json::from_slice(&body.bytes).with_context(|| format!("Unexpected answer from {url}"))?;
        Ok((value, body))
    }

    /// The same release file through GitHub's API, which some networks reach when they do not reach github.com.
    pub async fn through_api(&self, url: &str) -> Option<reqwest::RequestBuilder> {
        let path: Vec<&str> = url.strip_prefix(&self.login_page)?.strip_prefix('/')?.split('/').collect();
        let [owner, repo, "releases", "download", tag, _] = path[..] else { return None };
        let (release, _) = self.json::<serde_json::Value>(&format!("{}/repos/{owner}/{repo}/releases/tags/{tag}", self.api), 1800, false).await.ok()?;
        let file = release["assets"].as_array()?.iter().find(|a| a["browser_download_url"] == url)?;
        let at = reqwest::Url::parse(file["url"].as_str()?).ok().filter(|u| u.host_str().is_some_and(|h| self.is_api(h)))?;
        let token = self.token_for(&at);
        let req = self.client.get(at).header("Accept", "application/octet-stream");
        Some(match token {
            Some(t) => req.bearer_auth(t),
            None => req,
        })
    }

    /// Something worked out from several answers, beside them in the cache.
    pub fn keep<T: Serialize>(&self, name: &str, value: &T) -> Result<()> {
        fsx::write_json(&self.dir.join(format!("{name}.kept")), value)
    }
    pub fn recall<T: serde::de::DeserializeOwned + Default>(&self, name: &str) -> T {
        fsx::read_json(&self.dir.join(format!("{name}.kept"))).unwrap_or_default()
    }

    /// Delete saved pictures last checked before `before`. One that a list still shows is checked again
    /// every week. Pages stay: some are kept until the site changes them, to ask less of it.
    pub fn tidy(&self, before: u64) -> Result<u64> {
        let mut freed = 0;
        for e in std::fs::read_dir(&self.dir)?.flatten() {
            let note = e.path();
            if note.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Ok(meta) = fsx::read_json::<Meta>(&note) else { continue };
            let body = note.with_extension("");
            if meta.at >= before || !starts_as_picture(&body) {
                continue;
            }
            let size = std::fs::metadata(&body).map_or(0, |m| m.len());
            // One that is being read right now goes next time.
            if std::fs::remove_file(&body).is_ok() {
                let _ = std::fs::remove_file(&note);
                // "small" alone is from before there were several widths.
                for x in crate::small::WIDTHS.map(crate::small::ending).into_iter().chain(["small".into()]) {
                    let _ = std::fs::remove_file(note.with_extension(x));
                }
                freed += size;
            }
        }
        Ok(freed)
    }

    pub fn clear(&self) -> Result<()> {
        if self.dir.exists() {
            std::fs::remove_dir_all(&self.dir)?;
        }
        Ok(())
    }
}

fn starts_as_picture(file: &std::path::Path) -> bool {
    use std::io::Read;
    let mut b = [0; 12];
    std::fs::File::open(file).and_then(|mut f| f.read_exact(&mut b)).is_ok()
        && (b.starts_with(b"\x89PNG") || b.starts_with(&[0xFF, 0xD8]) || b.starts_with(b"GIF8") || (b.starts_with(b"RIFF") && b.ends_with(b"WEBP")))
}

pub fn friendly(host: &str, e: &reqwest::Error) -> anyhow::Error {
    if e.is_timeout() {
        anyhow!("{host} took too long to answer")
    } else if e.is_connect() {
        anyhow!("Could not reach {host}. Check your internet connection.")
    } else {
        anyhow!("Connection to {host} failed: {}", e.to_string().split(" for url").next().unwrap_or_default())
    }
}

#[cfg(test)]
pub mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::mpsc,
    };

    use super::*;

    /// A local stand-in that answers each connection with the next reply and passes on what it was sent.
    pub fn stand_in(replies: Vec<String>) -> (String, mpsc::Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("127.0.0.1:{}", l.local_addr().unwrap().port());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for reply in replies {
                let (mut c, _) = l.accept().unwrap();
                let mut got = vec![];
                let mut buf = [0; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = c.read(&mut buf).unwrap();
                    got.extend_from_slice(&buf[..n]);
                }
                tx.send(String::from_utf8_lossy(&got).to_lowercase()).unwrap();
                let _ = c.write_all(reply.as_bytes());
            }
        });
        (addr, rx)
    }

    pub fn ok(body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    }

    #[test]
    fn tidying_takes_only_old_pictures() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("cache");
        std::fs::create_dir_all(&dir).unwrap();
        let net = Net::new(dir.clone(), None).unwrap();
        let png = b"\x89PNG\r\n\x1a\n and the rest";
        for (name, bytes, at) in [("old", &png[..], 10), ("new", png, 100), ("page", b"<html>an old page</html>", 10)] {
            std::fs::write(dir.join(name), bytes).unwrap();
            fsx::write_json(&dir.join(format!("{name}.json")), &Meta { url: name.into(), etag: None, at }).unwrap();
        }
        std::fs::write(dir.join("old.small"), "small").unwrap();
        std::fs::write(dir.join("old.small240"), "small").unwrap();
        std::fs::write(dir.join("new.small240"), "small").unwrap();
        std::fs::write(dir.join("list.kept"), "[]").unwrap();
        std::fs::write(dir.join("damaged.json"), "{").unwrap();
        assert_eq!(net.tidy(50).unwrap(), png.len() as u64);
        let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["damaged.json", "list.kept", "new", "new.json", "new.small240", "page", "page.json"]);
        assert_eq!(net.tidy(50).unwrap(), 0);
    }

    fn signed_in(api: &str, dir: &std::path::Path) -> Net {
        let mut n = Net::new(dir.join("cache"), None).unwrap();
        n.api = format!("http://{api}");
        *n.auth.lock().unwrap() = Some(Auth { login: "octo".into(), token: "test-token".into() });
        n
    }

    #[tokio::test]
    async fn the_token_goes_to_githubs_api_only() {
        let t = tempfile::tempdir().unwrap();
        let (other, seen_other) = stand_in(vec![ok("{}"), ok("{}")]);
        let moved = format!("HTTP/1.1 302 Found\r\nLocation: http://{}/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", other.replace("127.0.0.1", "localhost"));
        let (api, seen_api) = stand_in(vec![ok("{}"), moved]);
        let net = signed_in(&api, t.path());
        net.get(&format!("http://{api}/repos/a/b"), 0, 1000, false).await.unwrap();
        assert!(seen_api.recv().unwrap().contains("authorization: bearer test-token"));
        // Another host, and a redirect from the API to another host, never see it.
        net.get(&format!("http://{other}/x"), 0, 1000, false).await.unwrap();
        assert!(!seen_other.recv().unwrap().contains("authorization"));
        net.get(&format!("http://{api}/redirects"), 0, 1000, false).await.unwrap();
        assert!(seen_api.recv().unwrap().contains("authorization"));
        assert!(!seen_other.recv().unwrap().contains("authorization"));
    }

    #[tokio::test]
    async fn background_work_leaves_questions_for_the_user() {
        let t = tempfile::tempdir().unwrap();
        let told = |left: u64, what: &str, reset: u64| format!("HTTP/1.1 200 OK\r\nX-RateLimit-Resource: {what}\r\nX-RateLimit-Remaining: {left}\r\nX-RateLimit-Reset: {reset}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
        let soon = unix() + 600;
        let (api, _seen) = stand_in(vec![told(41, "core", soon), told(3, "search", soon), told(40, "core", soon), told(40, "core", unix() - 1)]);
        let mut net = Net::new(t.path().join("cache"), None).unwrap();
        net.api = format!("http://{api}");
        assert!(net.spare(), "nothing known yet");
        for (n, spare) in [true, true, false, true].into_iter().enumerate() {
            net.get(&format!("http://{api}/{n}"), 0, 1000, false).await.unwrap();
            assert_eq!(net.spare(), spare, "after answer {n}");
        }
    }

    #[tokio::test]
    async fn a_refused_token_signs_out_by_itself() {
        let t = tempfile::tempdir().unwrap();
        let (api, _seen) = stand_in(vec!["HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()]);
        let net = signed_in(&api, t.path());
        let e = net.get(&format!("http://{api}/search"), 0, 1000, false).await.err().unwrap();
        assert_eq!(e.to_string(), DROPPED);
        assert!(net.login().is_none() && net.dropped.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn signing_in_checks_the_token_with_github() {
        let t = tempfile::tempdir().unwrap();
        let (api, seen) = stand_in(vec![ok(r#"{"login":"octo","id":1}"#), "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()]);
        let mut net = Net::new(t.path().join("cache"), None).unwrap();
        net.api = format!("http://{api}");
        assert_eq!(net.sign_in(" good-token \n").await.unwrap(), "octo");
        let req = seen.recv().unwrap();
        assert!(req.starts_with("get /user ") && req.contains("authorization: bearer good-token\r\n"));
        assert_eq!(net.login().as_deref(), Some("octo"));
        assert!(net.sign_in("bad-token").await.unwrap_err().to_string().contains("did not accept"));
        net.sign_out().unwrap();
        assert!(net.login().is_none());
        assert!(net.sign_in("").await.is_err());
    }
}
