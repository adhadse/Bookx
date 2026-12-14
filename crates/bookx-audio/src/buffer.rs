//! The buffer between the thread that decodes or synthesises and the audio device's callback.
//!
//! The producer ([`Ring::push`]) blocks while the buffer is full, so a sink feeds the device at the
//! speed of playback like a pipe to `pacat` does; the consumer ([`Ring::fill`]) never blocks: with no
//! data it writes silence and counts an underrun. Samples are `f32`, interleaved, already in the
//! device's rate and channel count.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Result, anyhow};

struct Inner {
    buf: VecDeque<f32>,
    capacity: usize,
    rate: u32,
    channels: u16,
    /// Set when the device reported an error or went away.
    failed: Option<String>,
    /// Data was queued and has not run dry since (an empty buffer then is an underrun).
    playing: bool,
    /// Samples taken by the device since the last `clear`, to tell a stalled device from a slow one.
    consumed: u64,
}

pub struct Ring {
    inner: Mutex<Inner>,
    space: Condvar,
    volume: AtomicU32,
    underruns: AtomicU64,
    /// Frames the device has taken since the ring was made (progress for tests and diagnostics).
    frames_played: AtomicU64,
}

/// Most samples the ring ever holds (64 MiB of `f32`), whatever format a device reports: a device is trusted
/// less than it looks (virtual devices, drivers), and 192 kHz x 8 channels x 0.4 s is 0.6 million.
pub const MAX_CAPACITY: usize = 1 << 24;

/// How long the producer waits for the device to take any data before it calls the device dead.
pub const STALL: Duration = Duration::from_secs(5);

