//! `bookx-cli audio-check`: plays a generated tone through the two audio paths of Bookx (read aloud:
//! mono 24 kHz; audiobooks: the player engine over a generated WAV) and reports what reached the output.
//!
//! By default the output is a virtual device that plays nothing and takes the audio faster than real
//! time, so CI runners without sound can check the whole path (conversion, buffering, player, sink).
//! `--device` plays through the system's real audio output: that is the check for a person on a Windows
//! or macOS machine, who should hear two tones (docs/port-audio.md).

use std::io::Write;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use bookx_audio::device::{NoDevice, VirtualOpener, VirtualStats};
use bookx_audio::output::Opener;
use bookx_audio::player::{Player, State};
use bookx_audio::sink::{AudioSink as BookSink, NativeSink as BookNative};
use bookx_tts::sink::{AudioSink as TtsSink, Mono};

pub struct Options {
    /// Play through the system's audio output instead of the virtual device.
    pub device: bool,
    /// Pretend there is no audio device (tests the error path).
    pub no_device: bool,
    /// Seconds of tone per path.
    pub seconds: u32,
    /// Also download the ONNX Runtime of this platform into this folder (network), check its hash and load it.
    pub runtime: Option<std::path::PathBuf>,
}

fn opener(o: &Options) -> (Box<dyn Opener>, Option<VirtualStats>) {
    if o.no_device {
        (Box::new(NoDevice), None)
    } else if o.device {
        (Box::new(bookx_audio::native::NativeOpener), None)
    } else {
        // 48 kHz stereo, 50 times real time: the sources are converted like for a real device
        let v = VirtualOpener::new(48_000, 2, 50.0);
        let stats = v.stats.clone();
        (Box::new(v), Some(stats))
    }
}

struct Report<'a> {
    out: &'a mut dyn Write,
    fails: u32,
}

impl Report<'_> {
    fn check(&mut self, ok: bool, what: &str) -> Result<()> {
        writeln!(self.out, "{} {what}", if ok { "ok  " } else { "FAIL" })?;
        if !ok {
            self.fails += 1;
        }
        Ok(())
    }
}

fn tone(rate: u32, secs: u32) -> Vec<i16> {
    (0..rate as u64 * secs as u64)
        .map(|i| ((i as f64 / rate as f64 * 440.0 * std::f64::consts::TAU).sin() * 8000.0) as i16)
        .collect()
}

