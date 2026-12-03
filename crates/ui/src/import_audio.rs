//! A new meeting from a recording (round 8, feature 3): the recording read, kept as the meeting's sound, and
//! heard as fast as the recognizer goes, on a thread of its own. The window takes its sentences as it takes
//! the microphone's: who said it, names put right, the line added. Drawing while importing, lines reach the board
//! model as a fast replay reaches them, at a speed that follows what the model and the recognizer keep up with.
//!
//! A stretch that cannot be read or heard becomes a "Missing 11:48–13:45" line that can be tried again.

use crate::pipeline::{ear_for, Speech};
use alcyo_audio::{file, Models, Sentence};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread;

/// What to do with the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A fast replay: lines go to the board model as the replay reaches them.
    DrawWhileImporting,
    /// Transcribe now; draw when the meeting is opened.
    DrawLater,
    /// Words and speakers, no board.
    TranscriptOnly,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::DrawWhileImporting => "draw",
            Self::DrawLater => "later",
            Self::TranscriptOnly => "transcript",
        }
    }

    #[cfg(test)]
    pub fn from_name(name: &str) -> Self {
        match name {
            "later" => Self::DrawLater,
            "transcript" => Self::TranscriptOnly,
            _ => Self::DrawWhileImporting,
        }
    }
}

/// The speeds to choose from while drawing.
pub const SPEEDS: [f64; 3] = [4.0, 8.0, 16.0];
/// Drawing starts at this speed.
pub const DEFAULT_SPEED: f64 = 8.0;
/// How many times real time a recording is heard, about: telling speakers apart bounds it (3.2× measured on a busy
/// desktop, 9.4× without), Apple's recognizer less. Only for the estimates; the progress shows the real rate.
pub const PACK_SPEED: f64 = 4.0;
pub const APPLE_SPEED: f64 = 2.0;
/// Seconds a board model takes for a line, about, to estimate drawing time: a line every this many seconds
/// of a meeting, as people speak.
const LINE_EVERY: f64 = 6.0;
/// Tokens a remote model reads and writes for a line, about.
pub const TOKENS_PER_LINE: f64 = 2500.0;
/// The recording is heard in stretches this long: one that fails is missing, the rest goes on.
pub const CHUNK_SECONDS: f64 = 30.0;

/// Seconds a board model takes to draw a line, about: a remote one, and one on this device.
pub const REMOTE_LINE_SECONDS: f64 = 1.5;
pub const LOCAL_LINE_SECONDS: f64 = 3.0;

/// The speed an importing replay can expect to keep, as every label says it: the speed chosen at most, held to
/// how fast the recording is heard and how fast the board model draws its lines. A whole number, never under 1×.
pub fn expected_speed(chosen: f64, hearing_speed: f64, line_seconds: f64) -> f64 {
    let drawing = LINE_EVERY / line_seconds.max(0.1);
    chosen.min(hearing_speed).min(drawing).floor().max(1.0)
}

/// A speed as the labels write it: "4", or "0.6" under 2×.
pub fn speed_label(speed: f64) -> String {
    if speed < 1.95 {
        format!("{:.1}", (speed * 10.0).round() / 10.0).trim_end_matches(".0").to_string()
    } else {
        format!("{:.0}", speed)
    }
}

/// How fast the importing replay really goes, measured over the last few seconds: nothing until it has moved
/// for long enough to tell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meter {
    /// (seconds that went by, seconds of the recording replayed), newest last.
    steps: Vec<(f64, f64)>,
}

/// The meter looks back this many seconds.
const METER_WINDOW: f64 = 3.0;

impl Meter {
    pub fn step(&mut self, dt: f64, advanced: f64) {
        self.steps.push((dt, advanced));
        let mut kept = 0.0;
        let mut from = self.steps.len();
        while from > 0 && kept < METER_WINDOW {
            from -= 1;
            kept += self.steps[from].0;
        }
        self.steps.drain(..from);
    }

