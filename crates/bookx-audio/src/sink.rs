//! Everything that plays audio: the [`AudioSink`] trait and its implementations, and the choice between them.
//!
//! * [`CommandSink`]: pipes raw 16-bit samples into `pacat` / `pw-cat` / `aplay` (or a user's own player).
//!   No native library, a Flatpak needs only the PulseAudio socket. The default on Linux.
//! * [`NativeSink`]: the system's audio API through cpal ([`crate::native`]): WASAPI on Windows, CoreAudio on
//!   macOS (and ALSA on Linux with the `native` feature). The default on Windows and macOS.
//! * [`NullSink`] / the virtual device ([`crate::device`]): play nothing, for tests and machines without sound.
//! * [`MemorySink`]: keeps the samples (tests).
//!
//! [`choose_kind`] is the one place that decides, from a [`Profile`] (audiobooks or read aloud: they differ in
//! their environment variables, the stream name and the latency they report) and the platform. Read aloud
//! (`bookx-tts`) uses the speech profile through a mono adapter. See docs/port-audio.md.

use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};

/// What differs between the two users of the output: the audiobook player and read aloud.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Profile {
    /// Environment variable with the user's own player command (an absolute program path and arguments).
    pub player_env: &'static str,
    /// Environment variable that picks the sink (`command`, `native`, `virtual[:N]`, `null[:N]`).
    pub sink_env: &'static str,
    /// Name of the stream in the sound server's mixer.
    pub stream_name: &'static str,
    /// A latency to report for a built-in player instead of computing it from the pipe size.
    pub fixed_latency: Option<Duration>,
    pub no_player: &'static str,
    pub player_stopped: &'static str,
}

impl Profile {
    pub const AUDIOBOOK: Profile = Profile {
        player_env: "BOOKX_AUDIO_PLAYER",
        sink_env: "BOOKX_AUDIO_SINK",
        stream_name: "Audiobook",
        fixed_latency: None,
        no_player: "no sound player found (pacat, pw-cat or aplay)",
        player_stopped: "the sound player stopped",
    };
    pub const SPEECH: Profile = Profile {
        player_env: "BOOKX_TTS_PLAYER",
        sink_env: "BOOKX_TTS_SINK",
        stream_name: "Read aloud",
        fixed_latency: Some(Duration::from_millis(120)),
        no_player: "no audio player found: install PulseAudio or PipeWire (pacat, pw-cat) or alsa-utils (aplay)",
        player_stopped: "the audio player stopped",
    };
}

pub trait AudioSink: Send {
    /// Plays interleaved 16-bit samples after what was written before. May block.
    fn write(&mut self, rate: u32, channels: u8, samples: &[i16]) -> Result<()>;
    /// Drops what is buffered and silences the output.
    fn flush(&mut self);
    /// What the output buffers before a sample is heard.
    fn latency(&self) -> Duration {
        Duration::ZERO
    }
}

/// Keeps the samples (tests). `delay` makes every write take that long, so a test can act while
/// "playing".
#[derive(Clone, Default)]
pub struct MemorySink {
    pub written: Arc<Mutex<Vec<i16>>>,
    pub formats: Arc<Mutex<Vec<(u32, u8)>>>,
    pub flushes: Arc<Mutex<usize>>,
    pub delay: Duration,
}

impl MemorySink {
    pub fn with_delay(delay: Duration) -> MemorySink {
        MemorySink {
            delay,
            ..Default::default()
        }
    }
}

impl AudioSink for MemorySink {
    fn write(&mut self, rate: u32, channels: u8, samples: &[i16]) -> Result<()> {
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
        let mut f = self.formats.lock().unwrap();
        if f.last() != Some(&(rate, channels)) {
            f.push((rate, channels));
        }
        self.written.lock().unwrap().extend_from_slice(samples);
        Ok(())
    }

    fn flush(&mut self) {
        *self.flushes.lock().unwrap() += 1;
    }
}

