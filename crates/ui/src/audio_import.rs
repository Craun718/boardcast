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
    Finished {
        error: Option<ImportError>,
        audio: Result<Option<f64>, String>,
    },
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
            let mut audio = Ok(None);
            let error = match ear_for(&models, &speech) {
                Ok((ear, _, _)) => {
                    let mut ear = ear.wait_for_turns();
                    let mut output_path = None;
                    let mut keeper = match output {
                        Ok(Some(path)) => {
                            let result = Keeper::create(&path);
                            output_path = Some(path);
                            result.map_err(|error| format!("{error:#}")).map(Some)
                        }
                        Ok(None) => Ok(None),
                        Err(error) => Err(error),
                    };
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
                                if let Ok(Some(writer)) = &mut keeper {
                                    if let Err(error) = writer.write(pcm) {
                                        keeper = Err(format!("{error:#}"));
                                    }
                                }
                                samples += pcm.len() as u64;
                                progress
                                    .store(samples * 1000 / SAMPLE_RATE as u64, Ordering::Relaxed);
                                ear.feed(pcm, &mut heard);
                            }
                        }
                        Ok(())
                    })();
                    ear.finish(&mut heard);
                    submit(&mut batch);
                    audio = keeper.and_then(|writer| match writer {
                        Some(writer) if samples > 0 => writer
                            .finish()
                            .map(Some)
                            .map_err(|error| format!("{error:#}")),
                        _ => Ok(None),
                    });
                    if !matches!(audio, Ok(Some(_))) {
                        if let Some(path) = output_path {
                            let _ = std::fs::remove_file(path);
                        }
                    }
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