    /// Times real time, once there is a second or more to go by and the replay has moved.
    pub fn speed(&self) -> Option<f64> {
        let (time, moved) = self.steps.iter().fold((0.0, 0.0), |(t, m), (dt, a)| (t + dt, m + a));
        (time >= 1.0 && moved > 0.0).then(|| moved / time)
    }
}

/// About how long an import takes, in seconds; `speed` is the expected speed of an importing replay.
pub fn estimate(seconds: f64, mode: Mode, speed: f64, hearing_speed: f64) -> f64 {
    let heard = seconds / hearing_speed.max(0.1);
    match mode {
        Mode::DrawWhileImporting => (seconds / speed.max(1.0)).max(heard),
        Mode::DrawLater | Mode::TranscriptOnly => heard,
    }
}

/// About how many lines a meeting this long has, for a remote model's cost.
pub fn lines_in(seconds: f64) -> usize {
    (seconds / LINE_EVERY).ceil() as usize
}

/// One meeting to make: its title and the recordings in it, each `(index of the file, where it starts in the
/// meeting in seconds)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub title: String,
    pub parts: Vec<(usize, f64)>,
    pub seconds: f64,
}

/// The title of a recording: its file name without the extension.
pub fn title_of(name: &str) -> String {
    let stem = std::path::Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    stem.to_string()
}

/// Meetings for the recordings chosen, `(file name, seconds)` each: a meeting each, or one with every recording
/// one after another, in the order chosen.
pub fn plan(files: &[(String, f64)], join: bool) -> Vec<Plan> {
    if join && files.len() > 1 {
        let mut at = 0.0;
        let parts = files
            .iter()
            .enumerate()
            .map(|(i, (_, s))| {
                let part = (i, at);
                at += s;
                part
            })
            .collect();
        return vec![Plan { title: title_of(&files[0].0), parts, seconds: at }];
    }
    files.iter().enumerate().map(|(i, (name, s))| Plan { title: title_of(name), parts: vec![(i, 0.0)], seconds: *s }).collect()
}

/// The stretches a recording is heard in, `(from, to)` in samples.
pub fn chunks(len: usize, chunk: usize) -> Vec<(usize, usize)> {
    let chunk = chunk.max(1);
    (0..len).step_by(chunk).map(|a| (a, (a + chunk).min(len))).collect()
}

/// A time in a recording as the transcript writes it: 11:48, or 1:02:03.
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// The stretch a missing line covers: "11:48–13:45".
pub fn span(from: f64, to: f64) -> String {
    format!("{}–{}", clock(from), clock(to))
}