impl Ring {
    /// A ring for a device of `rate` Hz and `channels`, holding `seconds` of audio.
    pub fn new(rate: u32, channels: u16, seconds: f64) -> Ring {
        let r = Ring {
            inner: Mutex::new(Inner {
                buf: VecDeque::new(),
                capacity: 0,
                rate: 0,
                channels: 0,
                failed: None,
                playing: false,
                consumed: 0,
            }),
            space: Condvar::new(),
            volume: AtomicU32::new(1.0f32.to_bits()),
            underruns: AtomicU64::new(0),
            frames_played: AtomicU64::new(0),
        };
        r.configure(rate, channels, seconds);
        r
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sets the device format once it is known and sizes the buffer (`seconds` of audio).
    pub fn configure(&self, rate: u32, channels: u16, seconds: f64) {
        let mut g = self.lock();
        g.rate = rate.max(1);
        g.channels = channels.max(1);
        g.capacity = ((g.rate as f64 * g.channels as f64 * seconds) as usize)
            .max(g.channels as usize)
            .min(MAX_CAPACITY);
    }

    pub fn rate(&self) -> u32 {
        self.lock().rate
    }

    pub fn channels(&self) -> u16 {
        self.lock().channels
    }

    /// Queues `samples`, waiting while the buffer is full. Fails when the device reported an error or
    /// took nothing for `stall`.
    pub fn push(&self, samples: &[f32], stall: Duration) -> Result<()> {
        let mut rest = samples;
        let mut g = self.lock();
        while !rest.is_empty() {
            if let Some(e) = &g.failed {
                return Err(anyhow!("{e}"));
            }
            let free = g.capacity.saturating_sub(g.buf.len());
            if free == 0 {
                let seen = g.consumed;
                let (ng, timeout) = self
                    .space
                    .wait_timeout(g, stall)
                    .unwrap_or_else(|e| e.into_inner());
                g = ng;
                if timeout.timed_out() && g.consumed == seen && g.buf.len() >= g.capacity {
                    return Err(anyhow!("the audio device stopped taking data"));
                }
                continue;
            }
            let n = free.min(rest.len());
            g.buf.extend(&rest[..n]);
            g.playing = true;
            rest = &rest[n..];
        }
        Ok(())
    }

    /// Fills the device's buffer: what is queued (times the volume), then silence. Never blocks for
    /// the producer: if the lock is busy the callback plays silence this time.
    /// Returns how many samples were real audio.
    pub fn fill(&self, out: &mut [f32]) -> usize {
        let Ok(mut g) = self.inner.try_lock() else {
            out.fill(0.0);
            return 0;
        };
        let vol = f32::from_bits(self.volume.load(Ordering::Relaxed));
        let n = g.buf.len().min(out.len());
        for (o, s) in out.iter_mut().zip(g.buf.drain(..n)) {
            *o = (s * vol).clamp(-1.0, 1.0);
        }
        out[n..].fill(0.0);
        if n < out.len() && g.playing {
            // the producer did not keep up: this is audible as a gap
            g.playing = false;
            self.underruns.fetch_add(1, Ordering::Relaxed);
        }
        g.consumed += n as u64;
        let ch = g.channels as u64;
        drop(g);
        self.frames_played
            .fetch_add(n as u64 / ch.max(1), Ordering::Relaxed);
        if n > 0 {
            self.space.notify_all();
        }
        n
    }

    /// Drops everything queued (a pause, a seek, a stop).
    pub fn clear(&self) {
        let mut g = self.lock();
        g.buf.clear();
        g.playing = false;
        self.space.notify_all();
    }

    /// Frames waiting to be played.
    pub fn buffered_frames(&self) -> usize {
        let g = self.lock();
        g.buf.len() / g.channels as usize
    }

    /// Seconds of audio waiting to be played.
    pub fn buffered(&self) -> Duration {
        let g = self.lock();
        let frames = g.buf.len() / g.channels as usize;
        Duration::from_secs_f64(frames as f64 / g.rate as f64)
    }

    /// Marks the device as failed: every later `push` returns this error.
    pub fn fail(&self, message: &str) {
        self.lock().failed = Some(message.to_string());
        self.space.notify_all();
    }

    pub fn failure(&self) -> Option<String> {
        self.lock().failed.clone()
    }

    /// Forgets a failure (a new device was opened).
    pub fn reset_failure(&self) {
        self.lock().failed = None;
    }

    pub fn set_volume(&self, volume: f32) {
        let v = if volume.is_finite() {
            volume.clamp(0.0, 2.0)
        } else {
            1.0
        };
        self.volume.store(v.to_bits(), Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    pub fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }

    pub fn frames_played(&self) -> u64 {
        self.frames_played.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_ring_never_grows_past_its_cap_whatever_the_device_reports() {
        let r = Ring::new(u32::MAX, u16::MAX, 10.0);
        assert_eq!(r.lock().capacity, MAX_CAPACITY);
        let r = Ring::new(48_000, 2, 0.4);
        assert_eq!(r.lock().capacity, 38_400);
    }

    use super::*;
    use std::sync::Arc;

    #[test]
    fn what_is_pushed_comes_out_in_order_then_silence() {
        let r = Ring::new(1000, 1, 1.0);
        r.push(&[0.1, 0.2, 0.3], STALL).unwrap();
        let mut out = [9.0; 5];
        assert_eq!(r.fill(&mut out), 3);
        assert_eq!(out, [0.1, 0.2, 0.3, 0.0, 0.0]);
        assert_eq!(r.frames_played(), 3);
    }

    #[test]
    fn running_dry_counts_one_underrun_per_gap() {
        let r = Ring::new(1000, 1, 1.0);
        let mut out = [0.0; 4];
        r.fill(&mut out);
        assert_eq!(
            r.underruns(),
            0,
            "silence before anything was queued is not a gap"
        );
        r.push(&[0.5; 2], STALL).unwrap();
        r.fill(&mut out);
        r.fill(&mut out);
        assert_eq!(r.underruns(), 1, "one gap, however long");
        r.push(&[0.5; 2], STALL).unwrap();
        r.fill(&mut out);
        assert_eq!(r.underruns(), 2);
    }

    #[test]
    fn clear_drops_the_queue_without_an_underrun() {
        let r = Ring::new(1000, 2, 1.0);
        r.push(&[0.5; 100], STALL).unwrap();
        assert_eq!(r.buffered_frames(), 50);
        r.clear();
        assert_eq!(r.buffered_frames(), 0);
        let mut out = [1.0; 4];
        r.fill(&mut out);
        assert_eq!(out, [0.0; 4]);
        assert_eq!(r.underruns(), 0);
    }

    #[test]
    fn volume_scales_and_is_clamped() {
        let r = Ring::new(1000, 1, 1.0);
        r.set_volume(0.5);
        r.push(&[0.8, -0.8], STALL).unwrap();
        let mut out = [0.0; 2];
        r.fill(&mut out);
        assert_eq!(out, [0.4, -0.4]);
        r.set_volume(2.0);
        r.push(&[0.8], STALL).unwrap();
        let mut one = [0.0; 1];
        r.fill(&mut one);
        assert_eq!(one, [1.0], "the sum never leaves the range");
        r.set_volume(f32::NAN);
        assert_eq!(r.volume(), 1.0);
        r.set_volume(-3.0);
        assert_eq!(r.volume(), 0.0);
    }

    #[test]
    fn a_full_buffer_blocks_the_producer_until_the_device_takes_data() {
        let r = Arc::new(Ring::new(100, 1, 0.5)); // 50 samples
        r.push(&[0.1; 50], STALL).unwrap();
        let r2 = r.clone();
        let t = std::thread::spawn(move || r2.push(&[0.2; 20], STALL));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!t.is_finished(), "the producer waits");
        let mut out = [0.0; 30];
        r.fill(&mut out);
        t.join().unwrap().unwrap();
        assert_eq!(r.buffered_frames(), 40);
    }

    #[test]
    fn a_device_that_takes_nothing_is_an_error_not_a_hang() {
        let r = Ring::new(100, 1, 0.1); // 10 samples
        r.push(&[0.1; 10], Duration::from_millis(30)).unwrap();
        let e = r.push(&[0.1; 5], Duration::from_millis(30)).unwrap_err();
        assert!(e.to_string().contains("stopped taking data"), "{e}");
    }

    #[test]
    fn a_failed_device_fails_the_producer_at_once() {
        let r = Arc::new(Ring::new(100, 1, 0.1));
        r.push(&[0.1; 10], STALL).unwrap();
        let r2 = r.clone();
        let t = std::thread::spawn(move || r2.push(&[0.2; 5], STALL));
        std::thread::sleep(Duration::from_millis(30));
        r.fail("device unplugged");
        let e = t.join().unwrap().unwrap_err();
        assert!(e.to_string().contains("unplugged"), "{e}");
        assert_eq!(r.failure().as_deref(), Some("device unplugged"));
        r.reset_failure();
        assert!(r.failure().is_none());
    }

    #[test]
    fn buffered_time_follows_the_format() {
        let r = Ring::new(48_000, 2, 1.0);
        r.push(&vec![0.0; 48_000], STALL).unwrap(); // 24000 frames
        assert_eq!(r.buffered(), Duration::from_millis(500));
    }
}
