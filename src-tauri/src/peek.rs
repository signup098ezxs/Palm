//! Looks at the list of files at the end of a ZIP on the web, so a mod that comes with a program
//! is refused before it is downloaded. Best effort: `prepare_now` looks again at every file.

use std::time::Duration;

use crate::{net::Net, policy};

/// Holds the end record and, for most mods, the whole list.
const TAIL: u64 = 128 << 10;
const MOST: u32 = 8 << 20;

/// The first program in the archive. `None` also when the server or the archive does not say.
pub async fn program(net: &Net, url: &str) -> Option<String> {
    tokio::time::timeout(Duration::from_secs(15), async {
        // GitHub's file store does not answer "the last bytes", so the size comes first.
        let size: u64 = {
            let r = net.client.get(url).header("Range", "bytes=0-0").send().await.ok().filter(|r| r.status().as_u16() == 206)?;
            r.headers().get("content-range")?.to_str().ok()?.rsplit('/').next()?.parse().ok()?
        };
        let tail = part(net, url, &format!("bytes={}-{}", size.saturating_sub(TAIL), size.checked_sub(1)?)).await?;
        let (at, len, end) = list(&tail)?;
        match end.checked_sub(len as usize) {
            Some(from) => first(&tail[from..end]),
            None if len <= MOST => first(&part(net, url, &format!("bytes={at}-{}", at as u64 + len as u64 - 1)).await?),
            None => None,
        }
    })
    .await
    .ok()?
}

async fn part(net: &Net, url: &str, range: &str) -> Option<Vec<u8>> {
    let r = net.client.get(url).header("Range", range).send().await.ok()?;
    // Any other answer is the whole file, which is not read here.
    if r.status().as_u16() != 206 || r.content_length().is_none_or(|n| n > MOST as u64) {
        return None;
    }
    Some(r.bytes().await.ok()?.to_vec())
}

fn number(b: &[u8], at: usize, bytes: usize) -> Option<u32> {
    Some(b.get(at..at + bytes)?.iter().rev().fold(0, |n, x| n << 8 | *x as u32))
}

/// Where the list starts in the file, its length, and where it ends in `tail`.
fn list(tail: &[u8]) -> Option<(u32, u32, usize)> {
    let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let (len, at) = (number(tail, end + 12, 4)?, number(tail, end + 16, 4)?);
    (at != u32::MAX && len != u32::MAX && len > 0).then_some((at, len, end))
}

fn first(mut list: &[u8]) -> Option<String> {
    while list.starts_with(b"PK\x01\x02") {
        let size = |at| number(list, at, 2).map(|n| n as usize);
        let (name, extra, comment) = (size(28)?, size(30)?, size(32)?);
        let text = String::from_utf8_lossy(list.get(46..46 + name)?).into_owned();
        if policy::is_program(&text) {
            return Some(text);
        }
        list = list.get(46 + name + extra + comment..)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_shows_in_the_list_of_a_zip() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("m.zip");
        let look = |files: &[(&str, &[u8])]| {
            crate::archive::tests::make_zip(&p, files);
            let b = std::fs::read(&p).unwrap();
            let (at, len, end) = list(&b).unwrap();
            assert_eq!(at as usize + len as usize, end);
            first(&b[at as usize..end])
        };
        assert_eq!(look(&[("plugins/a.asi", b"MZ"), ("tool/Setup.EXE", b"MZ"), ("b.txt", b"")]).as_deref(), Some("tool/Setup.EXE"));
        assert_eq!(look(&[("plugins/a.asi", b"MZ"), ("exe.txt", b"PK")]), None);
        assert!(list(b"no archive").is_none() && first(b"PK\x01\x02short").is_none());
    }

    #[tokio::test]
    #[ignore = "asks GitHub"]
    async fn real_releases() {
        let t = tempfile::tempdir().unwrap();
        let net = Net::new(t.path().into(), None).unwrap();
        for repo in ["SlopCityMods/RadioImporterVI", "ThiagoTodeschini/radio-swap-vi", "abyssalcurse/Patchbay", "d1ll3x3/FPVI", "Vausito/extras-menu", "JamesCicada/unlock-doors"] {
            let m = crate::sources::ModInfo { forge: "github".into(), repo: repo.into(), ..Default::default() };
            let all = crate::sources::forge::releases(&net, &m, false).await.unwrap();
            let (_, a) = crate::sources::forge::best(&all).unwrap();
            let at = std::time::Instant::now();
            println!("@@ {repo} {} {} MB -> {:?} in {:.1} s", a.name, a.size >> 20, program(&net, &a.url).await, at.elapsed().as_secs_f32());
        }
    }
}
