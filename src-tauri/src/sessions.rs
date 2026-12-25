//! The last time the game was played: when, on which runner and for how long. Palm watches the
//! runner's process while it is open. What was played while Palm was closed comes from the logs
//! LMB and Vodka's launcher keep. What neither shows stays unknown.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{fsx, runner};

/// How often Palm looks for the game, so also how exact the end of a session is.
pub const EVERY: Duration = Duration::from_secs(10);

/// Times are Unix seconds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub exe: PathBuf,
    /// The runner as it was then, such as "LMB 0.8.1".
    pub name: String,
    pub start: u64,
    pub end: u64,
    /// The game was open when this was written.
    pub live: bool,
    /// The end is known. Otherwise the game ran at least until then.
    pub whole: bool,
}

pub fn load(data: &Path) -> Option<Session> {
    fsx::read_json::<Session>(&data.join("last-session.json")).ok().filter(|s| s.start > 0)
}

pub fn store(data: &Path, s: &Session) -> anyhow::Result<()> {
    fsx::write_json(&data.join("last-session.json"), s)
}

/// The runner's name and version, for a session that starts or is found now.
fn name(exe: &Path) -> String {
    let kind = runner::kind(exe).map_or_else(|| exe.file_stem().unwrap_or_default().to_string_lossy().into_owned(), Into::into);
    match runner::version_of(exe) {
        Some(v) => format!("{kind} {v}"),
        None => kind,
    }
}

/// The game open now and when it started. A runner without a window only prepares shaders or the driver.
pub fn running() -> Option<(PathBuf, u64)> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut sys = System::new().ok()?;
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::Always));
    let games = sys.processes().values().filter(|p| p.exe().and_then(Path::file_name).is_some_and(|n| runner::is_runner_name(&n.to_string_lossy())));
    let games: Vec<_> = games.collect();
    if games.is_empty() {
        return None;
    }
    let shown = with_windows();
    games.into_iter().filter(|p| shown.contains(&p.pid().as_u32())).max_by_key(|p| p.start_time()).map(|p| (p.exe().unwrap_or(Path::new("")).to_path_buf(), p.start_time()))
}

/// A message box, such as Suspect's question about the driver before the game, or a runner's error. It is not the game.
fn is_box(w: windows_sys::Win32::Foundation::HWND) -> bool {
    let mut class = [0u16; 16];
    // SAFETY: the buffer is as long as the length passed; a window that is gone gives 0.
    let n = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW(w, class.as_mut_ptr(), class.len() as i32) };
    String::from_utf16_lossy(&class[..n.max(0) as usize]) == "#32770"
}

/// The processes that show a window of their own.
fn with_windows() -> Vec<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible};
    unsafe extern "system" fn each(w: windows_sys::Win32::Foundation::HWND, out: isize) -> i32 {
        // SAFETY: `out` is the vector below, which outlives the call to EnumWindows.
        unsafe {
            if IsWindowVisible(w) != 0 && !is_box(w) {
                let mut pid = 0;
                GetWindowThreadProcessId(w, &mut pid);
                (*(out as *mut Vec<u32>)).push(pid);
            }
        }
        1
    }
    let mut out: Vec<u32> = vec![];
    // SAFETY: the callback only runs during this call.
    unsafe { EnumWindows(Some(each), &raw mut out as isize) };
    out
}

/// The record after one look. `watched`: Palm also looked a moment ago, so a game gone now ended now.
pub fn step(last: Option<Session>, seen: Option<(PathBuf, u64)>, now: u64, watched: bool) -> Option<Session> {
    match (last, seen) {
        (Some(l), Some((exe, start))) if l.start == start && l.exe == exe => Some(Session { end: now, live: true, whole: false, ..l }),
        (_, Some((exe, start))) => Some(Session { name: name(&exe), exe, start, end: now, live: true, whole: false }),
        (Some(l), None) if l.live => Some(Session { end: if watched { now } else { l.end }, live: false, whole: watched, ..l }),
        (l, None) => l,
    }
}

/// The later of the record and what the logs show. A log also completes a record Palm was closed during.
pub fn later(last: Option<Session>, logs: Vec<Session>) -> Option<Session> {
    last.into_iter().chain(logs).filter(|s| s.start > 0 && s.end >= s.start).max_by_key(|s| (s.end, s.whole))
}

/// The last session in LMB's logs. Its launcher writes the start; the engine writes its own log until it ends.
pub fn lmb(exe: &Path) -> Option<Session> {
    let logs = runner::lmb_home(exe.parent()?)?.join("logs");
    let start = fsx::read_json::<Value>(&logs.join("session.json")).ok()?["start"].as_u64()?;
    let end = fs::metadata(logs.join("play.log.err")).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
    (end >= start).then(|| Session { exe: exe.into(), name: name(exe), start, end, live: false, whole: true })
}

