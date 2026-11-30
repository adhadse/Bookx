//! The KOReader engine is downloaded on demand and never shipped (docs/deep-check-design.md §8): the packaging
//! descriptions must not mention it and a package tree must not contain it. The logic is
//! `build-aux/check-no-engine.sh`, which `release-check.sh` and `tarball.sh` run too.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn script(args: &[&Path]) -> Option<(bool, String)> {
    let out = Command::new("bash")
        .arg(root().join("build-aux/check-no-engine.sh"))
        .args(args)
        .output()
        .ok()?;
    Some((
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout),
    ))
}

#[test]
fn the_packaging_files_do_not_mention_the_engine() {
    let Some((ok, text)) = script(&[]) else {
        return;
    };
    assert!(ok, "{text}");
}

#[test]
fn a_tree_with_engine_files_is_refused_and_a_clean_one_passes() {
    let base = std::env::temp_dir().join(format!("bookx-notbundled-{}", std::process::id()));
    let clean = base.join("clean/usr/share/bookx/koreader-plugin");
    let dirty = base.join("dirty/usr/lib/koreader");
    std::fs::create_dir_all(&clean).unwrap();
    std::fs::create_dir_all(&dirty).unwrap();
    std::fs::write(
        clean.join("main.lua"),
        "-- Bookx's own sync plugin is allowed",
    )
    .unwrap();
    std::fs::write(dirty.join("luajit"), "x").unwrap();
    let Some((ok, text)) = script(&[&base.join("clean")]) else {
        return;
    };
    assert!(ok, "{text}");
    let (ok, text) = script(&[&base.join("dirty")]).unwrap();
    assert!(!ok && text.contains("luajit"), "{text}");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn the_flatpak_manifest_and_package_lists_exist_so_the_check_is_not_vacuous() {
    for f in [
        "build-aux/com.adhadse.Bookx.json",
        "packaging/flathub/com.adhadse.Bookx.yml",
        "Cargo.toml",
        "Makefile",
    ] {
        assert!(root().join(f).is_file(), "{f}");
    }
    let cargo = std::fs::read_to_string(root().join("Cargo.toml")).unwrap();
    assert!(
        cargo.contains("[package.metadata.deb]")
            && cargo.contains("[package.metadata.generate-rpm]")
    );
}
