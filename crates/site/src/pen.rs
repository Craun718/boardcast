//! A pen that writes in stroke order. The letters are the centerlines the app writes English with, traced from
//! Excalifont by `scripts/excalifont-strokes.py`, so the pen follows them the way a hand would rather than
//! revealing filled letters.

use crate::sketch::Pt;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Where the baseline sits in the glyphs' own units, one unit being the font size.
pub const BASELINE: f64 = 0.88;

#[derive(serde::Deserialize)]
pub struct Glyph {
    pub strokes: Vec<Vec<Pt>>,
    pub advance: f64,
}

pub fn font() -> &'static HashMap<char, Glyph> {
    static FONT: OnceLock<HashMap<char, Glyph>> = OnceLock::new();
    FONT.get_or_init(|| serde_json::from_str(include_str!("excalifont.json")).expect("the pen's font"))
}

/// The hanzi and kana the boards write, as centerlines from the app's handwriting data (hanzi-writer-data, under the
/// Arphic Public License, as the terms list, and KanjiVG): `scripts/site-hanzi.py` copies the ones scenes.rs and
/// board.rs use from a checkout's assets/hanzi, which is not committed. They are in a 1024 box with y up; this sets
/// them on the pen's baseline, one font size wide. Read the first time a line needs a letter the font lacks.
pub fn hanzi() -> &'static HashMap<char, Glyph> {
    static HANZI: OnceLock<HashMap<char, Glyph>> = OnceLock::new();
    HANZI.get_or_init(|| {
        let table: HashMap<char, Vec<Vec<Pt>>> = serde_json::from_str(include_str!("hanzi.json")).expect("the boards' hanzi");
        table
            .into_iter()
            .map(|(ch, strokes)| {
                let strokes = strokes
                    .into_iter()
                    .map(|s| s.into_iter().map(|(x, y)| (x / 1024.0 * 1.08 - 0.03, (900.0 - y) / 1024.0 * 1.08 - 0.02 - 0.92 + BASELINE)).collect())
                    .collect();
                (ch, Glyph { strokes, advance: 1.0 })
            })
            .collect()
    })
}

pub struct Line {
    pub strokes: Vec<Vec<Pt>>,
    pub width: f64,
}

/// A line of text as pen strokes in page units. `y` is the baseline. Hanzi and kana come from [`hanzi`].
pub fn text_strokes(s: &str, x: f64, y: f64, size: f64) -> Line {
    let font = font();
    let space = &font[&' '];
    let mut strokes = vec![];
    let mut cx = x;
    for ch in s.chars() {
        let g = font.get(&ch).or_else(|| hanzi().get(&ch)).unwrap_or(space);
        for stroke in &g.strokes {
            if stroke.len() > 1 {
                strokes.push(stroke.iter().map(|&(px, py)| (cx + px * size, y + (py - BASELINE) * size)).collect());
            }
        }
        cx += g.advance * size;
    }
    Line { strokes, width: cx - x }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_word_is_as_wide_as_its_letters() {
        let line = super::text_strokes("Beta", 10.0, 50.0, 20.0);
        assert!(!line.strokes.is_empty());
        assert!(line.width > 20.0 && line.width < 100.0);
        assert!(line.strokes.iter().flatten().all(|p| p.0 >= 10.0 && p.1 < 60.0));
        // A hanzi is one font size wide, and written rather than left blank.
        let han = super::text_strokes("教", 0.0, 50.0, 20.0);
        assert!(!han.strokes.is_empty() && (han.width - 20.0).abs() < 1e-9);
    }
}
