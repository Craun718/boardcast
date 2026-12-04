//! People the user saved (#359, round 8): a name as it should be written, a note, other names they go by and
//! ways recognition mishears them, and a voiceprint that recognises them in any meeting.
//!
//! A voiceprint is only the average of CAM++ speaker embeddings, the same ones that tell speakers apart in a
//! meeting, and how far its samples spread. The sound it came from is not kept once it is enrolled: only a
//! picture of its loudness for the person's page. People live in one file beside the meetings, on this device
//! only.
//!
//! Names reach the board model only for the people of a meeting, those ticked when it started and those
//! recognised by voice in it, so a long list of saved people never makes the prompt long.

use crate::sound::{self, Glossary, Term};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A sentence this alike with a saved voiceprint is that person, and a meeting's speaker whose speech together is
/// ([`compare_speaker`]). Measured with voiceprints enrolled as the recorder does, from 15 s of each person's turns,
/// against the rest of the same meeting (`alcyo-audio`'s `examples/voiceprint-match.rs`, two English meetings of four
/// and a phone call of five, 2026-12-01). A sentence of 3 s or more scored a median 0.68 to 0.78 with its own person,
/// one of 1.5 to 3 s about 0.6, and other people's a median of 0.2, 3% of them 0.5 or more; a speaker's speech
/// together, 10 s or more of it, scored a median 0.84 with their own saved voice (a tenth under 0.79), and other
/// people's at most 0.47, 5 to 10 s of it at most 0.54. Sentences alone at 0.55 named 56% of the meetings' sentences;
/// with speakers named by all their speech, 87%, none of them wrongly, also with each person in turn left out as a
/// stranger. A bar of 0.5 named no more, and named strangers: one sentence over it names its slot's speaker, and
/// with it all their lines. A phone call of seven sounds alike: there other people's speech scored up to 0.69, and a
/// stranger is often taken for someone saved.
pub const RECOGNISE: f32 = 0.55;
/// Someone ticked as being in the meeting is expected: their voice is taken this much more readily. A hint,
/// never a limit: people not ticked are still recognised. 0.52 named no stranger in the meetings above; 0.51 did.
pub const TICKED_BONUS: f32 = 0.03;
/// The best person must beat the next by this much, or the voice is left unnamed rather than guessed.
pub const MARGIN: f32 = 0.06;
/// A sentence shorter than this, in seconds, does not name a saved person by itself: under 1.5 s a voiceprint is
/// about as alike with someone else's voice (up to 0.66) as with its own (median 0.37). Its diarization slot or the
/// speaker it joins can still say who it is.
pub const RECOGNISE_SECONDS: f64 = 1.5;
/// A meeting's speaker is compared with the saved voices, all their speech together, once they have said this much,
/// in seconds: 3 to 5 s of other people's speech scored up to 0.62 with someone saved, 5 to 10 s at most 0.54.
pub const SPEAKER_SECONDS: f64 = 5.0;
/// Enough speech for a voiceprint, in seconds: the reading takes about 15, and 9 is too short.
pub const MIN_SECONDS: f64 = 12.0;
/// The reading takes about this long.
pub const READ_SECONDS: f64 = 15.0;
/// Quieter than this, as the root mean square of the speech in dB below full scale, is too far from the microphone.
pub const QUIET_DB: f32 = -42.0;
/// A stretch of the sample less like the rest than this is someone else.
pub const OTHER_VOICE: f32 = 0.3;
/// The most people whose names a meeting's prompt carries.
pub const MOST_IN_PROMPT: usize = 16;
/// The most other names a person brings to a prompt.
pub const MOST_ALIASES: usize = 8;
/// How many bars the picture of a voiceprint's sample has.
pub const BARS: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: String,
    /// As it should be written.
    pub name: String,
    /// The name in Latin letters, for a name written in another script: "Li Xiang" for 李翔.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub latin: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<Alias>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<Voiceprint>,
    /// Meetings that recognised this voice, by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recognised_in: Vec<String>,
    #[serde(default)]
    pub created: u64,
}

/// Another name someone goes by, or a way recognition writes their name wrongly.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alias {
    pub text: String,
    /// Not a name they use, but how their name was misheard.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub misheard: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Voiceprint {
    /// The average of its samples' embeddings, at unit length.
    pub centroid: Vec<f32>,
    /// How many samples went into it.
    pub samples: u32,
    /// Seconds of speech in all.
    pub seconds: f64,
    /// The speech's level, in dB below full scale.
    pub level_db: f32,
    /// The least alike a stretch of its samples was with the average: how far one voice spreads.
    pub spread: f32,
    /// When it was last recorded, in ms since the epoch.
    pub recorded: u64,
    /// The loudness of the last sample, [`BARS`] bars from 0 to 100, to draw; the sound itself is not kept.
    #[serde(default)]
    pub bars: Vec<u8>,
    /// Each sample on its own, so one can be taken away again: the fields above are what they make together.
    /// Empty in a voiceprint saved before samples were kept apart; [`Voiceprint::parts`] then reads it as one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<VoiceSample>,
}

