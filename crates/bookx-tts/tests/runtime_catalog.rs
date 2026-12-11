//! The ONNX Runtime download list of every platform (docs/port-audio.md): the pins are well formed, and,
//! opt-in, the files are really downloaded and match their hashes.
//!
//! The download test needs the network (about 30 MB) and runs only with `BOOKX_ORT_DOWNLOAD=1` (and not
//! `NET=0`): `BOOKX_ORT_DOWNLOAD=1 cargo test -p bookx-tts --test runtime_catalog`.

use bookx_tts::download::{install_pack, sha256_file};
use bookx_tts::models::{
    ArchiveKind, Store, runtime_build_for, runtime_pack_for, runtime_unavailable_for,
};
use bookx_tts::synth::Cancel;

const PLATFORMS: [(&str, &str); 5] = [
    ("linux", "x86_64"),
    ("linux", "aarch64"),
    ("windows", "x86_64"),
    ("macos", "aarch64"),
    ("macos", "x86_64"),
];

fn is_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[test]
fn every_platform_has_an_https_origin_with_a_hash_and_a_size() {
    for (os, arch) in PLATFORMS {
        let name = format!("{os}-{arch}");
        let pack = runtime_pack_for(os, arch).unwrap_or_else(|| panic!("no pack for {name}"));
        assert_eq!(pack.files.len(), 1, "{name}");
        let b = runtime_build_for(os, arch).unwrap();
        let f = &pack.files[0];
        assert_eq!(f.rel, b.lib, "{name}");
        for o in f.origins() {
            assert!(o.url.starts_with("https://"), "{name}: {}", o.url);
            assert!(o.size > 1_000_000, "{name}: {} bytes", o.size);
            let x = o
                .extract
                .as_ref()
                .unwrap_or_else(|| panic!("{name}: no extract"));
            assert!(is_sha256(&x.sha256), "{name}: {}", x.sha256);
            assert!(x.size > 5_000_000, "{name}: {}", x.size);
            match &x.kind {
                ArchiveKind::Tgz => {
                    assert!(o.url.ends_with(".tgz"), "{name}");
                    assert!(
                        is_sha256(&o.sha256),
                        "{name}: the archive needs its own hash"
                    );
                    assert!(
                        x.member_suffix.contains("libonnxruntime"),
                        "{name}: {}",
                        x.member_suffix
                    );
                }
                ArchiveKind::ZipMember { member } => {
                    assert!(member.starts_with("runtimes/"), "{name}: {member}");
                    assert!(member.ends_with(b.lib), "{name}: {member}");
                    assert!(
                        o.sha256.is_empty(),
                        "{name}: only the member's bytes are downloaded"
                    );
                }
            }
        }
        // the file that is installed is the pinned library
        assert_eq!(f.installed_sha(), b.lib_pin.0, "{name}");
        assert_eq!(f.installed_size(), b.lib_pin.1, "{name}");
    }
}

#[test]
fn the_library_names_follow_the_platform() {
    assert_eq!(
        runtime_build_for("windows", "x86_64").unwrap().lib,
        "onnxruntime.dll"
    );
    assert_eq!(
        runtime_build_for("macos", "aarch64").unwrap().lib,
        "libonnxruntime.dylib"
    );
    assert_eq!(
        runtime_build_for("macos", "x86_64").unwrap().lib,
        "libonnxruntime.dylib"
    );
    assert_eq!(
        runtime_build_for("linux", "x86_64").unwrap().lib,
        "libonnxruntime.so"
    );
    assert_eq!(
        runtime_build_for("macos", "x86_64")
            .unwrap()
            .github_member(),
        "/lib/libonnxruntime.1.23.0.dylib"
    );
    assert_eq!(
        runtime_build_for("linux", "aarch64")
            .unwrap()
            .github_member(),
        "/lib/libonnxruntime.so.1.31.1"
    );
}

#[test]
fn macos_intel_is_pinned_to_the_last_build_microsoft_published() {
    let b = runtime_build_for("macos", "x86_64").unwrap();
    assert_eq!(b.version, "1.23.0");
    assert!(b.nuget.is_none() && b.github.is_some());
    // the others are on NuGet (a signed dylib on Apple silicon, a dll on Windows)
    assert!(
        runtime_build_for("macos", "aarch64")
            .unwrap()
            .nuget
            .is_some()
    );
    assert!(
        runtime_build_for("windows", "x86_64")
            .unwrap()
            .nuget
            .is_some()
    );
}

#[test]
fn a_platform_without_a_build_says_so_instead_of_offering_a_download() {
    for (os, arch) in [
        ("windows", "aarch64"),
        ("freebsd", "x86_64"),
        ("linux", "riscv64"),
    ] {
        assert!(runtime_pack_for(os, arch).is_none(), "{os} {arch}");
        let why = runtime_unavailable_for(os, arch).unwrap();
        assert!(
            why.contains("no build") && why.contains(os) && why.contains(arch),
            "{why}"
        );
    }
    assert!(runtime_unavailable_for("windows", "x86_64").is_none());
}

#[test]
fn the_new_platforms_download_and_match_their_hashes() {
    if std::env::var("BOOKX_ORT_DOWNLOAD").is_err() || std::env::var("NET").is_ok_and(|v| v == "0")
    {
        eprintln!(
            "skipped: set BOOKX_ORT_DOWNLOAD=1 to download the runtime of every new platform"
        );
        return;
    }
    for (os, arch) in [
        ("windows", "x86_64"),
        ("macos", "aarch64"),
        ("macos", "x86_64"),
    ] {
        let dir =
            std::env::temp_dir().join(format!("bookx-ort-{os}-{arch}-{}", std::process::id()));
        let store = Store::new(&dir);
        let pack = runtime_pack_for(os, arch).unwrap();
        install_pack(
            &store,
            &pack,
            &Cancel::new(),
            0,
            pack.download_size(),
            &mut |_| {},
        )
        .unwrap_or_else(|e| panic!("{os} {arch}: {e:#}"));
        let b = runtime_build_for(os, arch).unwrap();
        let file = store.dir_of(&pack).join(b.lib);
        assert_eq!(sha256_file(&file).unwrap(), b.lib_pin.0, "{os} {arch}");
        assert_eq!(std::fs::metadata(&file).unwrap().len(), b.lib_pin.1);
        std::fs::remove_dir_all(&dir).ok();
    }
}
