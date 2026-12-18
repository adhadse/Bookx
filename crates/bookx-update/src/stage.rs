//! Unpacking a downloaded release into a staging folder.
//!
//! The archive is signed, so this is defence in depth: even a signed archive is unpacked as if it
//! were hostile. No entry may leave the target folder (`..`, absolute paths, drive letters,
//! backslashes), links are refused except a tarball's relative symlinks that stay inside, and the
//! number of entries and the bytes written are capped.

use crate::UpdateError;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

const MAX_ENTRIES: usize = 200_000;
const MAX_TOTAL: u64 = 4 * 1024 * 1024 * 1024;
const MAX_FILE: u64 = 2 * 1024 * 1024 * 1024;

fn arch_err(m: impl Into<String>) -> UpdateError {
    UpdateError::Archive(m.into())
}

/// An archive entry name as a relative path under the target, or `None` when it is not safe.
pub fn safe_rel(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains('\0') || name.contains('\\') || name.starts_with('/') {
        return None;
    }
    let mut out = PathBuf::new();
    for part in name.split('/') {
        match part {
            "" | "." => continue,
            ".." => return None,
            p if p.contains(':') => return None,
            p => out.push(p),
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Does a symlink's relative target stay inside the tree? `link` is the link's own path under the
/// root.
pub fn symlink_stays_inside(link: &Path, target: &str) -> bool {
    if target.is_empty()
        || target.contains('\0')
        || target.contains('\\')
        || target.starts_with('/')
    {
        return false;
    }
    let mut depth = link.components().count() as i64 - 1;
    if depth < 1 {
        return false;
    }
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => depth -= 1,
            p if p.contains(':') => return false,
            _ => depth += 1,
        }
        // never above the program folder (the first component)
        if depth < 1 {
            return false;
        }
    }
    true
}

struct Budget {
    entries: usize,
    total: u64,
}

impl Budget {
    fn entry(&mut self) -> Result<(), UpdateError> {
        self.entries += 1;
        if self.entries > MAX_ENTRIES {
            return Err(arch_err("the archive has too many files"));
        }
        Ok(())
    }
}

/// Copies at most `limit` bytes and fails when the source is longer.
fn copy_capped(r: &mut dyn Read, w: &mut File, budget: &mut Budget) -> Result<(), UpdateError> {
    let mut buf = vec![0u8; 64 * 1024];
    let mut file_total = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        file_total += n as u64;
        budget.total += n as u64;
        if file_total > MAX_FILE || budget.total > MAX_TOTAL {
            return Err(arch_err("the archive is larger than expected"));
        }
        io::Write::write_all(w, &buf[..n])?;
    }
}

#[cfg(unix)]
fn set_mode(p: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(p, fs::Permissions::from_mode(mode & 0o777));
}
#[cfg(not(unix))]
fn set_mode(_: &Path, _: u32) {}

/// Unpacks a `.zip` into `dest` (created, must not exist yet).
pub fn extract_zip(zip_path: &Path, dest: &Path) -> Result<(), UpdateError> {
    let mut z = zip::ZipArchive::new(File::open(zip_path)?).map_err(|e| arch_err(e.to_string()))?;
    fs::create_dir(dest)?;
    let mut budget = Budget {
        entries: 0,
        total: 0,
    };
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| arch_err(e.to_string()))?;
        budget.entry()?;
        let name = e.name().map_err(|e| arch_err(e.to_string()))?.into_owned();
        let rel = safe_rel(&name)
            .ok_or_else(|| arch_err(format!("unsafe name in the archive: {name:?}")))?;
        let target = dest.join(&rel);
        let mode = e.unix_mode().unwrap_or(0o644);
        if mode & 0o170000 == 0o120000 {
            return Err(arch_err(format!("the archive contains a link: {name:?}")));
        }
        if e.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = File::create(&target)?;
        copy_capped(&mut e, &mut out, &mut budget)?;
        drop(out);
        set_mode(&target, mode);
    }
    Ok(())
}

