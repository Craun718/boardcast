//! The system's encoders on Apple's platforms, for the MP4 video: H.264 from VideoToolbox and AAC from AudioToolbox.
//! They come with the system, so the app carries no codec of its own for them and needs no licence. Only the
//! encoding is here; crates/export/src/mp4.rs lays the frames and packets out in the file.
//!
//! Plain C functions of the system's frameworks, called directly: the few needed don't warrant bindings.

use crate::mp4::Sample;
use anyhow::{bail, Context, Result};
use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::Mutex;

type OSStatus = i32;
type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFIndex = isize;

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

impl CMTime {
    fn ms(ms: i64) -> Self {
        Self { value: ms, timescale: 1000, flags: 1, epoch: 0 }
    }

    /// No time: as the duration of a frame, "not known"; as where to finish, "everything".
    fn invalid() -> Self {
        Self { value: 0, timescale: 0, flags: 0, epoch: 0 }
    }
}

const NUMBER_SINT32: CFIndex = 3;
const UTF8: u32 = 0x0800_0100;
/// 'avc1'.
const H264: u32 = 0x6176_6331;
/// '420v': 4:2:0 in two planes, luma then chroma interleaved, video range: what the hardware encoder takes as it is.
const NV12: u32 = 0x3432_3076;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanFalse: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: [usize; 6];
    static kCFTypeDictionaryValueCallBacks: [usize; 5];
    fn CFRelease(cf: CFTypeRef);
    fn CFNumberCreate(allocator: CFTypeRef, kind: CFIndex, value: *const c_void) -> CFTypeRef;
    fn CFDictionaryCreate(allocator: CFTypeRef, keys: *const CFTypeRef, values: *const CFTypeRef, count: CFIndex, key_callbacks: *const c_void, value_callbacks: *const c_void) -> CFDictionaryRef;
    fn CFDictionaryGetValue(dictionary: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef;
    fn CFArrayGetCount(array: CFTypeRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: CFIndex) -> CFTypeRef;
    fn CFBooleanGetValue(boolean: CFTypeRef) -> u8;
    fn CFDataGetLength(data: CFTypeRef) -> CFIndex;
    fn CFDataGetBytePtr(data: CFTypeRef) -> *const u8;
    fn CFStringCreateWithCString(allocator: CFTypeRef, text: *const c_char, encoding: u32) -> CFStringRef;
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    static kCMSampleAttachmentKey_NotSync: CFStringRef;
    static kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms: CFStringRef;
    fn CMSampleBufferGetDataBuffer(sample: CFTypeRef) -> CFTypeRef;
    fn CMSampleBufferGetPresentationTimeStamp(sample: CFTypeRef) -> CMTime;
    fn CMSampleBufferGetFormatDescription(sample: CFTypeRef) -> CFTypeRef;
    fn CMSampleBufferGetSampleAttachmentsArray(sample: CFTypeRef, create: u8) -> CFTypeRef;
    fn CMBlockBufferGetDataLength(block: CFTypeRef) -> usize;
    fn CMBlockBufferCopyDataBytes(block: CFTypeRef, offset: usize, length: usize, destination: *mut c_void) -> OSStatus;
    fn CMFormatDescriptionGetExtension(description: CFTypeRef, key: CFStringRef) -> CFTypeRef;
    fn CMVideoFormatDescriptionGetH264ParameterSetAtIndex(description: CFTypeRef, index: usize, set: *mut *const u8, size: *mut usize, count: *mut usize, nal_header_length: *mut i32) -> OSStatus;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: CFStringRef;
    static kCVPixelBufferWidthKey: CFStringRef;
    static kCVPixelBufferHeightKey: CFStringRef;
    static kCVPixelBufferIOSurfacePropertiesKey: CFStringRef;
    static kCVImageBufferColorPrimaries_ITU_R_709_2: CFStringRef;
    static kCVImageBufferTransferFunction_ITU_R_709_2: CFStringRef;
    static kCVImageBufferYCbCrMatrix_ITU_R_709_2: CFStringRef;
    fn CVPixelBufferCreate(allocator: CFTypeRef, width: usize, height: usize, format: u32, attributes: CFDictionaryRef, out: *mut *mut c_void) -> i32;
    fn CVPixelBufferPoolCreatePixelBuffer(allocator: CFTypeRef, pool: CFTypeRef, out: *mut *mut c_void) -> i32;
    fn CVPixelBufferLockBaseAddress(buffer: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddressOfPlane(buffer: *mut c_void, plane: usize) -> *mut c_void;
    fn CVPixelBufferGetBytesPerRowOfPlane(buffer: *mut c_void, plane: usize) -> usize;
    fn CVPixelBufferGetHeightOfPlane(buffer: *mut c_void, plane: usize) -> usize;
}

type OutputCallback = extern "C" fn(refcon: *mut c_void, frame_refcon: *mut c_void, status: OSStatus, flags: u32, sample: CFTypeRef);

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    static kVTCompressionPropertyKey_RealTime: CFStringRef;
    static kVTCompressionPropertyKey_AllowFrameReordering: CFStringRef;
    static kVTCompressionPropertyKey_ProfileLevel: CFStringRef;
    static kVTProfileLevel_H264_High_AutoLevel: CFStringRef;
    static kVTCompressionPropertyKey_AverageBitRate: CFStringRef;
    static kVTCompressionPropertyKey_MaxKeyFrameInterval: CFStringRef;
    static kVTCompressionPropertyKey_ColorPrimaries: CFStringRef;
    static kVTCompressionPropertyKey_TransferFunction: CFStringRef;
    static kVTCompressionPropertyKey_YCbCrMatrix: CFStringRef;
    fn VTCompressionSessionCreate(
        allocator: CFTypeRef,
        width: i32,
        height: i32,
        codec: u32,
        encoder_specification: CFDictionaryRef,
        source_attributes: CFDictionaryRef,
        compressed_allocator: CFTypeRef,
        callback: Option<OutputCallback>,
        refcon: *mut c_void,
        out: *mut *mut c_void,
    ) -> OSStatus;
    fn VTSessionSetProperty(session: *mut c_void, key: CFStringRef, value: CFTypeRef) -> OSStatus;
    fn VTCompressionSessionPrepareToEncodeFrames(session: *mut c_void) -> OSStatus;
    fn VTCompressionSessionGetPixelBufferPool(session: *mut c_void) -> CFTypeRef;
    fn VTCompressionSessionEncodeFrame(session: *mut c_void, image: *mut c_void, pts: CMTime, duration: CMTime, properties: CFDictionaryRef, frame_refcon: *mut c_void, info: *mut u32) -> OSStatus;
    fn VTCompressionSessionCompleteFrames(session: *mut c_void, until: CMTime) -> OSStatus;
    fn VTCompressionSessionInvalidate(session: *mut c_void);
}

