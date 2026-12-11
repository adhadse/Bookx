# Audio on Windows and macOS: the native sink and ONNX Runtime

Status: implemented, **never heard on real hardware** (CI runners have no sound device) | Owner: @adhadse | Part of the
ports spike, see [port-windows-macos.md](port-windows-macos.md)

Internal note, not for the wiki. Read aloud (`bookx-tts`) and audiobooks (`bookx-audio`) used to play by piping raw
samples into `pacat`, `pw-cat` or `aplay`, programs that do not exist on Windows and macOS. They now have a second kind
of sink, built on `cpal`, and the speech runtime (ONNX Runtime) can be downloaded for both systems.

## 1. Architecture

**`bookx-audio` is the single owner of audio output for the whole workspace.** `bookx-tts` has no sink code of its
own: it keeps the mono `AudioSink` trait its engines use, a `MemorySink` for tests, and `bookx_tts::sink::Mono`, a
ten-line adapter that writes a `bookx_audio::sink::AudioSink` as one channel. (bookx-audio never depends on
bookx-tts, so there is no cycle.)

```
 bookx-tts  PipelineEngine ──► tts::sink::AudioSink ──Mono──┐
 bookx-audio  Player worker ───────────────────────────────┴─► audio::sink::AudioSink
                                                                 ├─ CommandSink   (pacat / pw-cat / aplay / user player)
                                                                 ├─ NativeSink ──► output::Output ──► buffer::Ring ──► device callback
                                                                 │        resample::Converter (i16, any rate/channels → f32)   │
                                                                 │                                          native (cpal*) / device::VirtualOpener / device::NoDevice
                                                                 ├─ NullSink      (plays nothing, takes the time)
                                                                 └─ MemorySink    (tests)
```

Modules of `crates/bookx-audio` that make up the output side (the reading side is described in its crate docs):

| Module | What it does |
|---|---|
| `sink.rs` | `AudioSink` (interleaved `i16`, any rate and channels), `MemorySink`, `NullSink`, `CommandSink`, `NativeSink`, `SinkKind`, **`choose_kind`** (the one platform/environment decision), `Profile` (audiobook or speech: environment variables, mixer stream name, reported latency, messages), `sink_for_profile`, `sink_from_env`, `available`. |
| `command.rs` | runs the user's own player without a shell (`parse_player`, `split_words`) and finds the built-in ones only in fixed system directories (the one copy; `bookx-tts` had its own, now deleted). |
| `resample.rs` | `Converter`: interleaved `i16` of any rate and channel count to `f32` at the device's. Channels first (mono is copied to all, many to mono are averaged, stereo to more channels fills L/R and pads with zeros, more to fewer drops the extra), then linear-interpolation resampling whose position and last frame are carried across calls (writing in pieces equals writing whole; tested). Equal rates are copied bit-exactly. |
| `buffer.rs` | `Ring`: the bounded buffer between the producer thread and the device callback. `push` **blocks** while full (the writer is paced at the speed of playback, like the old pipe), with a 5 s stall limit that turns a dead device into an error instead of a hang. `fill` (the callback) **never blocks**: `try_lock`, copies what is there, writes silence for the rest, counts an underrun once per gap. Volume is applied here. `clear` is the flush. |
| `output.rs` | `Output`: opens the device on the **first write** (so constructing a sink never fails and never touches hardware), makes the converter for the source format (a format change mid-stream just builds a new one), pushes in chunks of 8192 source frames. A device that reported an error (unplugged) is dropped and a new one opened by the next write. `latency()` = frames waiting in the ring + the device's own buffer estimate (40 ms for cpal, a guess), which `Player` subtracts from the position and sleeps for before the end-of-book flush. |
| `native.rs` | `NativeOpener`: cpal default host, **default output device and its default config**; `f32`, `i16`, `u16` and `i32` device formats. A cpal `Stream` is not `Send` everywhere (CoreAudio), so it is built and kept in its own thread, ended by dropping a guard. Opening has a 10 s timeout. Errors from the stream callback mark the ring failed. |
| `device.rs` | `VirtualOpener` (a thread draining the ring at 1x, Nx or instantly), `NoDevice`, `virtual_from_spec("virtual[:N]")`. |
| `player.rs` | the playback engine; re-exports the sink types (`bookx_audio::player::AudioSink`, `MemorySink`, ... still work). |

The sink trait did not change. `NativeSink::write(rate, channels, samples)` calls `Output::write`. `flush` =
`Output::flush` = ring cleared + converter reset, so **pause and seek are instant** (the audiobook player already
flushes on both; read aloud flushes on stop). Volume stays where it was (the pipeline and the player scale the
samples); `Output::set_volume` exists for a future system-volume control.

### Environment

