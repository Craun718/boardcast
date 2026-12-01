//! A meeting's kept audio played back, for its replay: 16 kHz mono through the computer's output, at the
//! device's own rate and channels. Faster or slower, voices keep their pitch (see `stretch`). Without an output it
//! keeps time all the same, so the replay runs on.

use crate::stretch::Stretch;
use crate::SAMPLE_RATE;
use anyhow::{anyhow, Context, Result};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Where playback is, in seconds, shared with the output's thread as the bits of an f64.
#[derive(Clone)]
struct Shared {
    at: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    /// How fast it plays, as the bits of an f64: 1 as it was said.
    speed: Arc<AtomicU64>,
    /// A place to play from, in seconds, for the output's thread to take up: NaN when there is none.
    jump: Arc<AtomicU64>,
}

impl Default for Shared {
    fn default() -> Self {
        Self { at: Arc::default(), playing: Arc::default(), speed: Arc::new(AtomicU64::new(1f64.to_bits())), jump: Arc::new(AtomicU64::new(f64::NAN.to_bits())) }
    }
}

impl Shared {
    fn get(&self) -> f64 {
        f64::from_bits(self.at.load(Ordering::Relaxed))
    }

    fn set(&self, seconds: f64) {
        self.at.store(seconds.to_bits(), Ordering::Relaxed);
    }

    fn speed(&self) -> f64 {
        f64::from_bits(self.speed.load(Ordering::Relaxed))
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
    pub fn new(samples: Vec<f32>) -> Self {
        Self::shared(Arc::new(samples))
    }

    /// Ready to play samples shared with something else, as an import shares the recording it hears.
    pub fn shared(samples: Arc<Vec<f32>>) -> Self {
        let seconds = samples.len() as f64 / f64::from(SAMPLE_RATE);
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
            Some((since, from)) if self._stream.is_none() => from + since.elapsed().as_secs_f64() * self.shared.speed(),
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

    /// Play faster or slower, from where it is, without a break: 2 is twice as fast, up to 32. Voices keep their
    /// pitch.
    pub fn set_speed(&mut self, speed: f64) {
        let at = self.at();
        self.shared.speed.store(speed.clamp(0.25, 32.0).to_bits(), Ordering::Relaxed);
        if self.clock.is_some() {
            self.clock = Some((Instant::now(), at));
        }
    }

    pub fn speed(&self) -> f64 {
        self.shared.speed()
    }

    pub fn seek(&mut self, seconds: f64) {
        let seconds = seconds.clamp(0.0, self.seconds);
        self.shared.set(seconds);
        self.shared.jump.store(seconds.to_bits(), Ordering::Relaxed);
        if self.clock.is_some() {
            self.clock = Some((Instant::now(), seconds));
        }
    }
}

/// The output stream, reading the samples at `shared`'s place while it says to play.
fn open(samples: Arc<Vec<f32>>, shared: Shared) -> Result<cpal::Stream> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    // The iPad's default session is muted by the Ring/Silent switch: a replay plays as listening would.
    #[cfg(target_os = "ios")]
    if let Err(e) = crate::listen::record_session() {
        eprintln!("replay sound: {e:#}");
    }
    let host = cpal::default_host();
    let device = host.default_output_device().context("no sound output")?;
    let supported = device.default_output_config()?;
    let channels = usize::from(supported.channels());
    let rate = f64::from(supported.sample_rate());
    let step = f64::from(SAMPLE_RATE) / rate;
    let config = supported.config();
    // The recording stretched to the speed asked for, at 16 kHz, then read at the device's rate between two of
    // its samples.
    let mut stretch = Stretch::new();
    let (mut before, mut after, mut between) = (0.0f32, 0.0f32, 1.0f64);
    let rate16 = f64::from(SAMPLE_RATE);
    let mut next = move || -> f32 {
        if !shared.playing.load(Ordering::Relaxed) {
            return 0.0;
        }
        let jump = f64::from_bits(shared.jump.swap(f64::NAN.to_bits(), Ordering::Relaxed));
        if !jump.is_nan() {
            stretch.seek(jump * rate16);
            (before, after, between) = (0.0, 0.0, 1.0);
        }
        if stretch.position() >= samples.len() as f64 {
            shared.playing.store(false, Ordering::Relaxed);
            shared.set(samples.len() as f64 / rate16);
            return 0.0;
        }
        between += step;
        while between >= 1.0 {
            before = after;
            after = stretch.next(&samples, shared.speed());
            between -= 1.0;
        }
        shared.set(stretch.position() / rate16);
        before + (after - before) * between as f32
    };
    let on_error = |e: cpal::Error| eprintln!("replay sound: {e}");
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => {
            device.build_output_stream::<f32, _, _>(
                config,
                move |data: &mut [f32], _| {
                    for frame in data.chunks_mut(channels) {
                        let v = next();
                        frame.fill(v);
                    }
                },
                on_error,
                None,
            )?
        }
        cpal::SampleFormat::I16 => {
            device.build_output_stream::<i16, _, _>(
                config,
                move |data: &mut [i16], _| {
                    for frame in data.chunks_mut(channels) {
                        let v = next();
                        frame.fill((v.clamp(-1.0, 1.0) * 32767.0) as i16);
                    }
                },
                on_error,
                None,
            )?
        }
        other => return Err(anyhow!("unsupported sample format {other:?}")),
    };
    stream.play()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // Twice as fast, the time kept runs twice as fast.
        player.seek(1.0);
        player.set_speed(2.0);
        player.play();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let at = player.at();
        assert!(at > 1.18 && at < 1.6, "{at}");
        assert_eq!(player.speed(), 2.0);
    }
}
