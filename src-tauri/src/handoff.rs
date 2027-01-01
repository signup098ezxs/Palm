//! A window on a mod's own page, for sites that let people download but not programs. The
//! user reads the page and presses its Download button; Palm only takes the file from there.
//! It never presses anything itself, and the page cannot reach Palm: no capability names
//! these windows.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use tauri::{
    AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
    webview::{DownloadEvent, NewWindowResponse, PageLoadEvent},
};
use webview2_com::{DownloadStartingEventHandler, Microsoft::Web::WebView2::Win32::*};
use windows_core::{BOOL, HSTRING, Interface};

use crate::{app::App, browser, downloads, fsx, sources::ModInfo};

const LABEL: &str = "site-";
static NEXT: AtomicU32 = AtomicU32::new(0);

/// What the interface hears about the window.
#[derive(Clone, Serialize)]
struct News<'a> {
    uid: &'a str,
    /// started | progress | paused | done | failed | refused | closed
    state: &'a str,
    path: Option<PathBuf>,
    /// Bytes so far, and in all where the site says so.
    got: u64,
    total: Option<u64>,
}

thread_local! {
    /// The download each window runs. WebView2 allows them only on the main thread.
    static RUNNING: RefCell<HashMap<String, ICoreWebView2DownloadOperation>> = RefCell::default();
}

/// What Palm last said in the window, to say it again on the site's next page.
static SAID: Mutex<String> = Mutex::new(String::new());

/// Palm's line at the bottom of the site's window, where the user is looking. Only text goes in, and nothing comes back.
pub fn tell(app: &AppHandle, text: String) {
    for (_, w) in app.webview_windows().into_iter().filter(|(l, _)| l.starts_with(LABEL)) {
        let _ = w.eval(bar(&text));
    }
    *SAID.lock().unwrap() = text;
}

fn bar(text: &str) -> String {
    let text = serde_json::Value::from(text);
    format!(
        r#"(() => {{
  const text = {text}, id = "palm-says";
  let b = document.getElementById(id);
  if (!text || !document.body) return b?.remove();
  if (!b) {{
    b = document.createElement("div");
    b.id = id;
    b.setAttribute("role", "status");
    for (const [k, v] of Object.entries({{ position: "fixed", left: "0", right: "0", bottom: "0", zIndex: "2147483647", padding: "14px 20px", background: "rgb(29, 23, 38)", color: "white", borderTop: "3px solid rgb(255, 79, 147)", font: "600 16px/1.45 system-ui, sans-serif", textAlign: "center", pointerEvents: "none" }})) b.style[k] = v;
    document.body.append(b);
  }}
  if (b.textContent !== text) b.textContent = text;
}})()"#
    )
}

/// The bytes it will have in all, 0 when the site does not say. `push`: go on with it where it stands still.
/// None when it cannot. Runs on the main thread.
fn look(label: &str, push: bool) -> Option<u64> {
    let Some(op) = RUNNING.with_borrow(|all| all.get(label).cloned()) else { return Some(0) };
    let (mut state, mut can, mut total) = (COREWEBVIEW2_DOWNLOAD_STATE::default(), BOOL::default(), 0i64);
    // SAFETY: a live object on its own thread, and out-pointers to locals.
    unsafe {
        op.State(&mut state).ok()?;
        let _ = op.TotalBytesToReceive(&mut total);
        let _ = op.CanResume(&mut can);
        if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
            if !can.as_bool() {
                return None;
            }
            let _ = op.Resume();
        } else if push && state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
            let _ = op.Pause();
            let _ = op.Resume();
        }
    }
    Some(total.max(0) as u64)
}

fn drop_download(label: &str) {
    if let Some(op) = RUNNING.with_borrow_mut(|all| all.remove(label)) {
        // SAFETY: as above. Without this it would go on in the background after its window is gone.
        let _ = unsafe { op.Cancel() };
    }
}

async fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || drop(tx.send(f()))).ok()?;
    rx.await.ok()
}

#[derive(Debug, PartialEq)]
enum End {
    /// WebView2 said so, or the user stopped it.
    Known,
    /// All of it is there, but nobody said so.
    Whole,
    Stuck,
}

/// What the size of the file says, looked at once a second.
#[derive(Default)]
struct Pace {
    got: u64,
    still: u32,
}

impl Pace {
    fn end(&mut self, got: u64, total: u64) -> Option<End> {
        self.still = if got == self.got { self.still + 1 } else { 0 };
        self.got = got;
        match self.still {
            4.. if total > 0 && got == total => Some(End::Whole),
            120.. => Some(End::Stuck),
            _ => None,
        }
    }
    fn paused(&self) -> bool {
        self.got > 0 && self.still == 6
    }
    /// Not before the first byte: some links work only once.
    fn push(&self) -> bool {
        self.got > 0 && self.still > 0 && self.still.is_multiple_of(10)
    }
}

