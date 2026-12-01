//! How alike a saved person's voiceprint is with their sentences in a meeting, and with other people's.
//!
//! Usage: voiceprint-match <voice-models> <recording> [reference.json | --split SECONDS]
//!
//! With a reference (a list of `{ start, end, speaker }` in seconds, as in eval/asr/corpus.json), each speaker is
//! enrolled from their first READ seconds of turns that nobody else talks over, joined with short pauses as a
//! reading would have them, and measured the way the app's recorder measures a sample (`Voiceprinter::measure`,
//! then `people::enrol`). With `--split`, the one speaker is enrolled from the audio before SECONDS. The recording
//! is then heard as a meeting by the app's ear, with a stand-in recognizer as on the iPad (where Apple's speech
//! hears), and every sentence's voiceprint is scored against every saved voice; sentences overlapping the enrolment
//! are left out. Prints one line per sentence and a summary of the scores by length.

use alcyo_agent::people::{self, Known, Sample};
use alcyo_audio::file::Voiceprinter;
use alcyo_audio::{Ear, Recognizer, Recognizers, Sentence, SAMPLE_RATE};
use serde_json::Value;
use std::path::Path;

/// Stands in for the system's recognizer: every sentence says something, so every one reaches the app.
struct Anything;

impl Recognizer for Anything {
    fn recognize(&mut self, _samples: &[f32]) -> anyhow::Result<String> {
        Ok("something long enough to be a sentence".into())
    }
}