/// A Core Foundation object this code made, released when it goes.
struct Owned(CFTypeRef);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}

fn number(n: i32) -> Owned {
    Owned(unsafe { CFNumberCreate(null(), NUMBER_SINT32, (&n as *const i32).cast()) })
}

fn dictionary(pairs: &[(CFTypeRef, CFTypeRef)]) -> Owned {
    let keys: Vec<CFTypeRef> = pairs.iter().map(|p| p.0).collect();
    let values: Vec<CFTypeRef> = pairs.iter().map(|p| p.1).collect();
    unsafe {
        Owned(CFDictionaryCreate(
            null(),
            keys.as_ptr(),
            values.as_ptr(),
            pairs.len() as CFIndex,
            (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
            (&raw const kCFTypeDictionaryValueCallBacks).cast(),
        ))
    }
}

/// What the encoder has handed back so far: its frames, its codec record, and the first failure.
#[derive(Default)]
struct Encoded {
    samples: Vec<Sample>,
    avcc: Option<Vec<u8>>,
    failed: Option<OSStatus>,
}

/// Called by VideoToolbox, on its own thread, with each frame it has encoded.
extern "C" fn on_frame(refcon: *mut c_void, _frame: *mut c_void, status: OSStatus, _flags: u32, sample: CFTypeRef) {
    // SAFETY: the session is given a pointer to this mutex, which outlives it (see `h264`).
    let encoded = unsafe { &*(refcon as *const Mutex<Encoded>) };
    let mut encoded = encoded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if status != 0 {
        encoded.failed.get_or_insert(status);
        return;
    }
    // A frame the encoder dropped.
    if sample.is_null() {
        return;
    }
    unsafe {
        let block = CMSampleBufferGetDataBuffer(sample);
        if block.is_null() {
            return;
        }
        let length = CMBlockBufferGetDataLength(block);
        let mut data = vec![0_u8; length];
        let copied = CMBlockBufferCopyDataBytes(block, 0, length, data.as_mut_ptr().cast());
        if copied != 0 {
            encoded.failed.get_or_insert(copied);
            return;
        }
        let pts = CMSampleBufferGetPresentationTimeStamp(sample);
        let ms = if pts.timescale > 0 { (pts.value * 1000 / i64::from(pts.timescale)).max(0) as u64 } else { 0 };
        if encoded.avcc.is_none() {
            encoded.avcc = avc_config(CMSampleBufferGetFormatDescription(sample));
        }
        encoded.samples.push(Sample { ms, key: is_sync(sample), data });
    }
}

/// Whether a player can start at this frame: unless it is marked as not one.
unsafe fn is_sync(sample: CFTypeRef) -> bool {
    unsafe {
        let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, 0);
        if attachments.is_null() || CFArrayGetCount(attachments) == 0 {
            return true;
        }
        let first = CFArrayGetValueAtIndex(attachments, 0);
        let not_sync = CFDictionaryGetValue(first, kCMSampleAttachmentKey_NotSync);
        not_sync.is_null() || CFBooleanGetValue(not_sync) == 0
    }
}