/// Unpacks a `.tar.gz` into `dest` (created, must not exist yet).
pub fn extract_tar_gz(tgz: &Path, dest: &Path) -> Result<(), UpdateError> {
    let gz = flate2::read::GzDecoder::new(File::open(tgz)?);
    let mut ar = tar::Archive::new(gz);
    fs::create_dir(dest)?;
    let mut budget = Budget {
        entries: 0,
        total: 0,
    };
    for entry in ar.entries().map_err(|e| arch_err(e.to_string()))? {
        let mut e = entry.map_err(|e| arch_err(e.to_string()))?;
        budget.entry()?;
        let name = e
            .path()
            .map_err(|e| arch_err(e.to_string()))?
            .to_string_lossy()
            .into_owned();
        let rel = safe_rel(&name)
            .ok_or_else(|| arch_err(format!("unsafe name in the archive: {name:?}")))?;
        let target = dest.join(&rel);
        let ty = e.header().entry_type();
        let mode = e.header().mode().unwrap_or(0o644);
        if ty.is_dir() {
            fs::create_dir_all(&target)?;
        } else if ty.is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&target)?;
            copy_capped(&mut e, &mut out, &mut budget)?;
            drop(out);
            set_mode(&target, mode);
        } else if ty.is_symlink() {
            let link = e
                .link_name()
                .map_err(|e| arch_err(e.to_string()))?
                .map(|l| l.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !symlink_stays_inside(&rel, &link) {
                return Err(arch_err(format!("a link leaves the folder: {name:?}")));
            }
            make_symlink(&link, &target)?;
        } else if ty.is_pax_global_extensions()
            || ty.is_pax_local_extensions()
            || ty.is_gnu_longname()
        {
            continue;
        } else {
            return Err(arch_err(format!(
                "unsupported entry in the archive: {name:?}"
            )));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn make_symlink(target: &str, link: &Path) -> Result<(), UpdateError> {
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent)?;
    }
    std::os::unix::fs::symlink(target, link)?;
    Ok(())
}
#[cfg(not(unix))]
fn make_symlink(_: &str, _: &Path) -> Result<(), UpdateError> {
    Err(arch_err("links are not supported here"))
}

/// The single top-level folder of an unpacked release (`Bookx`, `Bookx.app`, `bookx-0.14.0-...`)
/// and a check that the executable is where the running one is.
pub fn top_folder(dest: &Path, exe_rel: &Path) -> Result<PathBuf, UpdateError> {
    let mut dirs = Vec::new();
    for e in fs::read_dir(dest)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            dirs.push(e.path());
        }
    }
    if dirs.len() != 1 {
        return Err(arch_err(
            "the archive does not hold exactly one program folder",
        ));
    }
    let top = dirs.remove(0);
    if !top.join(exe_rel).is_file() {
        return Err(arch_err(
            "the program is not where it should be in the archive",
        ));
    }
    Ok(top)
}

/// Does the path name something below `root` without a link on the way? Used before a swap.
pub fn is_plain_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