/// Stretches missing, joined where they touch or nearly.
pub fn join_gaps(mut gaps: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = vec![];
    for (a, b) in gaps {
        match out.last_mut() {
            Some(last) if a <= last.1 + 1.0 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// How fast the importing replay goes. The speed chosen is the most; it comes down when the board model has
/// lines waiting or the recognizer is not far enough ahead, and goes back up as they catch up.
#[derive(Clone, Debug, PartialEq)]
pub struct Pace {
    pub chosen: f64,
    pub effective: f64,
    /// Seconds since the speed last changed.
    since: f64,
}

/// More lines than this waiting for the board model slow the replay.
pub const BACKLOG: usize = 3;
/// The recognizer this many seconds of the recording ahead of the replay is enough.
pub const LEAD: f64 = 10.0;
/// The speed changes at most this often, in seconds, so it does not flicker.
const SETTLE: f64 = 1.5;

impl Pace {
    pub fn new(chosen: f64) -> Self {
        Self { chosen, effective: chosen, since: 0.0 }
    }

    pub fn choose(&mut self, chosen: f64) {
        self.chosen = chosen;
        self.effective = self.effective.min(chosen).max(1.0);
        if self.effective < chosen && self.since > SETTLE {
            self.effective = chosen;
        }
        self.since = 0.0;
    }

    /// Whether it goes slower than chosen now.
    #[cfg(test)]
    pub fn is_auto(&self) -> bool {
        self.effective + 0.01 < self.chosen
    }

    /// `dt` seconds went by; `waiting` lines wait for the board model, and the recognizer is `lead` seconds of
    /// the recording ahead of the replay (or done). Gives the speed to go at now.
    pub fn update(&mut self, dt: f64, waiting: usize, lead: f64, heard_all: bool) -> f64 {
        self.since += dt;
        // Never past what was heard: the replay waits for the recognizer.
        if !heard_all && lead <= 0.5 {
            return 0.0;
        }
        if self.since < SETTLE {
            return self.effective;
        }
        let behind = waiting > BACKLOG || (!heard_all && lead < LEAD / 2.0);
        let caught_up = waiting <= 1 && (heard_all || lead >= LEAD);
        let before = self.effective;
        if behind {
            self.effective = (self.effective * 0.7).max(1.0);
        } else if caught_up {
            self.effective = (self.effective * 1.4).min(self.chosen);
        }
        if (self.effective - before).abs() > 1e-9 {
            self.since = 0.0;
        }
        self.effective
    }
}

/// What the importing replay's sound does to stay with its playhead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Follow {
    /// The playhead waits: so does the sound, from this place.
    Pause { from: Option<f64> },
    /// Play at this speed, first moving to the place given.
    Play { speed: f64, from: Option<f64> },
}

/// The sound jumps to the playhead when it is further off than this many seconds of real time, or a second of
/// the recording, whichever is more; nearer, it is drawn in by playing a little faster or slower.
const SOUND_JUMP: f64 = 0.25;

/// How the importing replay's sound follows its playhead: the sound at `heard_at` in the recording, the playhead
/// at `playhead` going at `speed` (0 while it waits for the recognizer or is paused). Small differences are made
/// up over about half a second by playing a little faster or slower, so the sound never stutters; large ones jump.
pub fn follow(heard_at: f64, playhead: f64, speed: f64) -> Follow {
    let off = playhead - heard_at;
    if speed <= 0.0 {
        return Follow::Pause { from: (off.abs() > 0.1).then_some(playhead) };
    }
    if off.abs() > (speed * SOUND_JUMP).max(1.0) {
        return Follow::Play { speed, from: Some(playhead) };
    }
    Follow::Play { speed: speed + (off / 0.5).clamp(-speed / 2.0, speed / 2.0), from: None }
}

/// What an import is doing before anything is heard, for its card to say: the first minute of a long recording
/// goes on these.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// Reading the recording: the share read.
    Reading(f64),
    /// Loading the voice pack's models.
    Loading,
}

/// What the import thread says.
pub enum Said {
    /// What it is doing before anything is heard.
    Phase(Phase),
    /// The recording was read and kept: how long it is, and its samples, for the importing replay's sound.
    Read { seconds: f64, samples: Arc<Vec<f32>> },
    Sentence(Sentence),
    /// Heard so far, in seconds of the recording.
    Heard(f64),
    /// A stretch that could not be heard, in seconds.
    Missing(f64, f64),
    Done,
    Failed(String),
}

/// What to import into one meeting.
#[derive(Clone, Debug)]
pub struct Job {
    /// The recordings, each with where it starts in the meeting, in seconds.
    pub parts: Vec<(PathBuf, f64)>,
    /// Where the meeting's sound is kept, as Opus; `None` to keep nothing, as when a stretch is tried again.
    pub keep: Option<PathBuf>,
    /// Only this stretch of the meeting, in seconds, as when trying a missing one again.
    pub only: Option<(f64, f64)>,
}

pub struct Running {
    pub said: Receiver<Said>,
    pub cancel: Arc<AtomicBool>,
}

/// Import on a thread of its own. Whatever happens on it, the window hears how it ended: a panic is a failure too,
/// so the card never turns forever.
pub fn start(job: Job, models: Models, speech: Speech) -> Running {
    let (tx, said) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    thread::Builder::new()
        .name("import".into())
        .spawn(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&job, &models, &speech, &tx, &stop)));
            let failed = match outcome {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(format!("{e:#}")),
                Err(panic) => Some(panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| "the import stopped unexpectedly".into())),
            };
            if let Some(e) = failed.filter(|_| !stop.load(Ordering::Relaxed)) {
                let _ = tx.send(Said::Failed(e));
            }
        })
        .expect("starting the import thread");
    Running { said, cancel }
}