/// One sample of a voiceprint: what it alone came to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VoiceSample {
    /// The average of its stretches' embeddings, at unit length.
    pub centroid: Vec<f32>,
    /// Seconds of speech in it.
    pub seconds: f64,
    /// Its speech's level, in dB below full scale.
    pub level_db: f32,
    /// The least alike a stretch of it was with its average.
    pub spread: f32,
    /// When it was recorded, in ms since the epoch.
    pub recorded: u64,
    /// Its loudness, [`BARS`] bars from 0 to 100, to draw.
    #[serde(default)]
    pub bars: Vec<u8>,
}

impl Voiceprint {
    /// A voiceprint of these samples together. A meeting listens for their average, each weighed by the seconds
    /// of speech it brings (as [`enrol`] has always added a sample), not for the best of them: the bars
    /// [`RECOGNISE`] and [`MARGIN`] were measured against such averages, and an average of several recordings is
    /// steadier than any one of them, where the best of several would also take more strangers for the person.
    /// `None` when there are none.
    pub fn of_parts(parts: Vec<VoiceSample>) -> Option<Voiceprint> {
        let last = parts.iter().max_by_key(|p| p.recorded)?.clone();
        let size = parts.iter().map(|p| p.centroid.len()).max().unwrap_or(0);
        let mut sum = vec![0.0_f32; size];
        for part in &parts {
            // A sample of another length of embedding (another speaker model) cannot be added to the rest.
            if part.centroid.len() != size {
                continue;
            }
            let weight = part.seconds.max(1.0) as f32;
            for (s, x) in sum.iter_mut().zip(&part.centroid) {
                *s += x * weight;
            }
        }
        Some(Voiceprint {
            centroid: unit(&sum),
            samples: parts.len() as u32,
            seconds: parts.iter().map(|p| p.seconds).sum(),
            level_db: last.level_db,
            spread: parts.iter().map(|p| p.spread).fold(1.0_f32, f32::min),
            recorded: last.recorded,
            bars: last.bars.clone(),
            parts,
        })
    }

    /// Its samples, one by one. One saved before they were kept apart is one sample, however many went into it.
    pub fn parts(&self) -> Vec<VoiceSample> {
        if !self.parts.is_empty() {
            return self.parts.clone();
        }
        vec![VoiceSample { centroid: self.centroid.clone(), seconds: self.seconds, level_db: self.level_db, spread: self.spread, recorded: self.recorded, bars: self.bars.clone() }]
    }

    /// This voiceprint with one more sample.
    pub fn with(&self, part: VoiceSample) -> Voiceprint {
        let mut parts = self.parts();
        parts.push(part);
        Voiceprint::of_parts(parts).expect("it has a sample")
    }

    /// This voiceprint without its `index`th sample; `None` when that was the last.
    pub fn without(&self, index: usize) -> Option<Voiceprint> {
        let mut parts = self.parts();
        if index < parts.len() {
            parts.remove(index);
        }
        Voiceprint::of_parts(parts)
    }
}

/// What is wrong with a sample, so the sheet can say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    TooShort,
    TooQuiet,
    /// Someone else talks in it, or something loud that is not a voice.
    OtherVoices,
}

/// A recorded sample, measured: an embedding for each stretch of a few seconds, and its speech.
#[derive(Clone, Debug, Default)]
pub struct Sample {
    /// One embedding per stretch, each at unit length.
    pub prints: Vec<Vec<f32>>,
    /// Seconds of speech in it.
    pub seconds: f64,
    /// The speech's level in dB below full scale.
    pub level_db: f32,
    /// Its loudness over time, any number of values from 0 to 1.
    pub envelope: Vec<f32>,
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn unit(v: &[f32]) -> Vec<f32> {
    let len = dot(v, v).sqrt();
    if !len.is_finite() || len == 0.0 {
        return v.to_vec();
    }
    v.iter().map(|x| x / len).collect()
}

fn mean(prints: &[Vec<f32>]) -> Vec<f32> {
    let size = prints.iter().map(Vec::len).max().unwrap_or(0);
    let mut sum = vec![0.0; size];
    for print in prints {
        for (s, x) in sum.iter_mut().zip(print) {
            *s += x;
        }
    }
    unit(&sum)
}

/// Bars for the picture of a sample, from its loudness over time.
pub fn bars(envelope: &[f32]) -> Vec<u8> {
    if envelope.is_empty() {
        return vec![];
    }
    (0..BARS)
        .map(|i| {
            let (a, b) = (i * envelope.len() / BARS, ((i + 1) * envelope.len() / BARS).max(i * envelope.len() / BARS + 1).min(envelope.len()));
            let peak = envelope[a.min(envelope.len() - 1)..b].iter().copied().fold(0.0_f32, f32::max);
            (peak.clamp(0.0, 1.0) * 100.0).round() as u8
        })
        .collect()
}

/// What keeps a sample from making a good voiceprint; empty when it is fine.
pub fn check(sample: &Sample) -> Vec<Problem> {
    let mut problems = vec![];
    if sample.seconds < MIN_SECONDS || sample.prints.is_empty() {
        problems.push(Problem::TooShort);
    }
    if sample.level_db < QUIET_DB {
        problems.push(Problem::TooQuiet);
    }
    if sample.prints.len() >= 2 {
        // Each stretch against the rest, so one other voice cannot pull the average its way.
        let unlike = (0..sample.prints.len()).any(|i| {
            let rest: Vec<Vec<f32>> = sample.prints.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, p)| p.clone()).collect();
            dot(&sample.prints[i], &mean(&rest)) < OTHER_VOICE
        });
        if unlike {
            problems.push(Problem::OtherVoices);
        }
    }
    problems
}