One function (`choose_kind`, fed by `default_kind(&Profile)`) for both users. A profile only names the variables:

| | audiobook player | read aloud |
|---|---|---|
| sink override | `BOOKX_AUDIO_SINK` | `BOOKX_TTS_SINK` |
| own player | `BOOKX_AUDIO_PLAYER` | `BOOKX_TTS_PLAYER` |

Values for the sink: `command`, `native`, `virtual[:N]`, `null[:N]` (both profiles accept all of them). The names are
kept because the UI scenarios and users already use them; a new override goes into `Profile`, not into a second
selection function.

### Threads and the UI

Nothing here runs on the GTK thread: the TTS pipeline and the audiobook worker already ran in their own threads and
call the sink from there. `Output::write` can block (pacing) in those threads only. The device callback runs in the OS
audio thread; it takes the ring lock with `try_lock`, so a producer holding it costs one 10 ms silence at worst, never a
stall of the audio thread. No allocation in the callback except the first time a larger buffer is asked for.

### Builds

* cpal is a dependency of `bookx-audio` **on Windows and macOS only** (`[target.'cfg(any(windows, target_os = "macos"))']`),
  plus the optional feature `native` for Linux (ALSA, needs `libasound2-dev`; not enabled by anything, CI Linux has no
  ALSA headers). So the Linux build and the Flatpak do not compile cpal (Cargo.lock lists it, as it lists every target's crates).
* Licences: cpal Apache-2.0; its Windows (`windows`) and macOS (`coreaudio-rs`, `objc2-*`) chains are MIT/Apache/Zlib.
  `cargo deny check`: licences, bans and sources pass; advisories show only `serde_json` and `lettre` entries that exist
  on the base branch too (not caused by this change).
* Checked to compile for `x86_64-pc-windows-gnu`, `aarch64-apple-darwin`, `x86_64-apple-darwin` (`cargo check`), and
  built for real by the ports workflow.

## 2. How the sink is picked

Pure function `bookx_audio::sink::choose_kind(setting, custom_player, command_available, native_compiled, native_first)`:

1. `BOOKX_TTS_SINK` / `BOOKX_AUDIO_SINK`: `command` | `native` | `virtual[:N]` (`N`x real time, `0` = instant) | audio
   only `null[:N]` (existing: plays nothing and takes the time).
2. a custom player (`BOOKX_TTS_PLAYER` / `BOOKX_AUDIO_PLAYER`) → command sink.
3. **Windows and macOS** (and the native backend is compiled in) → native sink.
4. a command line player is installed (`pacat`, `pw-cat`, `aplay`) → command sink. **This is Linux today, unchanged.**
5. else the native sink if compiled in (Linux built with `--features bookx-audio/native`), else the command sink, whose
   error tells what to install.

There is no Preferences setting for the sink and none was added. The read-aloud diagnostics line "audio player"
now reports `bookx_tts::sink::available()` (true on Windows/macOS).

### Errors

No device: `Output::write` returns `opening the audio output: no audio output device found: connect speakers or
headphones and check the system sound settings`. Read aloud shows it on the player card (the pipeline already reports a
failing sink); the audiobook player pauses with it as `Status::error` and an `Event::Error`. No panic, no hang.
A device unplugged while playing: the stream's error callback fails the ring, the writer gets the error, the next write
opens the new default device.

## 3. Testing it

Automated (all headless, all in parallel, no shared state):

* `cargo test -p bookx-audio` (the `buffer`, `resample`, `output`, `device`, `native` and `sink` modules): converter (exact copy, channel maps, ratio for common rates, pieces == whole, sine keeps
  frequency and level), ring (order, underrun counting, flush, volume clamp, blocking producer, stall error, failed
  device), `Output` with a hand-driven device (lazy open, 24 kHz mono → 48 kHz stereo, latency, flush, format change,
  pacing, dead device then reopen, no-device error), the virtual device.
* `bookx-audio` `sink::command_tests` (the custom-player security tests, rate/format arguments, latency per profile) and `player::tests`: the choice table, a whole book played to the end through
  the native sink into the virtual device with the right frame count, a seek drops what was queued, no device pauses with
  an error.
* `bookx-cli audio-check` (`crates/bookx-cli/tests/audio_check.rs`): both paths, and `--no-device`.
* `crates/bookx-audio/tests/perf_budgets.rs`: an hour of 44.1 kHz stereo resampled in under 4 s (about 1 s release).
* `build-aux/ports-smoke.sh` (ports workflow, all three OSes): `audio-check` into the virtual device and with no device
  (both are checks), `audio-check --device` on the runner's real output (**informational**, a runner usually has no
  sound device: the log shows the clean error or, if there is a device, the result), and `audio-check --runtime DIR`
  (see below).

On real hardware, see section 6.

## 4. ONNX Runtime per platform