fn run(job: &Job, models: &Models, speech: &Speech, tx: &Sender<Said>, stop: &AtomicBool) -> anyhow::Result<()> {
    let rate = alcyo_audio::SAMPLE_RATE as usize;
    let mut samples: Vec<f32> = vec![];
    let mut gaps = vec![];
    // Reading says how far it is, over all the recordings joined into the meeting.
    let parts = job.parts.len().max(1) as f64;
    let _ = tx.send(Said::Phase(Phase::Reading(0.0)));
    for (k, (path, at)) in job.parts.iter().enumerate() {
        let decoded = file::decode_with(path, &mut |share| {
            let _ = tx.send(Said::Phase(Phase::Reading((k as f64 + share) / parts)));
            !stop.load(Ordering::Relaxed)
        })?;
        let start = (*at * rate as f64) as usize;
        if samples.len() < start {
            samples.resize(start, 0.0);
        }
        gaps.extend(decoded.gaps.iter().map(|(a, b)| (a + at, b + at)));
        samples.extend(decoded.samples);
    }
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let samples = Arc::new(samples);
    let seconds = samples.len() as f64 / rate as f64;
    let _ = tx.send(Said::Read { seconds, samples: samples.clone() });
    // The meeting's sound is kept beside the hearing, not before it: hearing starts as soon as the models are in.
    // A stopped import keeps it all the same, for the lines it has.
    let keeping = job.keep.clone().map(|keep| {
        let samples = samples.clone();
        thread::Builder::new().name("import-keep".into()).spawn(move || keep_sound(&keep, &samples))
    });
    // What could not be read is known before anything is heard.
    let span = job.only.unwrap_or((0.0, seconds));
    for (a, b) in join_gaps(gaps) {
        if b > span.0 && a < span.1 {
            let _ = tx.send(Said::Missing(a, b));
        }
    }
    let (from, to) = job.only.map_or((0, samples.len()), |(a, b)| (((a * rate as f64) as usize).min(samples.len()), ((b * rate as f64) as usize).min(samples.len())));
    // Steps twice as long as listening's: the diarization model runs half as often, which is what bounds how fast
    // a recording is heard. ALCYO_IMPORT_DIARIZATION=slow|long|off chooses, for measuring.
    let latency = match std::env::var("ALCYO_IMPORT_DIARIZATION").ok().as_deref() {
        Some("off") => None,
        Some("slow") => Some(alcyo_audio::Latency::Slow),
        _ => Some(alcyo_audio::Latency::Long),
    };
    let _ = tx.send(Said::Phase(Phase::Loading));
    let make = || ear_for(models, speech).map(|(ear, _, _)| ear.turns(models.clone(), latency).wait_for_turns());
    let mut ear = make()?;
    let started = std::time::Instant::now();
    let offset = from as f64 / rate as f64;
    // Heard from the start: the card leaves its loading for the first second heard.
    let _ = tx.send(Said::Heard(offset));
    for (a, b) in chunks(to - from, CHUNK_SECONDS as usize * rate) {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let (a, b) = (from + a, from + b);
        let piece = &samples[a..b];
        // Sentences go out as they are heard; a stretch whose hearing fails is missing, and the rest goes on.
        let heard = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for (k, window) in piece.chunks(rate).enumerate() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                ear.feed(window, &mut |mut s: Sentence| {
                    s.start += offset;
                    let _ = tx.send(Said::Sentence(s));
                });
                let _ = tx.send(Said::Heard((a + (k + 1) * rate).min(b) as f64 / rate as f64));
            }
        }));
        if heard.is_err() {
            let _ = tx.send(Said::Missing(a as f64 / rate as f64, b as f64 / rate as f64));
            ear = make()?;
        }
    }
    ear.finish(&mut |mut s: Sentence| {
        s.start += offset;
        let _ = tx.send(Said::Sentence(s));
    });
    let took = started.elapsed().as_secs_f64();
    let secs = (to - from) as f64 / rate as f64;
    eprintln!("import: heard {secs:.0} s in {took:.1} s, {:.1}x real time (diarization {latency:?})", secs / took.max(0.01));
    // Done once the sound is kept too, so the meeting's replay has it.
    if let Some(keeping) = keeping {
        match keeping.map_err(anyhow::Error::from).and_then(|t| t.join().map_err(|_| anyhow::anyhow!("keeping the sound stopped unexpectedly"))) {
            Ok(Ok(())) => {}
            Ok(Err(e)) | Err(e) => return Err(e.context("keeping the meeting's sound")),
        }
    }
    let _ = tx.send(Said::Done);
    Ok(())
}

