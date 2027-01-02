//! Safe extraction. The format is read from the file's first bytes, never its name.
//! Nothing here runs or loads what it extracts.

use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};

use crate::{fsx, policy};

/// Vice Living 1.30 brings 20,016 files.
const MAX_FILES: usize = 50_000;
const MAX_TOTAL: u64 = 20 * 1024 * 1024 * 1024;
/// Archives that expand past this ratio (and past 512 MB) are treated as bombs.
const MAX_RATIO: u64 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zip,
    SevenZ,
    Rar,
    /// A bare `.asi` / `.dll` / script, installed as it is.
    Loose,
}

pub fn detect(path: &Path) -> Result<Kind> {
    let mut head = [0u8; 8];
    let n = fs::File::open(path)
        .with_context(|| format!("Opening {}", path.display()))?
        .read(&mut head)?;
    let head = &head[..n];
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Ok(Kind::Zip);
    }
    if head.starts_with(b"7z\xbc\xaf\x27\x1c") {
        return Ok(Kind::SevenZ);
    }
    if head.starts_with(b"Rar!\x1a\x07") {
        return Ok(Kind::Rar);
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "asi" | "dll" => {
            ensure!(head.starts_with(b"MZ"), "This .{ext} file is not a Windows library");
            Ok(Kind::Loose)
        }
        "luau" | "lua" | "rpf" => Ok(Kind::Loose),
        // Only gets here while the user allows programs.
        _ if crate::policy::is_program(&format!("x.{ext}")) => Ok(Kind::Loose),
        "cmd" | "bat" | "ps1" => bail!(
            "This is an installer program. Palm never runs files from a mod. Open the mod's page and follow its author's steps."
        ),
        _ => bail!("Unknown file type. Palm opens ZIP, 7Z and RAR archives, and single .asi, .dll, .luau or .rpf files."),
    }
}

struct Budget {
    files: usize,
    total: u64,
    packed: u64,
}

impl Budget {
    fn file(&mut self) -> Result<()> {
        self.files += 1;
        ensure!(self.files <= MAX_FILES, "Archive holds more than {MAX_FILES} files");
        Ok(())
    }
    fn bytes(&mut self, n: u64) -> Result<()> {
        self.total += n;
        ensure!(self.total <= MAX_TOTAL, "Archive expands past 20 GB");
        ensure!(
            self.total < 512 << 20 || self.total / self.packed.max(1) < MAX_RATIO,
            "Archive expands suspiciously far (possible zip bomb)"
        );
        Ok(())
    }
}

/// Copy with the budget applied to real bytes, since declared sizes can lie.
fn pump(from: &mut dyn Read, to: &Path, budget: &mut Budget) -> Result<()> {
    ensure!(!to.exists(), "Archive holds the same file twice: {}", to.display());
    fs::create_dir_all(to.parent().context("No parent")?)?;
    let mut out = fs::File::create(to)?;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        budget.bytes(n as u64)?;
        out.write_all(&buf[..n])?;
    }
}

/// The name before a browser, or Palm's own download list, numbered it: `radio (2).asi` is `radio.asi`.
/// Installed under the numbered name, it would load beside the copy that is already there.
pub fn real_name(name: &str) -> String {
    let (stem, ext) = name.rsplit_once('.').map_or((name, ""), |(s, _)| (s, &name[s.len()..]));
    let cut = stem.strip_suffix(')').and_then(|s| s.rsplit_once(" (")).filter(|(s, n)| !s.trim().is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    cut.map_or_else(|| name.into(), |(s, _)| format!("{s}{ext}"))
}

/// Extract into `dest`, which must be new or empty.
pub fn extract(path: &Path, dest: &Path) -> Result<Kind> {
    let kind = detect(path)?;
    fs::create_dir_all(dest)?;
    ensure!(fs::read_dir(dest)?.next().is_none(), "Staging folder is not empty");
    let mut budget = Budget { files: 0, total: 0, packed: fs::metadata(path)?.len() };
    let done = |r: Result<()>| r.map_err(|e| if wants_password(&e) { anyhow::anyhow!(policy::LOCKED) } else { e });
    match kind {
        Kind::Zip => done(zip(path, dest, &mut budget))?,
        Kind::SevenZ => done(seven(path, dest, &mut budget))?,
        Kind::Rar => done(rar(path, dest, &mut budget))?,
        Kind::Loose => {
            let name = path.file_name().and_then(|n| n.to_str()).context("Unreadable file name")?;
            fs::copy(path, fsx::join_checked(dest, &real_name(name))?)?;
        }
    }
    ensure!(kind == Kind::Loose || !policy::needs_own_installer(&fsx::walk(dest)?), policy::OWN_INSTALLER);
    Ok(kind)
}

fn wants_password(e: &anyhow::Error) -> bool {
    use unrar::error::{Code, UnrarError};
    use zip::result::ZipError;
    e.chain().any(|c| {
        matches!(c.downcast_ref(), Some(ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED)))
            || matches!(c.downcast_ref(), Some(sevenz_rust2::Error::PasswordRequired))
            || matches!(c.downcast_ref(), Some(UnrarError { code: Code::MissingPassword | Code::BadPassword, .. }))
    })
}

