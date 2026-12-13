//! Getting KOReader onto the machine: download on demand into the cache folder, verify, install atomically.
//!
//! KOReader is **not shipped** with Bookx. The release archive of one pinned version is downloaded from GitHub
//! (about 30 MB), its SHA-256 compared with the value pinned in the source (GitHub's own `digest` of the asset
//! at release time; KOReader publishes no detached signature), unpacked to a temporary folder next to the final
//! one and moved into place with one `rename`. A partial or mismatching download is deleted and never executed.
//! Nothing in the archive is trusted: only regular files and folders below `lib/koreader/` are extracted, with
//! sizes and counts capped.

use std::fs;
use std::io::{BufReader, Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::cancel::Cancel;
use crate::fetch::Fetcher;

/// One downloadable release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub asset: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

/// The release this Bookx was tested with, for this machine; `None` when KOReader has no desktop build for it.
pub fn pinned_release() -> Option<Release> {
    pinned_release_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// Only KOReader's Linux build is pinned: it is an ELF program, so on macOS (or anywhere else) there is nothing to run.
pub fn pinned_release_for(os: &str, arch: &str) -> Option<Release> {
    if os != "linux" {
        return None;
    }
    let (arch, sha, size) = match arch {
        "x86_64" => (
            "x86_64",
            "299aadb28147a25e9432ced1214ea444a4184393b5ae97cf42402c8a61b1a1b0",
            30_144_476,
        ),
        "aarch64" => (
            "arm64",
            "68b399a99a88bf3f036f5e8b67d043215a28e11d375cf0823900aef7b1523a0b",
            29_279_188,
        ),
        _ => return None,
    };
    let version = "v2026.07.1";
    let asset = format!("koreader-linux-{arch}-{version}.tar.xz");
    Some(Release {
        url: format!("https://github.com/koreader/koreader/releases/download/{version}/{asset}"),
        version: version.into(),
        asset,
        sha256: sha.into(),
        size,
    })
}

/// A KOReader folder (`lib/koreader`) that can run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    pub root: PathBuf,
    pub version: String,
}

impl Install {
    pub fn luajit(&self) -> PathBuf {
        self.root.join("luajit")
    }

    /// A folder somebody unpacked by hand (`BOOKX_KOREADER_DIR`, tests).
    pub fn from_dir(root: &Path) -> Result<Install> {
        let root = root
            .canonicalize()
            .with_context(|| format!("{} does not exist", root.display()))?;
        if !root.join("luajit").is_file() || !root.join("reader.lua").is_file() {
            bail!(
                "{} is not a KOReader folder (luajit or reader.lua missing)",
                root.display()
            );
        }
        let version = fs::read_to_string(root.join("git-rev"))
            .map(|s| s.trim().chars().take(40).collect::<String>())
            .unwrap_or_else(|_| "unknown".into());
        Ok(Install { root, version })
    }
}

const MARKER: &str = ".bookx-installed";

fn release_dir(cache_root: &Path, version: &str) -> PathBuf {
    cache_root.join("koreader").join(version)
}

/// The installed copy of `release`, when it is complete.
pub fn installed(cache_root: &Path, release: &Release) -> Option<Install> {
    let dir = release_dir(cache_root, &release.version);
    let marker = fs::read_to_string(dir.join(MARKER)).ok()?;
    if marker.trim() != release.sha256 {
        return None;
    }
    let root = dir.join("lib").join("koreader");
    if !root.join("luajit").is_file() {
        return None;
    }
    Some(Install {
        root,
        version: release.version.clone(),
    })
}

/// Any installed version, the newest by name.
pub fn find_installed(cache_root: &Path) -> Option<Install> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(cache_root.join("koreader"))
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.join(MARKER).is_file())
        .collect();
    dirs.sort();
    dirs.pop().and_then(|d| {
        let root = d.join("lib").join("koreader");
        root.join("luajit").is_file().then(|| Install {
            version: d
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown")
                .to_string(),
            root,
        })
    })
}

