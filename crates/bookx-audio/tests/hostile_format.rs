//! A file's claims about its own format (sample rate, channel count) never decide how much memory is used:
//! the decoder refuses what no real recording has, and what gets through is converted in bounded pieces
//! (security review of the Windows and macOS ports, F2).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use bookx_audio::decode::{Decoder, MAX_CHANNELS, MAX_RATE, MIN_RATE, stream_info};
use bookx_audio::resample::Converter;
use bookx_audio::testgen::wav_samples;

/// The file lives in a folder of its own (removed on drop), so tests never share a path.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp(name: &str, bytes: &[u8]) -> (Dir, PathBuf) {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "bookx-hostile-format-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(name);
    std::fs::write(&p, bytes).unwrap();
    (Dir(d), p)
}

/// A WAV whose header claims `rate` and `channels` (the data is a few real samples).
fn wav(rate: u32, channels: u16) -> Vec<u8> {
    let mut v = wav_samples(44_100, 1, &vec![0i16; 4096]);
    // block align and byte rate are what the claim says, whatever they overflow to
    v[22..24].copy_from_slice(&channels.to_le_bytes());
    v[24..28].copy_from_slice(&rate.to_le_bytes());
    v
}

#[test]
fn a_one_hertz_wav_is_refused_instead_of_played() {
    let (_d, p) = temp("one.wav", &wav(1, 1));
    assert!(Decoder::open(&p).is_err());
    assert!(stream_info(&p).is_none());
}

#[test]
fn absurd_rates_and_channel_counts_are_refused_with_an_error() {
    for (rate, ch) in [
        (10_000_000, 2),
        (u32::MAX, 2),
        (MAX_RATE + 1, 2),
        (MIN_RATE - 1, 2),
        (44_100, 0xFFFF),
        (44_100, MAX_CHANNELS as u16 + 1),
    ] {
        let (_d, p) = temp("x.wav", &wav(rate, ch));
        assert!(
            Decoder::open(&p).is_err(),
            "{rate} Hz {ch} channels was accepted"
        );
        assert!(stream_info(&p).is_none(), "{rate} Hz {ch} channels");
    }
}

#[test]
fn the_real_range_is_accepted() {
    for (rate, ch) in [
        (MIN_RATE, 1),
        (8_000, 1),
        (44_100, 2),
        (192_000, 2),
        (48_000, 6),
    ] {
        let (_d, p) = temp("ok.wav", &wav_samples(rate, ch, &vec![0i16; 4096]));
        let d = Decoder::open(&p).unwrap_or_else(|e| panic!("{rate} {ch}: {e}"));
        assert_eq!((d.rate, d.channels as u16), (rate, ch));
    }
}

#[test]
fn a_file_with_a_tiny_sample_rate_cannot_make_the_converter_allocate_gigabytes() {
    let mut c = Converter::new(1, 1, 48_000, 2);
    let mut out = Vec::new();
    c.process(&vec![0i16; 8192], &mut out);
    assert!(out.len() < 4_000_000, "{} samples", out.len());
}

#[test]
fn a_device_with_a_huge_channel_count_is_converted_in_bounded_pieces() {
    let mut c = Converter::new(44_100, 2, 48_000, u16::MAX);
    let n = c.max_input_frames();
    let mut out = Vec::new();
    c.process(&vec![5i16; n * 2], &mut out);
    assert!(out.len() < 4_000_000, "{} samples", out.len());
}
