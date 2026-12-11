//! Where the speech goes: the mono [`AudioSink`] the pipeline writes to.
//!
//! All audio output lives in `bookx-audio` (command line players, the native cpal sink, the virtual device,
//! conversion and buffering, the platform choice and the `BOOKX_TTS_*` overrides): [`default_sink`] is that
//! output under the read-aloud profile (`bookx_audio::sink::Profile::SPEECH`) behind a thin mono adapter. This
//! module keeps only the trait the engine API uses and a sink that keeps the samples for tests.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use bookx_audio::sink::Profile;

pub trait AudioSink: Send {
    /// Plays mono 16-bit samples after what was written before. May block.
    fn write(&mut self, rate: u32, samples: &[i16]) -> Result<()>;
    /// Drops what is buffered and silences the output.
    fn flush(&mut self);
    /// What the output buffers before a sample is heard.
    fn latency(&self) -> Duration {
        Duration::ZERO
    }
}

/// A sink that keeps the samples (tests).
#[derive(Clone, Default)]
pub struct MemorySink {
    pub written: Arc<Mutex<Vec<i16>>>,
    pub flushes: Arc<Mutex<usize>>,
    pub rate: Arc<Mutex<u32>>,
}

impl AudioSink for MemorySink {
    fn write(&mut self, rate: u32, samples: &[i16]) -> Result<()> {
        *self.rate.lock().unwrap() = rate;
        self.written.lock().unwrap().extend_from_slice(samples);
        Ok(())
    }

    fn flush(&mut self) {
        *self.flushes.lock().unwrap() += 1;
    }
}

/// A `bookx-audio` sink used as a mono sink: speech is one channel.
pub struct Mono(pub Box<dyn bookx_audio::sink::AudioSink>);

impl AudioSink for Mono {
    fn write(&mut self, rate: u32, samples: &[i16]) -> Result<()> {
        self.0.write(rate, 1, samples)
    }

    fn flush(&mut self) {
        self.0.flush();
    }

    fn latency(&self) -> Duration {
        self.0.latency()
    }
}

/// The sink for this process: `bookx-audio` under the read-aloud profile (`$BOOKX_TTS_SINK`,
/// `$BOOKX_TTS_PLAYER`, the platform).
pub fn default_sink() -> Box<dyn AudioSink> {
    Box::new(Mono(bookx_audio::sink::sink_for_profile(&Profile::SPEECH)))
}

/// Can something play on this machine?
pub fn available() -> bool {
    bookx_audio::sink::available(&Profile::SPEECH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_sink_keeps_what_was_written() {
        let mut m = MemorySink::default();
        m.write(24000, &[1, 2]).unwrap();
        m.flush();
        assert_eq!(*m.written.lock().unwrap(), vec![1, 2]);
        assert_eq!(*m.flushes.lock().unwrap(), 1);
        assert_eq!(*m.rate.lock().unwrap(), 24000);
    }

    #[test]
    fn the_mono_adapter_writes_one_channel_and_passes_flush_and_latency_on() {
        let inner = bookx_audio::sink::MemorySink::default();
        let (written, formats, flushes) = (
            inner.written.clone(),
            inner.formats.clone(),
            inner.flushes.clone(),
        );
        let mut m = Mono(Box::new(inner));
        m.write(22_050, &[5, 6, 7]).unwrap();
        m.flush();
        assert_eq!(*written.lock().unwrap(), vec![5, 6, 7]);
        assert_eq!(*formats.lock().unwrap(), vec![(22_050, 1)]);
        assert_eq!(*flushes.lock().unwrap(), 1);
        assert_eq!(m.latency(), Duration::ZERO);
    }

    #[test]
    fn the_default_sink_is_the_speech_profile_of_bookx_audio() {
        let _ = default_sink();
        let _ = available();
    }
}
