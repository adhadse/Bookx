//! The system's own audio output, through cpal: WASAPI (Windows), CoreAudio (macOS), ALSA (Linux, with the
//! `native` feature). The default output device is used with its default configuration; `Output` converts
//! to it. Without the backend compiled in (Linux default), [`NativeOpener`] fails with a clear message.

use std::sync::Arc;

use anyhow::{Result, anyhow};

use crate::buffer::Ring;
use crate::output::{Opened, Opener};

/// Is a native backend compiled into this build?
pub const COMPILED: bool = cfg!(any(windows, target_os = "macos", feature = "native"));

/// Opens the default output device of the system.
#[derive(Default)]
pub struct NativeOpener;

#[cfg(not(any(windows, target_os = "macos", feature = "native")))]
impl Opener for NativeOpener {
    fn open(&mut self, _ring: Arc<Ring>) -> Result<Opened> {
        Err(anyhow!(
            "this build has no native audio output (build with the `native` feature, which needs the ALSA development files)"
        ))
    }
}

#[cfg(any(windows, target_os = "macos", feature = "native"))]
impl Opener for NativeOpener {
    fn open(&mut self, ring: Arc<Ring>) -> Result<Opened> {
        use std::sync::mpsc::{RecvTimeoutError, channel};
        use std::time::Duration;

        // A cpal stream is not `Send` on every platform (CoreAudio): it lives in its own thread, which
        // ends when the guard is dropped.
        let (tx, rx) = channel::<Result<(u32, u16)>>();
        let (stop_tx, stop_rx) = channel::<()>();
        let r2 = ring.clone();
        let thread = std::thread::Builder::new()
            .name("bookx-audio-device".into())
            .spawn(move || match backend::build(r2) {
                Ok((stream, rate, channels)) => {
                    let _ = tx.send(Ok((rate, channels)));
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            })?;
        let (rate, channels) = match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(r) => r?,
            Err(RecvTimeoutError::Timeout) => {
                return Err(anyhow!("the audio device did not answer within 10 seconds"));
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(anyhow!("the audio device thread ended without a result"));
            }
        };
        Ok(Opened {
            rate,
            channels,
            // WASAPI shared mode and CoreAudio default to 10 to 25 ms of device buffer; a measured number
            // would need the OS API, so this is an estimate (docs/port-audio.md)
            buffer: Duration::from_millis(40),
            _guard: Box::new(DeviceThread {
                stop: Some(stop_tx),
                thread: Some(thread),
            }),
        })
    }
}

#[cfg(any(windows, target_os = "macos", feature = "native"))]
struct DeviceThread {
    stop: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(any(windows, target_os = "macos", feature = "native"))]
impl Drop for DeviceThread {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(any(windows, target_os = "macos", feature = "native"))]
mod backend {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{FromSample, Sample, SampleFormat};

    /// The device callback: ring (f32) to the device's sample type.
    fn data_fn<T: Sample + FromSample<f32> + Send + 'static>(
        ring: Arc<Ring>,
    ) -> impl FnMut(&mut [T], &cpal::OutputCallbackInfo) + Send + 'static {
        let mut scratch: Vec<f32> = Vec::new();
        move |data: &mut [T], _| {
            if scratch.len() < data.len() {
                scratch.resize(data.len(), 0.0);
            }
            let s = &mut scratch[..data.len()];
            ring.fill(s);
            for (d, v) in data.iter_mut().zip(s.iter()) {
                *d = T::from_sample(*v);
            }
        }
    }

    pub fn build(ring: Arc<Ring>) -> Result<(cpal::Stream, u32, u16)> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or_else(|| {
            anyhow!(
                "no audio output device found: connect speakers or headphones and check the system sound settings"
            )
        })?;
        let supported = device
            .default_output_config()
            .map_err(|e| anyhow!("the audio output device has no usable format: {e}"))?;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let (rate, channels) = (config.sample_rate, config.channels);
        ring.configure(rate, channels, 0.4);
        let fail = {
            let ring = ring.clone();
            move |e: cpal::Error| ring.fail(&format!("the audio device failed: {e}"))
        };
        let stream = match format {
            SampleFormat::F32 => {
                device.build_output_stream(config, data_fn::<f32>(ring.clone()), fail, None)
            }
            SampleFormat::I16 => {
                device.build_output_stream(config, data_fn::<i16>(ring.clone()), fail, None)
            }
            SampleFormat::U16 => {
                device.build_output_stream(config, data_fn::<u16>(ring.clone()), fail, None)
            }
            SampleFormat::I32 => {
                device.build_output_stream(config, data_fn::<i32>(ring.clone()), fail, None)
            }
            other => {
                return Err(anyhow!(
                    "the audio device wants {other} samples, which Bookx cannot play"
                ));
            }
        }
        .map_err(|e| anyhow!("cannot open the audio device: {e}"))?;
        stream
            .play()
            .map_err(|e| anyhow!("cannot start the audio device: {e}"))?;
        Ok((stream, rate, channels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_backend_is_compiled_where_the_system_has_one() {
        assert_eq!(
            COMPILED,
            cfg!(any(windows, target_os = "macos", feature = "native"))
        );
    }

    #[cfg(not(any(windows, target_os = "macos", feature = "native")))]
    #[test]
    fn without_a_backend_open_says_so() {
        let e = NativeOpener
            .open(Arc::new(Ring::new(48_000, 2, 0.1)))
            .err()
            .unwrap();
        assert!(e.to_string().contains("no native audio output"), "{e}");
    }

    /// With a backend compiled in, opening either works (a machine with sound) or gives the clear
    /// "no device" error (CI runners): never a panic.
    #[cfg(any(windows, target_os = "macos", feature = "native"))]
    #[test]
    fn opening_the_default_device_works_or_fails_cleanly() {
        match NativeOpener.open(Arc::new(Ring::new(48_000, 2, 0.1))) {
            Ok(o) => {
                assert!(o.rate >= 8000 && o.channels >= 1);
            }
            Err(e) => {
                assert!(!e.to_string().is_empty());
            }
        }
    }
}
