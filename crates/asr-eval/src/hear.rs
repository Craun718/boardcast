//! Hears any 16 kHz mono recordings as the app does and keeps every sentence, for scoring elsewhere: words
//! against a meeting's reference, who spoke against its speaker turns (DER), and what the board is given.
//!
//!   asr-eval hear <root> <recording.wav>... [--output dir] [--turns off|slow|medium|fast|long] [--engine routed|sensevoice]
//!                 [--language auto|zh|en|ja]
//!
//! `--language` is the meeting's language as chosen in Settings, automatic by default.
//!
//! Each recording becomes `<output>/<name>.json`: the configuration, the time it took, and each sentence with
//! where it began and ended, its text, the recognizer that wrote it, its diarization slot and the slots heard
//! under it, and the speaker the app's rule gives it (speakers.rs, threshold 0.5). A recording whose file is
//! already there is skipped, so a long run can be resumed. Nothing is scored here.

use crate::speakers::{assign_at_app_threshold, Heard};
use anyhow::{ensure, Context, Result};
use alcyo_audio::{load_sense_voice, Ear, Engine, Language, Latency, Recognizers, Sentence, SAMPLE_RATE};
use serde_json::json;
use sherpa_onnx::Wave;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct Options {
    pub files: Vec<PathBuf>,
    pub output: PathBuf,
    pub latency: Option<Latency>,
    pub engine: String,
    /// The language chosen, as the setting names it: "auto", "zh", "en" or "ja".
    pub language: String,
}

fn engine_name(engine: Engine) -> &'static str {
    match engine {
        Engine::SenseVoice => "sensevoice",
        Engine::Parakeet => "parakeet",
        Engine::Reazon => "reazonspeech",
        Engine::System => "system",
    }
}

pub fn run(root: &Path, options: &Options) -> Result<()> {
    ensure!(!options.files.is_empty(), "give one or more 16 kHz mono WAV files");
    ensure!(["routed", "sensevoice"].contains(&options.engine.as_str()), "the engine is routed or sensevoice");
    std::fs::create_dir_all(&options.output)?;
    let models = root.join("resources/voice");
    for path in &options.files {
        let name = path.file_stem().context("a file name")?.to_string_lossy().to_string();
        let out = options.output.join(format!("{name}.json"));
        if out.is_file() {
            println!("{name}: kept from before");
            continue;
        }
        let wave = Wave::read(&path.to_string_lossy()).with_context(|| format!("reading {}", path.display()))?;
        ensure!(wave.sample_rate() == SAMPLE_RATE, "{} is not 16 kHz", path.display());
        let recognizers = match options.engine.as_str() {
            "routed" => Recognizers::load(&models).hearing(Language::from_setting(&options.language)),
            _ => Recognizers { system: None, sense_voice: Some(load_sense_voice(&models.join("sense-voice"))?), english: None, japanese: None, sense_voice_dir: Some(models.join("sense-voice")), chinese: None, language: Default::default() },
        };
        ensure!(!recognizers.is_empty(), "no speech models in {}; fetch them first", models.display());
        // A new ear for each recording: an ear counts time from the first sample it was given.
        let mut ear = Ear::with(&models, recognizers)?.turns(&models, options.latency).wait_for_turns();
        let started = Instant::now();
        let mut heard: Vec<Sentence> = vec![];
        let mut keep = |s: Sentence| heard.push(s);
        for chunk in wave.samples().chunks(1600) {
            ear.feed(chunk, &mut keep);
        }
        ear.finish(&mut keep);
        let elapsed = started.elapsed().as_secs_f64();
        let duration = wave.samples().len() as f64 / f64::from(SAMPLE_RATE);
        let prints: Vec<Heard> = heard.iter().map(|s| Heard { start: s.start, seconds: s.seconds, voiceprint: s.voiceprint.clone(), slot: s.slot, also: s.also.clone() }).collect();
        let speakers = assign_at_app_threshold(&prints);
        let sentences: Vec<_> = heard
            .iter()
            .zip(&speakers)
            .map(|(s, who)| json!({ "start": s.start, "end": s.start + s.seconds, "text": s.text, "engine": engine_name(s.engine), "slot": s.slot, "also": s.also, "speaker": who, "asr_ms": s.asr_ms }))
            .collect();
        let result = json!({
            "file": path.file_name().map(|f| f.to_string_lossy().to_string()),
            "engine": options.engine,
            "language": options.language,
            "turns": options.latency.map(|l| format!("{l:?}").to_lowercase()).unwrap_or_else(|| "off".into()),
            "duration": duration,
            "elapsed": elapsed,
            "rtf": elapsed / duration.max(1e-9),
            "sentences": sentences,
        });
        // Written whole, then renamed, so an interrupted run never leaves half a file to be skipped later.
        let tmp = out.with_extension("json.part");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&result)?)?;
        std::fs::rename(&tmp, &out)?;
        println!("{name}: {} sentences, {duration:.0} s heard in {elapsed:.0} s (RTF {:.3})", heard.len(), elapsed / duration.max(1e-9));
    }
    Ok(())
}
