//! A recording on disk read as the ear hears: 16 kHz mono. MP3, AAC in MP4 or M4A, WAV, FLAC and Ogg Vorbis
//! through Symphonia, Ogg Opus through the keeper's own reader. A stretch that will not decode is heard as
//! silence of its length and said, so an import can mark it as missing rather than fail.

use crate::SAMPLE_RATE;
use anyhow::{anyhow, bail, Context, Result};
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// The kinds of file an import takes, by extension.
pub const AUDIO_TYPES: &[&str] = &["m4a", "mp4", "aac", "mp3", "wav", "flac", "ogg", "oga", "opus"];

pub fn is_audio(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO_TYPES.contains(&e.to_ascii_lowercase().as_str()))
}

/// A recording read in full.
#[derive(Debug, Default)]
pub struct Decoded {
    /// 16 kHz mono.
    pub samples: Vec<f32>,
    /// Stretches that could not be decoded, in seconds from the start, heard as silence.
    pub gaps: Vec<(f64, f64)>,
}

/// How long a recording is, in seconds, without decoding it, where the file says.
pub fn duration(path: &Path) -> Option<f64> {
    if is_opus(path) {
        return crate::keep::read(path).ok().map(|s| s.len() as f64 / f64::from(SAMPLE_RATE));
    }
    let (format, _) = open(path).ok()?;
    let track = format.default_track()?;
    let rate = track.codec_params.sample_rate?;
    let frames = track.codec_params.n_frames?;
    Some(frames as f64 / f64::from(rate))
}

fn is_opus(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    if ext == "opus" {
        return true;
    }
    // An .ogg may hold Opus or Vorbis: the first page names the codec.
    if ext == "ogg" || ext == "oga" {
        let mut head = [0u8; 64];
        if let Ok(mut f) = File::open(path) {
            use std::io::Read;
            let n = f.read(&mut head).unwrap_or(0);
            return head[..n].windows(8).any(|w| w == b"OpusHead");
        }
    }
    false
}

fn open(path: &Path) -> Result<(Box<dyn symphonia::core::formats::FormatReader>, Hint)> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe().format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default()).context("reading the recording's format")?;
    Ok((probed.format, hint))
}

/// Read a recording whole, as 16 kHz mono.
pub fn decode(path: &Path) -> Result<Decoded> {
    decode_with(path, &mut |_| true)
}

