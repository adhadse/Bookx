//! [`Output`]: the sink-facing half. Opens the device on the first write, converts, queues.

use std::any::Any;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};

use crate::buffer::{Ring, STALL};
use crate::resample::Converter;

/// An open device. Dropping it stops the stream.
pub struct Opened {
    pub rate: u32,
    pub channels: u16,
    /// What the device itself buffers after the ring (an estimate).
    pub buffer: Duration,
    pub _guard: Box<dyn Any + Send>,
}

/// Opens an output device whose callback calls `ring.fill`.
pub trait Opener: Send {
    /// Opens the device and calls `ring.configure` with the device's format. Must not block for long.
    fn open(&mut self, ring: Arc<Ring>) -> Result<Opened>;
}

/// Seconds of audio the ring holds: enough to ride out a busy decoder, short enough that a pause is quick.
const RING_SECONDS: f64 = 0.4;
/// Source frames converted per push, so a long write does not hold one big temporary.
const CHUNK_FRAMES: usize = 8192;

pub struct Output {
    opener: Box<dyn Opener>,
    ring: Arc<Ring>,
    device: Option<Opened>,
    conv: Option<Converter>,
    stall: Duration,
    scratch: Vec<f32>,
}

impl Output {
    pub fn new(opener: Box<dyn Opener>) -> Output {
        Output {
            opener,
            ring: Arc::new(Ring::new(48_000, 2, RING_SECONDS)),
            device: None,
            conv: None,
            stall: STALL,
            scratch: Vec::new(),
        }
    }

    /// How long a write waits for a device that takes nothing before it reports an error.
    pub fn with_stall(mut self, stall: Duration) -> Output {
        self.stall = stall;
        self
    }

    pub fn ring(&self) -> &Arc<Ring> {
        &self.ring
    }

    pub fn set_volume(&self, volume: f32) {
        self.ring.set_volume(volume);
    }

    fn ensure_open(&mut self) -> Result<()> {
        if self.device.is_some() && self.ring.failure().is_none() {
            return Ok(());
        }
        // a device that failed (unplugged) is closed and a new one is tried
        self.device = None;
        self.ring.reset_failure();
        self.ring.clear();
        self.conv = None;
        let opened = self
            .opener
            .open(self.ring.clone())
            .context("opening the audio output")?;
        self.ring
            .configure(opened.rate, opened.channels, RING_SECONDS);
        self.device = Some(opened);
        Ok(())
    }

    /// Plays interleaved 16-bit samples after what was written before. Blocks while the buffer is full.
    pub fn write(&mut self, rate: u32, channels: u8, samples: &[i16]) -> Result<()> {
        self.ensure_open()?;
        let (dr, dc) = {
            let d = self.device.as_ref().expect("open");
            (d.rate, d.channels)
        };
        if !self
            .conv
            .as_ref()
            .is_some_and(|c| c.matches(rate, channels))
        {
            self.conv = Some(Converter::new(rate, channels, dr, dc));
        }
        let frames = CHUNK_FRAMES.min(self.conv.as_ref().expect("converter").max_input_frames());
        let per_chunk = frames * channels.max(1) as usize;
        for chunk in samples.chunks(per_chunk) {
            self.scratch.clear();
            let conv = self.conv.as_mut().expect("converter");
            conv.process(chunk, &mut self.scratch);
            self.ring.push(&self.scratch, self.stall)?;
        }
        Ok(())
    }

    /// Drops what is buffered: silence right away.
    pub fn flush(&mut self) {
        self.ring.clear();
        if let Some(c) = &mut self.conv {
            c.reset();
        }
    }

    /// What is between a written sample and the speaker: the ring plus the device's own buffer.
    pub fn latency(&self) -> Duration {
        match &self.device {
            Some(d) => self.ring.buffered() + d.buffer,
            None => Duration::ZERO,
        }
    }