/// A voiceprint from a sample, or added to the one a person has; the problems instead if it is not good enough.
pub fn enrol(have: Option<&Voiceprint>, sample: &Sample, now: u64) -> Result<Voiceprint, Vec<Problem>> {
    let problems = check(sample);
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(add(have, part_of(sample, now)))
}

/// A sample as a voiceprint keeps it, whether or not it is good enough.
pub fn part_of(sample: &Sample, now: u64) -> VoiceSample {
    let centroid = mean(&sample.prints);
    let spread = sample.prints.iter().map(|p| dot(p, &centroid)).fold(1.0_f32, f32::min);
    VoiceSample { centroid, seconds: sample.seconds, level_db: sample.level_db, spread, recorded: now, bars: bars(&sample.envelope) }
}

/// `part` added to the voiceprint a person has, or a voiceprint of it alone. Another sample weighs as much as the
/// seconds of speech it brings; one whose embedding is of another length starts the voiceprint over.
pub fn add(have: Option<&Voiceprint>, part: VoiceSample) -> Voiceprint {
    match have {
        Some(old) if old.centroid.len() == part.centroid.len() => old.with(part),
        _ => Voiceprint::of_parts(vec![part]).expect("it has a sample"),
    }
}

/// A saved voice a meeting listens for.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub name: String,
    pub centroid: Vec<f32>,
    /// Ticked as being in this meeting.
    pub ticked: bool,
}

/// The saved voices to listen for in a meeting, with the people ticked for it.
pub fn known(people: &[Person], ticked: &[String]) -> Vec<Known> {
    people
        .iter()
        .filter_map(|p| p.voice.as_ref().map(|v| Known { name: p.name.clone(), centroid: v.centroid.clone(), ticked: ticked.contains(&p.id) }))
        .collect()
}

/// How a voiceprint compared with the saved voices, which a meeting's diagnostics keep for each sentence.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    /// The likeliest person, as an index into the voices listened for, and how alike: the cosine, before any bonus.
    pub best: Option<(usize, f32)>,
    /// The next likeliest.
    pub runner_up: Option<(usize, f32)>,
    /// What the best needed: [`RECOGNISE`], less [`TICKED_BONUS`] for someone ticked.
    pub threshold: f32,
    /// The person it is, when it clearly is someone.
    pub person: Option<usize>,
}

fn bonus(k: &Known) -> f32 {
    if k.ticked {
        TICKED_BONUS
    } else {
        0.0
    }
}

/// Compare a voiceprint of `seconds` of speech with the saved voices. A ticked person needs a little less, and a
/// sentence shorter than [`RECOGNISE_SECONDS`] names nobody, however alike.
pub fn compare(known: &[Known], print: &[f32], seconds: f64) -> Match {
    let mut scored: Vec<(usize, f32)> = known.iter().enumerate().map(|(i, k)| (i, dot(&k.centroid, print))).collect();
    scored.sort_by(|a, b| (b.1 + bonus(&known[b.0])).total_cmp(&(a.1 + bonus(&known[a.0]))));
    let (best, runner_up) = (scored.first().copied(), scored.get(1).copied());
    let threshold = best.map_or(RECOGNISE, |(i, _)| RECOGNISE - bonus(&known[i]));
    let person = best.filter(|(i, score)| {
        let ahead = runner_up.is_none_or(|(j, other)| score + bonus(&known[*i]) - (other + bonus(&known[j])) >= MARGIN);
        seconds >= RECOGNISE_SECONDS && *score >= threshold && ahead
    });
    Match { best, runner_up, threshold, person: person.map(|(i, _)| i) }
}

/// Which saved voice a voiceprint of enough speech is, if one is clearly it, as for a meeting's voice built from
/// several sentences. A ticked person needs a little less.
pub fn recognise(known: &[Known], print: &[f32]) -> Option<usize> {
    compare(known, print, f64::INFINITY).person
}

/// Compare one of a meeting's speakers, all they have said so far, with the saved voices: `centroid` is their
/// voiceprints averaged, each weighed by its seconds, over `seconds` of speech. As [`compare`], and they must have
/// said [`SPEAKER_SECONDS`], and be more like the saved voice than like any of the meeting's other unnamed speakers
/// (`others`) by [`MARGIN`]: a stranger heard in two parts is more like their other part than like anyone saved.
pub fn compare_speaker(known: &[Known], centroid: &[f32], seconds: f64, others: &[Vec<f32>]) -> Match {
    let mut m = compare_among(known, centroid, f64::INFINITY, others);
    m.person = m.person.filter(|_| seconds >= SPEAKER_SECONDS);
    m
}

/// As [`compare`], for a voiceprint of a meeting with unnamed speakers (`others`, the direction of each one's
/// speech): one more like any of them than like the saved voice, by less than [`MARGIN`], names nobody.
pub fn compare_among(known: &[Known], print: &[f32], seconds: f64, others: &[Vec<f32>]) -> Match {
    let mut m = compare(known, print, seconds);
    let unknown = others.iter().map(|o| dot(o, print)).fold(f32::MIN, f32::max);
    m.person = m.person.filter(|_| m.best.is_some_and(|(_, score)| score - unknown >= MARGIN));
    m
}

