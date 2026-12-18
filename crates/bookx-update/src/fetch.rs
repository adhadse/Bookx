//! Asking the feed, and downloading one release file with proof.

use crate::feed::{self, Release};
use crate::net::{Transport, cancelled};
use crate::verify::{self, TrustRoot};

/// Checks `SHA256SUMS` against its signature bundle for a tag: `(bundle, sums, tag)`.
pub type SumsCheck<'a> = &'a dyn Fn(&[u8], &[u8], &str) -> Result<(), UpdateError>;

/// The real check: a Sigstore bundle from this project's release workflow.
pub fn sigstore(trust: &TrustRoot) -> impl Fn(&[u8], &[u8], &str) -> Result<(), UpdateError> + '_ {
    move |bundle, sums, tag| verify::verify_bundle(bundle, sums, tag, trust).map(|_| ())
}
use crate::{UpdateError, version};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const MAX_FEED: usize = 2 * 1024 * 1024;
const MAX_SMALL: usize = 256 * 1024;
const MAX_FILE: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// The feed has not changed since the last answer (the same ETag).
    NotModified,
    UpToDate {
        etag: Option<String>,
    },
    Available {
        release: Box<Release>,
        etag: Option<String>,
    },
}

/// Asks the feed whether a release newer than `current` exists.
pub fn check_latest(
    t: &dyn Transport,
    feed_url: &str,
    origin: &feed::Origin,
    current: &str,
    etag: Option<&str>,
) -> Result<Check, UpdateError> {
    let got = t.get(feed_url, MAX_FEED, etag)?;
    if got.status == 304 {
        return Ok(Check::NotModified);
    }
    let release = feed::parse_latest_from(&got.body, origin).map_err(UpdateError::Network)?;
    if version::is_newer(current, &release.tag) {
        Ok(Check::Available {
            release: Box::new(release),
            etag: got.etag,
        })
    } else {
        Ok(Check::UpToDate { etag: got.etag })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Fetching and checking `SHA256SUMS` and its signature.
    Signature,
    Download,
    /// Hashing the finished file.
    Check,
}

struct HashWriter<'a> {
    file: File,
    hash: Sha256,
    _p: std::marker::PhantomData<&'a ()>,
}

