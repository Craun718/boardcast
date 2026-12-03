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

pub struct Line {
    pub strokes: Vec<Vec<Pt>>,
    pub width: f64,
}

/// A line of text as pen strokes in page units. `y` is the baseline.
pub fn text_strokes(s: &str, x: f64, y: f64, size: f64) -> Line {
    text_strokes_with(s, x, y, size, &HashMap::new())
}

/// The same, with letters the font lacks taken from `extra`, in the font's units.
pub fn text_strokes_with(s: &str, x: f64, y: f64, size: f64, extra: &HashMap<char, Glyph>) -> Line {
    let font = font();
    let space = &font[&' '];
    let mut strokes = vec![];
    let mut cx = x;
    for ch in s.chars() {
        let g = font.get(&ch).or_else(|| extra.get(&ch)).unwrap_or(space);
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
    }
}