pub fn has_parent_dir(p: &Path) -> bool {
    p.components().any(|c| matches!(c, Component::ParentDir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bookx-stage-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_zip(path: &Path, files: &[(&str, &[u8], u32)]) {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, data, mode) in files {
            let opts = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
            if name.ends_with('/') {
                z.add_directory(*name, opts).unwrap();
            } else {
                z.start_file(*name, opts).unwrap();
                z.write_all(data).unwrap();
            }
        }
        z.finish().unwrap();
    }

    fn make_tgz(
        path: &Path,
        build: impl FnOnce(&mut tar::Builder<flate2::write::GzEncoder<File>>),
    ) {
        let gz =
            flate2::write::GzEncoder::new(File::create(path).unwrap(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        build(&mut b);
        b.into_inner().unwrap().finish().unwrap();
    }

    fn add_file(
        b: &mut tar::Builder<flate2::write::GzEncoder<File>>,
        name: &str,
        data: &[u8],
        mode: u32,
    ) {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(mode);
        h.set_cksum();
        b.append_data(&mut h, name, data).unwrap();
    }

    #[test]
    fn names_that_climb_out_are_refused() {
        for n in [
            "",
            "/etc/passwd",
            "../x",
            "a/../../x",
            "a\\b",
            "C:/x",
            "a/b:c",
            "a\0b",
            "a/..",
        ] {
            assert_eq!(safe_rel(n), None, "{n:?}");
        }
        assert_eq!(safe_rel("a/./b//c").unwrap(), PathBuf::from("a/b/c"));
        assert_eq!(
            safe_rel("Bookx/bin/bookx.exe").unwrap(),
            PathBuf::from("Bookx/bin/bookx.exe")
        );
    }

    #[test]
    fn symlinks_must_stay_inside() {
        let l = Path::new("root/usr/lib/libx.so");
        assert!(symlink_stays_inside(l, "libx.so.1"));
        assert!(symlink_stays_inside(l, "../bin/y"));
        assert!(symlink_stays_inside(l, "../../usr/bin/y"));
        assert!(!symlink_stays_inside(l, "../../../etc/passwd"));
        assert!(!symlink_stays_inside(l, "/etc/passwd"));
        assert!(!symlink_stays_inside(l, ""));
        assert!(!symlink_stays_inside(l, "a\\b"));
    }

    #[test]
    fn a_normal_zip_is_unpacked_with_its_modes() {
        let d = tmp("zip-ok");
        let z = d.join("a.zip");
        make_zip(
            &z,
            &[
                ("Bookx/", b"", 0o755),
                ("Bookx/bin/", b"", 0o755),
                ("Bookx/bin/bookx.exe", b"EXE", 0o755),
                ("Bookx/readme.txt", b"hi", 0o644),
            ],
        );
        let out = d.join("out");
        extract_zip(&z, &out).unwrap();
        assert_eq!(fs::read(out.join("Bookx/bin/bookx.exe")).unwrap(), b"EXE");
        let top = top_folder(&out, Path::new("bin/bookx.exe")).unwrap();
        assert_eq!(top, out.join("Bookx"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = fs::metadata(out.join("Bookx/bin/bookx.exe"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(m & 0o111, 0o111, "the program stays executable");
        }
    }

    #[test]
    fn a_zip_that_climbs_out_is_refused_and_writes_nothing_outside() {
        let d = tmp("zip-evil");
        for evil in [
            "../escape.txt",
            "Bookx/../../escape.txt",
            "/abs.txt",
            "C:/win.txt",
            "a\\..\\b.txt",
        ] {
            let z = d.join("e.zip");
            make_zip(&z, &[(evil, b"x", 0o644)]);
            let out = d.join("out");
            let _ = fs::remove_dir_all(&out);
            let e = extract_zip(&z, &out).unwrap_err();
            assert!(matches!(e, UpdateError::Archive(_)), "{evil}: {e}");
        }
        assert!(!d.join("escape.txt").exists());
        assert!(!d.parent().unwrap().join("escape.txt").exists());
    }

    #[test]
    fn a_zip_with_a_link_is_refused() {
        let d = tmp("zip-link");
        let z = d.join("l.zip");
        let mut w = zip::ZipWriter::new(File::create(&z).unwrap());
        w.add_symlink(
            "Bookx/link",
            "/etc/passwd",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        w.finish().unwrap();
        assert!(extract_zip(&z, &d.join("out")).is_err());
    }

    #[test]
    fn a_tarball_unpacks_its_files() {
        let d = tmp("tgz");
        let t = d.join("a.tar.gz");
        make_tgz(&t, |b| {
            add_file(b, "bookx-1/usr/bin/bookx", b"BIN", 0o755);
            add_file(b, "bookx-1/LICENSE", b"GPL", 0o644);
        });
        let out = d.join("out");
        extract_tar_gz(&t, &out).unwrap();
        assert_eq!(fs::read(out.join("bookx-1/usr/bin/bookx")).unwrap(), b"BIN");
        assert_eq!(
            top_folder(&out, Path::new("usr/bin/bookx")).unwrap(),
            out.join("bookx-1")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_tarball_keeps_links_that_stay_inside() {
        let d = tmp("tgz-link");
        let t = d.join("a.tar.gz");
        make_tgz(&t, |b| {
            add_file(b, "bookx-1/usr/bin/bookx", b"BIN", 0o755);
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(tar::EntryType::Symlink);
            h.set_size(0);
            h.set_mode(0o777);
            b.append_link(&mut h, "bookx-1/usr/bin/alias", "bookx")
                .unwrap();
        });
        let out = d.join("out");
        extract_tar_gz(&t, &out).unwrap();
        assert_eq!(
            fs::read_link(out.join("bookx-1/usr/bin/alias")).unwrap(),
            PathBuf::from("bookx")
        );
    }

    #[test]
    fn a_tarball_with_a_link_out_or_a_hard_link_is_refused() {
        let d = tmp("tgz-bad");
        let t2 = d.join("evil.tar.gz");
        make_tgz(&t2, |b| {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(tar::EntryType::Symlink);
            h.set_size(0);
            b.append_link(&mut h, "bookx-1/out", "../../../../etc")
                .unwrap();
        });
        assert!(extract_tar_gz(&t2, &d.join("out2")).is_err());

        let t3 = d.join("hard.tar.gz");
        make_tgz(&t3, |b| {
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(tar::EntryType::Link);
            h.set_size(0);
            b.append_link(&mut h, "bookx-1/h", "/etc/passwd").unwrap();
        });
        assert!(extract_tar_gz(&t3, &d.join("out3")).is_err());
    }

    #[test]
    fn a_tarball_name_that_climbs_out_is_refused() {
        let d = tmp("tgz-evil");
        let t = d.join("e.tar.gz");
        // the tar crate refuses to write "..", so the raw header is built by hand
        let gz =
            flate2::write::GzEncoder::new(File::create(&t).unwrap(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_size(1);
        h.set_mode(0o644);
        {
            let name = b"../escape.txt";
            h.as_old_mut().name[..name.len()].copy_from_slice(name);
        }
        h.set_cksum();
        b.append(&h, &b"x"[..]).unwrap();
        b.into_inner().unwrap().finish().unwrap();
        let e = extract_tar_gz(&t, &d.join("out")).unwrap_err();
        assert!(matches!(e, UpdateError::Archive(_)), "{e}");
        assert!(!d.join("escape.txt").exists());
    }

    #[test]
    fn the_program_folder_must_be_single_and_hold_the_executable() {
        let d = tmp("top");
        fs::create_dir_all(d.join("A/bin")).unwrap();
        fs::write(d.join("A/bin/x"), b"x").unwrap();
        assert!(top_folder(&d, Path::new("bin/x")).is_ok());
        assert!(top_folder(&d, Path::new("bin/other")).is_err());
        fs::create_dir_all(d.join("B")).unwrap();
        assert!(top_folder(&d, Path::new("bin/x")).is_err(), "two folders");
        let empty = tmp("top-empty");
        assert!(top_folder(&empty, Path::new("bin/x")).is_err());
    }

    #[test]
    fn junk_is_an_error() {
        let d = tmp("junk");
        let f = d.join("x.zip");
        fs::write(&f, b"not a zip").unwrap();
        assert!(extract_zip(&f, &d.join("o1")).is_err());
        assert!(extract_tar_gz(&f, &d.join("o2")).is_err());
        assert!(extract_zip(&d.join("missing.zip"), &d.join("o3")).is_err());
    }
}
