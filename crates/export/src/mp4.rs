//! An MP4 file around H.264 frames and AAC sound: the part of ISO/IEC 14496-12 and -14 a player needs for one
//! video and one sound track, written in memory. The index (`moov`) goes before the frames (`mdat`), so a chat
//! app or a browser can start playing before it has the whole file. The frames come from the system's encoder
//! (crates/export/src/apple.rs); this only lays them out, so it is the same and tested on every platform. On Windows,
//! Media Foundation's sink writer lays out its own (crates/export/src/media_foundation.rs).

/// A frame as the encoder gave it: when it shows, in ms, whether a player can start there, and its NAL units,
/// each after its length in four bytes (AVCC), as an MP4 sample holds them. Frames come in the order they show:
/// the encoder is told not to reorder them, so no frame needs a decode time of its own.
pub struct Sample {
    pub ms: u64,
    pub key: bool,
    pub data: Vec<u8>,
}

/// The video track: its size, the encoder's AVCDecoderConfigurationRecord (`avcC`), and its frames.
pub struct Video<'a> {
    pub width: u32,
    pub height: u32,
    pub avcc: &'a [u8],
    pub samples: &'a [Sample],
}

/// The sound track, AAC-LC in one channel: its sample rate, the samples the encoder put before the sound
/// (dropped by an edit list), and its packets of 1024 samples each.
pub struct Audio<'a> {
    pub rate: u32,
    pub priming: u32,
    pub packets: &'a [Vec<u8>],
}

/// Samples of AAC in each packet.
pub const AAC_FRAME: u64 = 1024;