/// A sink that plays nothing but takes the time the audio would take, `speedup` times faster
/// (`0` = no waiting at all). For the UI scenarios and machines without a sound server.
pub struct NullSink {
    pub speedup: f64,
}

impl AudioSink for NullSink {
    fn write(&mut self, rate: u32, channels: u8, samples: &[i16]) -> Result<()> {
        if self.speedup > 0.0 {
            let secs = samples.len() as f64 / (rate.max(1) as f64 * channels.max(1) as f64);
            std::thread::sleep(Duration::from_secs_f64(secs / self.speedup));
        }
        Ok(())
    }

    fn flush(&mut self) {}
}

fn in_path(program: &str) -> bool {
    crate::command::system_program(program).is_some()
}

/// `(program, args)` of the command line players to try for this format, in order.
pub fn player_candidates(rate: u32, channels: u8) -> Vec<(String, Vec<String>)> {
    player_candidates_for(&Profile::AUDIOBOOK, rate, channels)
}

/// [`player_candidates`] for a profile (its stream name).
pub fn player_candidates_for(
    profile: &Profile,
    rate: u32,
    channels: u8,
) -> Vec<(String, Vec<String>)> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let mut pacat = s(&[
        "--playback",
        "--raw",
        "--format=s16le",
        "--latency-msec=100",
        "--client-name=Bookx",
    ]);
    pacat.push(format!("--stream-name={}", profile.stream_name));
    pacat.push(format!("--channels={channels}"));
    pacat.push(format!("--rate={rate}"));
    let mut pw = s(&["--playback", "--raw", "--format", "s16"]);
    pw.extend([
        "--channels".into(),
        channels.to_string(),
        "--rate".into(),
        rate.to_string(),
        "-".into(),
    ]);
    let mut aplay = s(&["-q", "-t", "raw", "-f", "S16_LE"]);
    aplay.extend([
        "-c".into(),
        channels.to_string(),
        "-r".into(),
        rate.to_string(),
        "-".into(),
    ]);
    vec![
        ("pacat".into(), pacat),
        ("pw-cat".into(), pw),
        ("aplay".into(), aplay),
    ]
}

/// Pipes samples into a command line player.
pub struct CommandSink {
    format: (u32, u8),
    child: Option<Child>,
    custom: Option<String>,
    profile: Profile,
}

impl Default for CommandSink {
    fn default() -> Self {
        CommandSink::new()
    }
}

impl CommandSink {
    pub fn new() -> CommandSink {
        CommandSink::for_profile(Profile::AUDIOBOOK)
    }

    pub fn for_profile(profile: Profile) -> CommandSink {
        CommandSink {
            format: (0, 0),
            child: None,
            custom: std::env::var(profile.player_env)
                .ok()
                .filter(|s| !s.trim().is_empty()),
            profile,
        }
    }

    /// Is there a player on this machine?
    pub fn available() -> bool {
        CommandSink::available_for(&Profile::AUDIOBOOK)
    }

    pub fn available_for(profile: &Profile) -> bool {
        std::env::var_os(profile.player_env).is_some()
            || player_candidates_for(profile, 44_100, 2)
                .iter()
                .any(|c| in_path(&c.0))
    }

