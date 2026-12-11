//! `bookx-cli audio-check` on the virtual device and with no device. Own temp files, no shared state.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bookx_cli::{Env, run};

fn check(args: &[&str]) -> (i32, String) {
    let mut v = vec!["bookx-cli".to_string(), "audio-check".to_string()];
    v.extend(args.iter().map(|s| s.to_string()));
    let env = Env {
        default_library: std::env::temp_dir().join("bookx-audio-check-unused-lib"),
        stop: Arc::new(AtomicBool::new(false)),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&v, &env, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap() + &String::from_utf8(err).unwrap(),
    )
}

#[test]
fn both_paths_play_into_the_virtual_device() {
    let (code, text) = check(&["--seconds", "1"]);
    assert_eq!(code, 0, "{text}");
    assert!(
        text.contains("read aloud: 1 s of mono 24 kHz reached the device"),
        "{text}"
    );
    assert!(text.contains("audiobook: played to the end"), "{text}");
    assert!(!text.contains("FAIL"), "{text}");
}

#[test]
fn a_machine_without_an_audio_device_gets_clear_messages_not_a_crash() {
    let (code, text) = check(&["--no-device", "--seconds", "1"]);
    assert_eq!(code, 0, "{text}");
    assert!(
        text.contains("a missing device is reported cleanly"),
        "{text}"
    );
    assert!(
        text.contains("a missing device pauses with a message"),
        "{text}"
    );
}

#[test]
fn the_seconds_are_clamped() {
    let (code, text) = check(&["--seconds", "0"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("1 s of mono"), "{text}");
}
