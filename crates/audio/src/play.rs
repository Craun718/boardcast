//! A meeting's kept audio played back, for its replay: 16 kHz mono through the computer's output, at the
//! device's own rate and channels. Without an output it keeps time all the same, so the replay runs on.

use crate::SAMPLE_RATE;
use anyhow::{anyhow, Context, Result};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Decoded samples in an anonymous temporary file, paged in as playback accesses them.
pub struct ReplayAudio(memmap2::Mmap);

impl ReplayAudio {
    pub fn read(files: &[(Option<PathBuf>, f64, f64)], directory: &Path) -> Result<(Self, Vec<(f64, f64)>, Vec<f32>)> {
        let mut out = BufWriter::new(tempfile::tempfile_in(directory).context("creating a replay buffer")?);
        let per_ms = f64::from(SAMPLE_RATE) / 1000.0;
        let mut pieces = Vec::with_capacity(files.len());
        let mut first = 0;
        for (path, start, ms) in files {
            let mut samples = 0;
            let mut write_failed = false;
            let decoded = path.as_deref().map(|path| boardcast_keep::read_blocks(path, |block| {
                let result = out.write_all(bytemuck::cast_slice(block));
                write_failed |= result.is_err();
                result.context("buffering replay sound")?;
                samples += block.len();
                Ok(())
            }));
            if !matches!(decoded, Some(Ok(()))) {
                if let Some(Err(error)) = decoded {
                    if write_failed {
                        return Err(error);
                    }
                    eprintln!("a piece of the meeting's sound could not be read: {error:#}");
                }
                // An unreadable piece keeps its time. A hole in the file reads as PCM zeros.
                samples = (ms * per_ms) as usize;
                out.flush()?;
                out.get_ref().set_len(first)?;
                let end = (samples as u64).checked_mul(size_of::<f32>() as u64)
                    .and_then(|bytes| first.checked_add(bytes))
                    .context("replay buffer is too large")?;
                out.get_ref().set_len(end)?;
                out.seek(SeekFrom::Start(end))?;
            }
            first += samples as u64 * size_of::<f32>() as u64;
            pieces.push((*start, samples as f64 / per_ms));
        }
        out.flush()?;
        if first == 0 {
            return Err(anyhow!("the meeting's sound is empty"));
        }
        let mut file = out.into_inner()?;
        file.rewind()?;
        const STRETCHES: usize = 1200;
        let count = usize::try_from(first / size_of::<f32>() as u64).context("replay sample count is too large")?;
        let size = count.div_ceil(STRETCHES);
        let mut peaks = vec![0.0_f32; count.div_ceil(size)];
        let mut reader = BufReader::new(&file);
        let mut block = [0.0_f32; 4096];
        let mut at = 0;
        while at < count {
            let n = (count - at).min(block.len());
            reader.read_exact(bytemuck::cast_slice_mut(&mut block[..n]))?;
            for (offset, sample) in block[..n].iter().enumerate() {
                let peak = &mut peaks[(at + offset) / size];
                *peak = peak.max(sample.abs());
            }
            at += n;
        }
        let loudest = peaks.iter().copied().fold(0.0, f32::max).max(1e-4);
        for peak in &mut peaks {
            *peak = (*peak / loudest).sqrt();
        }
        // SAFETY: this anonymous temporary file is owned here. No writable handle is
        // shared and no further write or resize takes place after the read-only mapping.
        let samples = unsafe { memmap2::MmapOptions::new().map(&file) }?;
        Ok((Self(samples), pieces, peaks))
    }

    fn samples(&self) -> &[f32] {
        bytemuck::cast_slice(&self.0)
    }
}

/// Where playback is, in seconds, shared with the output's thread as the bits of an f64.
#[derive(Clone, Default)]
struct Shared {
    at: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
}

impl Shared {
    fn get(&self) -> f64 {
        f64::from_bits(self.at.load(Ordering::Relaxed))
    }

    fn set(&self, seconds: f64) {
        self.at.store(seconds.to_bits(), Ordering::Relaxed);
    }
}

pub struct Player {
    shared: Shared,
    seconds: f64,
    /// The output, while there is one; it stops when this goes.
    _stream: Option<cpal::Stream>,
    /// Without an output, the time playing went on from, and where it was then.
    clock: Option<(Instant, f64)>,
}

impl Player {
    /// Ready to play `samples` from the start, paused.
    pub fn new(samples: ReplayAudio) -> Self {
        let seconds = samples.samples().len() as f64 / f64::from(SAMPLE_RATE);
        let shared = Shared::default();
        let stream = match open(samples, shared.clone()) {
            Ok(stream) => Some(stream),
            Err(e) => {
                eprintln!("no sound for the replay, which keeps time without it: {e:#}");
                None
            }
        };
        Self { shared, seconds, _stream: stream, clock: None }
    }