/// A name written another way in a line, put right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Correction {
    /// What the line said.
    pub heard: String,
    /// The person's name, as it is now written.
    pub name: String,
    /// It was a misheard spelling, not another name the person goes by.
    pub misheard: bool,
}

fn latin(s: &str) -> bool {
    s.chars().all(|c| c.is_ascii())
}

fn at_edge(text: &str, start: usize, end: usize) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_ascii_alphanumeric());
    edge(text[..start].chars().last()) && edge(text[end..].chars().next())
}

/// Whether `needle` is at `at` in `text`, Latin text without case and only at word edges.
fn found_at(text: &str, lower: &str, at: usize, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    if latin(needle) {
        let n = needle.to_ascii_lowercase();
        let end = at + n.len();
        (lower.get(at..end) == Some(n.as_str()) && at_edge(text, at, end)).then_some(end)
    } else {
        text[at..].starts_with(needle).then_some(at + needle.len())
    }
}

/// The line with every other name of these people written as their name, and what was put right; `None` when
/// nothing was. A person's own name, or someone else's, is never touched, even inside a longer alias.
pub fn rewrite(text: &str, people: &[&Person]) -> Option<(String, Vec<Correction>)> {
    // Longest first, so "李翔哥" is taken before "李翔"; names before aliases of the same length.
    let mut words: Vec<(&str, Option<(&str, bool)>)> = vec![];
    for person in people {
        words.push((person.name.as_str(), None));
        for alias in &person.aliases {
            let taken = people.iter().any(|p| p.name == alias.text);
            if !alias.text.trim().is_empty() && !taken {
                words.push((alias.text.as_str(), Some((person.name.as_str(), alias.misheard))));
            }
        }
    }
    words.sort_by_key(|(w, to)| (std::cmp::Reverse(w.len()), to.is_some()));
    let lower = text.to_ascii_lowercase();
    let (mut out, mut fixes, mut at, mut last) = (String::new(), vec![], 0, 0);
    while at < text.len() {
        let hit = words.iter().find_map(|(word, to)| found_at(text, &lower, at, word).map(|end| (end, *to)));
        match hit {
            Some((end, None)) => at = end,
            Some((end, Some((name, misheard)))) => {
                out.push_str(&text[last..at]);
                out.push_str(name);
                let heard = text[at..end].to_string();
                if !fixes.iter().any(|f: &Correction| f.heard == heard && f.name == name) {
                    fixes.push(Correction { heard, name: name.to_string(), misheard });
                }
                at = end;
                last = end;
            }
            None => at += text[at..].chars().next().map_or(1, char::len_utf8),
        }
    }
    if fixes.is_empty() {
        return None;
    }
    out.push_str(&text[last..]);
    Some((out, fixes))
}

/// Whether `run` sounds like `name` but is written otherwise.
fn sounds_like(run: &str, name: &str) -> bool {
    if run == name {
        return false;
    }
    if sound::is_han_run(name) && sound::is_han_run(run) {
        return sound::sound_alike(run, name);
    }
    if sound::is_han_run(run) && latin(name) {
        return sound::pinyin_alike(run, name);
    }
    if latin(run) && latin(name) {
        if sound::squeeze(run) == sound::squeeze(name) {
            return false;
        }
        return sound::said_alike(run, name) || close_spelling(&sound::squeeze(run), &sound::squeeze(name));
    }
    sound::read_alike(run, name)
}

/// Two Latin spellings one letter apart, of a name long enough for that to mean something: Maia for Maya.
fn close_spelling(a: &str, b: &str) -> bool {
    if a.len() < 4 || b.len() < 4 || a.chars().next() != b.chars().next() {
        return false;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let here = row[j];
            row[j] = (row[j] + 1).min(row[j - 1] + 1).min(prev + usize::from(a[i - 1] != b[j - 1]));
            prev = here;
        }
    }
    row[b.len()] == 1
}

/// The runs of a line a name could be heard as: as many Chinese characters as the name has, or as many words.
fn runs(text: &str, name: &str) -> Vec<String> {
    let mut out = vec![];
    if latin(name) {
        let words: Vec<&str> = text.split(|c: char| !c.is_ascii_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
        let n = name.split_whitespace().count().max(1);
        for w in words.windows(n) {
            out.push(w.join(" "));
        }
        // A Latin name heard as Chinese characters: one character a syllable, two to four of them.
        let chars: Vec<char> = text.chars().collect();
        for size in 2..=4 {
            for w in chars.windows(size) {
                if w.iter().all(|c| sound::is_han(*c)) {
                    out.push(w.iter().collect());
                }
            }
        }
    } else {
        let chars: Vec<char> = text.chars().collect();
        let size = name.chars().count();
        if size > 0 {
            for w in chars.windows(size) {
                out.push(w.iter().collect());
            }
        }
    }
    out
}

/// Spellings in past transcripts that sound like a person's name but are written otherwise, most often heard
/// first, with how often: 李想 and 李响 for 李翔. Their own names and other names they go by are left out, and
/// so is anyone else's name.
pub fn suggest_misheard<'a>(person: &Person, others: &[&str], lines: impl IntoIterator<Item = &'a str>) -> Vec<(String, usize)> {
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    let name = person.name.trim();
    if name.is_empty() {
        return vec![];
    }
    let known = |run: &str| run == name || others.contains(&run) || person.aliases.iter().any(|a| a.text == run || sound::squeeze(&a.text) == sound::squeeze(run) && latin(run));
    for line in lines {
        for run in runs(line, name) {
            if !known(&run) && sounds_like(&run, name) {
                *found.entry(run).or_default() += 1;
            }
        }
    }
    let mut out: Vec<(String, usize)> = found.into_iter().collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out.truncate(8);
    out
}

