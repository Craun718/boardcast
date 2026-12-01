//! Sound played faster or slower with its pitch kept, for replays: voices sound like themselves at 0.5× and at 16×.
//!
//! WSOLA (waveform-similarity overlap-add): short windowed grains of the recording are laid down at a steady
//! output step while the place they are read from moves on at the speed asked for. Each grain is taken from
//! wherever near its nominal place best continues the grain before it, so the waves join without clicks or
//! echoes. At 1× the grains join back into the recording exactly. The speed can change at every grain, so a
//! replay that speeds up or waits stays continuous; at 16× one grain in sixteen is heard, a quick skim of the
//! words.
//!
//! Works on 16 kHz mono samples and gives 16 kHz mono samples, one at a time, without allocating, so it can run in
//! the output's own thread.

/// A grain, in samples: 32 ms at 16 kHz, long enough for a low voice's period, short enough not to smear words.
pub const GRAIN: usize = 512;
/// Grains overlap by half: a new one every this many samples of output.
pub const HOP: usize = GRAIN / 2;
/// How far from its nominal place a grain may be taken, either way: 10 ms, a period of a voice down to 50 Hz.
const TOLERANCE: usize = 160;

pub struct Stretch {
    /// The Hann window: overlapped by half, its halves add up to exactly one.
    window: Vec<f32>,
    /// Grains laid down and not yet given out.
    acc: Vec<f32>,
    /// The output being given out, and how far into it.
    ready: Vec<f32>,
    read: usize,
    /// Where the next grain is nominally read from, in samples of the recording.
    pos: f64,
    /// Where the grain given out now was read from, and the speed it was read at: output sample `i` of it plays
    /// the recording at `block_pos + i * block_rate`.
    block_pos: f64,
    block_rate: f64,
    /// Where the last grain was really taken from: the next one should continue it.
    prev: Option<usize>,
}

impl Default for Stretch {
    fn default() -> Self {
        Self::new()
    }
}

impl Stretch {
    pub fn new() -> Self {
        let window = (0..GRAIN).map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / GRAIN as f64).cos()) as f32).collect();
        Self { window, acc: vec![0.0; GRAIN], ready: vec![0.0; HOP], read: HOP, pos: 0.0, block_pos: 0.0, block_rate: 0.0, prev: None }
    }

    /// Play from `at`, in samples of the recording. The sound fades in over half a grain.
    pub fn seek(&mut self, at: f64) {
        self.acc.fill(0.0);
        self.read = HOP;
        self.pos = at.max(0.0);
        self.block_pos = self.pos;
        self.block_rate = 0.0;
        self.prev = None;
    }

    /// The place in the recording, in samples, of the next sample given out.
    pub fn position(&self) -> f64 {
        self.block_pos + self.read as f64 * self.block_rate
    }

    /// The next sample of `src` played at `rate` times its speed.
    pub fn next(&mut self, src: &[f32], rate: f64) -> f32 {
        if self.read >= HOP {
            self.grain(src, rate);
        }
        let v = self.ready[self.read];
        self.read += 1;
        v
    }

    /// Fill `out` with `src` played at `rate`.
    pub fn fill(&mut self, src: &[f32], rate: f64, out: &mut [f32]) {
        for v in out {
            *v = self.next(src, rate);
        }
    }

    /// Lay down the next grain and make the next stretch of output ready.
    fn grain(&mut self, src: &[f32], rate: f64) {
        let rate = rate.max(0.0);
        let nominal = self.pos.round() as usize;
        let start = match self.prev {
            Some(prev) => best_match(src, prev + HOP, nominal),
            None => nominal,
        };
        for (i, (a, w)) in self.acc.iter_mut().zip(&self.window).enumerate() {
            *a += w * src.get(start + i).copied().unwrap_or(0.0);
        }
        self.ready.copy_from_slice(&self.acc[..HOP]);
        self.acc.copy_within(HOP.., 0);
        self.acc[GRAIN - HOP..].fill(0.0);
        self.read = 0;
        self.block_pos = self.pos;
        self.block_rate = rate;
        self.prev = Some(start);
        self.pos += HOP as f64 * rate;
    }
}

