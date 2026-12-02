//! The hero's stroke field writes a few Chinese characters among the Latin ones. Their strokes come from the
//! glyph pack the web demo already carries (crates/demo/zh-glyphs.pack, from hanzi-writer-data), cut down here
//! to the characters the field uses and to whole numbers in 0..=1000, so the page carries a few kilobytes.

use std::{env, fs, path::Path};

/// Words a meeting board is made of; any the pack lacks are left out.
const CHARS: &str = "会说话讨论设计认进行看标点要定可以先后时间问题方案产品价格用户反馈发布上线下周一三我们这那都能做新";

fn main() {
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../demo/zh-glyphs.pack");
    println!("cargo:rerun-if-changed={}", pack.display());
    let bytes = fs::read(&pack).expect("crates/demo/zh-glyphs.pack");
    assert_eq!(&bytes[..8], b"BCGLYPH1", "not a glyph pack");
    let u32_at = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    let u16_at = |i: usize| u16::from_le_bytes(bytes[i..i + 2].try_into().unwrap());
    let f32_at = |i: usize| f32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    let count = u32_at(8) as usize;
    let data = 12 + count * 8;
    // Out: per glyph the char (u32), stroke count (u8); per stroke a point count (u8), then x, y as u16.
    let mut out: Vec<u8> = vec![];
    let mut kept = 0u8;
    for ch in CHARS.chars() {
        let Some(k) = (0..count).find(|&k| u32_at(12 + k * 8) == ch as u32) else { continue };
        let mut at = data + u32_at(16 + k * 8) as usize;
        let strokes = u16_at(at);
        at += 2;
        out.extend((ch as u32).to_le_bytes());
        out.push(strokes as u8);
        for _ in 0..strokes {
            let points = u16_at(at);
            at += 2;
            out.push(points.min(255) as u8);
            for p in 0..points {
                let (x, y) = (f32_at(at), f32_at(at + 4));
                at += 8;
                if p < 255 {
                    // The pack's units are hanzi-writer's: 1024 to the em, y up from a baseline 124 below.
                    let qx = ((x / 1024.0 * 1.08 - 0.03) * 1000.0).round().clamp(0.0, 1000.0) as u16;
                    let qy = (((900.0 - y) / 1024.0 * 1.08 - 0.02) * 1000.0).round().clamp(0.0, 1000.0) as u16;
                    out.extend(qx.to_le_bytes());
                    out.extend(qy.to_le_bytes());
                }
            }
        }
        kept += 1;
    }
    out.insert(0, kept);
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("cover-hanzi.bin"), out).unwrap();
}