impl Write for HashWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.file.write(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Downloads `asset` of `release` into `dir` and proves it is the file the release workflow signed.
///
/// `SHA256SUMS` and its bundle are fetched first and verified; only then is the big file downloaded
/// (to `<name>.part`, hashed on the way) and renamed to its final name when the hash is the listed
/// one. A file already there with the right hash is reused. On any failure no final file remains.
pub fn download_verified(
    t: &dyn Transport,
    check_sums: SumsCheck<'_>,
    release: &Release,
    asset: &str,
    dir: &Path,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64, Option<u64>),
) -> Result<PathBuf, UpdateError> {
    let a = release
        .asset(asset)
        .ok_or_else(|| UpdateError::Network(format!("{asset} is not part of this release")))?;
    let sums = release.asset(feed::SUMS_NAME);
    let bundle = release.asset(feed::SUMS_BUNDLE_NAME);
    let (Some(sums), Some(bundle)) = (sums, bundle) else {
        return Err(UpdateError::Verify(
            "this release has no signed checksums".into(),
        ));
    };

    progress(Phase::Signature, 0, None);
    let sums_body = t.get(&sums.url, MAX_SMALL, None)?.body;
    let bundle_body = t.get(&bundle.url, MAX_SMALL, None)?.body;
    if cancelled(stop) {
        return Err(UpdateError::Cancelled);
    }
    check_sums(&bundle_body, &sums_body, &release.tag)?;
    let want = verify::parse_sums(&String::from_utf8_lossy(&sums_body))
        .remove(asset)
        .ok_or_else(|| UpdateError::Verify(format!("{asset} is not in the signed checksums")))?;

    fs::create_dir_all(dir)?;
    let final_path = dir.join(asset);
    if final_path.is_file() && file_sha256(&final_path)? == want {
        return Ok(final_path);
    }
    let part = dir.join(format!("{asset}.part"));
    let _ = fs::remove_file(&final_path);
    let _ = fs::remove_file(&part);

    let cap = if a.size > 0 && a.size <= MAX_FILE {
        a.size
    } else {
        MAX_FILE
    };
    let mut w = HashWriter {
        file: File::create(&part)?,
        hash: Sha256::new(),
        _p: std::marker::PhantomData,
    };
    let res = t.download(&a.url, &mut w, cap, &mut |done, total| {
        progress(Phase::Download, done, total);
        !cancelled(stop)
    });
    let HashWriter { file, hash, .. } = w;
    let finish = res.and_then(|()| file.sync_all().map_err(UpdateError::from));
    if let Err(e) = finish {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    progress(Phase::Check, 0, None);
    let got = verify::hex(&hash.finalize());
    if got != want {
        let _ = fs::remove_file(&part);
        return Err(UpdateError::Verify(
            "the downloaded file does not match the signed checksum".into(),
        ));
    }
    fs::rename(&part, &final_path)?;
    Ok(final_path)
}

pub fn file_sha256(p: &Path) -> Result<String, UpdateError> {
    let mut f = File::open(p)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(verify::hex(&h.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::Asset;
    use crate::net::Fetched;
    use std::collections::HashMap;
    use std::sync::atomic::Ordering;

    const SUMS: &[u8] = include_bytes!("../tests/fixtures/SHA256SUMS");
    const BUNDLE: &[u8] = include_bytes!("../tests/fixtures/SHA256SUMS.sigstore.json");

    /// A fake network: URL -> body.
    struct Fake {
        files: HashMap<String, Vec<u8>>,
        etag: Option<String>,
    }

    impl Transport for Fake {
        fn get(&self, url: &str, max: usize, etag: Option<&str>) -> Result<Fetched, UpdateError> {
            if let (Some(want), Some(have)) = (&self.etag, etag)
                && want == have
            {
                return Ok(Fetched {
                    status: 304,
                    body: vec![],
                    etag: None,
                });
            }
            let body = self
                .files
                .get(url)
                .ok_or_else(|| UpdateError::Network(format!("404 {url}")))?;
            if body.len() > max {
                return Err(UpdateError::Network("too large".into()));
            }
            Ok(Fetched {
                status: 200,
                body: body.clone(),
                etag: self.etag.clone(),
            })
        }
        fn download(
            &self,
            url: &str,
            out: &mut dyn Write,
            max: u64,
            progress: &mut dyn FnMut(u64, Option<u64>) -> bool,
        ) -> Result<(), UpdateError> {
            let body = self
                .files
                .get(url)
                .ok_or_else(|| UpdateError::Network(format!("404 {url}")))?;
            if body.len() as u64 > max {
                return Err(UpdateError::Network("larger than expected".into()));
            }
            let mut done = 0;
            for chunk in body.chunks(7) {
                out.write_all(chunk).unwrap();
                done += chunk.len() as u64;
                if !progress(done, Some(body.len() as u64)) {
                    return Err(UpdateError::Cancelled);
                }
            }
            Ok(())
        }
    }

    fn url(name: &str) -> String {
        format!("https://github.com/adhadse/Bookx/releases/download/v0.13.1/{name}")
    }

    /// The real 0.13.1 signature, over the real SHA256SUMS; the "file" is something whose hash
    /// we put into place by swapping in a matching signed list is impossible, so the tests use
    /// the real list and the real file names with a payload whose hash cannot match.
    fn release() -> Release {
        let asset = |name: &str, size| Asset {
            name: name.into(),
            url: url(name),
            size,
        };
        Release {
            tag: "v0.13.1".into(),
            version: version::Version::parse("0.13.1").unwrap(),
            notes: String::new(),
            page_url: String::new(),
            assets: vec![
                asset("SHA256SUMS", 657),
                asset("SHA256SUMS.sigstore.json", 9749),
                asset("bookx-0.13.1-windows-x64.zip", 0),
            ],
        }
    }

    fn fake(payload: &[u8]) -> Fake {
        let mut files = HashMap::new();
        files.insert(url("SHA256SUMS"), SUMS.to_vec());
        files.insert(url("SHA256SUMS.sigstore.json"), BUNDLE.to_vec());
        files.insert(url("bookx-0.13.1-windows-x64.zip"), payload.to_vec());
        Fake { files, etag: None }
    }

    fn run(f: &Fake, dir: &Path, stop: &AtomicBool) -> Result<PathBuf, UpdateError> {
        download_verified(
            f,
            &sigstore(&TrustRoot::production()),
            &release(),
            "bookx-0.13.1-windows-x64.zip",
            dir,
            stop,
            &mut |_, _, _| {},
        )
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bookx-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_file_that_is_not_the_signed_one_is_rejected_and_leaves_nothing() {
        let dir = tmp("badhash");
        let stop = AtomicBool::new(false);
        let e = run(&fake(b"not the release"), &dir, &stop).unwrap_err();
        assert!(matches!(e, UpdateError::Verify(_)), "{e}");
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            0,
            "no .part or final file remains"
        );
    }

    #[test]
    fn a_swapped_signature_stops_before_the_big_download() {
        let dir = tmp("badsig");
        let stop = AtomicBool::new(false);
        let mut f = fake(b"x");
        let mut sums = SUMS.to_vec();
        sums[3] ^= 1;
        f.files.insert(url("SHA256SUMS"), sums);
        let e = run(&f, &dir, &stop).unwrap_err();
        assert!(matches!(e, UpdateError::Verify(_)));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn a_missing_signature_is_refused() {
        let dir = tmp("nosig");
        let stop = AtomicBool::new(false);
        let mut r = release();
        r.assets.retain(|a| a.name != "SHA256SUMS.sigstore.json");
        let e = download_verified(
            &fake(b"x"),
            &sigstore(&TrustRoot::production()),
            &r,
            "bookx-0.13.1-windows-x64.zip",
            &dir,
            &stop,
            &mut |_, _, _| {},
        )
        .unwrap_err();
        assert!(matches!(e, UpdateError::Verify(_)));
    }

    #[test]
    fn stopping_removes_the_partial_file() {
        let dir = tmp("stop");
        let stop = AtomicBool::new(false);
        let f = fake(&[7u8; 100]);
        let mut calls = 0;
        let e = download_verified(
            &f,
            &|_: &[u8], _: &[u8], _: &str| Ok(()),
            &release(),
            "bookx-0.13.1-windows-x64.zip",
            &dir,
            &stop,
            &mut |p, _, _| {
                if p == Phase::Download {
                    calls += 1;
                    if calls == 3 {
                        stop.store(true, Ordering::Relaxed);
                    }
                }
            },
        )
        .unwrap_err();
        assert_eq!(e, UpdateError::Cancelled);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn an_oversized_answer_is_refused() {
        let dir = tmp("big");
        let stop = AtomicBool::new(false);
        // the feed says 10 bytes; the server sends more
        let mut r = release();
        r.assets.last_mut().unwrap().size = 10;
        let e = download_verified(
            &fake(&[1u8; 64]),
            &sigstore(&TrustRoot::production()),
            &r,
            "bookx-0.13.1-windows-x64.zip",
            &dir,
            &stop,
            &mut |_, _, _| {},
        )
        .unwrap_err();
        assert!(matches!(e, UpdateError::Network(_)), "{e}");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    /// A fake whose signed list names the payload's real hash, with the signature check waved through.
    fn signed_fake(payload: &[u8]) -> Fake {
        let mut f = fake(payload);
        let line = format!(
            "{}  bookx-0.13.1-windows-x64.zip\n",
            verify::sha256_hex(payload)
        );
        f.files.insert(url("SHA256SUMS"), line.into_bytes());
        f
    }

    fn run_ok(f: &Fake, dir: &Path, stop: &AtomicBool) -> Result<PathBuf, UpdateError> {
        download_verified(
            f,
            &|_: &[u8], _: &[u8], _: &str| Ok(()),
            &release(),
            "bookx-0.13.1-windows-x64.zip",
            dir,
            stop,
            &mut |_, _, _| {},
        )
    }

    #[test]
    fn the_signed_file_is_downloaded_and_kept() {
        let dir = tmp("ok");
        let stop = AtomicBool::new(false);
        let p = run_ok(&signed_fake(b"0123456789"), &dir, &stop).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"0123456789");
        assert_eq!(p.file_name().unwrap(), "bookx-0.13.1-windows-x64.zip");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "no .part left");
    }

    #[test]
    fn a_good_file_already_there_is_reused_without_a_download() {
        let dir = tmp("reuse");
        let stop = AtomicBool::new(false);
        let f = signed_fake(b"0123456789");
        run_ok(&f, &dir, &stop).unwrap();
        // the file is gone from the "server": only the cached copy can satisfy the call
        let mut f2 = signed_fake(b"0123456789");
        f2.files.remove(&url("bookx-0.13.1-windows-x64.zip"));
        assert!(run_ok(&f2, &dir, &stop).is_ok());
        // a damaged cached copy is not reused
        fs::write(dir.join("bookx-0.13.1-windows-x64.zip"), b"damaged!!!").unwrap();
        assert!(run_ok(&f2, &dir, &stop).is_err());
    }

    #[test]
    fn the_feed_says_available_up_to_date_or_not_modified() {
        let doc = |tag: &str| {
            format!(
                r#"{{"tag_name":"{tag}","html_url":"","body":"","draft":false,"prerelease":false,"assets":[]}}"#
            )
            .into_bytes()
        };
        let mut f = Fake {
            files: HashMap::new(),
            etag: Some("\"e1\"".into()),
        };
        f.files
            .insert("https://api.github.com/x".into(), doc("v0.14.0"));
        match check_latest(
            &f,
            "https://api.github.com/x",
            &feed::Origin::Github,
            "0.13.1",
            None,
        )
        .unwrap()
        {
            Check::Available { release, etag } => {
                assert_eq!(release.tag, "v0.14.0");
                assert_eq!(etag.as_deref(), Some("\"e1\""));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            check_latest(
                &f,
                "https://api.github.com/x",
                &feed::Origin::Github,
                "0.14.0",
                None
            )
            .unwrap(),
            Check::UpToDate { .. }
        ));
        assert!(matches!(
            check_latest(
                &f,
                "https://api.github.com/x",
                &feed::Origin::Github,
                "0.15.0",
                None
            )
            .unwrap(),
            Check::UpToDate { .. }
        ));
        assert_eq!(
            check_latest(
                &f,
                "https://api.github.com/x",
                &feed::Origin::Github,
                "0.13.1",
                Some("\"e1\"")
            )
            .unwrap(),
            Check::NotModified
        );
        assert!(
            check_latest(
                &f,
                "https://api.github.com/missing",
                &feed::Origin::Github,
                "0.13.1",
                None
            )
            .is_err()
        );
    }
}