/// Watch a download until it is over. Only the file tells the truth: WebView2 may say nothing when a
/// connection breaks off, its numbers stop once it goes on by itself, and it says "failed" of a second
/// download that was turned down while the first goes on.
async fn watch(app: &AppHandle, label: &str, path: &Path, saving: &Mutex<Option<PathBuf>>, tell: impl Fn(&str, Option<PathBuf>, u64, Option<u64>)) -> End {
    let mut pace = Pace::default();
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if saving.lock().unwrap().as_deref() != Some(path) {
            return End::Known;
        }
        let (l, push) = (label.to_owned(), pace.push());
        let Some(Some(total)) = on_main(app, move || look(&l, push)).await else { return End::Stuck };
        let got = std::fs::metadata(path).map_or(0, |m| m.len());
        if let Some(end) = pace.end(got, total) {
            return end;
        }
        if pace.paused() {
            tell("paused", None, 0, None);
        } else if pace.still == 0 {
            tell("progress", None, got, Some(total).filter(|t| *t > 0));
        }
    }
}

/// Keep hold of each download of this window.
fn follow(w: &WebviewWindow, label: String, saving: Arc<Mutex<Option<PathBuf>>>) -> tauri::Result<()> {
    w.with_webview(move |view| {
        let start = DownloadStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut refused = BOOL::default();
            // SAFETY: WebView2 calls this on the main thread with live objects; the rest are out-pointers to locals.
            unsafe {
                args.Cancel(&mut refused)?;
                let op = args.DownloadOperation()?;
                if !refused.as_bool() {
                    RUNNING.with_borrow_mut(|all| all.insert(label.clone(), op));
                    return Ok(());
                }
                // `on_download` runs first and turns down a second download. But WebView2 also asks again
                // when it goes on with one that broke off, and that one has bytes already.
                let mut got = 0i64;
                op.BytesReceived(&mut got)?;
                if let Some(path) = saving.lock().unwrap().clone().filter(|_| got > 0) {
                    args.SetResultFilePath(&HSTRING::from(path.as_path()))?;
                    args.SetHandled(true)?;
                    args.SetCancel(false)?;
                }
            }
            Ok(())
        }));
        // SAFETY: as above.
        let hooked = unsafe { view.controller().CoreWebView2().and_then(|c| c.cast::<ICoreWebView2_4>()).and_then(|c| c.add_DownloadStarting(&start, &mut 0)) };
        if let Err(e) = hooked {
            eprintln!("Palm cannot follow this download: {e}");
        }
    })
}

/// `a.b` and `www.a.b` are one site; `evil-a.b` is another.
fn same_site(a: &Url, b: &Url) -> bool {
    let bare = |u: &Url| u.host_str().unwrap_or_default().trim_start_matches("www.").to_string();
    let (a, b) = (bare(a), bare(b));
    !b.is_empty() && (a == b || a.ends_with(&format!(".{b}")))
}

pub fn close(app: &AppHandle) {
    for (label, w) in app.webview_windows().into_iter().filter(|(l, _)| l.starts_with(LABEL)) {
        let _ = app.run_on_main_thread(move || drop_download(&label));
        let _ = w.destroy();
    }
    SAID.lock().unwrap().clear();
}