/// The meeting's sound kept as Opus, from a recording read whole.
fn keep_sound(path: &std::path::Path, samples: &[f32]) -> anyhow::Result<()> {
    let mut keeper = alcyo_audio::keep::Keeper::create(path)?;
    keeper.write(samples)?;
    keeper.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recordings_make_a_meeting_each_or_one_in_order() {
        let files = vec![("Weekly sync 2026-11-27.m4a".to_string(), 600.0), ("Part two.mp3".to_string(), 300.0), ("c.wav".to_string(), 60.0)];
        let each = plan(&files, false);
        assert_eq!(each.len(), 3);
        assert_eq!(each[0], Plan { title: "Weekly sync 2026-11-27".into(), parts: vec![(0, 0.0)], seconds: 600.0 });
        let one = plan(&files, true);
        assert_eq!(one, vec![Plan { title: "Weekly sync 2026-11-27".into(), parts: vec![(0, 0.0), (1, 600.0), (2, 900.0)], seconds: 960.0 }]);
        // One recording joins nothing.
        assert_eq!(plan(&files[..1], true), plan(&files[..1], false));
    }

    #[test]
    fn a_recording_is_heard_in_stretches() {
        assert_eq!(chunks(250, 100), vec![(0, 100), (100, 200), (200, 250)]);
        assert_eq!(chunks(0, 100), vec![]);
        assert_eq!(chunks(100, 100), vec![(0, 100)]);
    }

    #[test]
    fn missing_stretches_are_named_and_joined() {
        assert_eq!(span(708.0, 825.0), "11:48–13:45");
        assert_eq!(clock(3723.0), "1:02:03");
        assert_eq!(join_gaps(vec![(30.0, 40.0), (10.0, 20.0), (20.5, 25.0)]), vec![(10.0, 25.0), (30.0, 40.0)]);
    }

    #[test]
    fn estimates_follow_the_mode() {
        assert_eq!(estimate(2832.0, Mode::DrawWhileImporting, 8.0, 30.0), 354.0);
        assert!((estimate(2832.0, Mode::TranscriptOnly, 8.0, 30.0) - 94.4).abs() < 0.1);
        // Drawing cannot outrun hearing.
        assert_eq!(estimate(600.0, Mode::DrawWhileImporting, 16.0, 4.0), 150.0);
        assert_eq!(Mode::from_name(Mode::DrawLater.name()), Mode::DrawLater);
    }

    #[test]
    fn the_expected_speed_is_what_holds_it_back() {
        // Hearing at about 4x holds a chosen 8x to 4x, and the label says 4x.
        assert_eq!(expected_speed(8.0, PACK_SPEED, REMOTE_LINE_SECONDS), 4.0);
        // A slow model draws a line every 3 s, a line every 6 s of meeting: 2x.
        assert_eq!(expected_speed(16.0, 30.0, LOCAL_LINE_SECONDS), 2.0);
        // Nothing holds it back: the speed chosen.
        assert_eq!(expected_speed(4.0, 30.0, 0.5), 4.0);
        // Never under 1x, and whole.
        assert_eq!(expected_speed(8.0, 0.5, 1.5), 1.0);
        assert_eq!(expected_speed(8.0, 3.2, 1.5), 3.0);
        // The estimate and the label go by the same speed.
        let speed = expected_speed(8.0, PACK_SPEED, REMOTE_LINE_SECONDS);
        assert_eq!(estimate(2832.0, Mode::DrawWhileImporting, speed, PACK_SPEED), 708.0);
    }

    #[test]
    fn the_meter_says_nothing_until_it_can_tell() {
        let mut m = Meter::default();
        assert_eq!(m.speed(), None);
        m.step(0.5, 0.0);
        assert_eq!(m.speed(), None, "too soon");
        m.step(0.6, 0.0);
        assert_eq!(m.speed(), None, "not moved yet");
        for _ in 0..40 {
            m.step(0.1, 0.4);
        }
        let s = m.speed().unwrap();
        assert!((s - 4.0).abs() < 1e-6, "only the last seconds count: {s}");
        assert_eq!(speed_label(4.0), "4");
        assert_eq!(speed_label(0.62), "0.6");
        assert_eq!(speed_label(1.0), "1");
    }

    #[test]
    fn the_pace_slows_for_the_model_and_comes_back() {
        let mut pace = Pace::new(8.0);
        assert_eq!(pace.update(2.0, 0, 60.0, false), 8.0);
        // The model falls behind: down, step by step, never under 1x.
        assert!(pace.update(2.0, 6, 60.0, false) < 8.0);
        assert!(pace.is_auto());
        for _ in 0..20 {
            pace.update(2.0, 9, 60.0, false);
        }
        assert_eq!(pace.effective, 1.0);
        // It catches up: back up to what was chosen, never past it.
        for _ in 0..20 {
            pace.update(2.0, 0, 60.0, false);
        }
        assert_eq!(pace.effective, 8.0);
        assert!(!pace.is_auto());
    }

    #[test]
    fn the_pace_waits_for_the_recognizer() {
        let mut pace = Pace::new(16.0);
        assert_eq!(pace.update(2.0, 0, 0.2, false), 0.0, "nothing heard ahead: wait");
        let slower = pace.update(2.0, 0, 3.0, false);
        assert!(slower < 16.0 && slower > 0.0);
        // Once all is heard, only the model holds it back.
        for _ in 0..10 {
            pace.update(2.0, 0, 0.0, true);
        }
        assert_eq!(pace.effective, 16.0);
    }

    #[test]
    fn the_sound_follows_the_playhead() {
        // In step: the playhead's speed.
        assert_eq!(follow(30.0, 30.0, 8.0), Follow::Play { speed: 8.0, from: None });
        // A little behind: a little faster, never jumping; a little ahead: a little slower.
        let Follow::Play { speed, from: None } = follow(29.5, 30.0, 8.0) else { panic!() };
        assert!(speed > 8.0 && speed <= 12.0, "{speed}");
        let Follow::Play { speed, from: None } = follow(30.5, 30.0, 8.0) else { panic!() };
        assert!(speed < 8.0 && speed >= 4.0, "{speed}");
        // Far off: it jumps to the playhead.
        assert_eq!(follow(10.0, 30.0, 8.0), Follow::Play { speed: 8.0, from: Some(30.0) });
        assert_eq!(follow(33.0, 30.0, 4.0), Follow::Play { speed: 4.0, from: Some(30.0) });
        // At 16x four seconds of the recording go by in a quarter second: that much is drawn in, not jumped.
        assert!(matches!(follow(27.0, 30.0, 16.0), Follow::Play { from: None, .. }));
        // The playhead waits for the recognizer: the sound waits where the playhead is.
        assert_eq!(follow(30.0, 30.0, 0.0), Follow::Pause { from: None });
        assert_eq!(follow(31.2, 30.0, 0.0), Follow::Pause { from: Some(30.0) });
    }

    #[test]
    fn changes_settle_before_the_next() {
        let mut pace = Pace::new(8.0);
        pace.update(2.0, 9, 60.0, false);
        let once = pace.effective;
        assert_eq!(pace.update(0.5, 9, 60.0, false), once, "too soon to change again");
        pace.choose(4.0);
        assert!(pace.effective <= 4.0);
    }
}