/// The movie's own clock, and the video track's: milliseconds.
const MOVIE_SCALE: u32 = 1000;

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend(((body.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

/// A box with a version and flags before its body.
fn full(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut inner = vec![version];
    inner.extend(&flags.to_be_bytes()[1..]);
    inner.extend_from_slice(body);
    boxed(kind, &inner)
}

fn join(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.concat()
}

/// The unity matrix the headers carry.
const MATRIX: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

fn matrix() -> Vec<u8> {
    MATRIX.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn mvhd(duration: u64, next_track: u32) -> Vec<u8> {
    let mut b = vec![0; 8]; // created, modified
    b.extend(MOVIE_SCALE.to_be_bytes());
    b.extend((duration as u32).to_be_bytes());
    b.extend(0x0001_0000_u32.to_be_bytes()); // rate 1.0
    b.extend(0x0100_u16.to_be_bytes()); // volume 1.0
    b.extend([0; 10]);
    b.extend(matrix());
    b.extend([0; 24]);
    b.extend(next_track.to_be_bytes());
    full(b"mvhd", 0, 0, &b)
}

fn tkhd(id: u32, duration: u64, sound: bool, width: u32, height: u32) -> Vec<u8> {
    let mut b = vec![0; 8];
    b.extend(id.to_be_bytes());
    b.extend([0; 4]);
    b.extend((duration as u32).to_be_bytes());
    b.extend([0; 8]);
    b.extend(0_u16.to_be_bytes()); // layer
    b.extend(0_u16.to_be_bytes()); // alternate group
    b.extend(if sound { 0x0100_u16 } else { 0 }.to_be_bytes());
    b.extend([0; 2]);
    b.extend(matrix());
    b.extend((width << 16).to_be_bytes());
    b.extend((height << 16).to_be_bytes());
    // Enabled, and part of the movie.
    full(b"tkhd", 0, 3, &b)
}

fn mdhd(scale: u32, duration: u64) -> Vec<u8> {
    let mut b = vec![0; 8];
    b.extend(scale.to_be_bytes());
    b.extend((duration as u32).to_be_bytes());
    b.extend(0x55C4_u16.to_be_bytes()); // "und"
    b.extend([0; 2]);
    full(b"mdhd", 0, 0, &b)
}

fn hdlr(kind: &[u8; 4], name: &str) -> Vec<u8> {
    let mut b = vec![0; 4];
    b.extend_from_slice(kind);
    b.extend([0; 12]);
    b.extend_from_slice(name.as_bytes());
    b.push(0);
    full(b"hdlr", 0, 0, &b)
}

fn dinf() -> Vec<u8> {
    let url = full(b"url ", 0, 1, &[]);
    let mut dref = 1_u32.to_be_bytes().to_vec();
    dref.extend(url);
    boxed(b"dinf", &full(b"dref", 0, 0, &dref))
}

fn avc1(width: u32, height: u32, avcc: &[u8]) -> Vec<u8> {
    let mut b = vec![0; 6];
    b.extend(1_u16.to_be_bytes()); // data reference
    b.extend([0; 16]);
    b.extend((width as u16).to_be_bytes());
    b.extend((height as u16).to_be_bytes());
    b.extend(0x0048_0000_u32.to_be_bytes()); // 72 dpi
    b.extend(0x0048_0000_u32.to_be_bytes());
    b.extend([0; 4]);
    b.extend(1_u16.to_be_bytes()); // a frame a sample
    b.extend([0; 32]); // compressor name
    b.extend(0x0018_u16.to_be_bytes()); // colour, no alpha
    b.extend(0xFFFF_u16.to_be_bytes());
    b.extend(boxed(b"avcC", avcc));
    boxed(b"avc1", &b)
}

/// The two bytes of an AudioSpecificConfig: AAC-LC, the rate's index, one channel.
pub fn audio_specific_config(rate: u32) -> [u8; 2] {
    const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
    let index = RATES.iter().position(|r| *r == rate).unwrap_or(4) as u16;
    ((2 << 11) | (index << 7) | (1 << 3)).to_be_bytes()
}

/// An AVCDecoderConfigurationRecord (ISO/IEC 14496-15) from the stream's parameter sets, for an encoder that hands
/// those over rather than the record: the profile and level from the first sequence parameter set, and NAL units
/// after their lengths in four bytes.
pub fn avc_config(sps: &[&[u8]], pps: &[&[u8]]) -> Vec<u8> {
    let first = sps.first().copied().unwrap_or(&[]);
    let at = |i: usize| first.get(i).copied().unwrap_or(0);
    let mut out = vec![1, at(1), at(2), at(3), 0xFF, 0xE0 | sps.len() as u8];
    for set in sps {
        out.extend((set.len() as u16).to_be_bytes());
        out.extend_from_slice(set);
    }
    out.push(pps.len() as u8);
    for set in pps {
        out.extend((set.len() as u16).to_be_bytes());
        out.extend_from_slice(set);
    }
    out
}

/// A descriptor of the MPEG-4 systems layer: its tag, its length (always under 128 here), its body.
fn descriptor(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag, body.len() as u8];
    out.extend_from_slice(body);
    out
}

fn mp4a(audio: &Audio) -> Vec<u8> {
    let config = audio_specific_config(audio.rate);
    let biggest = audio.packets.iter().map(Vec::len).max().unwrap_or(0) as u32;
    let mut decoder = vec![0x40, 0x15]; // MPEG-4 audio; an audio stream
    decoder.extend(&biggest.to_be_bytes()[1..]);
    decoder.extend(0_u32.to_be_bytes()); // max bit rate, unknown
    decoder.extend(0_u32.to_be_bytes()); // average bit rate, unknown
    decoder.extend(descriptor(0x05, &config));
    let mut es = vec![0, 0, 0]; // ES id, flags
    es.extend(descriptor(0x04, &decoder));
    es.extend(descriptor(0x06, &[0x02]));
    let esds = full(b"esds", 0, 0, &descriptor(0x03, &es));
    let mut b = vec![0; 6];
    b.extend(1_u16.to_be_bytes());
    b.extend([0; 8]);
    b.extend(1_u16.to_be_bytes()); // one channel
    b.extend(16_u16.to_be_bytes());
    b.extend([0; 4]);
    b.extend((audio.rate << 16).to_be_bytes());
    b.extend(esds);
    boxed(b"mp4a", &b)
}

fn stsd(entry: Vec<u8>) -> Vec<u8> {
    let mut b = 1_u32.to_be_bytes().to_vec();
    b.extend(entry);
    full(b"stsd", 0, 0, &b)
}

/// Each sample's duration, as runs of equal ones.
fn stts(durations: &[u64]) -> Vec<u8> {
    let mut runs: Vec<(u32, u32)> = vec![];
    for &d in durations {
        match runs.last_mut() {
            Some((n, last)) if u64::from(*last) == d => *n += 1,
            _ => runs.push((1, d as u32)),
        }
    }
    let mut b = (runs.len() as u32).to_be_bytes().to_vec();
    for (n, d) in runs {
        b.extend(n.to_be_bytes());
        b.extend(d.to_be_bytes());
    }
    full(b"stts", 0, 0, &b)
}

fn stss(keys: &[u32]) -> Vec<u8> {
    let mut b = (keys.len() as u32).to_be_bytes().to_vec();
    for k in keys {
        b.extend(k.to_be_bytes());
    }
    full(b"stss", 0, 0, &b)
}

/// How many samples each chunk holds, as runs.
fn stsc(per_chunk: &[u32]) -> Vec<u8> {
    let mut runs: Vec<(u32, u32)> = vec![];
    for (i, &n) in per_chunk.iter().enumerate() {
        if runs.last().is_none_or(|(_, last)| *last != n) {
            runs.push((i as u32 + 1, n));
        }
    }
    let mut b = (runs.len() as u32).to_be_bytes().to_vec();
    for (first, n) in runs {
        b.extend(first.to_be_bytes());
        b.extend(n.to_be_bytes());
        b.extend(1_u32.to_be_bytes());
    }
    full(b"stsc", 0, 0, &b)
}

fn stsz(sizes: &[u32]) -> Vec<u8> {
    let mut b = 0_u32.to_be_bytes().to_vec();
    b.extend((sizes.len() as u32).to_be_bytes());
    for s in sizes {
        b.extend(s.to_be_bytes());
    }
    full(b"stsz", 0, 0, &b)
}

/// Where each chunk starts in the file: four bytes each, or eight once the file passes 4 GB.
fn chunk_offsets(offsets: &[u64], wide: bool) -> Vec<u8> {
    let mut b = (offsets.len() as u32).to_be_bytes().to_vec();
    for &o in offsets {
        if wide {
            b.extend(o.to_be_bytes());
        } else {
            b.extend((o as u32).to_be_bytes());
        }
    }
    if wide { full(b"co64", 0, 0, &b) } else { full(b"stco", 0, 0, &b) }
}

/// A track's samples laid out in the media data: each chunk's start (from the start of the payload) and how
/// many samples it holds.
#[derive(Default)]
struct Chunks {
    starts: Vec<u64>,
    counts: Vec<u32>,
}

/// The finished file.
pub fn write(video: Option<Video>, audio: Option<Audio>, duration_ms: u64) -> Vec<u8> {
    let video_samples: &[Sample] = video.as_ref().map_or(&[], |v| v.samples);
    let audio_packets: &[Vec<u8>] = audio.as_ref().map_or(&[], |a| a.packets);
    let rate = audio.as_ref().map_or(1, |a| u64::from(a.rate));
    // The payload, interleaved a second at a time so a player reading it in order has both tracks at hand.
    let mut payload: Vec<u8> = vec![];
    let (mut vc, mut ac) = (Chunks::default(), Chunks::default());
    let (mut v, mut a) = (0, 0);
    let mut second = 1_u64;
    while v < video_samples.len() || a < audio_packets.len() {
        let until_ms = second * 1000;
        let start = payload.len() as u64;
        let mut n = 0;
        while v < video_samples.len() && video_samples[v].ms < until_ms {
            payload.extend_from_slice(&video_samples[v].data);
            v += 1;
            n += 1;
        }
        if n > 0 {
            vc.starts.push(start);
            vc.counts.push(n);
        }
        let start = payload.len() as u64;
        let mut n = 0;
        while a < audio_packets.len() && (a as u64 * AAC_FRAME * 1000) / rate < until_ms {
            payload.extend_from_slice(&audio_packets[a]);
            a += 1;
            n += 1;
        }
        if n > 0 {
            ac.starts.push(start);
            ac.counts.push(n);
        }
        second += 1;
    }
    let audio_ms = audio.as_ref().map_or(0, |a| ((audio_packets.len() as u64 * AAC_FRAME).saturating_sub(u64::from(a.priming)) * 1000 / rate).min(duration_ms));
    let moov = |base: u64, wide: bool| -> Vec<u8> {
        let mut tracks = vec![];
        let mut id = 1;
        if let Some(video) = &video {
            let mut durations: Vec<u64> = video.samples.windows(2).map(|w| w[1].ms.saturating_sub(w[0].ms).max(1)).collect();
            if let Some(last) = video.samples.last() {
                durations.push(duration_ms.saturating_sub(last.ms).max(1));
            }
            let keys: Vec<u32> = video.samples.iter().enumerate().filter(|(_, s)| s.key).map(|(i, _)| i as u32 + 1).collect();
            let sizes: Vec<u32> = video.samples.iter().map(|s| s.data.len() as u32).collect();
            let offsets: Vec<u64> = vc.starts.iter().map(|s| s + base).collect();
            let stbl = boxed(b"stbl", &join(&[stsd(avc1(video.width, video.height, video.avcc)), stts(&durations), stss(&keys), stsc(&vc.counts), stsz(&sizes), chunk_offsets(&offsets, wide)]));
            let vmhd = full(b"vmhd", 0, 1, &[0; 8]);
            let minf = boxed(b"minf", &join(&[vmhd, dinf(), stbl]));
            let mdia = boxed(b"mdia", &join(&[mdhd(MOVIE_SCALE, duration_ms), hdlr(b"vide", "VideoHandler"), minf]));
            tracks.push(boxed(b"trak", &join(&[tkhd(id, duration_ms, false, video.width, video.height), mdia])));
            id += 1;
        }
        if let Some(audio) = &audio {
            let total = audio.packets.len() as u64 * AAC_FRAME;
            let durations = vec![AAC_FRAME; audio.packets.len()];
            let sizes: Vec<u32> = audio.packets.iter().map(|p| p.len() as u32).collect();
            let offsets: Vec<u64> = ac.starts.iter().map(|s| s + base).collect();
            let stbl = boxed(b"stbl", &join(&[stsd(mp4a(audio)), stts(&durations), stsc(&ac.counts), stsz(&sizes), chunk_offsets(&offsets, wide)]));
            let smhd = full(b"smhd", 0, 0, &[0; 4]);
            let minf = boxed(b"minf", &join(&[smhd, dinf(), stbl]));
            let mdia = boxed(b"mdia", &join(&[mdhd(audio.rate, total), hdlr(b"soun", "SoundHandler"), minf]));
            // The encoder's priming samples are skipped: the sound starts with the picture.
            let mut elst = 1_u32.to_be_bytes().to_vec();
            elst.extend((audio_ms as u32).to_be_bytes());
            elst.extend(audio.priming.to_be_bytes());
            elst.extend(0x0001_0000_u32.to_be_bytes());
            let edts = boxed(b"edts", &full(b"elst", 0, 0, &elst));
            tracks.push(boxed(b"trak", &join(&[tkhd(id, audio_ms, true, 0, 0), edts, mdia])));
            id += 1;
        }
        let mut body = mvhd(duration_ms, id);
        for t in tracks {
            body.extend(t);
        }
        boxed(b"moov", &body)
    };
    let mut ftyp = b"isom".to_vec();
    ftyp.extend(0x200_u32.to_be_bytes());
    for brand in [b"isom", b"iso2", b"avc1", b"mp41"] {
        ftyp.extend_from_slice(brand);
    }
    let ftyp = boxed(b"ftyp", &ftyp);
    // The index's size does not depend on the offsets in it, only on whether they need eight bytes.
    let large = payload.len() as u64 + 8 > u64::from(u32::MAX);
    let mdat_head = if large { 16 } else { 8 };
    let wide = ftyp.len() as u64 + moov(0, false).len() as u64 + mdat_head + payload.len() as u64 > u64::from(u32::MAX);
    let base = ftyp.len() as u64 + moov(0, wide).len() as u64 + mdat_head;
    let mut out = ftyp;
    out.extend(moov(base, wide));
    if large {
        out.extend(1_u32.to_be_bytes());
        out.extend_from_slice(b"mdat");
        out.extend((payload.len() as u64 + 16).to_be_bytes());
    } else {
        out.extend(((payload.len() + 8) as u32).to_be_bytes());
        out.extend_from_slice(b"mdat");
    }
    out.extend(payload);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The boxes at the top of `data`, or inside a box's body: each kind with its body.
    fn children(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
        let mut out = vec![];
        let mut at = 0;
        while at + 8 <= data.len() {
            let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
            let kind: [u8; 4] = data[at + 4..at + 8].try_into().unwrap();
            out.push((kind, &data[at + 8..at + size]));
            at += size;
        }
        out
    }

    fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Vec<&'a [u8]> {
        let Some((first, rest)) = path.split_first() else { return vec![data] };
        children(data).into_iter().filter(|(k, _)| k == *first).flat_map(|(_, body)| find(body, rest)).collect()
    }

    fn u32_at(data: &[u8], at: usize) -> u32 {
        u32::from_be_bytes(data[at..at + 4].try_into().unwrap())
    }

    /// A video of `n` frames, a key frame every ten, ten a second, each frame's bytes telling which it is.
    fn frames(n: u64) -> Vec<Sample> {
        (0..n).map(|i| Sample { ms: i * 100, key: i % 10 == 0, data: [&[0, 0, 0, 4][..], &(i as u32).to_be_bytes()].concat() }).collect()
    }

    #[test]
    fn the_index_comes_first_and_says_how_long_it_is() {
        let samples = frames(25);
        let packets: Vec<Vec<u8>> = (0..120).map(|i| vec![0xA0, i as u8]).collect();
        let bytes = write(Some(Video { width: 1280, height: 720, avcc: &[1, 0x64, 0, 0x1f, 0xff, 0xe0, 0x01, 0], samples: &samples }), Some(Audio { rate: 44100, priming: 2112, packets: &packets }), 2600);
        let top: Vec<[u8; 4]> = children(&bytes).into_iter().map(|(k, _)| k).collect();
        assert_eq!(top, vec![*b"ftyp", *b"moov", *b"mdat"], "ftyp, then the index, then the frames");
        let mvhd = find(&bytes, &[b"moov", b"mvhd"])[0];
        assert_eq!(u32_at(mvhd, 12), 1000, "the movie counts in ms");
        assert_eq!(u32_at(mvhd, 16), 2600, "the movie lasts as long as asked");
        let traks = find(&bytes, &[b"moov", b"trak"]);
        assert_eq!(traks.len(), 2);
        // The video's frame durations add up to the movie's length.
        let stts = find(traks[0], &[b"mdia", b"minf", b"stbl", b"stts"])[0];
        let runs = u32_at(stts, 4) as usize;
        let total: u64 = (0..runs).map(|r| u64::from(u32_at(stts, 8 + r * 8)) * u64::from(u32_at(stts, 12 + r * 8))).sum();
        assert_eq!(total, 2600);
        let mdhd = find(traks[0], &[b"mdia", b"mdhd"])[0];
        assert_eq!(u32_at(mdhd, 16), 2600);
        // Key frames are listed, counted from one.
        let stss = find(traks[0], &[b"mdia", b"minf", b"stbl", b"stss"])[0];
        assert_eq!((u32_at(stss, 4), u32_at(stss, 8), u32_at(stss, 12), u32_at(stss, 16)), (3, 1, 11, 21));
        // The sound skips the encoder's priming and lasts as long as the sound does.
        let elst = find(traks[1], &[b"edts", b"elst"])[0];
        assert_eq!(u32_at(elst, 8), ((120 * 1024 - 2112) * 1000 / 44100).min(2600) as u32);
        assert_eq!(u32_at(elst, 12), 2112);
        let esds = find(traks[1], &[b"mdia", b"minf", b"stbl", b"stsd"])[0];
        assert!(esds.windows(4).any(|w| w == b"mp4a") && esds.windows(2).any(|w| w == audio_specific_config(44100)));
    }

    /// Following the index to each frame finds the frame's own bytes.
    #[test]
    fn the_index_points_at_every_frame() {
        let samples = frames(37);
        let packets: Vec<Vec<u8>> = (0..200).map(|i| vec![0xA0, (i % 251) as u8, 7]).collect();
        let bytes = write(Some(Video { width: 640, height: 480, avcc: &[1, 0x42, 0, 0x1e, 0xff, 0xe0, 0x00], samples: &samples }), Some(Audio { rate: 48000, priming: 2112, packets: &packets }), 3700);
        for (t, track) in find(&bytes, &[b"moov", b"trak"]).into_iter().enumerate() {
            let stbl = find(track, &[b"mdia", b"minf", b"stbl"])[0];
            let stsc = find(stbl, &[b"stsc"])[0];
            let stsz = find(stbl, &[b"stsz"])[0];
            let stco = find(stbl, &[b"stco"])[0];
            let runs: Vec<(u32, u32)> = (0..u32_at(stsc, 4) as usize).map(|r| (u32_at(stsc, 8 + r * 12), u32_at(stsc, 12 + r * 12))).collect();
            let chunks = u32_at(stco, 4) as usize;
            let mut sample = 0;
            for c in 0..chunks {
                let per = runs.iter().rev().find(|(first, _)| *first as usize <= c + 1).unwrap().1;
                let mut at = u32_at(stco, 8 + c * 4) as usize;
                for _ in 0..per {
                    let size = u32_at(stsz, 12 + sample * 4) as usize;
                    let expected: &[u8] = if t == 0 { &samples[sample].data } else { &packets[sample] };
                    assert_eq!(&bytes[at..at + size], expected, "track {t} sample {sample}");
                    at += size;
                    sample += 1;
                }
            }
            assert_eq!(sample, if t == 0 { samples.len() } else { packets.len() }, "every sample is in a chunk");
        }
    }

    #[test]
    fn a_silent_video_has_one_track() {
        let samples = frames(3);
        let bytes = write(Some(Video { width: 2, height: 2, avcc: &[1], samples: &samples }), None, 300);
        assert_eq!(find(&bytes, &[b"moov", b"trak"]).len(), 1);
        assert_eq!(u32_at(find(&bytes, &[b"moov", b"mvhd"])[0], 96), 2, "the next track id follows the one track");
    }

    #[test]
    fn a_codec_record_is_made_from_parameter_sets() {
        let sps = [0x67, 0x64, 0x00, 0x1f, 0xac];
        let pps = [0x68, 0xee, 0x3c, 0x80];
        assert_eq!(avc_config(&[&sps], &[&pps]), vec![1, 0x64, 0x00, 0x1f, 0xFF, 0xE1, 0, 5, 0x67, 0x64, 0x00, 0x1f, 0xac, 1, 0, 4, 0x68, 0xee, 0x3c, 0x80]);
    }

    #[test]
    fn the_audio_config_names_aac_lc_its_rate_and_one_channel() {
        assert_eq!(audio_specific_config(44100), [0x12, 0x08]);
        assert_eq!(audio_specific_config(48000), [0x11, 0x88]);
        assert_eq!(audio_specific_config(16000), [0x14, 0x08]);
    }
}