/// The stream's AVCDecoderConfigurationRecord: the `avcC` the format description carries, or one made from its
/// parameter sets.
unsafe fn avc_config(description: CFTypeRef) -> Option<Vec<u8>> {
    if description.is_null() {
        return None;
    }
    unsafe {
        let atoms = CMFormatDescriptionGetExtension(description, kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms);
        if !atoms.is_null() {
            let key = Owned(CFStringCreateWithCString(null(), c"avcC".as_ptr(), UTF8));
            let data = CFDictionaryGetValue(atoms, key.0);
            if !data.is_null() {
                return Some(std::slice::from_raw_parts(CFDataGetBytePtr(data), CFDataGetLength(data) as usize).to_vec());
            }
        }
        let mut count = 0;
        let (mut set, mut size) = (null(), 0);
        if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(description, 0, &mut set, &mut size, &mut count, null_mut()) != 0 || count < 2 {
            return None;
        }
        let mut sets = vec![];
        for i in 0..count {
            if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(description, i, &mut set, &mut size, null_mut(), null_mut()) != 0 {
                return None;
            }
            sets.push(std::slice::from_raw_parts(set, size).to_vec());
        }
        // The first is the sequence parameter set, the rest picture parameter sets.
        let (sps, pps) = sets.split_at(1);
        Some(crate::mp4::avc_config(&sps.iter().map(Vec::as_slice).collect::<Vec<_>>(), &pps.iter().map(Vec::as_slice).collect::<Vec<_>>()))
    }
}

/// A compression session, invalidated and released when it goes, before what its callback writes to.
struct Session(*mut c_void);

impl Drop for Session {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                VTCompressionSessionInvalidate(self.0);
                CFRelease(self.0);
            }
        }
    }
}

fn check(status: OSStatus, what: &str) -> Result<()> {
    if status != 0 {
        bail!("{what} failed (OSStatus {status})");
    }
    Ok(())
}