const READ: f64 = 15.0;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (models, recording) = (Path::new(&args[0]), Path::new(&args[1]));
    let mut audio = alcyo_audio::file::decode(recording)?.samples;
    // A far-field recording made louder, as if spoken near the device (`GAIN=4`); the voiceprints barely change.
    if let Some(gain) = std::env::var("GAIN").ok().and_then(|g| g.parse::<f32>().ok()) {
        audio.iter_mut().for_each(|x| *x = (*x * gain).clamp(-1.0, 1.0));
    }
    let rate = f64::from(SAMPLE_RATE);
    let at = |s: f64| ((s * rate) as usize).min(audio.len());
    let printer = Voiceprinter::load(models).ok_or_else(|| anyhow::anyhow!("no speaker model"))?;
    let pause = vec![0.0_f32; SAMPLE_RATE as usize * 3 / 10];

    // Who speaks when, and the spans each speaker was enrolled from.
    let (reference, mut enrolled): (Vec<(f64, f64, String)>, Vec<(String, Vec<f32>, Vec<(f64, f64)>)>) = match args.get(2).map(String::as_str) {
        Some("--split") => {
            let split: f64 = args[3].parse()?;
            (vec![(0.0, f64::MAX, "S".into())], vec![("S".into(), audio[..at(split)].to_vec(), vec![(0.0, split)])])
        }
        Some(file) => {
            let turns: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(file)?)?;
            let turns: Vec<(f64, f64, String)> = turns.iter().filter_map(|t| Some((t["start"].as_f64()?, t["end"].as_f64()?, t["speaker"].as_str()?.to_string()))).collect();
            let mut speakers: Vec<String> = turns.iter().map(|t| t.2.clone()).collect();
            speakers.sort();
            speakers.dedup();
            let mut enrolled = vec![];
            for name in speakers {
                let mut sound = vec![];
                let mut spans = vec![];
                for (a, b, who) in &turns {
                    let alone = !turns.iter().any(|(c, d, other)| other != who && *c < *b && *d > *a);
                    if who == &name && alone && b - a >= 1.0 && (sound.len() as f64) < READ * rate {
                        sound.extend_from_slice(&audio[at(*a)..at(*b)]);
                        sound.extend_from_slice(&pause);
                        spans.push((*a, *b));
                    }
                }
                if sound.len() as f64 >= 6.0 * rate {
                    sound.truncate(at(READ + 2.0).min(sound.len()));
                    enrolled.push((name, sound, spans));
                }
            }
            (turns, enrolled)
        }
        None => anyhow::bail!("give a reference or --split SECONDS"),
    };

    // Enrolled as the app's recorder does it.
    let mut known = vec![];
    for (name, sound, _) in &mut enrolled {
        let m = printer.measure(sound);
        let sample = Sample { prints: m.prints, seconds: m.seconds, level_db: m.level_db, envelope: m.envelope };
        match people::enrol(None, &sample, 0) {
            Ok(voice) => {
                eprintln!("enrolled {name}: {:.1} s, {} stretches, spread {:.2}", sample.seconds, voice.samples.max(sample.prints.len() as u32), voice.spread);
                // Also the whole reading as one print, and in plain 3 s stretches with no windows left out.
                let whole = printer.print(sound).unwrap_or_default();
                let size = SAMPLE_RATE as usize * 3;
                let plain: Vec<Vec<f32>> = sound.chunks(size).filter(|c| c.len() >= size / 2).filter_map(|c| printer.print(c)).collect();
                let plain = people::enrol(None, &Sample { prints: plain, ..sample.clone() }, 0).map(|v| v.centroid).unwrap_or_default();
                known.push((name.clone(), voice.centroid, whole, plain));
            }
            Err(problems) => eprintln!("{name} did not enrol: {problems:?}"),
        }
    }

    let mut sentences: Vec<Sentence> = vec![];
    let mut ear = Ear::with(models, Recognizers::system(Box::new(Anything)))?.wait_for_turns();
    let mut heard = |s: Sentence| sentences.push(s);
    for chunk in audio.chunks(320) {
        ear.feed(chunk, &mut heard);
    }
    ear.finish(&mut heard);

    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    let truth = |a: f64, b: f64| {
        let mut best: Option<(String, f64)> = None;
        for (c, d, who) in &reference {
            let shared = b.min(*d) - a.max(*c);
            if shared > 0.0 && best.as_ref().is_none_or(|(_, s)| shared > *s) {
                best = Some((who.clone(), shared));
            }
        }
        best.map(|b| b.0)
    };
    // (seconds, same-speaker score, best other score, ways) per sentence for the summary.
    let mut rows: Vec<(f64, f32, f32, [f32; 3])> = vec![];
    let mut no_print = 0;
    println!("start\tsecs\tslot\ttruth\tsame\tbest_other\tsame_whole\tsame_plain\tdecision");
    for s in &sentences {
        let (a, b) = (s.start, s.start + s.seconds);
        let Some(who) = truth(a, b) else { continue };
        if enrolled.iter().any(|(_, _, spans)| spans.iter().any(|(c, d)| *c < b && *d > a)) {
            continue;
        }
        let Some(print) = &s.voiceprint else {
            no_print += 1;
            println!("{a:.1}\t{:.2}\t{:?}\t{who}\t-\t-\t-\t-\tno voiceprint", s.seconds, s.slot);
            continue;
        };
        let Some((_, mine, whole, plain)) = known.iter().find(|k| k.0 == who) else { continue };
        let same = dot(mine, print);
        let other = known.iter().filter(|k| k.0 != who).map(|k| dot(&k.1, print)).fold(f32::MIN, f32::max);
        let list: Vec<Known> = known.iter().map(|k| Known { name: k.0.clone(), centroid: k.1.clone(), ticked: false }).collect();
        let decision = people::recognise(&list, print).map_or("-".to_string(), |i| list[i].name.clone());
        println!("{a:.1}\t{:.2}\t{:?}\t{who}\t{same:.3}\t{other:.3}\t{:.3}\t{:.3}\t{decision}", s.seconds, s.slot, dot(whole, print), dot(plain, print));
        rows.push((s.seconds, same, other, [same, dot(whole, print), dot(plain, print)]));
    }
    // Everything heard, for trying other rules without hearing the recording again: `DUMP=<file.json>`.
    if let Some(path) = std::env::var_os("DUMP") {
        let heard: Vec<Value> = sentences
            .iter()
            .map(|s| {
                let (a, b) = (s.start, s.start + s.seconds);
                let enrolment = enrolled.iter().any(|(_, _, spans)| spans.iter().any(|(c, d)| *c < b && *d > a));
                serde_json::json!({ "start": a, "seconds": s.seconds, "slot": s.slot, "truth": truth(a, b), "enrolment": enrolment, "print": s.voiceprint })
            })
            .collect();
        let saved: Vec<Value> = known.iter().map(|k| serde_json::json!({ "name": k.0, "centroid": k.1 })).collect();
        std::fs::write(path, serde_json::json!({ "saved": saved, "sentences": heard }).to_string())?;
    }
    println!("\n{} sentences, {no_print} without a voiceprint", sentences.len());
    for (label, lo, hi) in [("<1.5 s", 0.0, 1.5), ("1.5-3 s", 1.5, 3.0), (">=3 s", 3.0, 1e9), ("all", 0.0, 1e9)] {
        let r: Vec<_> = rows.iter().filter(|r| r.0 >= lo && r.0 < hi).collect();
        if r.is_empty() {
            continue;
        }
        let stats = |v: &mut Vec<f32>| {
            v.sort_by(f32::total_cmp);
            let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
            format!("min {:.2} p10 {:.2} median {:.2} p90 {:.2} max {:.2}", q(0.0), q(0.1), q(0.5), q(0.9), q(1.0))
        };
        let mut same: Vec<f32> = r.iter().map(|r| r.1).collect();
        let mut other: Vec<f32> = r.iter().map(|r| r.2).filter(|x| *x > f32::MIN).collect();
        let mut whole: Vec<f32> = r.iter().map(|r| r.3[1]).collect();
        let mut plain: Vec<f32> = r.iter().map(|r| r.3[2]).collect();
        println!("{label} ({}): same {}", r.len(), stats(&mut same));
        println!("    same, enrolled whole: {}", stats(&mut whole));
        println!("    same, plain stretches: {}", stats(&mut plain));
        if !other.is_empty() {
            println!("    best other: {}", stats(&mut other));
        }
    }
    Ok(())
}
