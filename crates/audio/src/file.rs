//! Streaming WAV, MP3 and M4A decoding for the speech pipeline.

use crate::SAMPLE_RATE;
use anyhow::{Context, Result, bail};
use std::{
    fs::File,
    io::{self, ErrorKind, Read, Seek, SeekFrom, Take},
    path::Path,
};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{Decoder, DecoderOptions},
    errors::Error,
    formats::{FormatOptions, FormatReader},
    io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions},
    meta::MetadataOptions,
    probe::Hint,
};

pub struct AudioFile {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    expected_frames: Option<u64>,
    frames: u64,
    expected_media_end: Option<u64>,
    media_end: u64,
    first: Option<Vec<f32>>,
    rate: u32,
    weight: u32,
    sum: f64,
}

impl AudioFile {
    /// Validate by decoding the first block, keeping it for processing.
    pub fn open(path: &Path) -> Result<Self> {
        let mut hint = Hint::new();
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        hint.with_extension(&extension);
        let probe = |source: Box<dyn MediaSource>| {
            symphonia::default::get_probe().format(
                &hint,
                MediaSourceStream::new(source, MediaSourceStreamOptions::default()),
                &FormatOptions {
                    enable_gapless: true,
                    ..Default::default()
                },
                &MetadataOptions::default(),
            )
        };
        let format = match probe(Box::new(File::open(path)?)) {
            Err(Error::IoError(error))
                if extension == "m4a" && error.kind() == ErrorKind::UnexpectedEof =>
            {
                let mut file = File::open(path)?;
                let Some(end) = m4a_trailing_data_offset(&mut file)? else {
                    return Err(error.into());
                };
                file.rewind()?;
                probe(Box::new(BoundedFile {
                    reader: file.take(end),
                    end,
                }))?
                .format
            }
            result => result?.format,
        };
        let track = format.default_track().context("no audio track")?;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())?;
        let mut audio = Self {
            track: track.id,
            expected_frames: track.codec_params.n_frames.filter(|_| extension == "wav"),
            // For ISOBMFF this is the media duration in the packet time base,
            // which need not be the same as the number of decoded PCM frames.
            expected_media_end: track.codec_params.n_frames.filter(|&duration| {
                extension == "m4a" && duration != u64::MAX && duration != u64::from(u32::MAX)
            }),
            media_end: 0,
            format,
            decoder,
            frames: 0,
            first: None,
            rate: 0,
            weight: 0,
            sum: 0.0,
        };
        audio.first = Some(audio.read_block()?.context("the audio file is empty")?);
        Ok(audio)
    }

    pub fn read_block(&mut self) -> Result<Option<Vec<f32>>> {
        if let Some(first) = self.first.take() {
            return Ok(Some(first));
        }
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => {
                    if self
                        .expected_frames
                        .is_some_and(|expected| self.frames < expected)
                    {
                        bail!("the WAV ended before its declared length");
                    }
                    if self
                        .expected_media_end
                        .is_some_and(|end| self.media_end < end)
                    {
                        bail!("the M4A ended before its declared length");
                    }
                    return Ok(None);
                }
                Err(error) => return Err(error.into()),
            };
            if packet.track_id() != self.track {
                continue;
            }
            let decoded = self.decoder.decode(&packet)?;
            self.media_end = self.media_end.max(packet.ts().saturating_add(packet.dur()));
            let spec = *decoded.spec();
            let channels = spec.channels.count();
            if spec.rate == 0 || channels == 0 || (self.rate != 0 && self.rate != spec.rate) {
                bail!("invalid or changing audio format");
            }
            self.rate = spec.rate;
            self.frames += decoded.frames() as u64;
            let mut interleaved = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
            interleaved.copy_interleaved_ref(decoded);
            let mut pcm = Vec::new();
            for frame in interleaved.samples().chunks_exact(channels) {
                let mono = frame
                    .iter()
                    .filter(|sample| sample.is_finite())
                    .map(|&sample| f64::from(sample.clamp(-1.0, 1.0)))
                    .sum::<f64>()
                    / channels as f64;
                // Average over each output sample's interval. The integer phase carries across packets.
                let mut remaining = SAMPLE_RATE as u32;
                while remaining > 0 {
                    let weight = remaining.min(self.rate - self.weight);
                    self.sum += mono * f64::from(weight);
                    self.weight += weight;
                    remaining -= weight;
                    if self.weight == self.rate {
                        pcm.push((self.sum / f64::from(self.rate)) as f32);
                        self.weight = 0;
                        self.sum = 0.0;
                    }
                }
            }
            if !pcm.is_empty() {
                return Ok(Some(pcm));
            }
        }
    }
}

// Symphonia scans top-level boxes before decoding. Some recordings append
// bytes after the media and index that it mistakes for an oversized box.
fn m4a_trailing_data_offset(file: &mut File) -> io::Result<Option<u64>> {
    let length = file.metadata()?.len();
    let mut offset = 0;
    let mut has_media = false;
    let mut has_index = false;
    while length - offset >= 8 {
        file.seek(SeekFrom::Start(offset))?;
        let mut size = [0; 4];
        let mut kind = [0; 4];
        file.read_exact(&mut size)?;
        file.read_exact(&mut kind)?;
        let (size, header_size) = match u32::from_be_bytes(size) {
            0 => (length - offset, 8),
            1 if length - offset >= 16 => {
                let mut extended = [0; 8];
                file.read_exact(&mut extended)?;
                (u64::from_be_bytes(extended), 16)
            }
            1 => return Ok(None),
            size => (u64::from(size), 8),
        };
        if &kind == b"moof" || size < header_size {
            return Ok(None);
        }
        if size > length - offset {
            let invalid_kind = kind.iter().any(|&byte| byte < b' ');
            return Ok((has_media && has_index && invalid_kind).then_some(offset));
        }
        has_media |= &kind == b"mdat";
        has_index |= &kind == b"moov";
        offset += size;
    }
    Ok(None)
}