/// The last session in Suspect's logs. Its launcher writes one note just before the game starts and one when it has ended,
/// also when the user said no to the engine's question and nothing was played. Its own history leaves those out.
pub fn suspect(exe: &Path) -> Option<Session> {
    const NOTE: &str = "-runtime.log.launch.json";
    let home = runner::suspect_home(exe.parent()?);
    let secs = |p: &Path| Some(fs::metadata(p).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs());
    let notes = fs::read_dir(home.join("logs")).ok()?.flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().ends_with(NOTE));
    let mut notes: Vec<_> = notes.filter_map(|p| Some((secs(&p)?, p))).collect();
    notes.sort();
    let json = |p: &Path| fsx::read_json::<Value>(p).unwrap_or_default();
    let history = json(&home.join("launcher").join("sessions.json"));
    let played = |log: &str| history.as_array().is_some_and(|all| all.iter().any(|s| s["log"].as_str().is_some_and(|l| Path::new(log).file_name().is_some_and(|n| n == l))));
    notes.into_iter().rev().find_map(|(start, note)| {
        let log = note.to_string_lossy().trim_end_matches(".launch.json").to_string();
        let exit = json(Path::new(&format!("{log}.exit.json")));
        if exit["ExitCode"] == 0 && !played(&log) {
            return None;
        }
        // Without the second note the launcher was closed first: the game ran at least until its last line.
        let end = exit["Ended"].as_u64().or_else(|| secs(Path::new(&log)))?;
        let tag = json(&note)["Version"].as_str().unwrap_or_default().to_owned();
        let engine = Some(home.join("versions").join(&tag).join("victory-suspect.exe")).filter(|p| !tag.is_empty() && p.is_file()).unwrap_or_else(|| exe.into());
        (end >= start).then(|| Session { name: name(&engine), exe: engine, start, end, live: false, whole: exit["Ended"].is_u64() })
    })
}

