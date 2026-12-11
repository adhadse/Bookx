//! Performance budgets (release builds; debug gets 30x room, `BOOKX_PERF_SCALE` scales them).

use std::time::{Duration, Instant};

use bookx_sound::convert::Converter;

fn budget(release_secs: f64) -> Duration {
    let scale: f64 = std::env::var("BOOKX_PERF_SCALE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1.0);
    let debug = if cfg!(debug_assertions) { 30.0 } else { 1.0 };
    Duration::from_secs_f64(release_secs * scale * debug)
}

#[test]
fn resampling_an_hour_of_stereo_runs_far_faster_than_real_time() {
    // one hour of 44.1 kHz stereo to a 48 kHz stereo device, written in 4096-frame pieces like a decoder does
    let src: Vec<i16> = (0..4096 * 2)
        .map(|i| ((i / 2) as f32 * 0.05).sin().mul_add(9000.0, 0.0) as i16)
        .collect();
    let pieces = 44_100 * 3600 / 4096;
    let mut c = Converter::new(44_100, 2, 48_000, 2);
    let mut out = Vec::new();
    let t = Instant::now();
    let mut total = 0usize;
    for _ in 0..pieces {
        out.clear();
        c.process(&src, &mut out);
        total += out.len();
    }
    let took = t.elapsed();
    assert!(total > 48_000 * 2 * 3590, "{total}");
    // an hour of audio in under 4 s of CPU (a real device needs it 3600 times slower)
    assert!(took < budget(4.0), "an hour of audio took {took:?}");
}

#[test]
fn mono_speech_to_a_stereo_device_is_cheap() {
    let src = vec![1000i16; 24_000 * 600]; // ten minutes of 24 kHz speech
    let mut c = Converter::new(24_000, 1, 48_000, 2);
    let mut out = Vec::new();
    let t = Instant::now();
    c.process(&src, &mut out);
    let took = t.elapsed();
    assert!(out.len() > 48_000 * 2 * 599);
    assert!(took < budget(1.0), "ten minutes of speech took {took:?}");
}