pub fn run(o: &Options, out: &mut dyn Write) -> Result<i32> {
    let mut r = Report { out, fails: 0 };
    let kind = if o.no_device {
        "no device"
    } else if o.device {
        "system output"
    } else {
        "virtual device"
    };
    writeln!(r.out, "audio-check on the {kind}")?;
    let secs = o.seconds.clamp(1, 30);

    // read aloud: mono 24 kHz in pieces, like sentences
    let (op, stats) = opener(o);
    let mut sink = Mono(Box::new(BookNative::with_opener(op)));
    let samples = tone(24_000, secs);
    let mut wrote = Ok(());
    for piece in samples.chunks(24_000 / 2) {
        wrote = TtsSink::write(&mut sink, 24_000, piece);
        if wrote.is_err() {
            break;
        }
    }
    match (&wrote, o.no_device) {
        (Err(e), true) => r.check(
            format!("{e:#}").contains("no audio output device"),
            &format!("read aloud: a missing device is reported cleanly ({e:#})"),
        )?,
        (Err(e), false) => r.check(false, &format!("read aloud: write failed: {e:#}"))?,
        (Ok(()), _) => {
            std::thread::sleep(TtsSink::latency(&sink).min(Duration::from_secs(2)));
            if let Some(s) = &stats {
                let want = 48_000 * secs as u64;
                wait_for(|| s.frames.load(Ordering::SeqCst) + 4_800 >= want);
                let got = s.frames.load(Ordering::SeqCst);
                r.check(
                    got.abs_diff(want) <= 4_800,
                    &format!("read aloud: {secs} s of mono 24 kHz reached the device as {got} frames of 48 kHz (wanted about {want})"),
                )?;
            } else {
                r.check(true, &format!("read aloud: {secs} s tone written"))?;
            }
        }
    }
    TtsSink::flush(&mut sink);
    drop(sink);

    // audiobooks: the real player engine over a generated WAV (44.1 kHz mono)
    let dir = std::env::temp_dir().join(format!("bookx-audio-check-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir)?;
    let result = audiobook_part(o, &dir, secs, &mut r);
    let _ = std::fs::remove_dir_all(&dir);
    result?;
    if let Some(dir) = &o.runtime {
        runtime_part(dir, &mut r)?;
    }
    Ok(if r.fails == 0 { 0 } else { 1 })
}

/// The speech runtime: the catalogue entry of this platform, the download (hash and size are checked by the
/// installer), and loading the library with `ort`.
fn runtime_part(dir: &std::path::Path, r: &mut Report) -> Result<()> {
    use bookx_tts::models::{Store, find_pack, runtime_build, runtime_unavailable};
    let Some(b) = runtime_build() else {
        let why = runtime_unavailable().unwrap_or_default();
        return r.check(true, &format!("onnxruntime: not available here ({why})"));
    };
    writeln!(
        r.out,
        "     onnxruntime: {} {} ({})",
        b.platform, b.version, b.lib
    )?;
    let store = Store::new(dir);
    let Some(pack) = find_pack("onnxruntime") else {
        return r.check(
            false,
            "onnxruntime: the catalogue has no pack for this platform",
        );
    };
    let cancel = bookx_tts::synth::Cancel::new();
    let mut last = 0u64;
    let res = bookx_tts::download::install_pack(
        &store,
        &pack,
        &cancel,
        0,
        pack.download_size(),
        &mut |p| {
            last = p.done;
        },
    );
    if let Err(e) = res {
        return r.check(false, &format!("onnxruntime: download failed: {e:#}"));
    }
    r.check(
        true,
        &format!("onnxruntime: downloaded and verified ({last} bytes)"),
    )?;
    let Some(lib) = store.runtime_lib() else {
        return r.check(
            false,
            "onnxruntime: the library is not where the store looks for it",
        );
    };
    match bookx_tts::onnx::environment(&lib) {
        Ok(_) => r.check(true, &format!("onnxruntime: {} loads", lib.display())),
        Err(e) => r.check(false, &format!("onnxruntime: {e:#}")),
    }
}

fn wait_for(mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn audiobook_part(o: &Options, dir: &std::path::Path, secs: u32, r: &mut Report) -> Result<()> {
    std::fs::write(
        dir.join("1.wav"),
        bookx_audio::testgen::wav_tone(44_100, secs as u64 * 1000, 330.0),
    )?;
    let scan = bookx_audio::scan::scan_folder(dir).map_err(|e| anyhow!("{e:#}"))?;
    let total = scan.book.total_ms;
    let (op, stats) = opener(o);
    let sink: Box<dyn BookSink> = Box::new(BookNative::with_opener(op));
    let p = Player::start(scan.book, dir.to_path_buf(), sink, 0, 1.0);
    p.play();
    wait_for(|| {
        let s = p.status();
        s.state == State::Ended || s.error.is_some()
    });
    let s = p.status();
    if o.no_device {
        let msg = s.error.clone().unwrap_or_default();
        r.check(
            msg.contains("no audio output device") && s.state == State::Paused,
            &format!("audiobook: a missing device pauses with a message ({msg})"),
        )?;
        return Ok(());
    }
    if let Some(e) = &s.error {
        return r.check(false, &format!("audiobook: playback failed: {e}"));
    }
    r.check(
        s.state == State::Ended,
        &format!(
            "audiobook: played to the end ({} of {total} ms)",
            s.position_ms
        ),
    )?;
    if let Some(st) = &stats {
        let want = 48 * total;
        let got = st.frames.load(Ordering::SeqCst);
        r.check(
            got.abs_diff(want) <= 4_800,
            &format!("audiobook: {got} frames of 48 kHz reached the device (wanted about {want})"),
        )?;
    }
    Ok(())
}