/// Call off the main thread: building a window waits for it.
pub fn open(app: &AppHandle, m: &ModInfo, dir: PathBuf) -> Result<()> {
    let page = Url::parse(&m.page).context("Unusual page address")?;
    ensure!(page.scheme() == "https" && page.host_str().is_some(), "Palm only opens secure web links.");
    std::fs::create_dir_all(&dir).with_context(|| format!("Cannot use the download folder {}", dir.display()))?;
    close(app);
    let label = format!("{LABEL}{}", NEXT.fetch_add(1, Ordering::SeqCst));
    let tell = {
        let (app, uid) = (app.clone(), m.uid.clone());
        move |state: &str, path: Option<PathBuf>, got: u64, total: Option<u64>| {
            if state != "progress" {
                app.state::<App>().say(&format!("Download {uid}: the user's own download in a window, {state}"));
            }
            let _ = app.emit_to("main", "site", News { uid: &uid, state, path, got, total });
        }
    };
    let (all, tell) = (tell.clone(), move |state: &str, path: Option<PathBuf>| tell(state, path, 0, None));
    let main = app.get_webview_window("main").context("Palm's window is gone")?;
    // The file being saved. One at a time: a second press on Download must not start another.
    let saving: Arc<Mutex<Option<PathBuf>>> = Arc::default();
    let busy = saving.clone();
    let (label3, app3) = (label.clone(), app.clone());
    let (here, app2, label2, tell2, uid) = (page.clone(), app.clone(), label.clone(), tell.clone(), m.uid.clone());
    let w = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(page.clone()))
        .title(format!("{} - {}", m.name, page.host_str().unwrap_or_default()))
        .inner_size(1040.0, 760.0)
        .center()
        .parent(&main)?
        .on_page_load(|w, p| {
            if p.event() == PageLoadEvent::Finished {
                let _ = w.eval(bar(&SAID.lock().unwrap()));
            }
        })
        .on_navigation(|u| matches!(u.scheme(), "https" | "about" | "blob"))
        .on_new_window(move |url, _| {
            if url.scheme() == "https" {
                let (app, label, ours) = (app2.clone(), label2.clone(), same_site(&url, &here));
                // Not from inside the event: it holds the window.
                tauri::async_runtime::spawn(async move {
                    // The site's own links stay in this window. Others, and pop-ups, go to the user's
                    // browser; Palm watches its Downloads folder too.
                    let _ = match app.get_webview_window(&label).filter(|_| ours) {
                        Some(w) => w.navigate(url).map_err(|e| e.to_string()),
                        None => crate::app::open_url(url.into()),
                    };
                });
            }
            NewWindowResponse::Deny
        })
        .on_download(move |view, event| {
            let mut now = saving.lock().unwrap();
            match event {
                DownloadEvent::Requested { url, destination } => {
                    if now.is_some() {
                        return false;
                    }
                    let name = destination.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
                    let safe = matches!(url.scheme(), "https" | "blob") && fsx::safe_name(&name) && (browser::is_mod_file(&name) || crate::policy::is_program(&name));
                    // The user is asked about the program first.
                    let ask = crate::policy::is_program(&name) && !view.state::<App>().allows(&uid);
                    if !safe || ask {
                        tell2(if safe { "program" } else { "refused" }, None);
                        return false;
                    }
                    let to = downloads::free_name(&dir, &name, &view.state::<App>().downloads.list());
                    destination.clone_from(&to);
                    *now = Some(to.clone());
                    tell2("started", None);
                    let (app, label, saving, tell) = (app3.clone(), label3.clone(), saving.clone(), all.clone());
                    tauri::async_runtime::spawn(async move {
                        let end = watch(&app, &label, &to, &saving, &tell).await;
                        // Whoever takes the file out reports it.
                        if end == End::Known || saving.lock().unwrap().take().is_none() {
                            return;
                        }
                        let (l, w) = (label.clone(), app.get_webview_window(&label));
                        if end == End::Whole {
                            tell("done", Some(to), 0, None);
                            let _ = w.map(|w| w.destroy());
                            return;
                        }
                        on_main(&app, move || drop_download(&l)).await;
                        let _ = w.map(|w| w.show());
                        tell("failed", None, 0, None);
                    });
                }
                DownloadEvent::Finished { success: true, .. } => {
                    let Some(path) = now.take() else { return true };
                    RUNNING.with_borrow_mut(|all| all.remove(&label3));
                    if path.is_file() {
                        tell2("done", Some(path));
                        let w = view.window();
                        tauri::async_runtime::spawn(async move { w.destroy() });
                    } else {
                        tell2("failed", None);
                    }
                }
                // `watch` finds out what it means.
                _ => {}
            }
            true
        })
        .build()?;
    follow(&w, label, busy.clone())?;
    let hidden = w.clone();
    w.on_window_event(move |e| match e {
        // The download goes on, and Palm's own window shows how far it is.
        WindowEvent::CloseRequested { api, .. } if busy.lock().unwrap().is_some() => {
            api.prevent_close();
            let _ = hidden.hide();
            let _ = main.set_focus();
        }
        WindowEvent::Destroyed => tell("closed", None),
        _ => {}
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_of_the_file_tells_how_a_download_ends() {
        let mut p = Pace::default();
        for got in [10, 20, 30] {
            assert_eq!(p.end(got, 40), None);
            assert!(!p.paused() && !p.push());
        }
        // The connection is gone: said once, pushed every ten seconds, given up after two minutes.
        let (mut said, mut pushed) = (0, 0);
        let end = (1..).find_map(|n| {
            let end = p.end(30, 40);
            said += p.paused() as u32;
            pushed += p.push() as u32;
            end.map(|e| (n, e))
        });
        assert_eq!((end, said, pushed), (Some((120, End::Stuck)), 1, 12));
        // All there, and nobody said so.
        assert_eq!(p.end(40, 40), None);
        assert_eq!((0..4).filter_map(|_| p.end(40, 40)).collect::<Vec<_>>(), [End::Whole]);
        // A link that has not sent anything yet is left alone.
        let mut p = Pace::default();
        assert!((0..50).all(|_| p.end(0, 0).is_none() && !p.push() && !p.paused()));
    }

    #[test]
    fn what_palm_says_in_the_window_is_only_text() {
        let js = bar("</script>\"); alert(1); (\"");
        assert!(js.contains(r#"const text = "</script>\"); alert(1); (\"", id"#), "{js}");
    }

    #[test]
    fn a_look_alike_is_another_site() {
        let u = |s: &str| Url::parse(s).unwrap();
        let home = u("https://gta6-mods.io/mods/a");
        assert!(same_site(&u("https://media.gta6-mods.io/a.zip"), &home) && same_site(&u("https://www.gta6-mods.io/"), &home));
        assert!(!same_site(&u("https://notgta6-mods.io/"), &home) && !same_site(&u("https://gta6-mods.io.evil.com/"), &home));
    }
}