    fn spawn(&self, rate: u32, channels: u8) -> Result<Child> {
        if let Some(cmd) = &self.custom {
            let (program, args) = crate::command::parse_player(
                cmd,
                &[
                    ("{rate}", rate.to_string()),
                    ("{channels}", channels.to_string()),
                ],
            )
            .with_context(|| self.profile.player_env.to_string())?;
            return Command::new(program)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .with_context(|| format!("starting the player from {}", self.profile.player_env));
        }
        for (program, args) in player_candidates_for(&self.profile, rate, channels) {
            let Some(program) = crate::command::system_program(&program) else {
                continue;
            };
            if let Ok(c) = Command::new(program)
                .args(&args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                return Ok(c);
            }
        }
        Err(anyhow!(self.profile.no_player))
    }

    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            drop(c.stdin.take());
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for CommandSink {
    fn drop(&mut self) {
        self.stop();
    }
}

impl AudioSink for CommandSink {
    fn write(&mut self, rate: u32, channels: u8, samples: &[i16]) -> Result<()> {
        if self.child.is_none() || self.format != (rate, channels) {
            self.stop();
            self.child = Some(self.spawn(rate, channels)?);
            self.format = (rate, channels);
        }
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for s in samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        let stdin = self
            .child
            .as_mut()
            .and_then(|c| c.stdin.as_mut())
            .ok_or_else(|| anyhow!("the player has no input"))?;
        if let Err(e) = stdin.write_all(&bytes) {
            self.stop();
            return Err(anyhow!("{}: {e}", self.profile.player_stopped));
        }
        Ok(())
    }

    fn flush(&mut self) {
        self.stop();
    }

    fn latency(&self) -> Duration {
        if let Some(fixed) = self.profile.fixed_latency {
            return if self.custom.is_some() {
                Duration::ZERO
            } else {
                fixed
            };
        }
        let (rate, ch) = self.format;
        if rate == 0 {
            return Duration::ZERO;
        }
        // the player's own buffer (100 ms) plus a full pipe (64 KiB)
        let bytes_per_sec = rate as f64 * ch as f64 * 2.0;
        Duration::from_secs_f64(0.1 + 65_536.0 / bytes_per_sec)
    }
}

/// Plays through the system audio API (`crate::output`): the device opens with the first write and the
/// samples are converted to its rate and channel count.
pub struct NativeSink {
    out: crate::output::Output,
}

impl NativeSink {
    pub fn new() -> NativeSink {
        NativeSink::with_opener(Box::new(crate::native::NativeOpener))
    }

    pub fn with_opener(opener: Box<dyn crate::output::Opener>) -> NativeSink {
        NativeSink {
            out: crate::output::Output::new(opener),
        }
    }
}

impl Default for NativeSink {
    fn default() -> Self {
        NativeSink::new()
    }
}

impl AudioSink for NativeSink {
    fn write(&mut self, rate: u32, channels: u8, samples: &[i16]) -> Result<()> {
        self.out.write(rate, channels, samples)
    }

    fn flush(&mut self) {
        self.out.flush();
    }

    fn latency(&self) -> Duration {
        self.out.latency()
    }
}

/// Which sink plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SinkKind {
    /// `pacat`, `pw-cat`, `aplay` or the profile's own player (`$BOOKX_AUDIO_PLAYER`, `$BOOKX_TTS_PLAYER`).
    Command,
    /// The system audio API.
    Native,
    /// Plays nothing but takes the time (`speedup` times faster, `0` = instantly).
    Null(f64),
    /// The native path (conversion, buffering) with a device that plays nothing.
    Virtual,
}

/// The pure part of the choice. `setting` is the profile's sink variable (`$BOOKX_AUDIO_SINK`, `$BOOKX_TTS_SINK`): `null`, `null:20`, `command`, `native`,
/// `virtual[:speed]`. By default a custom player wins, then the native sink where there are no command line
/// players by nature (Windows, macOS), then a command line player, then the native sink if one is compiled in,
/// at last the command sink, whose error says what to install.
pub fn choose_kind(
    setting: Option<&str>,
    custom_player: bool,
    command_available: bool,
    native_compiled: bool,
    native_first: bool,
) -> SinkKind {
    match setting.map(str::trim) {
        Some("null") => return SinkKind::Null(1.0),
        Some(s) if s.starts_with("null:") => {
            return SinkKind::Null(s[5..].parse().unwrap_or(1.0));
        }
        Some("command") => return SinkKind::Command,
        Some("native") => return SinkKind::Native,
        Some(s) if crate::device::virtual_from_spec(s).is_some() => return SinkKind::Virtual,
        _ => {}
    }
    if custom_player {
        SinkKind::Command
    } else if native_first && native_compiled {
        SinkKind::Native
    } else if command_available {
        SinkKind::Command
    } else if native_compiled {
        SinkKind::Native
    } else {
        SinkKind::Command
    }
}

