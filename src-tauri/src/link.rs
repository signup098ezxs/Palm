//! `palm://mod/<id>`: what an "Install with Palm" button opens. Any website can send one, so it only
//! ever shows a mod's page. Installing stays a click of the user's, with every check.

use tauri::{AppHandle, Emitter, Manager, Url};

const SCHEME: &str = "palm";

/// The mod a link in the program's arguments asks for.
pub fn wanted(args: impl IntoIterator<Item = String>) -> Option<String> {
    let url = args.into_iter().find(|a| is_link(a))?;
    let url = Url::parse(&url).ok().filter(|u| u.scheme() == SCHEME && u.host_str() == Some("mod"))?;
    let uid = url.path().trim_matches('/').replace("%3A", ":").replace("%3a", ":").replace("%2F", "/").replace("%2f", "/").to_lowercase();
    let fits = uid.len() <= 200 && uid.contains(':') && uid.chars().all(|c| c.is_ascii_alphanumeric() || ":/._-".contains(c));
    fits.then_some(uid)
}

pub fn is_link(arg: &str) -> bool {
    arg.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("palm://"))
}

/// Palm is open already, and Windows started it again for the link.
pub fn arrived(app: &AppHandle, args: Vec<String>) {
    if let Some(uid) = wanted(args) {
        let _ = app.emit_to("main", "wanted", uid);
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_names_a_mod_and_nothing_else() {
        let get = |l: &str| wanted(["palm.exe".to_string(), l.to_string()]);
        assert_eq!(get("palm://mod/github:Ann/Auto-Loot").as_deref(), Some("github:ann/auto-loot"));
        assert_eq!(get("PALM://mod/github%3Aann%2Floot/").as_deref(), Some("github:ann/loot"));
        for bad in ["palm://install/github:a/b", "palm://mod/", "palm://mod/c%3A%5Cx", "palm://mod/github:a/b%22%20--json", "https://mod/github:a/b", "--json"] {
            assert_eq!(get(bad), None, "{bad}");
        }
        assert!(!is_link("palm:/"));
    }

    #[test]
    fn the_installer_registers_the_links() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["plugins"]["deep-link"]["desktop"]["schemes"][0], SCHEME);
    }
}
