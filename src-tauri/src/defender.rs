//! Asks Windows Security about a download before Palm opens it.

use anyhow::{Context, Result, bail, ensure};

use crate::fsx;

use std::{collections::BTreeSet, os::windows::process::CommandExt, path::{Path, PathBuf}, process::Command};

const NO_WINDOW: u32 = 0x0800_0000;

/// The names of the threats, and the flagged files inside an archive or a folder by their path in there.
pub type Logged = (String, Vec<String>);

/// The threat's name if Microsoft Defender flags the file. `None` is no proof of safety:
/// Defender may be off or replaced by another antivirus, which then guards the files itself.
pub fn scan(file: &Path) -> Option<String> {
    let stamp = || file.metadata().ok().map(|m| (m.len(), m.modified().ok()));
    let before = stamp();
    let (code, report) = ask(file)?;
    verdict(code, &report, before == stamp())
}

/// Has Defender look at a file or a folder: its exit code and its words.
fn ask(what: &Path) -> Option<(Option<i32>, String)> {
    let tool = PathBuf::from(std::env::var_os("ProgramFiles")?).join(r"Windows Defender\MpCmdRun.exe");
    // Without -DisableRemediation: with it Defender ignores the user's exclusions and lists nothing
    // in Protection history, so there was nothing the user could allow.
    let out = Command::new(tool).args(["-Scan", "-ScanType", "3", "-File"]).arg(what).creation_flags(NO_WINDOW).output().ok()?;
    Some((out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// Looks at the unpacked files of an archive the user let through: its own exclusion hides them from
/// the scan of the archive, and Defender may take one out without a word. `sure`: it surely did.
pub fn unpacked(dir: &Path, sure: bool) -> Option<(Option<String>, Vec<String>)> {
    let named = ask(dir).and_then(|(_, report)| threat(&report));
    let mut found = if sure || named.is_some() { logged_soon(dir) } else { logged(dir) };
    if found.is_some() {
        // The other files it found follow within a moment.
        std::thread::sleep(std::time::Duration::from_millis(1500));
        found = logged(dir).or(found);
    }
    match found {
        Some((threat, inner)) => Some((Some(threat), inner)),
        None => (sure || named.is_some()).then_some((named, vec![])),
    }
}

/// Defender writes its log a moment after it blocks a file.
pub fn logged_soon(file: &Path) -> Option<Logged> {
    (0..6).find_map(|n| {
        std::thread::sleep(std::time::Duration::from_millis(if n == 0 { 0 } else { 400 }));
        logged(file)
    })
}

/// What Defender wrote to its own log about this file or folder in the last minutes.
pub fn logged(file: &Path) -> Option<Logged> {
    let out = Command::new("wevtutil.exe")
        .args(["qe", "Microsoft-Windows-Windows Defender/Operational", "/q:*[System[(EventID=1116) and TimeCreated[timediff(@SystemTime) <= 600000]]]", "/c:100", "/rd:true", "/f:xml"])
        .creation_flags(NO_WINDOW)
        .output()
        .ok()?;
    entry(&String::from_utf8_lossy(&out.stdout), &file.to_string_lossy())
}

/// Every threat and every file inside that the entries about `file` name, also while it was still a
/// `.part`. Defender writes several entries when it finds one file after the other.
fn entry(log: &str, file: &str) -> Option<Logged> {
    let (mut threats, mut inner) = (BTreeSet::new(), BTreeSet::new());
    for e in log.split("<Event ") {
        let of = |name: &str| {
            let at = e.split_once(&format!("<Data Name='{name}'>"))?.1;
            Some(at.split_once("</Data>")?.0.replace("&gt;", ">").replace("&lt;", "<").replace("&apos;", "'").replace("&quot;", "\"").replace("&amp;", "&"))
        };
        let (Some(path), Some(threat)) = (of("Path"), of("Threat Name")) else { continue };
        for (_, rest) in path.split(';').filter_map(|p| p.split_once(file)) {
            let rest = rest.strip_prefix(".part").unwrap_or(rest);
            let inside = rest.strip_prefix("->").or_else(|| rest.strip_prefix('\\'));
            // `x.zip2` is another file than `x.zip`.
            if rest.is_empty() || inside.is_some() {
                threats.insert(threat.clone());
                inner.extend(inside.map(str::to_owned));
            }
        }
    }
    (!threats.is_empty()).then(|| (threats.into_iter().collect::<Vec<_>>().join(", "), inner.into_iter().collect()))
}

/// Every place a flagged file passes on its way into the game, and no folder as a whole. `name` is
/// the file's path inside the download, `mods` the folders mods go to. `*` stands for one folder, or for any part of a file name.
pub fn places(file: &Path, name: &str, data: &Path, mods: &[&Path]) -> Result<Vec<PathBuf>> {
    // What is flagged inside an archive in the download goes with that archive.
    let parts: Vec<&str> = name.split("->").next().unwrap_or(name).split(['/', '\\']).collect();
    ensure!(parts.iter().all(|p| fsx::safe_name(p)), "Palm cannot allow a file with this name: {name}");
    let last = parts[parts.len() - 1];
    let beside = |p: &Path, end: &str| PathBuf::from(format!("{}{end}", p.display()));
    let mut all = vec![file.to_path_buf(), beside(file, ".part")];
    // The archive itself is only read where it lies. What is flagged inside it comes under its own name.
    let archive = Path::new(last).extension().is_some_and(|e| ["zip", "7z", "rar"].iter().any(|x| e.eq_ignore_ascii_case(x)));
    if archive && parts.len() == 1 && file.file_name().is_some_and(|n| crate::archive::real_name(&n.to_string_lossy()) == last) {
        ensure!(all.iter().all(|p| p.is_absolute() && !p.to_string_lossy().contains('%')), "Palm cannot allow a file in this folder");
        return Ok(all);
    }
    all.push(parts.iter().fold(data.join("staging").join("*"), |p, x| p.join(x)));
    all.push(data.join("backups").join("*").join(format!("*-{last}")));
    // A mod's own folder keeps the folders of the download, below `programs` and the mod's name.
    // shortcut: six folders deep, as Windows takes no more than six `*` in one exclusion.
    let most = (parts.len() + 1).clamp(3, 6);
    for (dir, deep) in mods.iter().flat_map(|d| (0..=most).map(move |n| (d, n))) {
        let to = (0..deep).fold(dir.to_path_buf(), |p, _| p.join("*")).join(last);
        all.push(beside(&to, ".palm-new"));
        all.push(to);
    }
    // Windows fills in %names% in an exclusion, so it would cover another place than the one shown.
    ensure!(all.iter().all(|p| p.is_absolute() && !p.to_string_lossy().contains('%')), "Palm cannot allow a file in this folder");
    Ok(all)
}

/// Adds the places to Defender's exclusions. Windows asks the user for administrator rights first.
pub fn exclude(places: &[PathBuf]) -> Result<()> {
    let script = script(places);
    // Windows takes no longer command.
    ensure!(script.len() < 30_000, "Too many files of this mod were flagged for Palm to allow them.");
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED},
        System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
        UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let shell = PathBuf::from(std::env::var_os("SystemRoot").context("Windows' folder is unknown")?).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let (verb, file, args) = (wide("runas"), wide(&shell.to_string_lossy()), wide(&format!("-NoProfile -Command \"{script}\"")));
    // SAFETY: plain data, for which all zeroes is a valid value.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    (info.lpVerb, info.lpFile, info.lpParameters) = (verb.as_ptr(), file.as_ptr(), args.as_ptr());
    // SAFETY: the texts are NUL-terminated and outlive the call; the process handle is closed once.
    let code = unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(ERROR_CANCELLED as i32) {
                bail!("Nothing was allowed: Windows did not get your permission.");
            }
            return Err(e).context("Windows could not ask for permission");
        }
        let mut code = 1;
        WaitForSingleObject(info.hProcess, INFINITE);
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        code
    };
    ensure!(code == 0, "The file could not be allowed. Microsoft Defender may be off, or your organization manages it.");
    Ok(())
}

