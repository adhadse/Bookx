//! Source-level rules of the Audiobookshelf-compatible module (see docs/security.md): it never starts a
//! process, never deletes or writes a file of the library, and never takes a path from a request.

use std::path::PathBuf;

fn sources() -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/abs");
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.ends_with(".rs") {
            let text = std::fs::read_to_string(e.path()).unwrap();
            // the unit tests inside a file may use the file system
            let code = text.split("#[cfg(test)]").next().unwrap_or("").to_string();
            out.push((name, code));
        }
    }
    assert!(out.len() >= 8, "found {} files", out.len());
    out
}

#[test]
fn the_module_starts_no_process() {
    for (name, code) in sources() {
        for bad in ["Command", "std::process", "spawn(", "libc::", "unsafe "] {
            assert!(!code.contains(bad), "{name} contains `{bad}`");
        }
    }
}

#[test]
fn the_module_never_deletes_or_writes_library_files() {
    for (name, code) in sources() {
        for bad in [
            "remove_file",
            "remove_dir",
            "fs::write",
            "File::create",
            "fs::rename",
            "fs::copy",
            "remove_book(",
            "set_permissions",
        ] {
            let allowed = name == "ids.rs" && bad == "fs::write";
            assert!(allowed || !code.contains(bad), "{name} contains `{bad}`");
        }
        // only the secret of the ids is written, and only by ids.rs
        if name != "ids.rs" {
            assert!(
                !code.contains("OpenOptions"),
                "{name} opens files for writing"
            );
        }
    }
}

#[test]
fn files_are_only_opened_through_the_contained_open() {
    for (name, code) in sources() {
        assert!(!code.contains("File::open"), "{name}");
        assert!(!code.contains("fs::read("), "{name}");
        // only the id secret is read from a file, by ids.rs
        assert!(
            name == "ids.rs" || !code.contains("read_to_string"),
            "{name}"
        );
    }
    let play =
        std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/abs/play.rs"))
            .unwrap();
    let flat: String = play.split_whitespace().collect();
    assert!(flat.contains("open_contained(root,&track.rel_path)"));
    // both the single file and the archive open tracks through the one checked helper
    assert!(flat.matches("open_track(&it.root,track)").count() >= 2);
}