/// Limits on what an archive may expand to.
const MAX_ENTRIES: usize = 20_000;
const MAX_FILE: u64 = 200 << 20;
const MAX_TOTAL: u64 = 500 << 20;

struct Hashing<W: Write> {
    inner: W,
    hash: Sha256,
    bytes: u64,
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hash.update(&buf[..n]);
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

struct Capped {
    buf: Vec<u8>,
    max: usize,
}

impl Write for Capped {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.buf.len() + data.len() > self.max {
            return Err(std::io::Error::other(
                "the archive expands to more than the allowed size",
            ));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(unix)]
fn set_mode(path: &Path, exec: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(
        path,
        fs::Permissions::from_mode(if exec { 0o755 } else { 0o644 }),
    )?;
    Ok(())
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _exec: bool) -> Result<()> {
    Ok(())
}

/// Unpacks `lib/koreader/**` of a `.tar.xz` into `dest/lib/koreader`. Safe against hostile archives.
pub fn extract_tar_xz(archive_path: &Path, dest: &Path) -> Result<()> {
    let mut input = BufReader::new(fs::File::open(archive_path)?);
    let mut tar_bytes = Capped {
        buf: Vec::new(),
        max: MAX_TOTAL as usize + (64 << 20),
    };
    lzma_rs::xz_decompress(&mut input, &mut tar_bytes)
        .map_err(|e| anyhow::anyhow!("the archive is not a valid .tar.xz: {e}"))?;
    let mut tar = tar::Archive::new(Cursor::new(tar_bytes.buf));
    let mut entries = 0usize;
    let mut total = 0u64;
    let prefix = Path::new("lib").join("koreader");
    for entry in tar.entries()? {
        let mut entry = entry?;
        entries += 1;
        if entries > MAX_ENTRIES {
            bail!("the archive has too many entries");
        }
        let kind = entry.header().entry_type();
        let path = entry.path()?.into_owned();
        let mut clean = PathBuf::new();
        for c in path.components() {
            match c {
                Component::Normal(p) => clean.push(p),
                Component::CurDir => {}
                _ => bail!("unsafe path in the archive: {}", path.display()),
            }
        }
        let Ok(rel) = clean.strip_prefix(&prefix) else {
            continue;
        };
        let target = dest.join(&prefix).join(rel);
        if kind.is_dir() {
            fs::create_dir_all(&target)?;
        } else if kind.is_file() {
            let size = entry.header().size()?;
            total += size;
            if size > MAX_FILE || total > MAX_TOTAL {
                bail!("the archive expands to more than the allowed size");
            }
            if let Some(d) = target.parent() {
                fs::create_dir_all(d)?;
            }
            let mut out = fs::File::create(&target)?;
            std::io::copy(&mut (&mut entry).take(size), &mut out)?;
            let exec = entry.header().mode().unwrap_or(0o644) & 0o111 != 0;
            set_mode(&target, exec)?;
        }
        // symlinks, hard links, devices and everything else are skipped on purpose
    }
    Ok(())
}

/// Download, verify, unpack and install `release` below `cache_root`; returns the existing installation when
/// there is one.
pub fn install(
    cache_root: &Path,
    release: &Release,
    fetcher: &dyn Fetcher,
    progress: &mut dyn FnMut(&str, u64, Option<u64>),
    cancel: &Cancel,
) -> Result<Install> {
    if let Some(i) = installed(cache_root, release) {
        return Ok(i);
    }
    let base = cache_root.join("koreader");
    fs::create_dir_all(&base)?;
    remove_stale(&base);
    let tag = format!("{}-{}", std::process::id(), release.version);
    let partial = base.join(format!(".{tag}.partial"));
    let tmp = base.join(format!(".{tag}.tmp"));
    let cleanup = |p: &Path| {
        let _ = fs::remove_file(p);
        let _ = fs::remove_dir_all(p);
    };
    cleanup(&partial);
    cleanup(&tmp);

    let result = (|| -> Result<()> {
        let file = fs::File::create(&partial)?;
        let mut sink = Hashing {
            inner: std::io::BufWriter::new(file),
            hash: Sha256::new(),
            bytes: 0,
        };
        fetcher.download(
            &release.url,
            release.size + (1 << 20),
            &mut sink,
            &mut |done, total| progress("Downloading KOReader", done, total.or(Some(release.size))),
            cancel,
        )?;
        sink.flush()?;
        let got: String = sink
            .hash
            .clone()
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if sink.bytes != release.size || got != release.sha256 {
            bail!(
                "the downloaded file does not match the expected checksum (got {} bytes, sha256 {}); it was deleted and not used",
                sink.bytes,
                &got[..16]
            );
        }
        progress("Unpacking KOReader", 0, None);
        extract_tar_xz(&partial, &tmp)?;
        let root = tmp.join("lib").join("koreader");
        if !root.join("luajit").is_file() || !root.join("reader.lua").is_file() {
            bail!("the KOReader archive does not contain what was expected");
        }
        fs::write(tmp.join(MARKER), &release.sha256)?;
        let finalized = release_dir(cache_root, &release.version);
        if finalized.exists() {
            fs::remove_dir_all(&finalized)?;
        }
        fs::rename(&tmp, &finalized).context("moving KOReader into place")?;
        Ok(())
    })();
    cleanup(&partial);
    cleanup(&tmp);
    result?;
    installed(cache_root, release).context("the installation is incomplete")
}

/// Deletes `.partial` and `.tmp` leftovers of an installation that was killed (older than an hour, so a
/// concurrent installation of another process is left alone).
fn remove_stale(base: &Path) {
    let Ok(rd) = fs::read_dir(base) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !(name.starts_with('.') && (name.ends_with(".partial") || name.ends_with(".tmp"))) {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d > std::time::Duration::from_secs(3600));
        if old {
            let p = e.path();
            let _ = fs::remove_file(&p);
            let _ = fs::remove_dir_all(&p);
        }
    }
}

/// Disk space used by the downloaded engine, in bytes.
pub fn installed_size(cache_root: &Path) -> u64 {
    fn walk(p: &Path) -> u64 {
        let Ok(rd) = fs::read_dir(p) else { return 0 };
        rd.flatten()
            .map(|e| match e.metadata() {
                Ok(m) if m.is_dir() => walk(&e.path()),
                Ok(m) => m.len(),
                Err(_) => 0,
            })
            .sum()
    }
    walk(&cache_root.join("koreader"))
}

/// Removes every downloaded KOReader (Preferences → "Delete the downloaded engine").
pub fn uninstall(cache_root: &Path) -> Result<()> {
    let dir = cache_root.join("koreader");
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::CannedFetcher;

    /// A tar.xz with `files` (path, bytes, mode) plus any extra raw entries.
    pub(crate) fn make_tar_xz(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let mut tar_buf = Vec::new();
        {
            let mut b = tar::Builder::new(&mut tar_buf);
            for (p, d, mode) in files {
                let mut h = tar::Header::new_gnu();
                h.set_size(d.len() as u64);
                h.set_mode(*mode);
                h.set_entry_type(tar::EntryType::Regular);
                h.set_cksum();
                // set_path refuses ".."; write the name bytes directly for the hostile cases
                let name = p.as_bytes();
                h.as_old_mut().name[..name.len()].copy_from_slice(name);
                h.set_cksum();
                b.append(&h, *d).unwrap();
            }
            b.finish().unwrap();
        }
        let mut out = Vec::new();
        lzma_rs::xz_compress(&mut Cursor::new(tar_buf), &mut out).unwrap();
        out
    }

    fn release_for(bytes: &[u8]) -> Release {
        Release {
            version: "vtest".into(),
            asset: "a.tar.xz".into(),
            url: "https://github.com/x/y".into(),
            sha256: sha256_hex(bytes),
            size: bytes.len() as u64,
        }
    }

    fn cache(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("bookx-probe-inst-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn good_archive() -> Vec<u8> {
        make_tar_xz(&[
            ("lib/koreader/luajit", b"#!/bin/sh\nexit 0\n", 0o755),
            ("lib/koreader/reader.lua", b"-- reader", 0o644),
            ("lib/koreader/git-rev", b"vtest\n", 0o644),
            ("lib/koreader/frontend/a.lua", b"x", 0o644),
            ("README.md", b"ignored: outside lib/koreader", 0o644),
        ])
    }

    #[test]
    fn only_linux_has_a_pinned_release() {
        assert!(pinned_release_for("linux", "x86_64").is_some());
        assert!(pinned_release_for("linux", "aarch64").is_some());
        assert!(pinned_release_for("linux", "riscv64").is_none());
        assert!(pinned_release_for("macos", "aarch64").is_none());
        assert!(pinned_release_for("windows", "x86_64").is_none());
    }

    #[test]
    fn pinned_release_is_well_formed() {
        if let Some(r) = pinned_release() {
            assert!(
                r.url
                    .starts_with("https://github.com/koreader/koreader/releases/download/")
            );
            assert!(r.url.ends_with(&r.asset));
            assert_eq!(r.sha256.len(), 64);
            assert!(crate::fetch::host_allowed(&r.url));
        }
    }

    #[cfg(unix)]
    #[test]
    fn installs_verified_bytes_and_is_idempotent() {
        let bytes = good_archive();
        let rel = release_for(&bytes);
        let c = cache("ok");
        let f = CannedFetcher {
            bytes: bytes.clone(),
            ..Default::default()
        };
        let mut stages = Vec::new();
        let i = install(
            &c,
            &rel,
            &f,
            &mut |s, _, _| stages.push(s.to_string()),
            &Cancel::new(),
        )
        .unwrap();
        assert!(i.luajit().is_file());
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(i.luajit()).unwrap().permissions().mode() & 0o111,
                0o111
            );
            assert_eq!(
                fs::metadata(i.root.join("reader.lua"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o111,
                0
            );
        }
        assert!(
            stages.iter().any(|s| s == "Downloading KOReader")
                && stages.iter().any(|s| s == "Unpacking KOReader")
        );
        assert!(!c.join("koreader").join("README.md").exists());
        assert!(!i.root.ends_with("README.md"));
        // nothing but the final folder is left behind
        let left: Vec<String> = fs::read_dir(c.join("koreader"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left, vec!["vtest"]);
        // second call does not download
        let offline = CannedFetcher {
            offline: true,
            ..Default::default()
        };
        assert_eq!(
            install(&c, &rel, &offline, &mut |_, _, _| {}, &Cancel::new()).unwrap(),
            i
        );
        assert_eq!(find_installed(&c).unwrap(), i);
        assert_eq!(Install::from_dir(&i.root).unwrap().version, "vtest");
        uninstall(&c).unwrap();
        assert!(find_installed(&c).is_none());
    }

    #[test]
    fn a_wrong_checksum_is_refused_and_nothing_is_installed() {
        let bytes = good_archive();
        let mut rel = release_for(&bytes);
        rel.sha256 = "0".repeat(64);
        let c = cache("badsum");
        let f = CannedFetcher {
            bytes,
            ..Default::default()
        };
        let e = install(&c, &rel, &f, &mut |_, _, _| {}, &Cancel::new()).unwrap_err();
        assert!(e.to_string().contains("checksum"), "{e}");
        assert!(installed(&c, &rel).is_none());
        assert_eq!(
            fs::read_dir(c.join("koreader")).unwrap().count(),
            0,
            "partial file must be gone"
        );
    }

    #[test]
    fn a_dropped_connection_never_installs_a_partial_file() {
        let bytes = good_archive();
        let rel = release_for(&bytes);
        let c = cache("cut");
        let f = CannedFetcher {
            bytes: bytes.clone(),
            cut_at: Some(bytes.len() / 2),
            ..Default::default()
        };
        assert!(install(&c, &rel, &f, &mut |_, _, _| {}, &Cancel::new()).is_err());
        assert!(installed(&c, &rel).is_none());
        assert_eq!(fs::read_dir(c.join("koreader")).unwrap().count(), 0);
        // a truncated body that happens to be accepted by the transport is still caught by size and hash
        let short = CannedFetcher {
            bytes: bytes[..bytes.len() - 1].to_vec(),
            ..Default::default()
        };
        assert!(install(&c, &rel, &short, &mut |_, _, _| {}, &Cancel::new()).is_err());
    }

    #[test]
    fn offline_says_so() {
        let rel = release_for(b"x");
        let c = cache("offline");
        let f = CannedFetcher {
            offline: true,
            ..Default::default()
        };
        let e = install(&c, &rel, &f, &mut |_, _, _| {}, &Cancel::new()).unwrap_err();
        assert!(e.to_string().contains("offline"), "{e}");
    }

    #[test]
    fn cancel_leaves_nothing() {
        let bytes = good_archive();
        let rel = release_for(&bytes);
        let c = cache("cancel");
        let cancel = Cancel::new();
        cancel.cancel();
        let f = CannedFetcher {
            bytes,
            ..Default::default()
        };
        assert!(install(&c, &rel, &f, &mut |_, _, _| {}, &cancel).is_err());
        assert_eq!(fs::read_dir(c.join("koreader")).unwrap().count(), 0);
    }

    #[test]
    fn hostile_archives_are_neutralised() {
        for (name, files) in [
            (
                "traversal",
                vec![("lib/koreader/../../evil", b"x".as_slice(), 0o644u32)],
            ),
            ("absolute", vec![("/etc/evil", b"x".as_slice(), 0o644)]),
        ] {
            let bytes = make_tar_xz(&files);
            let rel = release_for(&bytes);
            let c = cache(name);
            let f = CannedFetcher {
                bytes,
                ..Default::default()
            };
            let r = install(&c, &rel, &f, &mut |_, _, _| {}, &Cancel::new());
            assert!(r.is_err(), "{name}");
            assert!(!c.join("evil").exists() && !c.join("koreader").join("evil").exists());
            assert!(!Path::new("/etc/evil").exists());
        }
        // an archive without the expected program
        let bytes = make_tar_xz(&[("lib/koreader/other", b"x", 0o644)]);
        let rel = release_for(&bytes);
        let c = cache("noluajit");
        let f = CannedFetcher {
            bytes,
            ..Default::default()
        };
        assert!(install(&c, &rel, &f, &mut |_, _, _| {}, &Cancel::new()).is_err());
        // not an xz file at all
        let bytes = b"this is not xz".to_vec();
        let rel = release_for(&bytes);
        let f = CannedFetcher {
            bytes,
            ..Default::default()
        };
        assert!(
            install(
                &cache("garbage"),
                &rel,
                &f,
                &mut |_, _, _| {},
                &Cancel::new()
            )
            .is_err()
        );
    }

    #[test]
    fn a_marker_of_another_build_is_not_trusted() {
        let bytes = good_archive();
        let rel = release_for(&bytes);
        let c = cache("marker");
        let f = CannedFetcher {
            bytes,
            ..Default::default()
        };
        install(&c, &rel, &f, &mut |_, _, _| {}, &Cancel::new()).unwrap();
        fs::write(c.join("koreader").join("vtest").join(MARKER), "other").unwrap();
        assert!(installed(&c, &rel).is_none());
    }

    #[test]
    fn stale_leftovers_go_but_fresh_ones_stay_and_size_is_reported() {
        let c = cache("stale");
        let base = c.join("koreader");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join(".1-vx.partial"), vec![0u8; 10]).unwrap();
        // make one leftover look old
        let old = base.join(".2-vx.tmp");
        fs::create_dir_all(&old).unwrap();
        let f = fs::File::open(&old).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(7200))
            .unwrap();
        remove_stale(&base);
        assert!(base.join(".1-vx.partial").exists());
        assert!(!old.exists());
        assert_eq!(installed_size(&c), 10);
        assert_eq!(installed_size(&c.join("none")), 0);
    }

    #[test]
    fn from_dir_validates() {
        let c = cache("fromdir");
        fs::create_dir_all(&c).unwrap();
        assert!(Install::from_dir(&c).is_err());
        assert!(Install::from_dir(&c.join("missing")).is_err());
    }
}