/// Read a recording whole, as 16 kHz mono, saying how far it has got: `progress` hears the share read (0 to 1)
/// every percent or so, where the file says how long it is, and stops the reading by answering false.
///
/// It is brought down to 16 kHz a stretch at a time as it is read, so half an hour of 48 kHz sound never sits in
/// memory at its own rate (a third of a gigabyte) beside what it becomes.
pub fn decode_with(path: &Path, progress: &mut dyn FnMut(f64) -> bool) -> Result<Decoded> {
    if is_opus(path) {
        return Ok(Decoded { samples: crate::keep::read(path)?, gaps: vec![] });
    }
    let (mut format, _) = open(path)?;
    let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or_else(|| anyhow!("no sound in the file"))?;
    let track_id = track.id;
    let rate = track.codec_params.sample_rate.ok_or_else(|| anyhow!("the file does not say its sample rate"))?;
    let expected = track.codec_params.n_frames.map(|n| n as usize);
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).context("this kind of sound cannot be read")?;
    let mut mono = Downsampled::new(rate);
    let mut gaps: Vec<(f64, f64)> = vec![];
    let mut buffer: Option<SampleBuffer<f32>> = None;
    let mut told = 0.0;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(e).context("reading the recording"),
        };
        if packet.track_id() != track_id {
            continue;
        }
        // Frames the file skipped, as where damage made the reader search for the next good one: silence, and
        // missing. Its timestamps say where each packet belongs.
        let at = packet.ts() as usize;
        if at > mono.fed + rate as usize / 10 {
            let from = mono.fed as f64 / f64::from(rate);
            mono.silence(at - mono.fed);
            let to = mono.fed as f64 / f64::from(rate);
            match gaps.last_mut() {
                Some(last) if (last.1 - from).abs() < 0.5 => last.1 = to,
                _ => gaps.push((from, to)),
            }
        }
        match decoder.decode(&packet) {
            Ok(audio) => {
                let spec = *audio.spec();
                let channels = spec.channels.count().max(1);
                let buf = buffer.get_or_insert_with(|| SampleBuffer::new(audio.capacity() as u64, spec));
                if buf.capacity() < audio.capacity() * channels {
                    *buf = SampleBuffer::new(audio.capacity() as u64, spec);
                }
                buf.copy_interleaved_ref(audio);
                mono.extend(buf.samples().chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
            }
            Err(Error::DecodeError(_)) => {
                // A damaged packet: silence its length, and remember where.
                let frames = packet.dur as usize;
                let from = mono.fed as f64 / f64::from(rate);
                mono.silence(frames);
                let to = mono.fed as f64 / f64::from(rate);
                match gaps.last_mut() {
                    Some(last) if (last.1 - from).abs() < 0.5 => last.1 = to,
                    _ => gaps.push((from, to)),
                }
            }
            Err(e) => return Err(e).context("decoding the recording"),
        }
        if let Some(n) = expected.filter(|n| *n > 0) {
            let share = (mono.fed as f64 / n as f64).min(1.0);
            if share - told >= 0.01 {
                told = share;
                if !progress(share) {
                    bail!("stopped");
                }
            }
        }
    }
    let fed = mono.fed;
    let mut samples = mono.finish();
    // Shorter than the file says: what was lost went where the damage began, or at the end.
    if let Some(expected) = expected.filter(|n| *n > fed + rate as usize / 2) {
        let lost = expected - fed;
        let at = gaps.first().map_or(fed, |g| ((g.1 * f64::from(rate)) as usize).min(fed));
        let to_out = |n: usize| (n as u64 * SAMPLE_RATE as u64 / u64::from(rate)) as usize;
        let at_out = to_out(at).min(samples.len());
        samples.splice(at_out..at_out, std::iter::repeat_n(0.0, to_out(lost)));
        let lost_s = lost as f64 / f64::from(rate);
        match gaps.first_mut() {
            Some(first) => {
                first.1 += lost_s;
                for g in gaps.iter_mut().skip(1) {
                    g.0 += lost_s;
                    g.1 += lost_s;
                }
            }
            None => gaps.push((at as f64 / f64::from(rate), at as f64 / f64::from(rate) + lost_s)),
        }
    }
    progress(1.0);
    Ok(Decoded { samples, gaps })
}

/// Sound at a file's own rate, brought down to 16 kHz in whole seconds as it comes: one second of the file is
/// exactly one second at 16 kHz, so the pieces join as the whole would.
struct Downsampled {
    rate: u32,
    /// Not yet brought down: less than a stretch.
    waiting: Vec<f32>,
    out: Vec<f32>,
    /// Samples taken in so far, at the file's rate.
    fed: usize,
}

/// Brought down every this many seconds of sound.
const STRETCH_SECONDS: usize = 10;

impl Downsampled {
    fn new(rate: u32) -> Self {
        Self { rate, waiting: Vec::with_capacity(rate as usize * (STRETCH_SECONDS + 1)), out: vec![], fed: 0 }
    }

    fn extend(&mut self, samples: impl Iterator<Item = f32>) {
        let before = self.waiting.len();
        self.waiting.extend(samples);
        self.fed += self.waiting.len() - before;
        self.bring_down(false);
    }

    fn silence(&mut self, n: usize) {
        // A long stretch of nothing goes a stretch at a time, so it never waits whole.
        let mut left = n;
        while left > 0 {
            let step = left.min(self.rate as usize * STRETCH_SECONDS);
            self.waiting.extend(std::iter::repeat_n(0.0, step));
            self.fed += step;
            left -= step;
            self.bring_down(false);
        }
    }

    fn bring_down(&mut self, all: bool) {
        let second = self.rate as usize;
        if !all && self.waiting.len() < second * STRETCH_SECONDS {
            return;
        }
        let whole = if all { self.waiting.len() } else { self.waiting.len() / second * second };
        if self.rate == SAMPLE_RATE as u32 {
            self.out.extend_from_slice(&self.waiting[..whole]);
        } else {
            self.out.extend(resample(&self.waiting[..whole], self.rate, SAMPLE_RATE as u32));
        }
        // What is left is under a second: moving it to the front is nothing.
        self.waiting.drain(..whole);
    }

    fn finish(mut self) -> Vec<f32> {
        self.bring_down(true);
        self.out
    }
}

