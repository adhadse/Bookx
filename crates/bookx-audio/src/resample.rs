//! 16-bit samples of any rate and channel count to the device's `f32` format.
//!
//! Channels are mapped first (mono is copied to every channel, several channels to mono are averaged,
//! stereo to more channels fills the first two, more channels to fewer drops the extra ones), then the
//! rate is changed by linear interpolation that carries its position across calls, so a stream
//! written in pieces comes out the same as one written whole. Equal rates are copied exactly.
//!
//! Linear interpolation is cheap and fine for speech and for up-conversion (22.05, 24, 44.1 kHz to
//! 44.1 or 48 kHz); converting down from a much higher rate (96 kHz files) aliases a little.

pub struct Converter {
    src_rate: u32,
    src_channels: u8,
    dst_rate: u32,
    dst_channels: u16,
    /// Source frames per output frame.
    step: f64,
    /// Position of the next output frame in the extended input (frame 0 is `prev`).
    pos: f64,
    /// The last frame (device channels) of the previous call; `None` before the first sample.
    prev: Option<Vec<f32>>,
}

impl Converter {
    pub fn new(src_rate: u32, src_channels: u8, dst_rate: u32, dst_channels: u16) -> Converter {
        Converter {
            src_rate: src_rate.max(1),
            src_channels: src_channels.max(1),
            dst_rate: dst_rate.max(1),
            dst_channels: dst_channels.max(1),
            step: src_rate.max(1) as f64 / dst_rate.max(1) as f64,
            pos: 0.0,
            prev: None,
        }
    }

    /// Is this converter for that source format?
    pub fn matches(&self, rate: u32, channels: u8) -> bool {
        self.src_rate == rate.max(1) && self.src_channels == channels.max(1)
    }

    /// Starts a new stream (after a flush): no carried position.
    pub fn reset(&mut self) {
        self.pos = 0.0;
        self.prev = None;
    }

    /// Output samples for `n` input frames (an estimate for reserving).
    pub fn estimate(&self, frames: usize) -> usize {
        ((frames as f64 / self.step).ceil() as usize + 2) * self.dst_channels as usize
    }

    fn map_frame(&self, src: &[i16], out: &mut Vec<f32>) {
        let sc = self.src_channels as usize;
        let dc = self.dst_channels as usize;
        let f = |s: i16| s as f32 / 32768.0;
        match (sc, dc) {
            (a, b) if a == b => out.extend(src.iter().map(|&s| f(s))),
            (1, b) => out.extend(std::iter::repeat_n(f(src[0]), b)),
            (a, 1) => out.push(src.iter().map(|&s| f(s)).sum::<f32>() / a as f32),
            (a, b) if a > b => out.extend(src[..b].iter().map(|&s| f(s))),
            (a, b) => {
                out.extend(src.iter().map(|&s| f(s)));
                out.extend(std::iter::repeat_n(0.0, b - a));
            }
        }
    }