/// The people whose names a meeting's model hears: those ticked for it and those recognised by voice in it, at
/// most [`MOST_IN_PROMPT`].
pub fn in_meeting<'a>(people: &'a [Person], ticked: &[String], recognised: &[String]) -> Vec<&'a Person> {
    people.iter().filter(|p| ticked.contains(&p.id) || recognised.contains(&p.name)).take(MOST_IN_PROMPT).collect()
}

/// The glossary terms for a meeting's people, to join the user's own glossary: each name, heard as its aliases.
pub fn terms(people: &[&Person]) -> Vec<Term> {
    people
        .iter()
        .map(|p| Term { text: p.name.clone(), heard: p.aliases.iter().take(MOST_ALIASES).map(|a| a.text.clone()).chain((!p.latin.is_empty()).then(|| p.latin.clone())).collect() })
        .collect()
}

/// The user's glossary with a meeting's people added, a person's name taking the place of a glossary entry
/// for the same name.
pub fn glossary_with(glossary: &Glossary, people: &[&Person]) -> Glossary {
    let mut out = glossary.clone();
    out.merge(Glossary { terms: terms(people), ..Glossary::default() });
    out.people = people.iter().map(|p| (*p).clone()).collect();
    out
}

/// What the board model is told about a meeting's people, in English or Chinese; `None` without any.
pub fn note(people: &[&Person], english: bool) -> Option<String> {
    if people.is_empty() {
        return None;
    }
    let each: Vec<String> = people
        .iter()
        .map(|p| {
            let (also, misheard): (Vec<&Alias>, Vec<&Alias>) = p.aliases.iter().take(MOST_ALIASES).partition(|a| !a.misheard);
            let list = |v: &[&Alias], sep: &str| v.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join(sep);
            let mut s = p.name.clone();
            let mut parts = vec![];
            if !p.note.is_empty() {
                parts.push(p.note.clone());
            }
            if english {
                if !also.is_empty() {
                    parts.push(format!("also called {}", list(&also, ", ")));
                }
                if !misheard.is_empty() {
                    parts.push(format!("may be misheard as {}", list(&misheard, ", ")));
                }
            } else {
                if !also.is_empty() {
                    parts.push(format!("也叫{}", list(&also, "、")));
                }
                if !misheard.is_empty() {
                    parts.push(format!("可能被听成{}", list(&misheard, "、")));
                }
            }
            if !parts.is_empty() {
                s = format!("{s} ({})", parts.join(if english { "; " } else { "；" }));
            }
            s
        })
        .collect();
    Some(if english {
        format!("People in this meeting; write their names exactly so: {}", each.join(", "))
    } else {
        format!("参会的人，名字照这样写：{}", each.join("、"))
    })
}

/// The people saved on this device, in the order they were added.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct People {
    #[serde(default)]
    pub people: Vec<Person>,
}