struct BoundedFile {
    reader: Take<File>,
    end: u64,
}

impl Read for BoundedFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buf)
    }
}

impl Seek for BoundedFile {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let pos = match pos {
            SeekFrom::End(delta) => SeekFrom::Start(
                self.end
                    .checked_add_signed(delta)
                    .ok_or_else(|| io::Error::from(ErrorKind::InvalidInput))?,
            ),
            other => other,
        };
        let offset = self.reader.get_mut().seek(pos)?;
        self.reader.set_limit(self.end.saturating_sub(offset));
        Ok(offset)
    }
}

impl MediaSource for BoundedFile {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_downmix_and_resampling_keep_phase_across_blocks() {
        // One second of stereo PCM. Its two channels average to 0.25.
        let frames = 44_100_u32;
        let bytes = frames * 4;
        let mut wave = b"RIFF".to_vec();
        wave.extend_from_slice(&(bytes + 36).to_le_bytes());
        wave.extend_from_slice(b"WAVEfmt ");
        wave.extend_from_slice(&16_u32.to_le_bytes());
        wave.extend_from_slice(&1_u16.to_le_bytes());
        wave.extend_from_slice(&2_u16.to_le_bytes());
        wave.extend_from_slice(&frames.to_le_bytes());
        wave.extend_from_slice(&bytes.to_le_bytes());
        wave.extend_from_slice(&4_u16.to_le_bytes());
        wave.extend_from_slice(&16_u16.to_le_bytes());
        wave.extend_from_slice(b"data");
        wave.extend_from_slice(&bytes.to_le_bytes());
        for _ in 0..frames {
            wave.extend_from_slice(&16_384_i16.to_le_bytes());
            wave.extend_from_slice(&0_i16.to_le_bytes());
        }
        let path =
            std::env::temp_dir().join(format!("boardcast-decode-{}.wav", std::process::id()));
        std::fs::write(&path, &wave).unwrap();
        let mut decoded = AudioFile::open(&path).unwrap();
        let mut samples = 0;
        while let Some(block) = decoded.read_block().unwrap() {
            assert!(block.iter().all(|sample| (sample - 0.25).abs() < 1e-6));
            samples += block.len();
        }
        assert_eq!(samples, SAMPLE_RATE as usize);
        drop(decoded);

        std::fs::write(&path, &wave[..wave.len() - 4]).unwrap();
        let mut decoded = AudioFile::open(&path).unwrap();
        assert!(
            loop {
                match decoded.read_block() {
                    Ok(Some(_)) => {}
                    Ok(None) => break false,
                    Err(_) => break true,
                }
            },
            "a truncated WAV should report an error after its valid blocks"
        );
        drop(decoded);

        std::fs::write(&path, b"not audio").unwrap();
        assert!(AudioFile::open(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn m4a_decodes_aac_lc_and_alac() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for name in ["aac-lc.m4a", "alac.m4a"] {
            let mut decoded = AudioFile::open(&fixtures.join(name)).unwrap();
            let mut samples = Vec::new();
            while let Some(block) = decoded.read_block().unwrap() {
                assert!(block.len() < SAMPLE_RATE as usize);
                samples.extend(block);
            }
            // The AAC file can include encoder padding. Both files contain a 440 Hz tone.
            assert!(
                (3900..4900).contains(&samples.len()),
                "{name}: {}",
                samples.len()
            );
            assert!(samples.iter().all(|sample| sample.is_finite()));
            let crossings = samples[1000..3000]
                .windows(2)
                .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
                .count();
            assert!((54..=56).contains(&crossings), "{name}: {crossings}");
        }
    }

    #[test]
    fn m4a_decodes_with_invalid_trailing_data() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/aac-lc.m4a");
        let mut bytes = std::fs::read(&fixture).unwrap();
        bytes.extend_from_slice(&[0, 0, 16, 0, 2, 0, 0, 0, 1]);
        let mut file = tempfile::Builder::new().suffix(".m4a").tempfile().unwrap();
        std::io::Write::write_all(&mut file, &bytes).unwrap();

        let decode = |path: &Path| {
            let mut audio = AudioFile::open(path).unwrap();
            let mut samples = Vec::new();
            while let Some(block) = audio.read_block().unwrap() {
                samples.extend(block);
            }
            samples
        };
        assert_eq!(decode(file.path()), decode(&fixture));
    }

    #[test]
    fn m4a_with_truncated_media_reports_an_error_after_valid_packets() {
        // A two-second 440 Hz AAC tone with its sample table intact and media cut short.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/truncated.m4a");
        let mut decoded = AudioFile::open(&path).unwrap();
        assert!(decoded.read_block().unwrap().is_some());
        loop {
            match decoded.read_block() {
                Ok(Some(_)) => {}
                Ok(None) => panic!("truncated M4A reported a clean end"),
                Err(error) => {
                    assert_eq!(
                        error.to_string(),
                        "the M4A ended before its declared length"
                    );
                    break;
                }
            }
        }
    }

    #[test]
    fn bundled_demo_mp3_decodes_incrementally() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../landing/public/media/en-office-plan.mp3");
        let mut decoded = AudioFile::open(&path).unwrap();
        let mut total = 0;
        while let Some(block) = decoded.read_block().unwrap() {
            assert!(block.len() < SAMPLE_RATE as usize);
            assert!(block.iter().all(|sample| sample.is_finite()));
            total += block.len();
        }
        assert!(total > 60 * SAMPLE_RATE as usize);
    }
}