/// The frames, each `(when, in ms, and its RGBA at width by height)`, as H.264: the codec record and the frames in
/// the order they show. The encoder is told not to reorder frames, so each frame's decode time is its own.
pub(crate) fn h264(width: u32, height: u32, frames: impl Iterator<Item = Result<(f64, Vec<u8>)>>) -> Result<(Vec<u8>, Vec<Sample>)> {
    let encoded = Box::new(Mutex::new(Encoded::default()));
    let (w, h) = (width as usize, height as usize);
    let (format, wide, high) = (number(NV12 as i32), number(width as i32), number(height as i32));
    let surface = dictionary(&[]);
    let source = unsafe { dictionary(&[(kCVPixelBufferPixelFormatTypeKey, format.0), (kCVPixelBufferWidthKey, wide.0), (kCVPixelBufferHeightKey, high.0), (kCVPixelBufferIOSurfacePropertiesKey, surface.0)]) };
    let mut session = Session(null_mut());
    let refcon = (&*encoded as *const Mutex<Encoded>).cast_mut().cast();
    check(unsafe { VTCompressionSessionCreate(null(), width as i32, height as i32, H264, null(), source.0, null(), Some(on_frame), refcon, &mut session.0) }, "starting the video encoder")?;
    let (bit_rate, key_every) = (number(2_000_000), number(50));
    unsafe {
        // Settings an encoder may not have are not worth failing over; the frame order is.
        VTSessionSetProperty(session.0, kVTCompressionPropertyKey_RealTime, kCFBooleanFalse);
        check(VTSessionSetProperty(session.0, kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse), "keeping the frames in order")?;
        VTSessionSetProperty(session.0, kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_H264_High_AutoLevel);
        VTSessionSetProperty(session.0, kVTCompressionPropertyKey_AverageBitRate, bit_rate.0);
        VTSessionSetProperty(session.0, kVTCompressionPropertyKey_MaxKeyFrameInterval, key_every.0);
        // The colours are converted as BT.709 (crates/export/src/live.rs, yuv420), and said to be.
        VTSessionSetProperty(session.0, kVTCompressionPropertyKey_ColorPrimaries, kCVImageBufferColorPrimaries_ITU_R_709_2);
        VTSessionSetProperty(session.0, kVTCompressionPropertyKey_TransferFunction, kCVImageBufferTransferFunction_ITU_R_709_2);
        VTSessionSetProperty(session.0, kVTCompressionPropertyKey_YCbCrMatrix, kCVImageBufferYCbCrMatrix_ITU_R_709_2);
        check(VTCompressionSessionPrepareToEncodeFrames(session.0), "preparing the video encoder")?;
    }
    let pool = unsafe { VTCompressionSessionGetPixelBufferPool(session.0) };
    for frame in frames {
        let (t, rgba) = frame?;
        let (luma, cb, cr) = crate::live::yuv420(&rgba, w, h);
        let mut buffer: *mut c_void = null_mut();
        let made = unsafe { if pool.is_null() { CVPixelBufferCreate(null(), w, h, NV12, source.0, &mut buffer) } else { CVPixelBufferPoolCreatePixelBuffer(null(), pool, &mut buffer) } };
        if made != 0 || buffer.is_null() {
            bail!("no picture buffer for the video encoder (CVReturn {made})");
        }
        let buffer = Owned(buffer.cast_const());
        let pixels = buffer.0.cast_mut();
        unsafe {
            check(CVPixelBufferLockBaseAddress(pixels, 0), "writing a frame")?;
            let (y_plane, y_row) = (CVPixelBufferGetBaseAddressOfPlane(pixels, 0).cast::<u8>(), CVPixelBufferGetBytesPerRowOfPlane(pixels, 0));
            let (c_plane, c_row) = (CVPixelBufferGetBaseAddressOfPlane(pixels, 1).cast::<u8>(), CVPixelBufferGetBytesPerRowOfPlane(pixels, 1));
            let filled = !y_plane.is_null() && !c_plane.is_null() && y_row >= w && c_row >= w && CVPixelBufferGetHeightOfPlane(pixels, 0) >= h && CVPixelBufferGetHeightOfPlane(pixels, 1) >= h / 2;
            if filled {
                for y in 0..h {
                    std::ptr::copy_nonoverlapping(luma[y * w..].as_ptr(), y_plane.add(y * y_row), w);
                }
                for y in 0..h / 2 {
                    let row = std::slice::from_raw_parts_mut(c_plane.add(y * c_row), w);
                    for x in 0..w / 2 {
                        row[2 * x] = cb[y * (w / 2) + x];
                        row[2 * x + 1] = cr[y * (w / 2) + x];
                    }
                }
            }
            CVPixelBufferUnlockBaseAddress(pixels, 0);
            if !filled {
                bail!("the video encoder's picture buffer is not the expected shape");
            }
            check(VTCompressionSessionEncodeFrame(session.0, pixels, CMTime::ms(t.round() as i64), CMTime::invalid(), null(), null_mut(), null_mut()), "encoding a frame")?;
        }
        if let Some(status) = encoded.lock().unwrap_or_else(std::sync::PoisonError::into_inner).failed {
            check(status, "encoding a frame")?;
        }
    }
    check(unsafe { VTCompressionSessionCompleteFrames(session.0, CMTime::invalid()) }, "finishing the video")?;
    // Invalidated before what its callback wrote is read.
    drop(session);
    let Encoded { mut samples, avcc, failed } = encoded.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(status) = failed {
        check(status, "encoding a frame")?;
    }
    samples.sort_by_key(|s| s.ms);
    Ok((avcc.context("the video encoder gave no codec record")?, samples))
}