    /// The device format once open.
    pub fn device_format(&self) -> Option<(u32, u16)> {
        self.device.as_ref().map(|d| (d.rate, d.channels))
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.ring.clear();
        self.device = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A device the test drives by hand: `fill` is called by the test, like the audio callback would.
    struct Manual {
        rate: u32,
        channels: u16,
        opens: Arc<Mutex<usize>>,
        ring: Arc<Mutex<Option<Arc<Ring>>>>,
    }

    impl Opener for Manual {
        fn open(&mut self, ring: Arc<Ring>) -> Result<Opened> {
            *self.opens.lock().unwrap() += 1;
            ring.configure(self.rate, self.channels, RING_SECONDS);
            *self.ring.lock().unwrap() = Some(ring);
            Ok(Opened {
                rate: self.rate,
                channels: self.channels,
                buffer: Duration::from_millis(20),
                _guard: Box::new(()),
            })
        }
    }

    type Handles = (Output, Arc<Mutex<usize>>, Arc<Mutex<Option<Arc<Ring>>>>);

    fn manual(rate: u32, channels: u16) -> Handles {
        let opens = Arc::new(Mutex::new(0));
        let ring = Arc::new(Mutex::new(None));
        let o = Output::new(Box::new(Manual {
            rate,
            channels,
            opens: opens.clone(),
            ring: ring.clone(),
        }));
        (o, opens, ring)
    }

    #[test]
    fn the_device_opens_on_the_first_write_not_at_construction() {
        let (mut o, opens, _) = manual(48_000, 2);
        assert_eq!(*opens.lock().unwrap(), 0);
        assert!(o.device_format().is_none());
        assert_eq!(o.latency(), Duration::ZERO);
        o.write(48_000, 2, &[0; 100]).unwrap();
        o.write(48_000, 2, &[0; 100]).unwrap();
        assert_eq!(*opens.lock().unwrap(), 1);
        assert_eq!(o.device_format(), Some((48_000, 2)));
    }

    #[test]
    fn mono_24k_speech_reaches_a_48k_stereo_device_converted() {
        let (mut o, _, ring) = manual(48_000, 2);
        o.write(24_000, 1, &vec![16384; 2400]).unwrap(); // 100 ms
        let ring = ring.lock().unwrap().clone().unwrap();
        let frames = ring.buffered_frames();
        assert!((frames as i64 - 4800).abs() <= 2, "{frames}");
        let mut out = vec![0.0; 9600];
        assert_eq!(ring.fill(&mut out), 9600);
        assert!(out.iter().all(|&s| (s - 0.5).abs() < 1e-6));
    }

    #[test]
    fn latency_is_the_ring_plus_the_device_buffer() {
        let (mut o, _, _) = manual(48_000, 1);
        o.write(48_000, 1, &vec![0; 4800]).unwrap(); // 100 ms
        let l = o.latency();
        assert!(
            l >= Duration::from_millis(119) && l <= Duration::from_millis(121),
            "{l:?}"
        );
    }

    #[test]
    fn flush_empties_the_buffer_and_the_next_write_starts_clean() {
        let (mut o, opens, ring) = manual(10_000, 1);
        o.write(5_000, 1, &vec![20_000; 1000]).unwrap();
        let ring = ring.lock().unwrap().clone().unwrap();
        assert!(ring.buffered_frames() > 0);
        o.flush();
        assert_eq!(ring.buffered_frames(), 0, "a seek silences at once");
        o.write(5_000, 1, &[0; 10]).unwrap();
        let mut out = vec![1.0; 10];
        ring.fill(&mut out);
        assert!(
            out.iter().all(|&s| s.abs() < 1e-6),
            "no sample of before the flush: {out:?}"
        );
        assert_eq!(*opens.lock().unwrap(), 1, "the device stays open");
    }

    #[test]
    fn a_format_change_midway_is_converted_not_rejected() {
        let (mut o, _, ring) = manual(48_000, 2);
        o.write(24_000, 1, &[100; 240]).unwrap();
        o.write(44_100, 2, &[100; 882]).unwrap();
        let ring = ring.lock().unwrap().clone().unwrap();
        assert!(ring.buffered_frames() > 480);
    }

    #[test]
    fn a_slow_consumer_paces_the_writer() {
        let (o, _, ring) = manual(1_000, 1);
        let mut o = o.with_stall(Duration::from_secs(5));
        o.write(1_000, 1, &[1; 10]).unwrap();
        let ring = ring.lock().unwrap().clone().unwrap();
        // ring holds 0.4 s = 400 samples; writing 1000 blocks until the "device" drains
        let r2 = ring.clone();
        let drain = std::thread::spawn(move || {
            let mut got = 0;
            let mut buf = [0.0; 50];
            while got < 1010 {
                got += r2.fill(&mut buf);
                std::thread::sleep(Duration::from_millis(5));
            }
            got
        });
        o.write(1_000, 1, &vec![1; 1000]).unwrap();
        assert_eq!(drain.join().unwrap(), 1010);
    }

    #[test]
    fn a_device_that_stops_is_an_error_then_reopens() {
        let (o, opens, ring) = manual(1_000, 1);
        let mut o = o.with_stall(Duration::from_millis(40));
        o.write(1_000, 1, &[1; 10]).unwrap();
        // nobody drains: 400 samples fit, the rest cannot be written
        let e = o.write(1_000, 1, &vec![1; 2_000]).unwrap_err();
        assert!(e.to_string().contains("stopped taking data"), "{e:#}");
        // the device reports it is gone: the next write opens a new one
        ring.lock().unwrap().clone().unwrap().fail("unplugged");
        o.write(1_000, 1, &[1; 10]).unwrap();
        assert_eq!(*opens.lock().unwrap(), 2);
    }

    #[test]
    fn no_device_is_an_error_from_write_with_context() {
        let mut o = Output::new(Box::new(crate::device::NoDevice));
        let e = o.write(24_000, 1, &[0; 10]).unwrap_err();
        let text = format!("{e:#}");
        assert!(text.contains("opening the audio output"), "{text}");
        assert!(text.contains("no audio output device"), "{text}");
        o.flush();
        assert_eq!(o.latency(), Duration::ZERO);
    }

    #[test]
    fn volume_reaches_the_device() {
        let (mut o, _, ring) = manual(1_000, 1);
        o.set_volume(0.5);
        o.write(1_000, 1, &[16384; 4]).unwrap();
        let ring = ring.lock().unwrap().clone().unwrap();
        let mut out = [0.0; 4];
        ring.fill(&mut out);
        assert_eq!(out, [0.25; 4]);
    }

    #[test]
    fn an_underrun_is_counted_when_the_writer_is_slow() {
        let (mut o, _, ring) = manual(1_000, 1);
        o.write(1_000, 1, &[1; 10]).unwrap();
        let ring = ring.lock().unwrap().clone().unwrap();
        let mut out = [0.0; 100];
        ring.fill(&mut out);
        assert_eq!(ring.underruns(), 1);
    }
}
