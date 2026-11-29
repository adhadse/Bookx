//! Hostile books against the mutation layer and the whole search: nothing may panic, hang, allocate without
//! limit or write outside its temporary folder. Zip bombs and hostile names are refused by `Archive` before the
//! probe code sees them; what gets through (huge manifests, odd hrefs, broken markup) must stay bounded.

use std::io::{Cursor, Write};
use std::time::{Duration, Instant};

use bookx_core::archive::Archive;
use bookx_editing::testepub::{self, add_item, clean_epub3, to_archive, to_bytes};
use bookx_probe::cancel::Cancel;
use bookx_probe::diagnose::{Options, diagnose};
use bookx_probe::mock::MockEngine;
use bookx_probe::mutation::{find_references, list_parts, neutralise, remove};
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

fn zip_with(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (n, d) in entries {
        w.start_file(
            *n,
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .unwrap();
        w.write_all(d).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn opts(tag: &str) -> Options {
    let mut o = Options::new(
        std::env::temp_dir().join(format!("bookx-probe-evil-{}-{tag}", std::process::id())),
    );
    o.max_probes = 40;
    o.max_time = Some(Duration::from_secs(20));
    o.jobs = 2;
    o
}

#[test]
fn evil_not_a_zip_and_truncated_zip() {
    for bytes in [
        b"".to_vec(),
        b"PK\x03\x04garbage".to_vec(),
        to_bytes(&clean_epub3())[..200].to_vec(),
    ] {
        assert!(
            diagnose(
                &bytes,
                &MockEngine::new(),
                &opts("zip"),
                &Cancel::new(),
                &|_| {}
            )
            .is_err()
        );
    }
}

#[test]
fn evil_zip_bomb_is_refused() {
    // 600 MB of zeros deflates to under 1 MB; Archive refuses members above its limit
    let big = vec![0u8; 600 << 20];
    let bytes = zip_with(&[
        ("mimetype", b"application/epub+zip".to_vec()),
        ("OEBPS/x.bin", big),
    ]);
    assert!(bytes.len() < 3 << 20);
    let t = Instant::now();
    assert!(
        diagnose(
            &bytes,
            &MockEngine::new(),
            &opts("bomb"),
            &Cancel::new(),
            &|_| {}
        )
        .is_err()
    );
    assert!(t.elapsed() < Duration::from_secs(30));
}

#[test]
fn evil_path_traversal_names_never_leave_the_probe_folder() {
    let o = opts("traversal");
    let mut f = clean_epub3();
    f.push(("../../escape.txt".into(), b"BOOKX-PROBE-HANG".to_vec()));
    f.push(("/abs/escape2.txt".into(), b"x".to_vec()));
    f.push(("OEBPS/../../escape3.txt".into(), b"x".to_vec()));
    let bytes = to_bytes(&f);
    let _ = diagnose(&bytes, &MockEngine::new(), &o, &Cancel::new(), &|_| {});
    let parent = o.scratch.parent().unwrap();
    for name in ["escape.txt", "escape2.txt", "escape3.txt"] {
        assert!(!parent.join(name).exists());
        assert!(!parent.parent().unwrap().join(name).exists());
    }
}

#[test]
fn evil_huge_manifest_stays_bounded() {
    let mut f = clean_epub3();
    let mut items = String::new();
    for i in 0..20_000 {
        items.push_str(&format!(
            "<item id=\"g{i}\" href=\"missing/{i}.png\" media-type=\"image/png\"/>"
        ));
    }
    testepub::rep(
        &mut f,
        testepub::OPF,
        "</manifest>",
        &format!("{items}</manifest>"),
    );
    let a = to_archive(&f);
    let t = Instant::now();
    // the manifest items without files are not parts
    let parts = list_parts(&a).unwrap();
    assert_eq!(parts.len(), 6);
    assert!(t.elapsed() < Duration::from_secs(20));
    let _ = neutralise(&a, &["OEBPS/images/cover.png".into()]).unwrap();
}

#[test]
fn evil_many_real_parts_with_a_probe_budget() {
    let mut f = clean_epub3();
    for i in 0..400 {
        add_item(
            &mut f,
            &format!("e{i}"),
            &format!("img/e{i}.png"),
            "image/png",
            "",
            Some(&testepub::png()),
        );
    }
    testepub::set(&mut f, "OEBPS/img/e399.png", b"BOOKX-PROBE-HANG".to_vec());
    let o = opts("many");
    let t = Instant::now();
    let d = diagnose(
        &to_bytes(&f),
        &MockEngine::new(),
        &o,
        &Cancel::new(),
        &|_| {},
    )
    .unwrap();
    assert!(d.report.probes <= 40);
    assert!(t.elapsed() < Duration::from_secs(60));
    assert!(
        d.report
            .culprits
            .iter()
            .any(|c| c.part.path == "OEBPS/img/e399.png"),
        "{:?}",
        d.report
    );
}

#[test]
fn evil_hostile_references_and_markup_do_not_panic() {
    let mut f = clean_epub3();
    let nasty = [
        "<img src=\"../../../etc/passwd\"/>",
        "<img src=\"%2e%2e/%2e%2e/x.png\"/>",
        "<img src=\"data:image/png;base64,AAAA\"/>",
        "<a href=\"images/cover.png#a#b\">x</a>",
        "<img src='images/cover.png'",
        "<object data=\"images/cover.png\"><p>unclosed",
        "<link href=\"style.css\" <img src=\"images/cover.png\">",
        &"<div>".repeat(5000),
        "\u{0}\u{1}<img src=\"images/cover.png\"/>\u{ffff}",
    ];
    let body = nasty.join("\n");
    testepub::set(
        &mut f,
        "OEBPS/ch1.xhtml",
        testepub::xhtml3("<title>t</title>", &body).into_bytes(),
    );
    testepub::set(&mut f, "OEBPS/style.css", b"@import url(".to_vec());
    let a = to_archive(&f);
    let _ = find_references(&a, "OEBPS/images/cover.png");
    for p in list_parts(&a).unwrap() {
        let _ = remove(&a, std::slice::from_ref(&p.path));
        let _ = neutralise(&a, std::slice::from_ref(&p.path));
    }
    let big_css = "a{b:url(x.png)}".repeat(200_000);
    testepub::set(&mut f, "OEBPS/style.css", big_css.into_bytes());
    let a = to_archive(&f);
    let t = Instant::now();
    let _ = remove(&a, &["OEBPS/images/cover.png".into()]);
    assert!(t.elapsed() < Duration::from_secs(60), "{:?}", t.elapsed());
}

#[test]
fn evil_archive_member_names_with_odd_characters() {
    let mut f = clean_epub3();
    f.push(("OEBPS/ünï cödé/a b.png".into(), testepub::png()));
    f.push(("OEBPS/new\nline.png".into(), testepub::png()));
    let a: Archive = to_archive(&f);
    let _ = list_parts(&a).unwrap();
    let _ = diagnose(
        &to_bytes(&f),
        &MockEngine::new(),
        &opts("names"),
        &Cancel::new(),
        &|_| {},
    )
    .unwrap();
}