#[repr(C)]
struct StreamDescription {
    sample_rate: f64,
    format: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
struct AudioBuffer {
    channels: u32,
    size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    count: u32,
    buffers: [AudioBuffer; 1],
}

#[repr(C)]
#[derive(Default)]
struct PacketDescription {
    start: i64,
    variable_frames: u32,
    size: u32,
}

#[repr(C)]
#[derive(Default)]
struct PrimeInfo {
    leading: u32,
    trailing: u32,
}

type InputProc = extern "C" fn(converter: *mut c_void, packets: *mut u32, data: *mut AudioBufferList, descriptions: *mut *mut PacketDescription, user: *mut c_void) -> OSStatus;

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioConverterNew(source: *const StreamDescription, destination: *const StreamDescription, out: *mut *mut c_void) -> OSStatus;
    fn AudioConverterDispose(converter: *mut c_void) -> OSStatus;
    fn AudioConverterSetProperty(converter: *mut c_void, id: u32, size: u32, data: *const c_void) -> OSStatus;
    fn AudioConverterGetProperty(converter: *mut c_void, id: u32, size: *mut u32, data: *mut c_void) -> OSStatus;
    fn AudioConverterFillComplexBuffer(converter: *mut c_void, input: InputProc, user: *mut c_void, packets: *mut u32, output: *mut AudioBufferList, descriptions: *mut PacketDescription) -> OSStatus;
}

/// 'lpcm', 'aac ', and the converter's properties: 'brat', 'xops', 'prim'.
const LPCM: u32 = 0x6c70_636d;
const AAC: u32 = 0x6161_6320;
const BIT_RATE: u32 = 0x6272_6174;
const MAX_PACKET: u32 = 0x786f_7073;
const PRIME_INFO: u32 = 0x7072_696d;
/// The AAC's sample rate: the one every player takes. The converter brings the 16 kHz sound up to it.
const AAC_RATE: u32 = 44_100;

/// The sound as AAC packets of 1024 samples, at `rate`, after `priming` samples of the encoder's own.
pub(crate) struct Aac {
    pub(crate) rate: u32,
    pub(crate) priming: u32,
    pub(crate) packets: Vec<Vec<u8>>,
}

/// The sound left to give the converter, as 16-bit samples.
struct Feed {
    pcm: Vec<i16>,
    at: usize,
}

extern "C" fn feed(_converter: *mut c_void, packets: *mut u32, data: *mut AudioBufferList, descriptions: *mut *mut PacketDescription, user: *mut c_void) -> OSStatus {
    // SAFETY: `aac` passes its own `Feed`, which lives through every call of the converter.
    unsafe {
        let feed = &mut *(user as *mut Feed);
        let n = (*packets as usize).min(feed.pcm.len() - feed.at).min(4096);
        let buffer = &mut (*data).buffers[0];
        buffer.channels = 1;
        if n == 0 {
            // The end of the sound: the converter gives what it still holds.
            buffer.size = 0;
            buffer.data = null_mut();
        } else {
            buffer.size = (n * 2) as u32;
            buffer.data = feed.pcm.as_mut_ptr().add(feed.at).cast();
        }
        (*data).count = 1;
        feed.at += n;
        *packets = n as u32;
        if !descriptions.is_null() {
            *descriptions = null_mut();
        }
    }
    0
}

/// A converter, disposed of when it goes.
struct Converter(*mut c_void);

impl Drop for Converter {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { AudioConverterDispose(self.0) };
        }
    }
}