    /// Converts interleaved `samples` (a partial trailing frame is ignored) and appends to `out`.
    pub fn process(&mut self, samples: &[i16], out: &mut Vec<f32>) {
        let sc = self.src_channels as usize;
        let dc = self.dst_channels as usize;
        let frames = samples.len() / sc;
        if frames == 0 {
            return;
        }
        if self.src_rate == self.dst_rate {
            for fr in samples.chunks_exact(sc) {
                self.map_frame(fr, out);
            }
            return;
        }
        // channel-mapped input; frame 0 is the carried previous frame
        let mut mapped: Vec<f32> = Vec::with_capacity((frames + 1) * dc);
        match &self.prev {
            Some(p) => mapped.extend_from_slice(p),
            None => {
                self.map_frame(&samples[..sc], &mut mapped);
            }
        }
        for fr in samples.chunks_exact(sc) {
            self.map_frame(fr, &mut mapped);
        }
        let total = mapped.len() / dc; // frames + 1
        loop {
            let i = self.pos as usize;
            if i + 1 >= total {
                break;
            }
            let t = (self.pos - i as f64) as f32;
            let (a, b) = (
                &mapped[i * dc..(i + 1) * dc],
                &mapped[(i + 1) * dc..(i + 2) * dc],
            );
            out.extend(a.iter().zip(b).map(|(x, y)| x + (y - x) * t));
            self.pos += self.step;
        }
        // the last frame becomes frame 0 of the next call
        self.pos -= (total - 1) as f64;
        self.prev = Some(mapped[(total - 1) * dc..].to_vec());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(c: &mut Converter, s: &[i16]) -> Vec<f32> {
        let mut o = Vec::new();
        c.process(s, &mut o);
        o
    }

    #[test]
    fn equal_rates_are_copied_exactly() {
        let mut c = Converter::new(8000, 1, 8000, 1);
        let o = run(&mut c, &[0, 16384, -32768, 32767]);
        assert_eq!(o, vec![0.0, 0.5, -1.0, 32767.0 / 32768.0]);
    }

    #[test]
    fn mono_is_copied_to_every_channel() {
        let mut c = Converter::new(8000, 1, 8000, 2);
        assert_eq!(run(&mut c, &[16384, -16384]), vec![0.5, 0.5, -0.5, -0.5]);
    }

    #[test]
    fn stereo_to_mono_averages_and_stereo_to_surround_pads() {
        let mut c = Converter::new(8000, 2, 8000, 1);
        assert_eq!(run(&mut c, &[16384, 0, -16384, 16384]), vec![0.25, 0.0]);
        let mut c = Converter::new(8000, 2, 8000, 4);
        assert_eq!(run(&mut c, &[16384, -16384]), vec![0.5, -0.5, 0.0, 0.0]);
        let mut c = Converter::new(8000, 6, 8000, 2);
        assert_eq!(run(&mut c, &[16384, 8192, 1, 2, 3, 4]), vec![0.5, 0.25]);
    }

    #[test]
    fn a_partial_trailing_frame_is_ignored() {
        let mut c = Converter::new(8000, 2, 8000, 2);
        assert_eq!(run(&mut c, &[16384, 0, 5]).len(), 2);
        assert!(run(&mut c, &[7]).is_empty());
    }

    #[test]
    fn upsampling_doubles_the_frames_and_interpolates() {
        let mut c = Converter::new(1000, 1, 2000, 1);
        let o = run(&mut c, &[0, 16384, 0, 16384, 0, 16384]);
        assert!(o.len() >= 10 && o.len() <= 12, "{}", o.len());
        // every second output frame is a source sample, the ones between are the midpoints
        assert_eq!(o[0], 0.0);
        assert!(
            (o[1] - 0.0).abs() < 1e-6,
            "first pair is the duplicated first frame"
        );
        assert!((o[3] - 0.25).abs() < 1e-6, "{o:?}");
        assert!((o[2] - 0.0).abs() < 1e-6, "{o:?}");
    }

    #[test]
    fn the_length_follows_the_ratio_for_common_rates() {
        for (src, dst) in [
            (22_050, 48_000),
            (24_000, 48_000),
            (44_100, 48_000),
            (48_000, 44_100),
            (24_000, 44_100),
        ] {
            let mut c = Converter::new(src, 1, dst, 2);
            let o = run(&mut c, &vec![1000; src as usize]);
            let frames = o.len() / 2;
            assert!(frames.abs_diff(dst as usize) <= 2, "{src}->{dst}: {frames}");
        }
    }

    #[test]
    fn writing_in_pieces_gives_the_same_samples_as_writing_whole() {
        let src: Vec<i16> = (0..2000)
            .map(|i| ((i as f32 * 0.07).sin() * 12000.0) as i16)
            .collect();
        let mut whole = Converter::new(24_000, 1, 44_100, 1);
        let a = run(&mut whole, &src);
        let mut parts = Converter::new(24_000, 1, 44_100, 1);
        let mut b = Vec::new();
        for p in src.chunks(137) {
            parts.process(p, &mut b);
        }
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            assert!((x - y).abs() < 1e-5);
        }
    }

    #[test]
    fn a_sine_keeps_its_frequency_and_level() {
        // 1 kHz at 24 kHz to 48 kHz: count zero crossings
        let src: Vec<i16> = (0..24_000)
            .map(|i| {
                ((i as f32 / 24_000.0 * 1000.0 * std::f32::consts::TAU).sin() * 20000.0) as i16
            })
            .collect();
        let mut c = Converter::new(24_000, 1, 48_000, 1);
        let o = run(&mut c, &src);
        let crossings = o.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((crossings as i32 - 1000).abs() <= 2, "{crossings}");
        let peak = o.iter().cloned().fold(0.0f32, f32::max);
        assert!(peak > 0.6 && peak <= 0.62, "{peak}");
    }

    #[test]
    fn reset_forgets_the_carried_frame() {
        let mut c = Converter::new(1000, 1, 2000, 1);
        run(&mut c, &[32767; 4]);
        c.reset();
        let o = run(&mut c, &[0, 0]);
        assert!(o.iter().all(|&x| x == 0.0), "{o:?}");
    }

    #[test]
    fn matches_tells_the_source_format() {
        let c = Converter::new(24_000, 1, 48_000, 2);
        assert!(c.matches(24_000, 1));
        assert!(!c.matches(24_000, 2));
        assert!(!c.matches(22_050, 1));
        assert!(c.estimate(24_000) >= 96_000);
    }
}