/// Where near `nominal` a grain best continues the one before, whose natural continuation starts at `natural`: the
/// start whose first half is most like the natural continuation's, by normalised correlation. The natural
/// continuation itself wins whenever it is in reach and nothing is strictly better, so 1× gives the recording back.
fn best_match(src: &[f32], natural: usize, nominal: usize) -> usize {
    let reference = |i: usize| src.get(natural + i).copied().unwrap_or(0.0);
    let ref_energy: f32 = (0..HOP).map(|i| reference(i) * reference(i)).sum();
    if ref_energy < 1e-9 {
        // Silence to continue: nothing to match, the nominal place it is.
        return nominal;
    }
    let lo = nominal.saturating_sub(TOLERANCE);
    let hi = nominal + TOLERANCE;
    let score = |s: usize| -> f32 {
        let (mut dot, mut energy) = (0.0f32, 0.0f32);
        // Every other sample is enough to tell the waves apart, at half the work.
        for i in (0..HOP).step_by(2) {
            let x = src.get(s + i).copied().unwrap_or(0.0);
            dot += x * reference(i);
            energy += x * x;
        }
        if energy < 1e-9 {
            f32::MIN
        } else {
            dot / energy.sqrt()
        }
    };
    let (mut best, mut best_score) = if (lo..=hi).contains(&natural) { (natural, score(natural)) } else { (nominal, f32::MIN) };
    for s in lo..=hi {
        let sc = score(s);
        if sc > best_score + best_score.abs() * 1e-5 {
            (best, best_score) = (s, sc);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 16_000.0;

    fn sine(freq: f64, seconds: f64) -> Vec<f32> {
        (0..(seconds * RATE) as usize).map(|i| (0.5 * (std::f64::consts::TAU * freq * i as f64 / RATE).sin()) as f32).collect()
    }

    /// Played at `rate` until the recording is used up: the output.
    fn play(src: &[f32], rate: f64) -> Vec<f32> {
        let mut s = Stretch::new();
        let mut out = vec![];
        while s.position() < src.len() as f64 {
            out.push(s.next(src, rate));
        }
        out
    }

    /// The frequency of a steady tone, by counting its upward zero crossings.
    fn frequency(x: &[f32]) -> f64 {
        let ups = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f64 / (x.len() as f64 / RATE)
    }

    #[test]
    fn the_length_follows_the_speed() {
        let src = sine(440.0, 8.0);
        for rate in [0.5, 1.0, 2.0, 4.0, 8.0, 16.0] {
            let out = play(&src, rate);
            let want = src.len() as f64 / rate;
            assert!((out.len() as f64 - want).abs() <= HOP as f64 + 1.0, "{rate}x: {} samples, {want} wanted", out.len());
        }
    }

    #[test]
    fn the_pitch_stays() {
        let src = sine(440.0, 8.0);
        for rate in [0.5, 2.0, 8.0, 16.0] {
            let out = play(&src, rate);
            // Past the fade-in.
            let f = frequency(&out[GRAIN..out.len() - GRAIN]);
            assert!((f - 440.0).abs() < 440.0 * 0.03, "{rate}x: {f:.1} Hz");
        }
        // A low voice too.
        let low = sine(110.0, 8.0);
        let f = frequency(&play(&low, 4.0)[GRAIN..]);
        assert!((f - 110.0).abs() < 110.0 * 0.04, "{f:.1} Hz");
    }

    #[test]
    fn at_1x_the_recording_comes_back() {
        let src: Vec<f32> = sine(440.0, 1.0).iter().zip(sine(173.0, 1.0)).map(|(a, b)| a * 0.6 + b * 0.4).collect();
        let out = play(&src, 1.0);
        // After the first half grain, which fades in, every sample is the recording's own.
        let worst = out[HOP..].iter().zip(&src[HOP..]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-5, "{worst}");
    }

    #[test]
    fn changing_speed_stays_continuous() {
        let src = sine(440.0, 40.0);
        let mut s = Stretch::new();
        let mut out = vec![];
        let mut rate = 1.0;
        for k in 0..400 {
            // A new speed every 1000 samples, up and down, as an importing replay's pace does.
            if k % 4 == 0 {
                rate = [1.0, 4.0, 16.0, 2.0, 8.0, 0.5][(k / 4) % 6];
            }
            for _ in 0..250 {
                out.push(s.next(&src, rate));
            }
        }
        // No click: from one sample to the next a 440 Hz sine at 0.5 moves at most 0.5 * 2π * 440 / 16000 ≈ 0.086.
        let jump = out[HOP..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(jump < 0.1, "{jump}");
        let f = frequency(&out[GRAIN..]);
        assert!((f - 440.0).abs() < 440.0 * 0.03, "{f:.1} Hz");
    }

    #[test]
    fn the_position_maps_output_to_the_recording() {
        let src = sine(440.0, 20.0);
        let mut s = Stretch::new();
        s.seek(16_000.0 * 3.0);
        assert_eq!(s.position(), 48_000.0);
        // One second of output at 4x is four seconds of the recording.
        let mut out = vec![0.0; 16_000];
        s.fill(&src, 4.0, &mut out);
        assert!((s.position() - 16_000.0 * 7.0).abs() < 1.0, "{}", s.position());
        // Then half a second at 8x: four more, less the end of the grain begun at 4x.
        let mut out = vec![0.0; 8_000];
        s.fill(&src, 8.0, &mut out);
        assert!((s.position() - 16_000.0 * 11.0).abs() <= HOP as f64 * 4.0, "{}", s.position());
        // Every sample moves the position on by the speed of its grain: nothing is skipped or counted twice.
        let mut last = s.position();
        for k in 0..5_000 {
            let rate = if k < 2_500 { 16.0 } else { 0.5 };
            s.next(&src, rate);
            let step = s.position() - last;
            assert!(step > 0.0 && step <= 16.0 + 1e-9, "{step}");
            last = s.position();
        }
        // Each grain is read near where the position says: the sound heard is the sound placed.
        let mut tagged = vec![0.0f32; 16_000 * 20];
        for (i, v) in tagged.iter_mut().enumerate() {
            *v = (i / 1600) as f32 / 200.0;
        }
        let mut s = Stretch::new();
        s.seek(16_000.0);
        let mut last = 0.0;
        for _ in 0..16_000 {
            last = s.next(&tagged, 8.0);
        }
        // The level is a staircase of 0.1 s steps: what is heard now is within a step or two of the position.
        let heard = f64::from(last) * 200.0 * 1600.0;
        assert!((heard - s.position()).abs() < 3.0 * 1600.0, "heard {heard}, position {}", s.position());
    }

    /// The pitch of the voiced 40 ms stretches of speech, by autocorrelation between 60 and 400 Hz: the quartiles
    /// and the median, and how many stretches were voiced.
    fn pitch_range(x: &[f32]) -> String {
        let (frame, hop) = (640, 320);
        let mut pitches = vec![];
        let loud = x.chunks(frame).map(|c| c.iter().map(|v| v * v).sum::<f32>()).fold(0.0f32, f32::max);
        for start in (0..x.len().saturating_sub(frame + 400)).step_by(hop) {
            let f = &x[start..start + frame];
            let energy: f32 = f.iter().map(|v| v * v).sum();
            if energy < loud * 0.05 {
                continue;
            }
            let (mut best, mut lag) = (0.0f32, 0);
            for l in 40..=266 {
                let g = &x[start + l..start + l + frame];
                let dot: f32 = f.iter().zip(g).map(|(a, b)| a * b).sum();
                let e2: f32 = g.iter().map(|v| v * v).sum();
                let r = dot / (energy * e2).sqrt().max(1e-9);
                if r > best {
                    (best, lag) = (r, l);
                }
            }
            if best > 0.6 {
                pitches.push(RATE / lag as f64);
            }
        }
        pitches.sort_by(f64::total_cmp);
        let q = |p: f64| pitches.get(((pitches.len() as f64 - 1.0) * p) as usize).copied().unwrap_or(0.0);
        format!("{:.0}/{:.0}/{:.0} Hz over {} voiced stretches", q(0.25), q(0.5), q(0.75), pitches.len())
    }

    /// A recording stretched to WAV files, to listen to or measure: ALCYO_STRETCH_IN=<recording>
    /// ALCYO_STRETCH_OUT=<folder> cargo test -p alcyo-audio --lib stretch -- --ignored
    #[test]
    #[ignore]
    fn write_stretched_recordings() {
        let (Ok(input), Ok(folder)) = (std::env::var("ALCYO_STRETCH_IN"), std::env::var("ALCYO_STRETCH_OUT")) else { return };
        let src = crate::file::decode(std::path::Path::new(&input)).unwrap().samples;
        println!("recording: voice pitch {}", pitch_range(&src));
        // Read faster as a tape would, for comparison: the pitch goes up with the speed.
        let tape: Vec<f32> = src.iter().step_by(2).copied().collect();
        println!("tape at 2x: voice pitch {}", pitch_range(&tape));
        for rate in [0.5, 1.0, 2.0, 4.0, 8.0, 16.0] {
            let started = std::time::Instant::now();
            let out = play(&src, rate);
            let took = started.elapsed().as_secs_f64();
            println!("{rate}x: voice pitch {}", pitch_range(&out));
            let path = std::path::Path::new(&folder).join(format!("stretch-{rate}x.wav"));
            let mut bytes = Vec::with_capacity(44 + out.len() * 2);
            let data = (out.len() * 2) as u32;
            bytes.extend(b"RIFF");
            bytes.extend((36 + data).to_le_bytes());
            bytes.extend(b"WAVEfmt ");
            bytes.extend(16u32.to_le_bytes());
            bytes.extend(1u16.to_le_bytes());
            bytes.extend(1u16.to_le_bytes());
            bytes.extend(16_000u32.to_le_bytes());
            bytes.extend(32_000u32.to_le_bytes());
            bytes.extend(2u16.to_le_bytes());
            bytes.extend(16u16.to_le_bytes());
            bytes.extend(b"data");
            bytes.extend(data.to_le_bytes());
            for v in &out {
                bytes.extend(((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
            }
            std::fs::write(&path, bytes).unwrap();
            println!("{rate}x: {:.2} s from {:.2} s, made in {took:.3} s", out.len() as f64 / RATE, src.len() as f64 / RATE);
        }
    }

    #[test]
    fn a_seek_starts_afresh() {
        let src = sine(440.0, 4.0);
        let mut s = Stretch::new();
        let mut out = vec![0.0; 4_000];
        s.fill(&src, 2.0, &mut out);
        s.seek(0.0);
        assert_eq!(s.position(), 0.0);
        // It fades in from silence, no leftover grain.
        assert_eq!(s.next(&src, 2.0), 0.0);
        // Past the end it is silent.
        s.seek(src.len() as f64 + 10.0);
        assert!((0..1000).all(|_| s.next(&src, 2.0) == 0.0));
    }
}
