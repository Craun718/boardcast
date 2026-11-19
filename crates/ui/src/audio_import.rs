use crate::pipeline::{ear_for, Speech};
use boardcast_audio::{file::AudioFile, keep::Keeper, Sentence, SAMPLE_RATE};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{channel, sync_channel, Receiver, Sender},
        Arc,
    },
    thread,
};

pub enum AudioImport {
    Checking {
        name: String,
        result: Receiver<anyhow::Result<AudioFile>>,
    },
    Running(RecordingImport),
}

pub enum ImportError {
    Decode(String),
    Recognition(String),
    WorkerStopped,
}

pub enum ImportUpdate {
    Batch {
        sentences: Vec<Sentence>,
        resume: Sender<()>,
    },
    Audio(AudioPiece),
    Finished {
        error: Option<ImportError>,
        audio: Result<(), String>,
    },
}

pub struct AudioPiece {
    pub name: String,
    pub start: u64,
    pub seconds: f64,
}

const CHECKPOINT_SAMPLES: u64 = SAMPLE_RATE as u64 * 30;

struct AudioCheckpoint {
    path: PathBuf,
    first_sample: u64,
    writer: Option<Keeper>,
}

impl AudioCheckpoint {
    fn write(&mut self, start: u64, samples: u64, pcm: &[f32], tx: &std::sync::mpsc::SyncSender<ImportUpdate>) -> anyhow::Result<()> {
        if self.writer.is_none() {
            self.first_sample = samples;
            self.writer = Some(Keeper::create(&self.pending(start))?);
        }
        if let Some(writer) = &mut self.writer {
            writer.write(pcm)?;
        }
        if samples + pcm.len() as u64 - self.first_sample >= CHECKPOINT_SAMPLES {
            self.finish_piece(start, tx)?;
        }
        Ok(())
    }

    fn stamp(&self, start: u64) -> u64 {
        start + self.first_sample * 1000 / SAMPLE_RATE as u64
    }

    fn pending(&self, start: u64) -> PathBuf {
        self.path.with_file_name(format!("audio-{}.opus.part", self.stamp(start)))
    }

    fn finish_piece(&mut self, start: u64, tx: &std::sync::mpsc::SyncSender<ImportUpdate>) -> anyhow::Result<()> {
        if let Some(writer) = self.writer.take() {
            let start = self.stamp(start);
            let name = format!("audio-{start}.opus");
            let pending = self.path.with_file_name(format!("{name}.part"));
            let seconds = writer.finish()?;
            std::fs::rename(pending, self.path.with_file_name(&name))?;
            let _ = tx.send(ImportUpdate::Audio(AudioPiece { name, start, seconds }));
        }
        Ok(())
    }
}

pub struct RecordingImport {
    pub meeting: u64,
    pub start: u64,
    pub name: String,
    pub updates: Receiver<ImportUpdate>,
    pub waiting: Option<(u64, Sender<()>)>,
    pub cancel: Arc<AtomicBool>,
    pub processed_ms: Arc<AtomicU64>,
    pub model_failed: bool,
    pub shown_second: u64,
}

impl AudioImport {
    pub fn check(path: PathBuf) -> Self {
        let name = path
            .file_stem()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let (tx, result) = channel();
        thread::spawn(move || {
            let _ = tx.send(AudioFile::open(&path));
        });
        Self::Checking { name, result }
    }
}

impl RecordingImport {
    pub fn start(
        meeting: u64,
        start: u64,
        name: String,
        mut input: AudioFile,
        models: PathBuf,
        speech: Speech,
        output: Result<Option<PathBuf>, String>,
    ) -> Self {
        let (tx, updates) = sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let processed_ms = Arc::new(AtomicU64::new(0));
        let (stop, progress) = (cancel.clone(), processed_ms.clone());
        thread::spawn(move || {
            let mut audio = Ok(());
            let error = match ear_for(&models, &speech) {
                Ok((ear, _, _)) => {
                    let mut ear = ear.wait_for_turns();
                    let mut output = output.map(|path| path.map(|path| AudioCheckpoint { path, first_sample: 0, writer: None }));
                    let mut samples = 0;
                    let mut batch = Vec::new();
                    let mut chars = 0;
                    let submit = |batch: &mut Vec<Sentence>| {
                        if batch.is_empty() {
                            return;
                        }
                        let (resume, settled) = channel();
                        if tx
                            .send(ImportUpdate::Batch {
                                sentences: std::mem::take(batch),
                                resume,
                            })
                            .is_err()
                            || settled.recv().is_err()
                        {
                            stop.store(true, Ordering::Relaxed);
                        }
                    };
                    let mut heard = |sentence: Sentence| {
                        let length = sentence.text.chars().count();
                        if chars + length > 1500 && !batch.is_empty() {
                            submit(&mut batch);
                            chars = 0;
                        }
                        chars += length;
                        batch.push(sentence);
                        if batch.len() == 8 || chars >= 1500 {
                            submit(&mut batch);
                            chars = 0;
                        }
                    };
                    let read: anyhow::Result<()> = (|| {
                        while !stop.load(Ordering::Relaxed) {
                            let Some(block) = input.read_block()? else {
                                break;
                            };
                            for pcm in block.chunks(SAMPLE_RATE as usize / 10) {
                                if stop.load(Ordering::Relaxed) {
                                    break;
                                }
                                let first_sample = samples;
                                samples += pcm.len() as u64;
                                progress.store(samples * 1000 / SAMPLE_RATE as u64, Ordering::Relaxed);
                                if let Ok(Some(checkpoint)) = &mut output {
                                    if let Err(error) = checkpoint.write(start, first_sample, pcm, &tx) {
                                        checkpoint.writer.take();
                                        let _ = std::fs::remove_file(checkpoint.pending(start));
                                        output = Err(format!("{error:#}"));
                                    }
                                }
                                ear.feed(pcm, &mut heard);
                            }
                        }
                        Ok(())
                    })();
                    ear.finish(&mut heard);
                    submit(&mut batch);
                    audio = output.and_then(|checkpoint| {
                        if let Some(mut checkpoint) = checkpoint {
                            if let Err(error) = checkpoint.finish_piece(start, &tx) {
                                let _ = std::fs::remove_file(checkpoint.pending(start));
                                return Err(format!("{error:#}"));
                            }
                        }
                        Ok(())
                    });
                    read.err()
                        .map(|error| ImportError::Decode(format!("{error:#}")))
                }
                Err(error) => Some(ImportError::Recognition(format!("{error:#}"))),
            };
            let _ = tx.send(ImportUpdate::Finished { error, audio });
        });
        Self {
            meeting,
            start,
            name,
            updates,
            waiting: None,
            cancel,
            processed_ms,
            model_failed: false,
            shown_second: 0,
        }
    }
}