/// Adds the exclusions and reads them back: exit code 0 means every one is there.
fn script(places: &[PathBuf]) -> String {
    // PowerShell also ends a text at a curly single quote.
    let quoted = |p: &PathBuf| format!("'{}'", p.to_string_lossy().chars().flat_map(|c| std::iter::repeat_n(c, if "'\u{2018}\u{2019}\u{201A}\u{201B}".contains(c) { 2 } else { 1 })).collect::<String>());
    let list = places.iter().map(quoted).collect::<Vec<_>>().join(",");
    format!("$p = @({list}); try {{ Add-MpPreference -ExclusionPath $p -ErrorAction Stop; $have = (Get-MpPreference).ExclusionPath; exit @($p | Where-Object {{ $have -notcontains $_ }}).Count }} catch {{ exit 99 }}")
}

/// Defender answers 0 when it found nothing and also when it removed the threat, so a file that is
/// gone or changed after the scan counts as flagged.
fn verdict(code: Option<i32>, report: &str, untouched: bool) -> Option<String> {
    match (code, threat(report)) {
        (Some(2), Some(name)) => Some(name),
        (_, name) if !untouched => Some(name.unwrap_or_else(|| "a threat".into())),
        _ => None,
    }
}

/// Exit code 2 also means "the scan failed", so only a named threat counts.
fn threat(report: &str) -> Option<String> {
    report.lines().find_map(|l| Some(l.strip_prefix("Threat")?.trim_start().strip_prefix(':')?.trim().to_string()))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    #[test]
    fn only_the_flagged_file_is_let_through() {
        let (file, data, runner) = (Path::new(r"D:\dl\a.zip"), Path::new(r"C:\palm"), Path::new(r"C:\run\bin"));
        let all = super::places(file, "V/plugins/x.asi", data, &[runner]).unwrap();
        let has = |p: &str| all.contains(&PathBuf::from(p));
        assert!(has(r"D:\dl\a.zip") && has(r"D:\dl\a.zip.part") && has(r"C:\palm\staging\*\V\plugins\x.asi") && has(r"C:\palm\backups\*\*-x.asi"));
        assert!(has(r"C:\run\bin\x.asi") && has(r"C:\run\bin\*\x.asi") && has(r"C:\run\bin\*\x.asi.palm-new"));
        let deep = super::places(file, "V/bins/both/x.asi", data, &[runner]).unwrap();
        assert!(deep.contains(&PathBuf::from(r"C:\run\bin\*\*\*\*\x.asi.palm-new")), "programs, mod, bins, both");
        // Each names a file: none lets a whole folder through.
        assert!(all.iter().all(|p| { let n = p.file_name().unwrap().to_string_lossy(); n.contains("x.asi") || n.contains("a.zip") }));
        assert_eq!(super::places(file, "x.asi", data, &[]).unwrap().len(), 4);
        // The download itself needs no place in the game; an archive inside it is unpacked first.
        assert_eq!(super::places(Path::new(r"D:\dl\a (2).zip"), "a.zip", data, &[runner]).unwrap(), [r"D:\dl\a (2).zip", r"D:\dl\a (2).zip.part"].map(PathBuf::from));
        assert!(super::places(file, "b.zip", data, &[runner]).unwrap().contains(&PathBuf::from(r"C:\palm\staging\*\b.zip")));
        assert!(super::places(Path::new(r"D:\%TEMP%\a.zip"), "a.zip", data, &[runner]).is_err());
        for bad in ["*", "V/*.asi", "../x.asi", "", "a\"b.asi", "%TEMP%"] {
            assert!(super::places(file, bad, data, &[runner]).is_err(), "{bad}");
        }
    }

    /// The real PowerShell reads the names back as they were, and none ends the text early.
    #[test]
    fn names_reach_powershell_unchanged() {
        let odd = [PathBuf::from(r"C:\it's $(exit 7) \a;b.asi"), PathBuf::from("C:\\it\u{2019}s & `n.asi")];
        let fake = "function Add-MpPreference($ExclusionPath, $ErrorAction) { $script:got = $ExclusionPath }; function Get-MpPreference { @{ ExclusionPath = $script:got } }; ";
        let run = |odd: &[PathBuf], more: &str| {
            std::process::Command::new("powershell.exe").args(["-NoProfile", "-Command"]).arg(format!("{fake}{more}{}", super::script(odd))).status().unwrap().code()
        };
        assert_eq!(run(&odd, ""), Some(0));
        assert_eq!(run(&odd, "function Get-MpPreference { @{ ExclusionPath = @() } }; "), Some(2));
        assert_eq!(run(&odd, "function Add-MpPreference { throw 'no' }; "), Some(99));
    }

    #[test]
    fn only_a_named_threat_counts() {
        let found = "Scan finished.\r\nThreat information\r\nThreat                  : Trojan:Win32/Posilod.CA!cl\r\nResources : 4 total";
        assert_eq!(super::threat(found).as_deref(), Some("Trojan:Win32/Posilod.CA!cl"));
        assert_eq!(super::threat("CmdTool: Failed with hr = 0x80508023"), None);
    }

    #[test]
    fn the_log_names_the_threat_and_the_file_inside() {
        let log = "<Event xmlns='x'><EventData><Data Name='Threat Name'>Trojan:Win32/Other</Data><Data Name='Path'>file:_C:\\dl\\a.zip2</Data></EventData></Event>\
                   <Event xmlns='x'><EventData><Data Name='Threat Name'>Trojan:Win32/Bearfoos.A!ml</Data><Data Name='Path'>containerfile:_C:\\dl\\a.zip; file:_C:\\dl\\a.zip-&gt;V/plugins/vise-luau.asi</Data></EventData></Event>";
        assert_eq!(super::entry(log, r"C:\dl\a.zip"), Some(("Trojan:Win32/Bearfoos.A!ml".into(), vec!["V/plugins/vise-luau.asi".into()])));
        assert_eq!(super::entry(log, r"C:\dl\b.zip"), None);
        assert_eq!(super::entry(log, r"C:\dl"), Some(("Trojan:Win32/Bearfoos.A!ml, Trojan:Win32/Other".into(), vec!["a.zip".into(), "a.zip->V/plugins/vise-luau.asi".into(), "a.zip2".into()])));
        assert_eq!(super::entry(&log.replace("a.zip2", "c.dll.part"), r"C:\dl\c.dll"), Some(("Trojan:Win32/Other".into(), vec![])));
        // One entry after the other, each with what was found so far.
        let two = |p: &str| format!("<Event ><Data Name='Threat Name'>T</Data><Data Name='Path'>{p}</Data>");
        let log = two(r"file:_C:\s\1\a\version.dll; file:_C:\s\1\b\dxgi.dll") + &two(r"file:_C:\s\1\a\version.dll") + &two(r"file:_C:\s\12\x.dll");
        assert_eq!(super::entry(&log, r"C:\s\1"), Some(("T".into(), vec![r"a\version.dll".into(), r"b\dxgi.dll".into()])));
    }

    #[test]
    fn a_file_defender_removed_is_flagged_and_an_allowed_one_is_not() {
        let found = "Threat                  : Trojan:Win32/Wacatac.B!ml";
        assert_eq!(super::verdict(Some(2), found, true).as_deref(), Some("Trojan:Win32/Wacatac.B!ml"));
        assert_eq!(super::verdict(Some(0), found, false).as_deref(), Some("Trojan:Win32/Wacatac.B!ml"));
        assert_eq!(super::verdict(Some(0), "", false).as_deref(), Some("a threat"));
        assert_eq!(super::verdict(Some(0), "found no threats", true), None);
        assert_eq!(super::verdict(Some(2), "CmdTool: Failed with hr = 0x80508023", true), None);
    }
}