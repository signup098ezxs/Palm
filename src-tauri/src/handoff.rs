//! A window on a mod's own page, for sites that let people download but not programs. The
//! user reads the page and presses its Download button; Palm only takes the file from there.
//! It never presses anything itself, and the page cannot reach Palm: no capability names
//! these windows.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use tauri::{
    AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent,
    webview::{DownloadEvent, NewWindowResponse},
};

use crate::{app::App, browser, downloads, fsx, sources::ModInfo};

const LABEL: &str = "site-";
static NEXT: AtomicU32 = AtomicU32::new(0);

/// What the interface hears about the window.
#[derive(Clone, Serialize)]
struct News<'a> {
    uid: &'a str,
    /// started | done | failed | refused | closed
    state: &'a str,
    path: Option<PathBuf>,
}

/// `a.b` and `www.a.b` are one site; `evil-a.b` is another.
fn same_site(a: &Url, b: &Url) -> bool {
    let bare = |u: &Url| u.host_str().unwrap_or_default().trim_start_matches("www.").to_string();
    let (a, b) = (bare(a), bare(b));
    !b.is_empty() && (a == b || a.ends_with(&format!(".{b}")))
}

pub fn close(app: &AppHandle) {
    for (_, w) in app.webview_windows().into_iter().filter(|(l, _)| l.starts_with(LABEL)) {
        let _ = w.destroy();
    }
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
        move |state: &str, path: Option<PathBuf>| {
            app.state::<App>().say(&format!("Download {uid}: the user's own download in a window, {state}"));
            let _ = app.emit_to("main", "site", News { uid: &uid, state, path });
        }
    };
    let main = app.get_webview_window("main").context("Palm's window is gone")?;
    // The file being saved. One at a time: a second press on Download must not start another.
    let saving: Arc<Mutex<Option<PathBuf>>> = Arc::default();
    let (here, app2, label2, tell2, uid) = (page.clone(), app.clone(), label.clone(), tell.clone(), m.uid.clone());
    let w = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(page.clone()))
        .title(format!("{} - {}", m.name, page.host_str().unwrap_or_default()))
        .inner_size(1040.0, 760.0)
        .center()
        .parent(&main)?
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
                    *now = Some(to);
                    tell2("started", None);
                }
                DownloadEvent::Finished { success, .. } => {
                    let Some(path) = now.take() else { return true };
                    if success && path.is_file() {
                        tell2("done", Some(path));
                        let w = view.window();
                        tauri::async_runtime::spawn(async move { w.destroy() });
                    } else {
                        tell2("failed", None);
                    }
                }
                _ => {}
            }
            true
        })
        .build()?;
    w.on_window_event(move |e| {
        if matches!(e, WindowEvent::Destroyed) {
            tell("closed", None);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_alike_is_another_site() {
        let u = |s: &str| Url::parse(s).unwrap();
        let home = u("https://gta6-mods.io/mods/a");
        assert!(same_site(&u("https://media.gta6-mods.io/a.zip"), &home) && same_site(&u("https://www.gta6-mods.io/"), &home));
        assert!(!same_site(&u("https://notgta6-mods.io/"), &home) && !same_site(&u("https://gta6-mods.io.evil.com/"), &home));
    }
}