/// From one rate to another, averaging over each output sample's span when going down, so higher sounds
/// fold away rather than alias into speech; linear between samples when going up.
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() {
        return input.to_vec();
    }
    let ratio = f64::from(from) / f64::from(to);
    // Counted in whole numbers, so a second at one rate is exactly a second at the other.
    let n = (input.len() as u64 * u64::from(to) / u64::from(from)) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let centre = i as f64 * ratio;
        if ratio > 1.0 {
            let (a, b) = ((centre - ratio / 2.0).max(0.0) as usize, ((centre + ratio / 2.0).ceil() as usize).min(input.len()).max(1));
            let a = a.min(b - 1);
            out.push(input[a..b].iter().sum::<f32>() / (b - a) as f32);
        } else {
            let k = centre.floor() as usize;
            let t = (centre - k as f64) as f32;
            let next = input.get(k + 1).copied().unwrap_or(input[k]);
            out.push(input[k] * (1.0 - t) + next * t);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice-like tone for `seconds`, then `pause` seconds of silence.
    fn said(seconds: f64, pause: f64) -> Vec<f32> {
        let n = (seconds * f64::from(SAMPLE_RATE)) as usize;
        let mut v: Vec<f32> = (0..n).map(|i| (i as f32 * 180.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin() * 0.3).collect();
        v.extend(std::iter::repeat_n(0.0, (pause * f64::from(SAMPLE_RATE)) as usize));
        v
    }

    #[test]
    fn a_voiceprint_is_made_of_whole_stretches_of_the_reading() {
        // Two seconds of silence before the reading and after it, and short pauses between its phrases.
        let mut sample = vec![0.0; SAMPLE_RATE as usize * 2];
        for _ in 0..5 {
            sample.extend(said(2.5, 0.4));
        }
        sample.extend(vec![0.0; SAMPLE_RATE as usize * 2]);
        let got = stretches(&sample);
        let size = (STRETCH * f64::from(SAMPLE_RATE)) as usize;
        // From the first word, end to end, each the sound as it was (pauses in), not loud windows joined up.
        assert_eq!(got[0].start, SAMPLE_RATE as usize * 2);
        assert!(got.windows(2).all(|w| w[0].end == w[1].start), "{got:?}");
        assert!(got.iter().all(|r| r.len() == size || r == got.last().unwrap()), "{got:?}");
        // 14.1 s from the first word to the last: four whole stretches and 2.1 s.
        assert_eq!(got.len(), 5, "{got:?}");
        // Not into the silence after the last word.
        assert_eq!(got.last().unwrap().end, SAMPLE_RATE as usize * 161 / 10, "{got:?}");
    }

    #[test]
    fn a_long_pause_and_a_short_end_make_no_stretch() {
        let mut sample = said(3.0, 6.0);
        sample.extend(said(3.0, 0.0));
        sample.extend(said(0.5, 0.0));
        let got = stretches(&sample);
        // 3 s of voice, two of pause only, 3 s of voice, then half a second: too short to say anything.
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(stretches(&vec![0.0; 48_000]).is_empty());
    }

    #[test]
    fn resampling_keeps_length_and_level() {
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5).collect();
        let down = resample(&tone, 48_000, 16_000);
        assert_eq!(down.len(), 16_000);
        let peak = down.iter().fold(0.0_f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.4 && peak <= 0.5, "{peak}");
        let up = resample(&down, 16_000, 32_000);
        assert_eq!(up.len(), 32_000);
        assert_eq!(resample(&[], 44_100, 16_000), Vec::<f32>::new());
    }

    #[test]
    fn brought_down_a_stretch_at_a_time_it_is_as_long_and_sounds_as_brought_down_whole() {
        for rate in [44_100_u32, 48_000, 22_050, 8_000, 16_000] {
            // 25.3 s of a voice-like tone, given in packets of 1152 as an MP3 gives them, with a gap of silence.
            let tone: Vec<f32> = (0..(rate as f64 * 25.3) as usize).map(|i| (i as f32 * 220.0 * std::f32::consts::TAU / rate as f32).sin() * 0.4).collect();
            let mut stream = Downsampled::new(rate);
            for packet in tone[..rate as usize * 12].chunks(1152) {
                stream.extend(packet.iter().copied());
            }
            stream.silence(rate as usize * 3);
            for packet in tone[rate as usize * 15..].chunks(1152) {
                stream.extend(packet.iter().copied());
            }
            assert_eq!(stream.fed, tone.len());
            let got = stream.finish();
            let mut whole = tone.clone();
            whole[rate as usize * 12..rate as usize * 15].fill(0.0);
            let want = resample(&whole, rate, SAMPLE_RATE as u32);
            assert_eq!(got.len(), want.len(), "{rate}");
            let worst = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max);
            assert!(worst < 0.05, "{rate}: {worst}");
        }
    }

    #[test]
    fn reading_says_how_far_it_has_got_and_can_be_stopped() {
        let dir = std::env::temp_dir().join(format!("alcyo-file-progress-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("十二月 会议 (1).wav");
        let (rate, frames) = (16_000u32, 16_000usize * 4);
        let mut bytes = vec![];
        let data_len = (frames * 2) as u32;
        bytes.extend(b"RIFF");
        bytes.extend((36 + data_len).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * 2).to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(data_len.to_le_bytes());
        for i in 0..frames {
            bytes.extend((((i as f32 * 0.05).sin() * 8000.0) as i16).to_le_bytes());
        }
        std::fs::write(&path, bytes).unwrap();
        let mut seen = vec![];
        let read = decode_with(&path, &mut |share| {
            seen.push(share);
            true
        })
        .unwrap();
        assert_eq!(read.samples.len(), frames);
        assert!(seen.len() > 3 && seen.windows(2).all(|w| w[0] <= w[1]) && *seen.last().unwrap() == 1.0, "{seen:?}");
        assert!(decode_with(&path, &mut |share| share < 0.5).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_wav_is_read_as_16k_mono() {
        let dir = std::env::temp_dir().join(format!("alcyo-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("two.wav");
        // Two seconds of stereo at 8 kHz, 16-bit.
        let (rate, frames) = (8000u32, 16_000usize);
        let mut bytes = vec![];
        let data_len = (frames * 4) as u32;
        bytes.extend(b"RIFF");
        bytes.extend((36 + data_len).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * 4).to_le_bytes());
        bytes.extend(4u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(data_len.to_le_bytes());
        for i in 0..frames {
            let v = ((i as f32 * 0.05).sin() * 8000.0) as i16;
            bytes.extend(v.to_le_bytes());
            bytes.extend(v.to_le_bytes());
        }
        std::fs::write(&path, bytes).unwrap();
        assert!(is_audio(&path));
        assert!((duration(&path).unwrap() - 2.0).abs() < 0.01);
        let d = decode(&path).unwrap();
        assert_eq!(d.samples.len(), 32_000);
        assert!(d.gaps.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}

/// Voiceprints of a sample read aloud, for saving someone's voice (#359): CAM++, the model that tells a
/// meeting's speakers apart.
pub struct Voiceprinter {
    extractor: sherpa_onnx::SpeakerEmbeddingExtractor,
}

/// A sample measured for a voiceprint: an embedding for each stretch of [`STRETCH`] seconds of voice, the
/// seconds of voice, its level in dB below full scale, and its loudness over time from 0 to 1.
#[derive(Clone, Debug, Default)]
pub struct Measured {
    pub prints: Vec<Vec<f32>>,
    pub seconds: f64,
    pub level_db: f32,
    pub envelope: Vec<f32>,
}

/// How long each stretch of a sample is, in seconds.
pub const STRETCH: f64 = 3.0;

impl Voiceprinter {
    /// From the models' `speaker/campplus_zh_en.onnx`; `None` without it.
    pub fn load(models: impl Into<crate::Models>) -> Option<Self> {
        let models: crate::Models = models.into();
        let path = models.file("speaker/campplus_zh_en.onnx");
        if !path.is_file() {
            return None;
        }
        let config = sherpa_onnx::SpeakerEmbeddingExtractorConfig { model: Some(path.to_string_lossy().to_string()), num_threads: 2, ..Default::default() };
        sherpa_onnx::SpeakerEmbeddingExtractor::create(&config).map(|extractor| Self { extractor })
    }

    /// The voiceprint of some speech, at unit length.
    pub fn print(&self, samples: &[f32]) -> Option<Vec<f32>> {
        let stream = self.extractor.create_stream()?;
        stream.accept_waveform(SAMPLE_RATE, samples);
        stream.input_finished();
        if !self.extractor.is_ready(&stream) {
            return None;
        }
        let mut print = self.extractor.compute(&stream)?;
        let length = print.iter().map(|x| x * x).sum::<f32>().sqrt();
        if !length.is_finite() || length == 0.0 {
            return None;
        }
        print.iter_mut().for_each(|x| *x /= length);
        Some(print)
    }

    /// A sample measured: the reading from its first word to its last, in [`stretches`] embedded whole.
    pub fn measure(&self, samples: &[f32]) -> Measured {
        let mut m = measure_level(samples);
        for stretch in stretches(samples) {
            if let Some(p) = self.print(&samples[stretch]) {
                m.prints.push(p);
            }
        }
        m
    }
}

/// The stretches of a sample its voiceprint is made of: [`STRETCH`] seconds each, end to end from the first word
/// to the last, pauses and quiet sounds left in, as a meeting's sentences are when their voiceprints are made. Only
/// the 20 ms windows louder than a tenth of the loudest were once kept, joined up, and those prints were further from
/// the same voice in a meeting: 0.62 against 0.68 at the median in a four-person meeting, 0.74 against 0.78 for one
/// speaker's later sentences (`examples/voiceprint-match.rs`, 2026-11-30). A stretch less than a third voiced, as in
/// a long pause, or shorter than half a stretch says too little.
pub fn stretches(samples: &[f32]) -> Vec<std::ops::Range<usize>> {
    let window = SAMPLE_RATE as usize / 50;
    let rms: Vec<f32> = samples.chunks(window).map(|w| (w.iter().map(|x| x * x).sum::<f32>() / w.len() as f32).sqrt()).collect();
    let loudest = rms.iter().copied().fold(0.0_f32, f32::max);
    let loud: Vec<bool> = rms.iter().map(|r| *r > loudest * 0.1 && *r > 1e-4).collect();
    let (Some(first), Some(last)) = (loud.iter().position(|l| *l), loud.iter().rposition(|l| *l)) else { return vec![] };
    let size = (STRETCH * f64::from(SAMPLE_RATE)) as usize;
    let (from, to) = (first * window, ((last + 1) * window).min(samples.len()));
    (from..to)
        .step_by(size)
        .map(|a| a..(a + size).min(to))
        .filter(|r| {
            let windows = &loud[r.start / window..r.end.div_ceil(window).min(loud.len())];
            r.len() >= size / 2 && windows.iter().filter(|l| **l).count() * 3 >= windows.len()
        })
        .collect()
}

/// From the first 20 ms window louder than a tenth of the loudest to the last, in seconds.
fn spoken_span(samples: &[f32]) -> f64 {
    let window = SAMPLE_RATE as usize / 50;
    let rms: Vec<f32> = samples.chunks(window).map(|w| (w.iter().map(|x| x * x).sum::<f32>() / w.len() as f32).sqrt()).collect();
    let loudest = rms.iter().copied().fold(0.0_f32, f32::max);
    let loud = |r: &f32| *r > loudest * 0.1 && *r > 1e-4;
    match (rms.iter().position(loud), rms.iter().rposition(loud)) {
        (Some(a), Some(b)) => ((b - a + 1) * window) as f64 / f64::from(SAMPLE_RATE),
        _ => 0.0,
    }
}

/// The 20 ms windows of a sample louder than a tenth of its loudest, end to end.
fn voiced(samples: &[f32]) -> Vec<f32> {
    let window = SAMPLE_RATE as usize / 50;
    let rms: Vec<f32> = samples.chunks(window).map(|w| (w.iter().map(|x| x * x).sum::<f32>() / w.len() as f32).sqrt()).collect();
    let loudest = rms.iter().copied().fold(0.0_f32, f32::max);
    samples.chunks(window).zip(&rms).filter(|(_, r)| **r > loudest * 0.1 && **r > 1e-4).flat_map(|(w, _)| w.iter().copied()).collect()
}

/// Seconds of voice, level and loudness over time of a sample, without voiceprints. The seconds run from the
/// first word to the last, pauses between words included, as long as the reading took.
pub fn measure_level(samples: &[f32]) -> Measured {
    let voiced = voiced(samples);
    let seconds = spoken_span(samples);
    let rms = if voiced.is_empty() { 0.0 } else { (voiced.iter().map(|x| x * x).sum::<f32>() / voiced.len() as f32).sqrt() };
    let level_db = if rms > 0.0 { 20.0 * rms.log10() } else { -120.0 };
    let window = SAMPLE_RATE as usize / 10;
    let envelope = samples.chunks(window).map(|w| crate::loudness(w.iter().fold(0.0_f32, |m, x| m.max(x.abs())))).collect();
    Measured { prints: vec![], seconds, level_db, envelope }
}