Catalogue: `crates/bookx-tts/src/catalog_data.rs` (generated by `build-aux/tts-catalog.py --only-ort`, which downloads
everything and **stops if two origins of one platform give different files**) and `models::runtime_build_for(os, arch)`.

| Platform | Version | Origin | Pinned file (SHA-256 of the extracted library) |
|---|---|---|---|
| linux-x64 / linux-arm64 | 1.31.1 | NuGet member, GitHub `.tgz` fallback (same library) | unchanged |
| windows-x64 | 1.31.1 | **NuGet only**: `runtimes/win-x64/native/onnxruntime.dll` (6.3 MB of 17.3 MB, Range request) | `cb2fa518…92db0c` (17 253 728 B) |
| macos-arm64 | 1.31.1 | **NuGet only**: `runtimes/osx-arm64/native/libonnxruntime.dylib` (12.6 MB of 44.8 MB) | `2685dc29…26fdc` (44 830 288 B) |
| macos-x86_64 | **1.23.0** | **GitHub only**: `onnxruntime-osx-x86_64-1.23.0.tgz` (11.6 MB), member `lib/libonnxruntime.1.23.0.dylib` | `091d265e…97d6f` (39 582 416 B), archive `a8e43eda…20cf0f` |
| anything else (Windows arm64, BSD, riscv, ...) | | none | the settings page shows "Voice downloads are not available" and lists nothing |

Where the hashes came from: the script downloads the official Microsoft assets and hashes them (the GitHub release
`v1.31.1`, `v1.23.0`, and `microsoft.ml.onnxruntime.1.31.1.nupkg` on `globalcdn.nuget.org`). Verified on 2026-12-11.
Why these origins:

* **Windows**: the GitHub zip is 83 MB because it carries a 430 MB `.pdb`; the zip is not an `ArchiveKind` the installer
  can read by Range anyway. Its `onnxruntime.dll` is byte-identical to the NuGet one (checked), so only a mirror is
  lost. Only `onnxruntime.dll` is needed (the CPU provider is built in; `onnxruntime_providers_shared.dll` is for GPU
  providers).
* **macOS arm64**: the NuGet dylib and the GitHub dylib **differ** (44 830 288 vs 44 797 256 bytes: the NuGet one is
  code-signed). Apple silicon refuses to load an unsigned library into a hardened process, so the signed NuGet file is
  the one pinned, and there is **no GitHub fallback** (a fallback would install a different file than the pinned one).
* **macOS x86_64**: Microsoft stopped publishing Intel macOS binaries after 1.23.0 (GitHub 1.24+ has `osx-arm64` only,
  NuGet has none). Intel Macs get 1.23.0, the last official build. `ort` 2.0.0-rc.15 only requires 1.17+ at run time and
  logs a notice for a newer library, so 1.23.0 is accepted; whether Kokoro/Piper models run correctly on it is **not
  verified** (no Intel Mac). If it turns out not to work, mark the platform unavailable in `runtime_build_for` (a one
  line change) and the UI says so.

Installed as `<store>/onnxruntime/<lib>` with `lib` = `onnxruntime.dll`, `libonnxruntime.dylib` or `libonnxruntime.so`
(`models::RUNTIME_LIB` by `cfg`). `Store::runtime_lib()` returns that file (or `$ORT_DYLIB_PATH`); `ort::init_from(path)`
loads it by absolute path, so the Windows DLL search path (and a `System32\onnxruntime.dll` of Windows ML) does not matter.

Tests: `crates/bookx-tts/tests/runtime_catalog.rs` (every platform: https URL, 64-hex hashes, sizes, member names, the
unavailable message; offline) and, opt-in, `BOOKX_ORT_DOWNLOAD=1 cargo test -p bookx-tts --test runtime_catalog`
downloads the three new platforms and checks each hash (done once for this change: all three match; not part of the
default `cargo test` so CI does not download 30 MB per run). The ports smoke test runs `bookx-cli audio-check --runtime`
on each OS runner: it installs the pack of **that** platform into a temp folder with the real installer (hash checked),
then loads the library with `ort` (so a wrong architecture or a signature problem shows up on the runner; macOS arm64
is the one to watch).

### espeak-ng (phonemes for Kokoro and Piper)

Both bundles already carry `espeak-ng` and its data. What was missing was finding them: `espeak_program()` only searched
`PATH` for a file called `espeak-ng` (no `.exe` on Windows; a Finder-launched app has no Homebrew `PATH`), and the
binaries of MSYS2 and Homebrew remember the **absolute data path of the build machine**. Now (`phonemize.rs`):

* search order: next to the running program, `PATH`, then `/opt/homebrew/bin`, `/usr/local/bin`, `/opt/local/bin` (macOS)
  or `C:\Program Files\eSpeak NG`, `C:\msys64\ucrt64\bin` (Windows); `EXE_SUFFIX` is added on Windows;