/// The last session in Vodka's launcher log, which holds the output of everything it started.
pub fn vodka(log: &Path) -> Option<Session> {
    const PLAY: &str = "[launcher] Play \u{2022} ";
    let bytes = fs::read(log).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let (_, run) = text.rsplit_once(PLAY)?;
    let run = run.split("[launcher] Play finished").next()?;
    let mut lines = run.lines();
    let exe = PathBuf::from(lines.next()?.trim());
    let at = |l: &str| Some(chrono::DateTime::parse_from_rfc3339(l.strip_prefix("[stderr] ")?.split(' ').next()?).ok()?.timestamp() as u64);
    let start = lines.clone().find_map(at)?;
    let end = lines.rev().find_map(at)?;
    Some(Session { name: name(&exe), exe, start, end, live: false, whole: true })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(start: u64, end: u64, live: bool, whole: bool) -> Session {
        Session { exe: "C:/a/vodka.exe".into(), name: "Vodka".into(), start, end, live, whole }
    }

    #[test]
    fn a_session_starts_grows_and_ends() {
        let game = Some((PathBuf::from("C:/a/vodka.exe"), 100));
        let a = step(None, game.clone(), 130, false).unwrap();
        assert_eq!((a.start, a.end, a.live, a.name.as_str()), (100, 130, true, "Vodka"));
        let b = step(Some(a), game, 140, true);
        let c = step(b.clone(), None, 150, true).unwrap();
        assert_eq!((c.start, c.end, c.live, c.whole), (100, 150, false, true));
        // Palm was closed when the game ended: only the time it saw is known.
        let cut = step(b, None, 9_000, false).unwrap();
        assert_eq!((cut.end, cut.live, cut.whole), (140, false, false));
        // Nothing new, nothing changes; the next start replaces the record.
        assert_eq!(step(Some(c.clone()), None, 9_000, true), Some(c.clone()));
        assert_eq!(step(Some(c), Some(("C:/a/vodka.exe".into(), 8_000)), 9_000, true).unwrap().start, 8_000);
    }

    #[test]
    fn logs_complete_a_record_and_never_replace_a_later_one() {
        let cut = session(100, 140, false, false);
        assert_eq!(later(Some(cut), vec![session(100, 900, false, true)]), Some(session(100, 900, false, true)));
        let new = session(2_000, 2_600, false, true);
        assert_eq!(later(Some(new.clone()), vec![session(100, 900, false, true)]), Some(new));
        assert_eq!(later(None, vec![session(900, 100, false, true)]), None);
    }

    #[test]
    fn reads_when_suspect_was_last_played() {
        let (_t, exe, _) = runner::tests::suspect_fixture();
        assert_eq!(suspect(&exe), None, "never started");
        let logs = runner::suspect_home(exe.parent().unwrap()).join("logs");
        fs::create_dir_all(&logs).unwrap();
        let log = logs.join("20261225-120000-runtime.log");
        fs::write(&log, "x").unwrap();
        fs::write(format!("{}.launch.json", log.display()), r#"{"Engine":"suspect","Version":"v2.2.1"}"#).unwrap();
        fs::write(logs.join("20261225-130000-prepare.log"), "x").unwrap();
        let s = suspect(&exe).unwrap();
        assert_eq!((s.name.as_str(), s.whole), ("Suspect 2.2.1", false), "the launcher was closed before the game");
        fs::write(format!("{}.exit.json", log.display()), format!(r#"{{"ExitCode":0,"Ended":{}}}"#, s.start + 600)).unwrap();
        let history = runner::suspect_home(exe.parent().unwrap()).join("launcher/sessions.json");
        fs::create_dir_all(history.parent().unwrap()).unwrap();
        fs::write(&history, r#"[{"log":"20261225-120000-runtime.log","outcome":"clean"}]"#).unwrap();
        let played = suspect(&exe).unwrap();
        assert_eq!((played.end - played.start, played.whole, &played.exe), (600, true, &exe));
        // A later start the user cancelled: both notes are there, but the launcher's history leaves it out.
        let later = logs.join("20261225-140000-runtime.log");
        let note = |code: i32| {
            fs::write(format!("{}.launch.json", later.display()), r#"{"Version":"v2.2.1"}"#).unwrap();
            fs::File::options().write(true).open(format!("{}.launch.json", later.display())).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(played.start + 1000)).unwrap();
            fs::write(format!("{}.exit.json", later.display()), format!(r#"{{"ExitCode":{code},"Ended":{}}}"#, played.start + 1003)).unwrap();
        };
        note(0);
        assert_eq!(suspect(&exe).unwrap(), played);
        note(-1073741819);
        assert_eq!(suspect(&exe).unwrap().start, played.start + 1000, "a crash right after the start was a real start");
    }

    #[test]
    fn a_message_box_is_not_the_game() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow};
        for (class, is) in [("#32770", true), ("STATIC", false)] {
            let wide: Vec<u16> = class.encode_utf16().chain([0]).collect();
            // SAFETY: a window of a class Windows brings, never shown and destroyed on the same thread.
            unsafe {
                let w = CreateWindowExW(0, wide.as_ptr(), std::ptr::null(), 0, 0, 0, 9, 9, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
                assert!(!w.is_null());
                assert_eq!(is_box(w), is, "{class}");
                DestroyWindow(w);
            }
        }
    }

    #[test]
    fn reads_the_last_play_in_vodkas_log_and_not_its_other_jobs() {
        let t = tempfile::tempdir().unwrap();
        let log = t.path().join("launcher.log");
        assert_eq!(vodka(&log), None);
        fs::write(&log, "[launcher] Play \u{2022} C:\\a\\vodka.exe\n[stderr] 2026-12-21T05:16:02.2Z  INFO x\n[launcher] Play finished\n\
            [launcher] Play \u{2022} C:\\b\\vodka.exe\n[launcher] GPU: x\n[stderr] 2026-12-21T10:13:50.4Z  INFO a\n[stdout] b\n[stderr] 2026-12-21T10:55:24.8Z  INFO c\n[launcher] Play finished\n\
            [launcher] NVIDIA Shader Profile \u{2022} C:\\c\\vodka.exe\n[stderr] 2026-12-22T01:00:00.0Z  INFO d\n").unwrap();
        let s = vodka(&log).unwrap();
        assert_eq!((s.exe, s.end - s.start), (PathBuf::from("C:\\b\\vodka.exe"), 41 * 60 + 34));
    }

    #[test]
    fn reads_lmbs_last_session() {
        let (_t, exe) = runner::tests::lmb_fixture();
        assert_eq!(lmb(&exe), None);
        let logs = exe.parent().unwrap().parent().unwrap().join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("session.json"), r#"{"start":1798177244,"pending":true}"#).unwrap();
        let log = fs::File::create(logs.join("play.log.err")).unwrap();
        log.set_modified(UNIX_EPOCH + Duration::from_secs(1_798_178_000)).unwrap();
        let s = lmb(&exe).unwrap();
        assert_eq!((s.start, s.end, s.whole), (1_798_177_244, 1_798_178_000, true));
        // A log older than the start belongs to an earlier session.
        log.set_modified(UNIX_EPOCH + Duration::from_secs(1_798_000_000)).unwrap();
        assert_eq!(lmb(&exe), None);
    }
}