    /// Whether the sound is heard, or only its time kept.
    pub fn audible(&self) -> bool {
        self._stream.is_some()
    }

    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    /// Where playback is, in seconds; it stops at the end.
    pub fn at(&self) -> f64 {
        let at = match self.clock {
            Some((since, from)) if self._stream.is_none() => from + since.elapsed().as_secs_f64(),
            _ => self.shared.get(),
        };
        at.min(self.seconds)
    }

    pub fn play(&mut self) {
        if self.at() >= self.seconds {
            self.seek(0.0);
        }
        if self._stream.is_none() {
            self.clock = Some((Instant::now(), self.shared.get()));
        }
        self.shared.playing.store(true, Ordering::Relaxed);
    }

    pub fn pause(&mut self) {
        let at = self.at();
        self.shared.playing.store(false, Ordering::Relaxed);
        self.shared.set(at);
        self.clock = None;
    }

    pub fn seek(&mut self, seconds: f64) {
        let seconds = seconds.clamp(0.0, self.seconds);
        self.shared.set(seconds);
        if self.clock.is_some() {
            self.clock = Some((Instant::now(), seconds));
        }
    }
}

/// The output stream, reading the samples at `shared`'s place while it says to play.
fn open(samples: ReplayAudio, shared: Shared) -> Result<cpal::Stream> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = host.default_output_device().context("no sound output")?;
    let supported = device.default_output_config()?;
    let channels = usize::from(supported.channels());
    let rate = f64::from(supported.sample_rate());
    let step = f64::from(SAMPLE_RATE) / rate;
    let config = supported.config();
    // The next value for the device, the samples read in between, and the place moved on.
    let next = move || -> f32 {
        if !shared.playing.load(Ordering::Relaxed) {
            return 0.0;
        }
        let at = shared.get() * f64::from(SAMPLE_RATE);
        let i = at.floor() as usize;
        let k = (at - at.floor()) as f32;
        let samples = samples.samples();
        let value = match (samples.get(i), samples.get(i + 1)) {
            (Some(a), Some(b)) => a + (b - a) * k,
            (Some(a), None) => *a,
            _ => {
                shared.playing.store(false, Ordering::Relaxed);
                0.0
            }
        };
        shared.set((at + step) / f64::from(SAMPLE_RATE));
        value
    };
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => build::<f32>(&device, config, channels, next)?,
        cpal::SampleFormat::I16 => build::<i16>(&device, config, channels, next)?,
        cpal::SampleFormat::I32 => build::<i32>(&device, config, channels, next)?,
        other => return Err(anyhow!("unsupported sample format {other:?}")),
    };
    stream.play()?;
    Ok(stream)
}

fn build<T>(device: &cpal::Device, config: cpal::StreamConfig, channels: usize, next: impl Fn() -> f32 + Send + 'static) -> Result<cpal::Stream>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    use cpal::traits::DeviceTrait;
    Ok(device.build_output_stream::<T, _, _>(
        config,
        move |data, _| {
            for frame in data.chunks_mut(channels) {
                frame.fill(T::from_sample(next().clamp(-1.0, 1.0)));
            }
        },
        |e: cpal::Error| eprintln!("replay sound: {e}"),
        None,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_buffer_matches_kept_audio_and_retains_missing_piece_timing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recording.opus");
        let mut keeper = boardcast_keep::Keeper::create(&path).unwrap();
        let tone: Vec<_> = (0..3200).map(|sample| (sample as f32 * 0.1).sin() * 0.3).collect();
        keeper.write(&tone).unwrap();
        let seconds = keeper.finish().unwrap();
        let files = [(None, 1000.0, 50.0), (Some(path), 1200.0, seconds * 1000.0)];
        let (audio, pieces, peaks) = ReplayAudio::read(&files, dir.path()).unwrap();
        let (expected, expected_pieces) = boardcast_keep::read_pieces(&files);
        assert_eq!(audio.samples(), expected);
        assert_eq!(audio.samples().len(), 4000);
        assert_eq!(pieces, expected_pieces);
        assert!(peaks.first().is_some_and(|&peak| peak == 0.0));
        assert!(peaks.contains(&1.0));
    }

    #[test]
    fn without_sound_the_player_keeps_time() {
        let mut player = Player { shared: Shared::default(), seconds: 10.0, _stream: None, clock: None };
        assert_eq!(player.at(), 0.0);
        player.seek(4.0);
        assert_eq!(player.at(), 4.0);
        player.play();
        std::thread::sleep(std::time::Duration::from_millis(60));
        let at = player.at();
        assert!(at > 4.04 && at < 4.5, "{at}");
        player.pause();
        let held = player.at();
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(player.at(), held, "paused, it holds");
        player.seek(99.0);
        assert_eq!(player.at(), 10.0, "never past the end");
    }
}