fn zip(path: &Path, dest: &Path, budget: &mut Budget) -> Result<()> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path)?).context("Damaged ZIP archive")?;
    // Such a mod can hold more files than Palm unpacks, so it is looked for first.
    ensure!(!policy::needs_own_installer(&zip.file_names().flatten().map(|n| n.into_owned()).collect::<Vec<_>>()), policy::OWN_INSTALLER);
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).context("Damaged or password-protected ZIP archive")?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().context("Unreadable file name in ZIP archive")?.into_owned();
        ensure!(!entry.is_symlink(), "Archive holds a link: {name}");
        budget.file()?;
        let to = fsx::join_checked(dest, &name)?;
        pump(&mut entry, &to, budget)?;
    }
    Ok(())
}

fn seven(path: &Path, dest: &Path, budget: &mut Budget) -> Result<()> {
    let mut reader = sevenz_rust2::ArchiveReader::open(path, sevenz_rust2::Password::empty())
        .context("Damaged or password-protected 7Z archive")?;
    let mut failed = None;
    reader
        .for_each_entries(|entry, data| {
            if entry.is_directory() {
                return Ok(true);
            }
            let result = (|| {
                // Windows reparse-point attribute, or a Unix symlink mode in the high half.
                let attr = entry.windows_attributes();
                ensure!(
                    attr & 0x400 == 0 && (attr >> 16) & 0o170000 != 0o120000,
                    "Archive holds a link: {}",
                    entry.name()
                );
                budget.file()?;
                pump(data, &fsx::join_checked(dest, entry.name())?, budget)
            })();
            match result {
                Ok(()) => Ok(true),
                Err(e) => {
                    failed = Some(e);
                    Ok(false)
                }
            }
        })
        .context("Damaged 7Z archive")?;
    failed.map_or(Ok(()), Err)
}

