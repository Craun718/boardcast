//! The system's encoders on Windows, for the MP4 video: H.264 and AAC from Media Foundation. They come with Windows,
//! so the app carries no codec of its own for them and needs no licence.
//!
//! Media Foundation's sink writer does the whole of it: it finds the two encoders, feeds them, and lays the frames
//! and the sound out in the MP4 file. Driving the encoders by hand, to lay them out with crates/export/src/mp4.rs as
//! on Apple's platforms, would mean following each encoder's own way of taking and giving buffers (hardware encoders
//! work asynchronously), turning H.264 with start codes into the file's form, and finding the codec record and the
//! sound encoder's priming; the sink writer does all that, the same on every Windows. Its index goes after the frames,
//! which players and chat apps take for a file sent whole.
//!
//! Some editions of Windows have no Media Foundation: the N and KN editions without the Media Feature Pack, and
//! servers without the desktop. Its functions are looked up when first needed rather than linked, so the app still
//! starts there; `available` says no, the export panel says why, and the WebM video still works.

use anyhow::{bail, Context, Result};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use windows::core::{Interface, GUID, HRESULT, PCSTR, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

/// The video's bit rate. Handwriting on flat paper needs little; the same as on Apple's platforms.
const VIDEO_BITS: u32 = 2_000_000;
/// The frame rate the encoder is told; frames come only when the picture changes, each with its own time.
const VIDEO_FPS: u64 = 10;
/// Windows' AAC encoder takes 44.1 or 48 kHz only, so the kept sound (16 kHz) is brought up to this.
const AAC_RATE: u32 = 48_000;
/// 96 kbit/s, one of the four rates the encoder takes (12000, 16000, 20000 or 24000 bytes a second).
const AAC_BYTES_PER_SECOND: u32 = 12_000;
/// The sound goes to the sink writer in pieces this long, in samples at `AAC_RATE`: a tenth of a second.
const SOUND_PIECE: usize = 4_800;

type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Shutdown = unsafe extern "system" fn() -> HRESULT;
type Create = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type CreateAttributes = unsafe extern "system" fn(*mut *mut c_void, u32) -> HRESULT;
type CreateBuffer = unsafe extern "system" fn(u32, *mut *mut c_void) -> HRESULT;
type CreateFile = unsafe extern "system" fn(i32, i32, i32, PCWSTR, *mut *mut c_void) -> HRESULT;
type CreateWriter = unsafe extern "system" fn(PCWSTR, *mut c_void, *mut c_void, *mut *mut c_void) -> HRESULT;
#[cfg(test)]
type CreateReader = unsafe extern "system" fn(PCWSTR, *mut c_void, *mut *mut c_void) -> HRESULT;
type Enumerate = unsafe extern "system" fn(GUID, u32, *const MFT_REGISTER_TYPE_INFO, *const MFT_REGISTER_TYPE_INFO, *mut *mut *mut c_void, *mut u32) -> HRESULT;

/// Media Foundation's functions, found in its libraries.
struct Mf {
    startup: Startup,
    shutdown: Shutdown,
    media_type: Create,
    sample: Create,
    attributes: CreateAttributes,
    buffer: CreateBuffer,
    file: CreateFile,
    writer: CreateWriter,
    #[cfg(test)]
    reader: CreateReader,
    enumerate: Enumerate,
}

/// Media Foundation, if this Windows has it.
fn mf() -> Option<&'static Mf> {
    static MF: OnceLock<Option<Mf>> = OnceLock::new();
    MF.get_or_init(|| unsafe {
        // Only from the system's own folder.
        let plat = LoadLibraryExW(windows::core::w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let rw = LoadLibraryExW(windows::core::w!("mfreadwrite.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let find = |module: HMODULE, name: &'static [u8]| GetProcAddress(module, PCSTR(name.as_ptr()));
        Some(Mf {
            startup: std::mem::transmute::<unsafe extern "system" fn() -> isize, Startup>(find(plat, b"MFStartup\0")?),
            shutdown: std::mem::transmute::<unsafe extern "system" fn() -> isize, Shutdown>(find(plat, b"MFShutdown\0")?),
            media_type: std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(find(plat, b"MFCreateMediaType\0")?),
            sample: std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(find(plat, b"MFCreateSample\0")?),
            attributes: std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateAttributes>(find(plat, b"MFCreateAttributes\0")?),
            buffer: std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateBuffer>(find(plat, b"MFCreateMemoryBuffer\0")?),
            file: std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateFile>(find(plat, b"MFCreateFile\0")?),
            writer: std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateWriter>(find(rw, b"MFCreateSinkWriterFromURL\0")?),
            #[cfg(test)]
            reader: std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateReader>(find(rw, b"MFCreateSourceReaderFromURL\0")?),
            enumerate: std::mem::transmute::<unsafe extern "system" fn() -> isize, Enumerate>(find(plat, b"MFTEnumEx\0")?),
        })
    })
    .as_ref()
}

const MISSING: &str = "This Windows has no Media Foundation (an N edition without the Media Feature Pack), so it cannot make MP4 video. The WebM video works.";

fn check<T>(result: windows::core::Result<T>, what: &str) -> Result<T> {
    result.map_err(|e| anyhow::anyhow!("{what} failed: {} (HRESULT {:#010x})", e.message(), e.code().0))
}

/// An object a Media Foundation function makes.
unsafe fn made<T: Interface>(what: &str, make: impl FnOnce(*mut *mut c_void) -> HRESULT) -> Result<T> {
    let mut raw = null_mut();
    check(make(&mut raw).ok(), what)?;
    if raw.is_null() {
        bail!("{what} gave nothing");
    }
    Ok(unsafe { T::from_raw(raw) })
}

/// Media Foundation started on this thread, and stopped when this goes.
struct Started {
    mf: &'static Mf,
    com: bool,
}

impl Started {
    fn new() -> Result<Self> {
        let mf = mf().context(MISSING)?;
        // The sink writer is made of COM objects. A thread that already has COM another way keeps it.
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        // MFSTARTUP_LITE: no network sources are needed.
        if let Err(e) = check(unsafe { (mf.startup)(MF_VERSION, MFSTARTUP_LITE) }.ok(), "starting Media Foundation") {
            if com {
                unsafe { CoUninitialize() };
            }
            return Err(e);
        }
        Ok(Self { mf, com })
    }

    /// Whether an encoder from `major`/`subtype` is installed.
    fn has_encoder(&self, category: GUID, major: GUID, subtype: GUID) -> bool {
        let out = MFT_REGISTER_TYPE_INFO { guidMajorType: major, guidSubtype: subtype };
        let mut list: *mut *mut c_void = null_mut();
        let mut count = 0_u32;
        let flags = (MFT_ENUM_FLAG_SYNCMFT.0 | MFT_ENUM_FLAG_SORTANDFILTER.0) as u32;
        let found = unsafe { (self.mf.enumerate)(category, flags, null(), &out, &mut list, &mut count) }.is_ok();
        if !list.is_null() {
            unsafe {
                for i in 0..count as usize {
                    let activate = *list.add(i);
                    if !activate.is_null() {
                        drop(IMFActivate::from_raw(activate));
                    }
                }
                CoTaskMemFree(Some(list as *const c_void));
            }
        }
        found && count > 0
    }

    fn media_type(&self) -> Result<IMFMediaType> {
        unsafe { made("making a media type", |p| (self.mf.media_type)(p)) }
    }

    /// A sample holding `bytes`, from `at` for `ms`, both in ms.
    fn sample(&self, bytes: &[u8], at: f64, ms: f64) -> Result<IMFSample> {
        let length = u32::try_from(bytes.len()).context("a frame too big for Media Foundation")?;
        unsafe {
            let buffer: IMFMediaBuffer = made("making a buffer", |p| (self.mf.buffer)(length, p))?;
            let mut data: *mut u8 = null_mut();
            check(buffer.Lock(&mut data, None, None), "writing a buffer")?;
            if data.is_null() {
                let _ = buffer.Unlock();
                bail!("Media Foundation gave a buffer with nowhere to write");
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
            check(buffer.Unlock(), "writing a buffer")?;
            check(buffer.SetCurrentLength(length), "writing a buffer")?;
            let sample: IMFSample = made("making a sample", |p| (self.mf.sample)(p))?;
            check(sample.AddBuffer(&buffer), "making a sample")?;
            check(sample.SetSampleTime(hundred_ns(at)), "timing a sample")?;
            check(sample.SetSampleDuration(hundred_ns(ms.max(1.0))), "timing a sample")?;
            Ok(sample)
        }
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.mf.shutdown)();
            if self.com {
                CoUninitialize();
            }
        }
    }
}

/// Media Foundation's clock: hundreds of nanoseconds.
fn hundred_ns(ms: f64) -> i64 {
    (ms * 10_000.0).round() as i64
}

/// Whether this Windows can make MP4 video: Media Foundation is there, with an H.264 and an AAC encoder. Found out
/// once.
pub(crate) fn available() -> bool {
    static ABLE: OnceLock<bool> = OnceLock::new();
    *ABLE.get_or_init(|| {
        Started::new().is_ok_and(|mf| {
            mf.has_encoder(MFT_CATEGORY_VIDEO_ENCODER, MFMediaType_Video, MFVideoFormat_H264) && mf.has_encoder(MFT_CATEGORY_AUDIO_ENCODER, MFMediaType_Audio, MFAudioFormat_AAC)
        })
    })
}

/// A file written aside, removed when this goes.
struct Aside(std::path::PathBuf);

impl Drop for Aside {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn wide(path: &std::path::Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// RGBA at `w` by `h` as NV12, which the H.264 encoder takes as it is: the luma, then Cb and Cr interleaved at half
/// size, converted as BT.709 as for the other videos (crates/export/src/live.rs, yuv420).
fn nv12(rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (luma, cb, cr) = crate::live::yuv420(rgba, w, h);
    let mut out = luma;
    out.reserve(cb.len() * 2);
    for (b, r) in cb.into_iter().zip(cr) {
        out.push(b);
        out.push(r);
    }
    out
}

/// One channel at `rate` as 16-bit samples at `AAC_RATE`, drawn straight between the samples kept: speech has
/// little above the 8 kHz the kept sound holds anyway.
fn at_aac_rate(samples: &[f32], rate: u32) -> Vec<i16> {
    if samples.is_empty() {
        return vec![];
    }
    let n = (samples.len() as u64 * u64::from(AAC_RATE) / u64::from(rate)) as usize;
    let step = f64::from(rate) / f64::from(AAC_RATE);
    (0..n)
        .map(|i| {
            let at = i as f64 * step;
            let k = at as usize;
            let (a, b) = (samples[k.min(samples.len() - 1)], samples[(k + 1).min(samples.len() - 1)]);
            let s = f64::from(a) + (f64::from(b) - f64::from(a)) * (at - k as f64);
            (s.clamp(-1.0, 1.0) * 32767.0).round() as i16
        })
        .collect()
}

/// The frames, each `(when, in ms, and its RGBA at width by height)`, and the sound (one channel at `rate`) as an MP4
/// file of H.264 and AAC that runs `end_ms`.
pub(crate) fn mp4(width: u32, height: u32, frames: impl Iterator<Item = Result<(f64, Vec<u8>)>>, end_ms: f64, sound: &[f32], rate: u32) -> Result<Vec<u8>> {
    let mf = Started::new()?;
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let aside = Aside(std::env::temp_dir().join(format!("alcyo-video-{}-{}.mp4", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed))));
    let path = wide(&aside.0);
    let (w, h) = (width as usize, height as usize);
    let pcm = at_aac_rate(sound, rate);
    unsafe {
        let attributes: IMFAttributes = made("making the writer's settings", |p| (mf.mf.attributes)(p, 4))?;
        check(attributes.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4), "choosing MP4")?;
        // Frames are drawn as fast as the encoder takes them; nothing waits on a clock.
        check(attributes.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1), "setting up the writer")?;
        // The index stays after the frames: asked to put it first (MF_MPEG4SINK_MOOV_BEFORE_MDAT), Windows Server 2022's
        // sink writer wrote it over the start of the frames, leaving no `mdat`. Players read it at the end just as well.
        // The file opened to read as well as write, as the sink writer may read back what it wrote.
        let file: IMFByteStream = made("opening the video file", |p| (mf.mf.file)(MF_ACCESSMODE_READWRITE.0, MF_OPENMODE_DELETE_IF_EXIST.0, MF_FILEFLAGS_NONE.0, PCWSTR(path.as_ptr()), p))?;
        let writer: IMFSinkWriter = made("starting the video writer", |p| (mf.mf.writer)(PCWSTR(path.as_ptr()), file.as_raw(), attributes.as_raw(), p))?;

        let frame_size = (u64::from(width) << 32) | u64::from(height);
        let video_type = |subtype: &GUID| -> Result<IMFMediaType> {
            let t = mf.media_type()?;
            check(t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video), "describing the video")?;
            check(t.SetGUID(&MF_MT_SUBTYPE, subtype), "describing the video")?;
            check(t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32), "describing the video")?;
            check(t.SetUINT64(&MF_MT_FRAME_SIZE, frame_size), "describing the video")?;
            check(t.SetUINT64(&MF_MT_FRAME_RATE, (VIDEO_FPS << 32) | 1), "describing the video")?;
            check(t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1), "describing the video")?;
            Ok(t)
        };
        let encoded = video_type(&MFVideoFormat_H264)?;
        check(encoded.SetUINT32(&MF_MT_AVG_BITRATE, VIDEO_BITS), "describing the video")?;
        // Baseline has no B-frames, so frames stay in order (as on Apple, where reordering is off): with High,
        // Windows' encoder reorders and the sink writer shifts every frame one frame late, with no edit list.
        check(encoded.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32), "describing the video")?;
        let video = check(writer.AddStream(&encoded), "adding the video")?;
        check(writer.SetInputMediaType(video, &video_type(&MFVideoFormat_NV12)?, None::<&IMFAttributes>), "giving the video encoder its pictures")?;

        let audio = if pcm.is_empty() {
            None
        } else {
            let audio_type = |subtype: &GUID| -> Result<IMFMediaType> {
                let t = mf.media_type()?;
                check(t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio), "describing the sound")?;
                check(t.SetGUID(&MF_MT_SUBTYPE, subtype), "describing the sound")?;
                check(t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16), "describing the sound")?;
                check(t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AAC_RATE), "describing the sound")?;
                check(t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1), "describing the sound")?;
                Ok(t)
            };
            let encoded = audio_type(&MFAudioFormat_AAC)?;
            check(encoded.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AAC_BYTES_PER_SECOND), "describing the sound")?;
            // Raw AAC frames, as an MP4 holds them.
            check(encoded.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0), "describing the sound")?;
            let stream = check(writer.AddStream(&encoded), "adding the sound")?;
            let pcm_type = audio_type(&MFAudioFormat_PCM)?;
            check(pcm_type.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2), "describing the sound")?;
            check(pcm_type.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AAC_RATE * 2), "describing the sound")?;
            check(writer.SetInputMediaType(stream, &pcm_type, None::<&IMFAttributes>), "giving the sound encoder its samples")?;
            Some(stream)
        };
        check(writer.BeginWriting(), "starting the video")?;

        // The sound goes in beside the frames, a little ahead of them, so the writer need not hold much of either.
        let piece_ms = SOUND_PIECE as f64 * 1000.0 / f64::from(AAC_RATE);
        let mut heard = 0_usize;
        let mut sound_until = |until_ms: f64| -> Result<()> {
            let Some(stream) = audio else { return Ok(()) };
            while heard < pcm.len() && heard as f64 * 1000.0 / f64::from(AAC_RATE) <= until_ms {
                let piece = &pcm[heard..(heard + SOUND_PIECE).min(pcm.len())];
                let bytes: Vec<u8> = piece.iter().flat_map(|s| s.to_le_bytes()).collect();
                let at = heard as f64 * 1000.0 / f64::from(AAC_RATE);
                check(writer.WriteSample(stream, &mf.sample(&bytes, at, piece.len() as f64 * 1000.0 / f64::from(AAC_RATE))?), "writing the sound")?;
                heard += piece.len();
            }
            Ok(())
        };
        let mut frames = frames.peekable();
        let mut written = 0;
        while let Some(frame) = frames.next() {
            let (t, rgba) = frame?;
            if rgba.len() != w * h * 4 {
                bail!("a frame is not {width} by {height}");
            }
            // Each frame shows until the next, the last until the end.
            let next = match frames.peek() {
                Some(Ok((next, _))) => *next,
                _ => end_ms.max(t + 1.0),
            };
            sound_until(t + 10.0 * piece_ms)?;
            check(writer.WriteSample(video, &mf.sample(&nv12(&rgba, w, h), t, next - t)?), "encoding a frame")?;
            written += 1;
        }
        if written == 0 {
            bail!("no frames to encode");
        }
        sound_until(f64::INFINITY)?;
        check(writer.Finalize(), "finishing the video")?;
        // The file is closed when the writer and the stream go.
        drop(writer);
        let _ = file.Close();
        drop(file);
    }
    drop(mf);
    std::fs::read(&aside.0).with_context(|| format!("reading {}", aside.0.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The boxes at the top of an MP4, or inside one: each its kind and its body.
    fn children(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
        let mut out = vec![];
        let mut at = 0;
        while at + 8 <= data.len() {
            let mut size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
            let kind: [u8; 4] = data[at + 4..at + 8].try_into().unwrap();
            let mut head = 8;
            if size == 1 {
                size = u64::from_be_bytes(data[at + 8..at + 16].try_into().unwrap()) as usize;
                head = 16;
            } else if size == 0 {
                size = data.len() - at;
            }
            let kinds: Vec<String> = out.iter().map(|(k, b): &([u8; 4], &[u8])| format!("{}:{}", String::from_utf8_lossy(k), b.len())).collect();
            assert!(size >= head && at + size <= data.len(), "box {:?} of {size} bytes at {at} runs past the end ({} bytes), after {kinds:?}", String::from_utf8_lossy(&kind), data.len());
            out.push((kind, &data[at + head..at + size]));
            at += size;
        }
        out
    }

    fn find<'a>(data: &'a [u8], kind: &[u8; 4]) -> Vec<&'a [u8]> {
        children(data).into_iter().filter(|(k, _)| k == kind).map(|(_, b)| b).collect()
    }

    /// Windows' encoders, as the MP4 video uses them, on the Windows this runs on (the windows package job): a short
    /// clip with a tone is a well-formed MP4 with an H.264 and an AAC track, and Media Foundation plays it back,
    /// decoding every frame and the sound.
    #[test]
    fn media_foundation_makes_a_playable_mp4() {
        if !available() {
            // Only an N edition without the Media Feature Pack; the runner has it.
            assert!(std::env::var_os("CI").is_none(), "the CI runner should have Media Foundation");
            return;
        }
        let (w, h) = (320_u32, 240_u32);
        // Twenty frames a tenth of a second apart, a bar moving across, then held to two seconds.
        let frames = (0..20).map(|i| {
            let mut rgba = vec![255_u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in (i * 12)..(i * 12 + 20) {
                    let at = ((y * w + x.min(w - 1)) * 4) as usize;
                    rgba[at..at + 3].copy_from_slice(&[30, 30, 30]);
                }
            }
            Ok((f64::from(i) * 100.0, rgba))
        });
        // Two seconds of a tone at 16 kHz.
        let tone: Vec<f32> = (0..32_000).map(|i| 0.3 * (i as f32 * 440.0 * std::f32::consts::TAU / 16_000.0).sin()).collect();
        let file = mp4(w, h, frames, 2000.0, &tone, 16_000).unwrap();
        if let Some(dir) = std::env::var_os("ALCYO_MP4_SAMPLE") {
            std::fs::write(std::path::Path::new(&dir).join("windows-encoders.mp4"), &file).unwrap();
        }

        // Its boxes: a file type, the index with a video and a sound track, and the frames.
        let top: Vec<[u8; 4]> = children(&file).iter().map(|(k, _)| *k).collect();
        assert_eq!(top[0], *b"ftyp", "{top:?}");
        assert!(top.contains(b"moov") && top.contains(b"mdat"), "{top:?}");
        let moov = find(&file, b"moov")[0];
        let tracks = find(moov, b"trak");
        assert_eq!(tracks.len(), 2, "a video and a sound track");
        let entries: Vec<[u8; 4]> = tracks
            .iter()
            .map(|trak| {
                let stbl = find(find(find(find(trak, b"mdia")[0], b"minf")[0], b"stbl")[0], b"stsd")[0];
                // stsd: version and flags, a count, then the first entry.
                stbl[12..16].try_into().unwrap()
            })
            .collect();
        assert!(entries.contains(b"avc1") && entries.contains(b"mp4a"), "{entries:?}");

        // Played back by Media Foundation: every frame decodes, and so does the sound.
        let started = Started::new().unwrap();
        let dir = std::env::temp_dir().join(format!("alcyo-mp4-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip.mp4");
        std::fs::write(&path, &file).unwrap();
        let name = wide(&path);
        unsafe {
            let reader: IMFSourceReader = made("opening the clip", |p| (started.mf.reader)(PCWSTR(name.as_ptr()), null_mut(), p)).unwrap();
            let decoded = |stream: MF_SOURCE_READER_CONSTANTS, subtype: GUID, major: GUID| -> (usize, i64, i64) {
                let want = started.media_type().unwrap();
                want.SetGUID(&MF_MT_MAJOR_TYPE, &major).unwrap();
                want.SetGUID(&MF_MT_SUBTYPE, &subtype).unwrap();
                reader.SetCurrentMediaType(stream.0 as u32, None, &want).unwrap();
                let (mut count, mut first, mut last) = (0, None, 0);
                loop {
                    let mut flags = 0_u32;
                    let mut at = 0_i64;
                    let mut sample: Option<IMFSample> = None;
                    reader.ReadSample(stream.0 as u32, 0, None, Some(&mut flags as *mut u32), Some(&mut at as *mut i64), Some(&mut sample as *mut Option<IMFSample>)).unwrap();
                    if sample.is_some() {
                        count += 1;
                        first.get_or_insert(at);
                        last = at;
                    }
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        break;
                    }
                }
                (count, first.unwrap_or(0), last)
            };
            let (frames, first, last) = decoded(MF_SOURCE_READER_FIRST_VIDEO_STREAM, MFVideoFormat_NV12, MFMediaType_Video);
            assert_eq!(frames, 20, "every frame decodes");
            assert!(first.abs() <= hundred_ns(50.0), "the first frame shows at 0 s, not {first}");
            assert!((last - hundred_ns(1900.0)).abs() <= hundred_ns(50.0), "the last frame shows at 1.9 s, not {last}");
            let (pieces, _, last) = decoded(MF_SOURCE_READER_FIRST_AUDIO_STREAM, MFAudioFormat_PCM, MFMediaType_Audio);
            assert!(pieces > 0, "the sound decodes");
            assert!(last >= hundred_ns(1500.0), "the sound runs about two seconds, last piece at {last}");
        }
        drop(started);
        // And by FFmpeg, when the runner has it.
        if let Ok(out) = std::process::Command::new("ffprobe").args(["-v", "error", "-show_entries", "stream=codec_name", "-of", "csv=p=0"]).arg(&path).output() {
            let streams = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && streams.contains("h264") && streams.contains("aac"), "ffprobe: {streams} {}", String::from_utf8_lossy(&out.stderr));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