impl People {
    /// The file beside the meetings.
    pub fn path(meetings: &Path) -> PathBuf {
        meetings.join("people.json")
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Written whole to a file beside it, then put in its place, so a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let part = path.with_extension("json.part");
        std::fs::write(&part, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&part, path)?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Person> {
        self.people.iter().find(|p| p.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Person> {
        self.people.iter_mut().find(|p| p.id == id)
    }

    pub fn by_name(&self, name: &str) -> Option<&Person> {
        self.people.iter().find(|p| p.name == name)
    }

    /// Add someone, giving them an id; their id back.
    pub fn add(&mut self, mut person: Person, now: u64) -> String {
        if person.id.is_empty() {
            let mut n = now;
            while self.get(&format!("p{n:x}")).is_some() {
                n += 1;
            }
            person.id = format!("p{n:x}");
        }
        person.created = now;
        let id = person.id.clone();
        self.people.push(person);
        id
    }

    pub fn remove(&mut self, id: &str) {
        self.people.retain(|p| p.id != id);
    }

    /// The bytes voiceprints take in the file, for the Storage page.
    pub fn voiceprint_bytes(&self) -> u64 {
        self.people.iter().filter_map(|p| p.voice.as_ref()).map(|v| serde_json::to_vec(v).map_or(0, |b| b.len() as u64)).sum()
    }

    pub fn voiceprints(&self) -> usize {
        self.people.iter().filter(|p| p.voice.is_some()).count()
    }

    /// A meeting recognised these people: remembered for each, once a meeting.
    pub fn recognised(&mut self, meeting: &str, names: &[String]) -> bool {
        let mut changed = false;
        for p in self.people.iter_mut().filter(|p| names.contains(&p.name)) {
            if !p.recognised_in.iter().any(|m| m == meeting) {
                p.recognised_in.push(meeting.to_string());
                changed = true;
            }
        }
        changed
    }
}

/// The initial on someone's avatar: the first character of a Chinese or Japanese name, else the first letter.
pub fn initial(name: &str) -> String {
    name.trim().chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn print(seed: &[f32]) -> Vec<f32> {
        unit(seed)
    }

    fn person(name: &str, aliases: &[(&str, bool)]) -> Person {
        Person { id: format!("id-{name}"), name: name.into(), aliases: aliases.iter().map(|(t, m)| Alias { text: (*t).into(), misheard: *m }).collect(), ..Default::default() }
    }

    fn sample(prints: Vec<Vec<f32>>, seconds: f64, level_db: f32) -> Sample {
        Sample { prints, seconds, level_db, envelope: vec![0.2, 0.8, 0.4] }
    }

    #[test]
    fn a_clean_sample_enrols_and_a_poor_one_says_why() {
        let one = sample(vec![print(&[1.0, 0.1, 0.0]), print(&[1.0, 0.0, 0.1]), print(&[0.9, 0.1, 0.1])], 14.0, -24.0);
        let v = enrol(None, &one, 7).expect("a good sample");
        assert_eq!(v.samples, 1);
        assert!((dot(&v.centroid, &v.centroid) - 1.0).abs() < 1e-4);
        assert!(v.spread > 0.9);
        assert_eq!(v.bars.len(), BARS);
        assert_eq!(enrol(None, &sample(one.prints.clone(), 4.0, -24.0), 7), Err(vec![Problem::TooShort]));
        assert_eq!(enrol(None, &sample(one.prints.clone(), 14.0, -55.0), 7), Err(vec![Problem::TooQuiet]));
        let two = sample(vec![print(&[1.0, 0.0, 0.0]), print(&[1.0, 0.05, 0.0]), print(&[0.0, 1.0, 0.0])], 14.0, -24.0);
        assert_eq!(enrol(None, &two, 7), Err(vec![Problem::OtherVoices]));
    }

    #[test]
    fn another_sample_joins_the_voiceprint_by_its_seconds() {
        let a = enrol(None, &sample(vec![print(&[1.0, 0.0]), print(&[1.0, 0.02])], 13.0, -20.0), 1).unwrap();
        let b = enrol(Some(&a), &sample(vec![print(&[0.8, 0.6]), print(&[0.8, 0.62])], 13.0, -20.0), 2).unwrap();
        assert_eq!(b.samples, 2);
        assert_eq!(b.seconds, 26.0);
        assert!(b.centroid[1] > 0.2 && b.centroid[1] < 0.6, "between the two: {:?}", b.centroid);
    }

    #[test]
    fn samples_are_kept_apart_and_one_can_go_again() {
        let a = enrol(None, &sample(vec![print(&[1.0, 0.0]), print(&[1.0, 0.02])], 13.0, -20.0), 1).unwrap();
        let b = enrol(Some(&a), &sample(vec![print(&[0.8, 0.6]), print(&[0.8, 0.62])], 20.0, -30.0), 2).unwrap();
        let c = enrol(Some(&b), &sample(vec![print(&[0.0, 1.0]), print(&[0.02, 1.0])], 15.0, -25.0), 3).unwrap();
        assert_eq!(c.parts.len(), 3);
        assert_eq!((c.samples, c.seconds, c.recorded, c.level_db), (3, 48.0, 3, -25.0));
        assert_eq!(c.parts.iter().map(|p| p.seconds).collect::<Vec<_>>(), vec![13.0, 20.0, 15.0]);
        // The middle one taken away: as if it had never been added.
        let without = c.without(1).unwrap();
        let direct = enrol(Some(&a), &sample(vec![print(&[0.0, 1.0]), print(&[0.02, 1.0])], 15.0, -25.0), 3).unwrap();
        assert_eq!(without.parts.len(), 2);
        assert_eq!(without.seconds, 28.0);
        for (x, y) in without.centroid.iter().zip(&direct.centroid) {
            assert!((x - y).abs() < 1e-5, "{:?} {:?}", without.centroid, direct.centroid);
        }
        // The last one taken away: no voiceprint.
        assert_eq!(a.without(0), None);
    }

    #[test]
    fn a_voiceprint_saved_before_samples_were_kept_apart_still_reads() {
        let old = r#"{"centroid":[0.6,0.8],"samples":2,"seconds":30.0,"level_db":-22.0,"spread":0.8,"recorded":5,"bars":[1,2]}"#;
        let v: Voiceprint = serde_json::from_str(old).unwrap();
        assert!(v.parts.is_empty());
        assert_eq!(v.parts().len(), 1, "read as one sample");
        assert_eq!(v.parts()[0].seconds, 30.0);
        // Adding to it keeps what it was as the first sample.
        let more = v.with(VoiceSample { centroid: vec![0.6, 0.8], seconds: 15.0, recorded: 9, ..Default::default() });
        assert_eq!((more.parts.len(), more.seconds), (2, 45.0));
        assert!((more.centroid[0] - 0.6).abs() < 1e-5);
        // A voiceprint with no parts written is written as before, so an older version reads it.
        let back = serde_json::to_string(&v).unwrap();
        assert!(!back.contains("parts"), "{back}");
        let again: Voiceprint = serde_json::from_str(&serde_json::to_string(&more).unwrap()).unwrap();
        assert_eq!(again, more);
    }

    #[test]
    fn a_voice_is_recognised_above_the_threshold_and_clearly_ahead() {
        let known = vec![
            Known { name: "李翔".into(), centroid: print(&[1.0, 0.0, 0.0]), ticked: false },
            Known { name: "Maya".into(), centroid: print(&[0.0, 1.0, 0.0]), ticked: false },
        ];
        assert_eq!(recognise(&known, &print(&[1.0, 0.2, 0.0])), Some(0));
        assert_eq!(recognise(&known, &print(&[0.1, 1.0, 0.1])), Some(1));
        // 0.4 alike: a stranger who sounds a bit like 李翔 is not named.
        assert_eq!(recognise(&known, &print(&[0.4, 0.0, 0.917])), None);
        // Alike with both: not guessed.
        assert_eq!(recognise(&known, &print(&[1.0, 1.0, 0.1])), None);
        assert_eq!(recognise(&[], &print(&[1.0])), None);
    }

    #[test]
    fn being_ticked_is_a_hint_not_a_limit() {
        let mut known = vec![Known { name: "李翔".into(), centroid: print(&[1.0, 0.0, 0.0]), ticked: false }, Known { name: "王磊".into(), centroid: print(&[0.0, 0.0, 1.0]), ticked: false }];
        // 0.53 alike: under the bar until 李翔 is ticked.
        let v = print(&[0.53, 0.848, 0.0]);
        assert_eq!(recognise(&known, &v), None);
        known[0].ticked = true;
        assert_eq!(recognise(&known, &v), Some(0));
        // Someone not ticked is still recognised.
        assert_eq!(recognise(&known, &print(&[0.0, 0.1, 1.0])), Some(1));
    }

    #[test]
    fn scores_like_a_meetings_are_told_apart() {
        // Scores as measured: the same person's sentences of a few seconds, and other people's.
        let at = |score: f32| print(&[score, (1.0 - score * score).sqrt(), 0.0]);
        let known = vec![Known { name: "李翔".into(), centroid: print(&[1.0, 0.0, 0.0]), ticked: false }];
        for same in [0.56, 0.59, 0.68, 0.74, 0.85] {
            assert_eq!(compare(&known, &at(same), 2.0).person, Some(0), "{same}");
        }
        for other in [0.05, 0.17, 0.24, 0.32, 0.4, 0.46] {
            assert_eq!(compare(&known, &at(other), 4.0).person, None, "{other}");
        }
    }

    #[test]
    fn a_short_sentence_names_nobody_however_alike() {
        let known = vec![Known { name: "李翔".into(), centroid: print(&[1.0, 0.0]), ticked: true }];
        let m = compare(&known, &print(&[0.9, 0.436]), RECOGNISE_SECONDS - 0.1);
        assert_eq!(m.person, None);
        // What it scored is still told, for the diagnostics, with the ticked person's lower bar.
        assert!((m.best.unwrap().1 - 0.9).abs() < 1e-3, "{m:?}");
        assert_eq!(m.threshold, RECOGNISE - TICKED_BONUS);
        assert_eq!(compare(&known, &print(&[0.9, 0.436]), RECOGNISE_SECONDS).person, Some(0));
    }

    #[test]
    fn the_runner_up_is_told_and_too_close_a_one_names_nobody() {
        let known = vec![
            Known { name: "李翔".into(), centroid: print(&[1.0, 0.0, 0.0]), ticked: false },
            Known { name: "Maya".into(), centroid: print(&[0.0, 1.0, 0.0]), ticked: true },
        ];
        // 0.58 with 李翔 and 0.62 with Maya, who is ticked: Maya is ahead, by more than the margin.
        let v = print(&[0.58, 0.62, 0.5288]);
        let m = compare(&known, &v, 3.0);
        assert_eq!((m.best.map(|b| b.0), m.runner_up.map(|b| b.0), m.person), (Some(1), Some(0), Some(1)));
        // Untick Maya: 0.62 against 0.58 is too close to call.
        let known: Vec<Known> = known.into_iter().map(|k| Known { ticked: false, ..k }).collect();
        assert_eq!(compare(&known, &v, 3.0).person, None);
    }

    #[test]
    fn a_speaker_is_compared_once_they_have_said_enough_and_against_the_unknown() {
        let known = vec![Known { name: "李翔".into(), centroid: print(&[1.0, 0.0, 0.0]), ticked: false }];
        let speech = print(&[0.7, 0.714, 0.0]);
        assert_eq!(compare_speaker(&known, &speech, SPEAKER_SECONDS - 0.5, &[]).person, None);
        assert_eq!(compare_speaker(&known, &speech, SPEAKER_SECONDS, &[]).person, Some(0));
        // Another unnamed speaker of the meeting is as like this one as 李翔's voice is: a stranger in two parts.
        assert_eq!(compare_speaker(&known, &speech, 10.0, &[print(&[0.4, 0.9, 0.17])]).person, None);
        assert_eq!(compare_speaker(&known, &speech, 10.0, &[print(&[0.0, 0.3, 0.95])]).person, Some(0));
        // A sentence the same way.
        assert_eq!(compare_among(&known, &speech, 2.0, &[print(&[0.4, 0.9, 0.17])]).person, None);
    }

    #[test]
    fn known_voices_are_the_people_with_a_voiceprint() {
        let mut a = person("李翔", &[]);
        a.voice = Some(Voiceprint { centroid: vec![1.0], ..Default::default() });
        let b = person("周宁", &[]);
        let k = known(&[a, b], &["id-李翔".to_string()]);
        assert_eq!(k.len(), 1);
        assert!(k[0].ticked);
    }

    #[test]
    fn aliases_are_written_as_the_name_and_say_what_was_heard() {
        let li = person("李翔", &[("小李", false), ("李想", true), ("Lee", false)]);
        let (text, fixes) = rewrite("李想 owns the price page, right?", &[&li]).unwrap();
        assert_eq!(text, "李翔 owns the price page, right?");
        assert_eq!(fixes, vec![Correction { heard: "李想".into(), name: "李翔".into(), misheard: true }]);
        let (text, fixes) = rewrite("Fifteen percent. 小李, can you ask lee?", &[&li]).unwrap();
        assert_eq!(text, "Fifteen percent. 李翔, can you ask 李翔?");
        assert_eq!(fixes.len(), 2);
        assert!(!fixes[0].misheard);
        // Not inside another word, and the right name stays.
        assert_eq!(rewrite("Fleet of 李翔", &[&li]), None);
        assert_eq!(rewrite("nothing here", &[&li]), None);
    }

    #[test]
    fn a_name_is_never_rewritten_inside_itself_or_someone_else() {
        // "翔" alone would be inside 李翔; "Ai" is inside another person's alias.
        let li = person("李翔", &[("翔", false)]);
        let wang = person("王翔宇", &[]);
        assert_eq!(rewrite("李翔 and 王翔宇", &[&li, &wang]), None);
        let (text, _) = rewrite("翔 said", &[&li, &wang]).unwrap();
        assert_eq!(text, "李翔 said");
    }

    #[test]
    fn misheard_spellings_are_found_by_sound() {
        let li = person("李翔", &[("李想", true)]);
        let lines = ["李响说下周发布", "我问了李响和李翔", "李想也同意", "理想的情况", "Maia 和 Maya"];
        let found = suggest_misheard(&li, &[], lines.iter().copied());
        assert_eq!(found[0], ("李响".to_string(), 2), "{found:?}");
        assert!(!found.iter().any(|(s, _)| s == "李想"), "already an alias");
        assert!(!found.iter().any(|(s, _)| s == "李翔"));
        assert!(found.iter().any(|(s, _)| s == "理想"), "理想 reads li xiang too");
        let maya = person("Maya", &[]);
        assert_eq!(suggest_misheard(&maya, &[], lines.iter().copied()), vec![("Maia".to_string(), 1)]);
        // Another saved person is never suggested.
        assert!(!suggest_misheard(&li, &["李响"], lines.iter().copied()).iter().any(|(s, _)| s == "李响"));
    }

    #[test]
    fn a_latin_name_is_heard_in_chinese_characters() {
        let li = person("Li Xiang", &[]);
        let found = suggest_misheard(&li, &[], ["明天李想来"].iter().copied());
        assert!(found.iter().any(|(s, _)| s == "李想"), "{found:?}");
    }

    #[test]
    fn the_prompt_only_carries_the_people_of_the_meeting() {
        let mut everyone: Vec<Person> = (0..40).map(|i| person(&format!("Person{i}"), &[("x", false)])).collect();
        everyone[3] = person("李翔", &[("小李", false), ("李想", true)]);
        let ticked = vec!["id-李翔".to_string()];
        let recognised = vec!["Person7".to_string()];
        let these = in_meeting(&everyone, &ticked, &recognised);
        assert_eq!(these.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["李翔", "Person7"]);
        let n = note(&these, true).unwrap();
        assert!(n.contains("李翔 (also called 小李; may be misheard as 李想)"), "{n}");
        assert!(!n.contains("Person8"));
        assert!(note(&[], true).is_none());
        let zh = note(&these, false).unwrap();
        assert!(zh.contains("也叫小李") && zh.contains("可能被听成李想"), "{zh}");
        // However many are ticked, at most MOST_IN_PROMPT go in.
        let all: Vec<String> = everyone.iter().map(|p| p.id.clone()).collect();
        assert_eq!(in_meeting(&everyone, &all, &[]).len(), MOST_IN_PROMPT);
        let g = glossary_with(&Glossary::parse("OpenAI"), &these);
        assert_eq!(g.terms.len(), 3);
        assert_eq!(g.terms[1].heard, vec!["小李".to_string(), "李想".to_string()]);
    }

    #[test]
    fn people_are_kept_in_a_file() {
        let dir = std::env::temp_dir().join(format!("alcyo-people-{}", std::process::id()));
        let path = People::path(&dir);
        let mut people = People::default();
        let id = people.add(person("李翔", &[("小李", false)]), 1000);
        people.get_mut(&id).unwrap().voice = Some(Voiceprint { centroid: vec![0.6, 0.8], samples: 1, seconds: 12.0, ..Default::default() });
        assert!(people.recognised("m1", &["李翔".to_string()]));
        assert!(!people.recognised("m1", &["李翔".to_string()]));
        people.save(&path).unwrap();
        let back = People::load(&path);
        assert_eq!(back, people);
        assert_eq!(back.voiceprints(), 1);
        assert!(back.voiceprint_bytes() > 0);
        std::fs::remove_dir_all(&dir).ok();
    }
}