/// The kind for this process: the profile's environment variables and the platform.
pub fn default_kind(profile: &Profile) -> SinkKind {
    choose_kind(
        std::env::var(profile.sink_env).ok().as_deref(),
        std::env::var_os(profile.player_env).is_some_and(|v| !v.is_empty()),
        CommandSink::available_for(profile),
        crate::native::COMPILED,
        cfg!(any(windows, target_os = "macos")),
    )
}

/// The sink of the audiobook player for this process, see [`choose_kind`].
pub fn sink_from_env() -> Box<dyn AudioSink> {
    sink_for_profile(&Profile::AUDIOBOOK)
}

/// The sink for this process under a profile (read aloud passes [`Profile::SPEECH`]).
pub fn sink_for_profile(profile: &Profile) -> Box<dyn AudioSink> {
    sink_for(
        default_kind(profile),
        &std::env::var(profile.sink_env).unwrap_or_default(),
        profile,
    )
}

/// Can something play on this machine under this profile?
pub fn available(profile: &Profile) -> bool {
    match default_kind(profile) {
        SinkKind::Command => CommandSink::available_for(profile),
        _ => true,
    }
}

/// The sink of a kind; `spec` is the `virtual[:N]` setting for [`SinkKind::Virtual`].
pub fn sink_for(kind: SinkKind, spec: &str, profile: &Profile) -> Box<dyn AudioSink> {
    match kind {
        SinkKind::Null(speedup) => Box::new(NullSink { speedup }),
        SinkKind::Command => Box::new(CommandSink::for_profile(*profile)),
        SinkKind::Native => Box::new(NativeSink::new()),
        SinkKind::Virtual => match crate::device::virtual_from_spec(spec) {
            Some(v) => Box::new(NativeSink::with_opener(Box::new(v))),
            None => Box::new(NativeSink::new()),
        },
    }
}

#[cfg(all(test, unix))]
mod command_tests {
    use super::*;