* `espeak_data_dir()` finds `espeak-ng-data` (checked by its `phontab`) beside the program, in `../share` (Windows zip,
  Homebrew) or `../Resources/share` (`Bookx.app`) and sets `ESPEAK_DATA_PATH` for the child process, unless the user
  already set it. Verified only by unit tests with fake layouts, not by running the Windows/macOS espeak.

Not done: an install hint for espeak-ng on Windows/macOS in the setup text (`setup::espeak_install_command` reads
`/etc/os-release`); the bundles carry it, so it matters only for a user who deleted it.

## 5. Known limits

* **Never run with sound.** Everything above the device is tested; the cpal device code compiles on all three targets
  and its "open" path is exercised on the runners (it reports "no device" there), but no sample has left a speaker.
* Resampling is linear interpolation: fine for speech and for up-conversion, slightly aliased when converting down from
  96 kHz or more. A windowed-sinc resampler would fix it (a `rubato`-style dependency); not needed yet.
* The device buffer is cpal's default; `latency()` assumes 40 ms of it. The audiobook position and the read-aloud highlight
  can be off by the difference (tens of ms, below what is noticed).
* Always the default output device at open time. Changing it while playing: the stream keeps the old device until a
  failure; no device picker, no hot-plug listener. A Bluetooth headset that connects mid-playback is used after the
  next stop/start.
* The stream stays open (playing silence) while the engine lives; after reading stops the OS may show the app as "using
  audio". Closing it after some idle seconds is a possible follow-up.
* Surround sources are cut to the first channels instead of properly downmixed (audiobooks are mono or stereo).
* Sample rates: whatever the device's default config is (typically 44.1 or 48 kHz, 32-bit float).
* Exclusive mode, ASIO, JACK, Bluetooth codecs: not used.
* macOS: sandboxed or notarized builds need no extra entitlement for output; **input** is not used. ONNX Runtime is
  downloaded after the app is signed, so a hardened-runtime build with library validation enabled would refuse it
  (`com.apple.security.cs.disable-library-validation`, or ship the library inside the app). The current ad-hoc build has
  neither; see the signing section of [port-windows-macos.md](port-windows-macos.md).
* Linux is unchanged by default; building with `--features bookx-audio/native` needs `libasound2-dev` and the choice rule
  above prefers a command line player when one exists.

## 6. Checklist for a person on a real machine

Windows 10/11 and macOS 14+ (arm64 and, if you have one, Intel). Build the zip/app from the ports run, or build locally.

1. **Tone, read-aloud path**: `bookx-cli audio-check --device --seconds 3`. You should hear **two** 3-second tones
   (440 Hz, then 330 Hz), no clicks at the start or end, and see `ok` lines. Output on a headset and on built-in speakers.
2. `bookx-cli audio-check --runtime %TEMP%\ort` (or a folder on macOS): ends with `ONNX Runtime ... loads`. On Apple
   silicon, if it says "code signature" or "not valid for use in process", tell us (library validation).
3. In the app: Preferences → Read Aloud → download **Kokoro**. It downloads ONNX Runtime first (about 6 MB on Windows,
   12 MB on macOS), then the model. Open a book, start read aloud: voice should start within a few seconds, sentences
   should join without gaps, the highlight should follow the voice. Listen for: crackle or stutter (underrun; start
   a heavy app in parallel to provoke it), wrong pitch or speed (sample-rate handling: speech too fast/slow or "chipmunk"
   means a rate bug), left-only or right-only sound, a pop when pausing.
4. **Pause/resume/stop** in read aloud: silence must be immediate (within ~0.4 s), resume continues from the sentence.
5. **Audiobook**: add an MP3 and an M4B (44.1 kHz and 22.05 kHz if you have both). Play, pause (instant silence),
   seek forward and back (no old audio after the jump), skip chapters, change speed (pitch must not change), sleep timer
   at the end of the chapter (no cut-off of the last word: the player waits `latency()`).
6. **Devices**: start playback, change the default output in system settings (or unplug the headset): expect an error
   message or silence, and playback working after pressing play again. Start with **no** output device (disable it in
   Device Manager / unplug everything on a desktop Mac): expect "no audio output device found", not a crash.
7. **Volume** of the system mixer works; Bookx does not set it.
8. Bluetooth headset: latency may be large (A2DP); the audiobook position display lags by it. Note by how much.
9. espeak-ng: with Kokoro/Piper voice, other languages (German, French) speak plausibly (phonemes found), also when
   Bookx is started from the Start menu / Finder, not from a terminal.
10. Report anything odd as an issue with the output of `bookx-cli audio-check --device` and the log of the app
    (Report a Problem).