/// `samples` (one channel, at `rate`) as AAC-LC.
pub(crate) fn aac(samples: &[f32], rate: u32) -> Result<Aac> {
    let source = StreamDescription { sample_rate: f64::from(rate), format: LPCM, flags: 4 | 8, bytes_per_packet: 2, frames_per_packet: 1, bytes_per_frame: 2, channels: 1, bits_per_channel: 16, reserved: 0 };
    // AAC-LC (object type 2), in packets of 1024 samples.
    let target = StreamDescription { sample_rate: f64::from(AAC_RATE), format: AAC, flags: 2, bytes_per_packet: 0, frames_per_packet: crate::mp4::AAC_FRAME as u32, bytes_per_frame: 0, channels: 1, bits_per_channel: 0, reserved: 0 };
    let mut converter = Converter(null_mut());
    check(unsafe { AudioConverterNew(&source, &target, &mut converter.0) }, "starting the sound encoder")?;
    let bit_rate: u32 = 64_000;
    unsafe { AudioConverterSetProperty(converter.0, BIT_RATE, 4, (&bit_rate as *const u32).cast()) };
    let mut most: u32 = 0;
    let mut size = 4;
    if unsafe { AudioConverterGetProperty(converter.0, MAX_PACKET, &mut size, (&mut most as *mut u32).cast()) } != 0 || most == 0 {
        most = 8192;
    }
    let mut input = Feed { pcm: samples.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16).collect(), at: 0 };
    let mut packets = vec![];
    loop {
        let mut bytes = vec![0_u8; most as usize];
        let mut list = AudioBufferList { count: 1, buffers: [AudioBuffer { channels: 1, size: most, data: bytes.as_mut_ptr().cast() }] };
        let mut count: u32 = 1;
        let mut description = PacketDescription::default();
        check(unsafe { AudioConverterFillComplexBuffer(converter.0, feed, (&mut input as *mut Feed).cast(), &mut count, &mut list, &mut description) }, "encoding the sound")?;
        if count == 0 {
            break;
        }
        let length = if description.size > 0 { description.size } else { list.buffers[0].size };
        bytes.truncate(length as usize);
        packets.push(bytes);
    }
    let mut prime = PrimeInfo::default();
    let mut size = std::mem::size_of::<PrimeInfo>() as u32;
    // Apple's AAC encoder puts 2112 samples of its own first, when it does not say.
    if unsafe { AudioConverterGetProperty(converter.0, PRIME_INFO, &mut size, (&mut prime as *mut PrimeInfo).cast()) } != 0 || prime.leading == 0 {
        prime.leading = 2112;
    }
    Ok(Aac { rate: AAC_RATE, priming: prime.leading, packets })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The system's encoders, as the MP4 video uses them, on the Mac this runs on (the macOS package job).
    #[test]
    fn apple_encoders_make_a_playable_mp4() {
        let (w, h) = (320_u32, 240_u32);
        // Twenty frames a tenth of a second apart, a bar moving across.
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
        let (avcc, samples) = h264(w, h, frames).unwrap();
        assert_eq!(avcc[0], 1, "an AVCDecoderConfigurationRecord starts with its version");
        assert_eq!(samples.len(), 20, "a frame out for each frame in");
        assert!(samples[0].key, "the first frame is a key frame");
        assert!(samples.windows(2).all(|p| p[0].ms < p[1].ms), "in the order they show");
        assert_eq!(samples[19].ms, 1900);
        // A second of a tone at 16 kHz.
        let tone: Vec<f32> = (0..16_000).map(|i| 0.3 * (i as f32 * 440.0 * std::f32::consts::TAU / 16_000.0).sin()).collect();
        let sound = aac(&tone, 16_000).unwrap();
        assert_eq!(sound.rate, 44_100);
        // A second at 44.1 kHz is 43 packets of 1024, with the encoder's priming before.
        let expected = (44_100 + sound.priming as usize).div_ceil(1024);
        assert!((sound.packets.len() as i64 - expected as i64).abs() <= 2, "{} packets, about {expected} expected", sound.packets.len());
        let file = crate::mp4::write(Some(crate::mp4::Video { width: w, height: h, avcc: &avcc, samples: &samples }), Some(crate::mp4::Audio { rate: sound.rate, priming: sound.priming, packets: &sound.packets }), 2000);
        assert_eq!(&file[4..8], b"ftyp");
        if let Some(dir) = std::env::var_os("ALCYO_MP4_SAMPLE") {
            std::fs::write(std::path::Path::new(&dir).join("apple-encoders.mp4"), &file).unwrap();
        }
    }
}
