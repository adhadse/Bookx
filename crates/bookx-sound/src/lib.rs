#![forbid(unsafe_code)]
//! Native audio output for read aloud and audiobooks, GTK-free.
//!
//! [`Output`] takes interleaved 16-bit samples of any rate and channel count, converts them to what the
//! device wants ([`convert`]), and hands them to the device's callback through a bounded buffer
//! ([`ring`]): a write blocks while the buffer is full (so the caller is paced at the speed of playback),
//! the device never blocks (silence on underrun), `flush` empties the buffer at once.
//!
//! The device is behind the [`Opener`] trait:
//!
//! * [`native`] (cpal: WASAPI on Windows, CoreAudio on macOS, ALSA with the `native` feature on Linux),
//! * [`VirtualOpener`]: a thread that drains the buffer in real time (or faster) and plays nothing, for
//!   tests and for machines without sound (`bookx-cli audio-check`),
//! * [`NoDevice`]: always the error a machine without an output device gives.
//!
//! The two sink traits of `bookx-tts` and `bookx-audio` are implemented over [`Output`] in those crates.
//! See docs/port-audio.md.

pub mod convert;
pub mod native;
pub mod output;
pub mod ring;

pub use output::{Opened, Opener, Output};
pub use ring::Ring;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Result, anyhow};

/// An opener that fails the way a machine with no sound device does.
pub struct NoDevice;

impl Opener for NoDevice {
    fn open(&mut self, _ring: Arc<Ring>) -> Result<Opened> {
        Err(anyhow!(
            "no audio output device found: connect speakers or headphones and check the system sound settings"
        ))
    }
}

/// What a [`VirtualOpener`] device did.
#[derive(Clone, Default)]
pub struct VirtualStats {
    /// Frames taken from the buffer.
    pub frames: Arc<AtomicU64>,
}

/// A device of `rate` Hz and `channels` that consumes audio in a thread and plays nothing. `speedup`
/// times real time (`0` = as fast as the buffer fills).
pub struct VirtualOpener {
    pub rate: u32,
    pub channels: u16,
    pub speedup: f64,
    pub stats: VirtualStats,
}

impl VirtualOpener {
    pub fn new(rate: u32, channels: u16, speedup: f64) -> VirtualOpener {
        VirtualOpener {
            rate,
            channels,
            speedup,
            stats: VirtualStats::default(),
        }
    }
}

/// `virtual`, `virtual:20` (twenty times real time) or `virtual:0` (instant): a [`VirtualOpener`] for a 48 kHz
/// stereo device, so the conversion path runs. `None` if `spec` is something else.
pub fn virtual_from_spec(spec: &str) -> Option<VirtualOpener> {
    let speedup = match spec.trim() {
        "virtual" => 1.0,
        s => s.strip_prefix("virtual:")?.trim().parse::<f64>().ok()?,
    };
    if !speedup.is_finite() || speedup < 0.0 {
        return None;
    }
    Some(VirtualOpener::new(48_000, 2, speedup))
}

struct Stop {
    flag: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Stop {
    fn drop(&mut self) {
        self.flag.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Opener for VirtualOpener {
    fn open(&mut self, ring: Arc<Ring>) -> Result<Opened> {
        let tick = Duration::from_millis(10);
        let (rate, channels) = (self.rate, self.channels);
        ring.configure(rate, channels, 0.4);
        let flag = Arc::new(AtomicBool::new(false));
        let (f2, frames, speedup) = (flag.clone(), self.stats.frames.clone(), self.speedup);
        let per_tick =
            (rate as f64 * tick.as_secs_f64() * if speedup > 0.0 { speedup } else { 1.0 }) as usize
                * channels as usize;
        let thread = std::thread::Builder::new()
            .name("bookx-virtual-audio".into())
            .spawn(move || {
                let mut buf = vec![0.0f32; per_tick.max(channels as usize)];
                while !f2.load(Ordering::SeqCst) {
                    let n = ring.fill(&mut buf);
                    frames.fetch_add(n as u64 / channels.max(1) as u64, Ordering::SeqCst);
                    if speedup > 0.0 || n == 0 {
                        std::thread::sleep(tick);
                    }
                }
            })?;
        Ok(Opened {
            rate,
            channels,
            buffer: tick,
            _guard: Box::new(Stop {
                flag,
                thread: Some(thread),
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_device_is_a_clear_error() {
        let e = NoDevice
            .open(Arc::new(Ring::new(48_000, 2, 0.1)))
            .err()
            .unwrap();
        assert!(e.to_string().contains("no audio output device"), "{e}");
    }

    #[test]
    fn virtual_specs_parse() {
        assert_eq!(virtual_from_spec("virtual").unwrap().speedup, 1.0);
        assert_eq!(virtual_from_spec("virtual:20").unwrap().speedup, 20.0);
        assert_eq!(virtual_from_spec("virtual:0").unwrap().speedup, 0.0);
        assert!(virtual_from_spec("virtual:x").is_none());
        assert!(virtual_from_spec("virtual:-1").is_none());
        assert!(virtual_from_spec("virtual:inf").is_none());
        assert!(virtual_from_spec("native").is_none());
    }

    #[test]
    fn the_virtual_device_drains_the_buffer_and_counts_frames() {
        let dev = VirtualOpener::new(8000, 1, 0.0);
        let frames = dev.stats.frames.clone();
        let mut o = Output::new(Box::new(dev));
        // 1 s of audio written; the device takes it as fast as it is queued
        o.write(8000, 1, &vec![1000; 8000]).unwrap();
        for _ in 0..200 {
            if o.ring().buffered_frames() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(o.ring().buffered_frames(), 0);
        drop(o);
        let got = frames.load(Ordering::SeqCst);
        assert!(got.abs_diff(8000) <= 2, "{got}");
    }
}