fn rar(path: &Path, dest: &Path, budget: &mut Budget) -> Result<()> {
    let mut archive = unrar::Archive::new(path).open_for_processing().context("Damaged RAR archive")?;
    while let Some(header) = archive.read_header().context("Damaged or password-protected RAR archive")? {
        let entry = header.entry();
        if !entry.is_file() {
            archive = header.skip()?;
            continue;
        }
        // The library reads a whole entry into memory, so check the declared size first.
        ensure!(entry.unpacked_size <= 2 << 30, "A file in this RAR is larger than 2 GB");
        budget.file()?;
        let to = fsx::join_checked(dest, &entry.filename.to_string_lossy())?;
        let (data, next) = header.read().context("Damaged or password-protected RAR archive")?;
        pump(&mut data.as_slice(), &to, budget)?;
        archive = next;
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::path::PathBuf;

    pub fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, data) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    fn setup(files: &[(&str, &[u8])]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let (a, d) = (t.path().join("a.bin"), t.path().join("out"));
        make_zip(&a, files);
        (t, a, d)
    }

    #[test]
    fn a_locked_archive_is_named_as_such() {
        let (_t, a, d) = setup(&[("m.asi", b"MZ")]);
        // The flag for "encrypted", in the file's own header and in the list at the end.
        let mut b = fs::read(&a).unwrap();
        let list = b.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        b[6] |= 1;
        b[list + 8] |= 1;
        fs::write(&a, b).unwrap();
        assert_eq!(extract(&a, &d).unwrap_err().to_string(), policy::LOCKED);
        assert!(wants_password(&anyhow::Error::from(sevenz_rust2::Error::PasswordRequired).context("x")));
        assert!(!wants_password(&anyhow::anyhow!("Damaged or password-protected ZIP archive")));
    }

    #[test]
    fn a_numbered_download_installs_under_its_real_name() {
        for (is, was) in [("radio (2).asi", "radio.asi"), ("VI-Presence (12).dll", "VI-Presence.dll"), ("a (x).asi", "a (x).asi"), ("a ().asi", "a ().asi"), ("(2).asi", "(2).asi"), (" (2).asi", " (2).asi"), ("mod.asi", "mod.asi"), ("mod (1)", "mod")] {
            assert_eq!(real_name(is), was);
        }
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("radio (2).asi");
        fs::write(&file, "MZ").unwrap();
        extract(&file, &t.path().join("s")).unwrap();
        assert!(t.path().join("s/radio.asi").is_file());
    }

    #[test]
    fn extracts_zip_by_content_not_name() {
        let (_t, a, d) = setup(&[("mods/x.asi", b"MZ"), ("README.md", b"hi")]);
        assert_eq!(extract(&a, &d).unwrap(), Kind::Zip);
        assert_eq!(fsx::walk(&d).unwrap(), ["mods/x.asi", "README.md"]);
    }

    #[test]
    fn traversal_writes_nothing_outside() {
        let (t, a, d) = setup(&[("../evil.asi", b"MZ")]);
        assert!(extract(&a, &d).is_err());
        assert!(!t.path().join("evil.asi").exists());
    }

    #[test]
    fn names_differing_only_by_case_are_refused() {
        let (_t, a, d) = setup(&[("a/X.asi", b"1"), ("a/x.ASI", b"2")]);
        assert!(extract(&a, &d).unwrap_err().to_string().contains("same file twice"));
    }

    #[test]
    fn a_mod_that_builds_game_archives_itself_is_refused() {
        let said = |files: &[&str]| {
            let (_t, a, d) = setup(&files.iter().map(|f| (*f, &b"x"[..])).collect::<Vec<_>>());
            extract(&a, &d).map_err(|e| e.to_string())
        };
        let own = Err(policy::OWN_INSTALLER.to_string());
        assert_eq!(said(&["V/Install.cmd", "V/audio/Story000.rpf/sfx/1.opus", "V/mod/voice.asi"]), own);
        assert_eq!(said(&["Install.bat", "mods/x.asi"]), Ok(Kind::Zip), "Palm can do without this script");
        assert_eq!(said(&["Install.bat", "mods/stream/x.rpf/1.ytd", "pack/y.rpf"]), Ok(Kind::Zip), "a loader reads this folder");
        assert_eq!(said(&["audio/x.rpf/1.opus", "installer/readme.txt"]), Ok(Kind::Zip), "nothing says it packs them");

        // Said instead of the limit on files.
        let many: Vec<String> = (0..=MAX_FILES).map(|i| format!("audio/x.rpf/{i}")).chain(["install.ps1".into()]).collect();
        assert_eq!(said(&many.iter().map(String::as_str).collect::<Vec<_>>()), own);

        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        fs::create_dir_all(src.join("audio/x.rpf")).unwrap();
        fs::write(src.join("audio/x.rpf/1.opus"), b"x").unwrap();
        fs::write(src.join("install.cmd"), b"x").unwrap();
        let a = t.path().join("a.7z");
        sevenz_rust2::compress_to_path(&src, &a).unwrap();
        assert_eq!(extract(&a, &t.path().join("out")).map_err(|e| e.to_string()), own);
    }

    #[test]
    fn a_mod_with_many_pictures_fits() {
        let mut b = Budget { files: 0, total: 0, packed: 1 };
        assert!((0..20_016).all(|_| b.file().is_ok()));
        assert!((20_016..=MAX_FILES).any(|_| b.file().is_err()));
    }

    #[test]
    fn bomb_is_stopped() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("b.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&a).unwrap());
        z.start_file("x", zip::write::SimpleFileOptions::default()).unwrap();
        let block = vec![0u8; 1 << 20];
        for _ in 0..600 {
            z.write_all(&block).unwrap();
        }
        z.finish().unwrap();
        let e = extract(&a, &t.path().join("o")).unwrap_err();
        assert!(e.to_string().contains("suspiciously"), "{e}");
    }

    #[test]
    fn extracts_7z() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        fs::create_dir_all(src.join("plugins")).unwrap();
        fs::write(src.join("plugins/p.asi"), b"MZdata").unwrap();
        let a = t.path().join("a.7z");
        sevenz_rust2::compress_to_path(&src, &a).unwrap();
        let d = t.path().join("out");
        assert_eq!(extract(&a, &d).unwrap(), Kind::SevenZ);
        assert!(fsx::walk(&d).unwrap().iter().any(|f| f.ends_with("plugins/p.asi")));
    }

    #[test]
    fn installers_and_junk_are_refused() {
        let t = tempfile::tempdir().unwrap();
        for (name, data) in [("setup.bat", &b"MZ"[..]), ("x.asi", b"nope"), ("x.html", b"<html>")] {
            let p = t.path().join(name);
            fs::write(&p, data).unwrap();
            assert!(detect(&p).is_err(), "{name}");
        }
    }
}