    /// An executable player script (a real file, run directly).
    fn write_player(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("player.sh");
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn tmpdir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("bookx-sink-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sink(profile: Profile, custom: Option<String>) -> CommandSink {
        CommandSink {
            format: (0, 0),
            child: None,
            custom,
            profile,
        }
    }

    #[test]
    fn a_custom_player_is_never_run_through_a_shell() {
        let dir = tmpdir();
        let marker = dir.join("pwned");
        for spec in [
            format!("cat > /dev/null; touch {}", marker.display()),
            format!("sh -c 'touch {}'", marker.display()),
            format!("/bin/cat $(touch {})", marker.display()),
        ] {
            for profile in [Profile::SPEECH, Profile::AUDIOBOOK] {
                if let Ok(mut c) = sink(profile, Some(spec.clone())).spawn(8000, 1) {
                    drop(c.stdin.take());
                    let _ = c.wait();
                }
            }
        }
        assert!(!marker.exists(), "a shell ran part of the player variable");
        assert!(
            sink(Profile::SPEECH, Some("cat".into()))
                .spawn(8000, 1)
                .is_err(),
            "a PATH lookup is not allowed"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn speech_players_get_the_rate_and_raw_mono_format() {
        let c = player_candidates_for(&Profile::SPEECH, 22050, 1);
        assert_eq!(c[0].0, "pacat");
        assert!(c[0].1.contains(&"--rate=22050".to_string()));
        assert!(c[0].1.contains(&"--format=s16le".to_string()));
        assert!(c[0].1.contains(&"--channels=1".to_string()));
        assert!(c[0].1.contains(&"--stream-name=Read aloud".to_string()));
        assert!(c[1].1.contains(&"22050".to_string()));
        assert!(
            c[1].1.contains(&"--raw".to_string()),
            "pw-cat needs --raw for samples on stdin"
        );
        assert!(c[2].1.contains(&"S16_LE".to_string()));
        assert!(c.iter().all(|p| !p.1.is_empty()));
        let a = player_candidates(44_100, 2);
        assert!(a[0].1.contains(&"--stream-name=Audiobook".to_string()));
    }

    #[test]
    fn a_custom_player_receives_the_samples_on_stdin() {
        let dir = tmpdir();
        let out = dir.join("out.raw");
        let script = write_player(&dir, &format!("cat > '{}'", out.display()));
        let mut s = sink(
            Profile::SPEECH,
            Some(format!("{} {{rate}}", script.display())),
        );
        s.write(8000, 1, &[1, -2, 300]).unwrap();
        s.write(8000, 1, &[4]).unwrap();
        // closing stdin lets `cat` finish
        let mut child = s.child.take().unwrap();
        drop(child.stdin.take());
        child.wait().unwrap();
        let raw = std::fs::read(&out).unwrap();
        assert_eq!(raw, [1, 0, 0xfe, 0xff, 0x2c, 1, 4, 0]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn flush_kills_the_player_and_the_next_write_or_rate_starts_a_new_one() {
        let dir = tmpdir();
        let script = write_player(&dir, "cat > /dev/null");
        let mut s = sink(Profile::SPEECH, Some(script.display().to_string()));
        s.write(8000, 1, &[0; 10]).unwrap();
        let first = s.child.as_ref().unwrap().id();
        s.flush();
        assert!(s.child.is_none());
        s.write(8000, 1, &[0; 10]).unwrap();
        assert_ne!(s.child.as_ref().unwrap().id(), first);
        let second = s.child.as_ref().unwrap().id();
        s.write(16000, 1, &[0; 10]).unwrap();
        assert_ne!(s.child.as_ref().unwrap().id(), second);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_profile_decides_the_reported_latency_and_the_messages() {
        let mut speech = sink(Profile::SPEECH, None);
        assert_eq!(speech.latency(), Duration::from_millis(120));
        speech.custom = Some("/x".into());
        assert_eq!(
            speech.latency(),
            Duration::ZERO,
            "a user's player is not guessed at"
        );
        let mut book = sink(Profile::AUDIOBOOK, None);
        assert_eq!(book.latency(), Duration::ZERO, "nothing written yet");
        book.format = (44_100, 2);
        assert!(
            book.latency() > Duration::from_millis(400),
            "{:?}",
            book.latency()
        );
        let e = sink(Profile::SPEECH, Some("/nonexistent/x".into()))
            .spawn(8000, 1)
            .unwrap_err();
        assert!(format!("{e:#}").contains("BOOKX_TTS_PLAYER"), "{e:#}");
        let e = sink(Profile::AUDIOBOOK, Some("relative".into()))
            .spawn(8000, 1)
            .unwrap_err();
        assert!(format!("{e:#}").contains("BOOKX_AUDIO_PLAYER"), "{e:#}");
    }

    #[test]
    fn both_profiles_use_one_choice_function_with_their_own_variables() {
        assert_eq!(Profile::SPEECH.sink_env, "BOOKX_TTS_SINK");
        assert_eq!(Profile::AUDIOBOOK.sink_env, "BOOKX_AUDIO_SINK");
        let _ = default_kind(&Profile::SPEECH);
        let _ = available(&Profile::SPEECH);
        let _ = sink_for_profile(&Profile::SPEECH);
        let mut v = sink_for(SinkKind::Virtual, "virtual:0", &Profile::SPEECH);
        v.write(24_000, 1, &[1; 240]).unwrap();
    }
}
