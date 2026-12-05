//! The home page's still boards: three meetings it fits, two of the things it does, and a meeting held in three
//! languages. The page names each one
//! (`<svg class="bfig" data-board="scene-teach">`, with its size and description); this draws it with the live
//! board's pen (sketch.rs) as the page starts, and site.css writes it in, stroke by stroke, when its card comes
//! into view.

use crate::pen::{Glyph, BASELINE};
use crate::sketch::{Ink::*, Sketch};
use std::collections::HashMap;

/// The hanzi and kana the boards write, as centerlines from the app's handwriting data (hanzi-writer-data, under the
/// Arphic Public License, as the terms list, and KanjiVG): `scripts/site-hanzi.py` copies the ones this file and
/// board.rs use from a checkout's assets/hanzi, which is not committed. They are in a 1024 box with y up; this sets
/// them on the pen's baseline, one font size wide.
const HANZI: &str = include_str!("hanzi.json");

fn hanzi() -> HashMap<char, Glyph> {
    let table: HashMap<char, Vec<Vec<(f64, f64)>>> = serde_json::from_str(HANZI).expect("the boards' hanzi");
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
}

/// A title underlined in red, as the board heads a meeting.
fn title(b: &mut Sketch, x: f64, y: f64, size: f64, s: &str) -> f64 {
    let w = b.text(x, y, size, s, Black, false);
    b.line(x - 4.0, y + 12.0, x + w + 4.0, y + 14.0, Red, 3.0);
    w
}

fn scene_teach() -> Sketch {
    let mut b = Sketch::new().with_glyphs(hanzi());
    let w = title(&mut b, 24.0, 50.0, 30.0, "Fractions, week 3");
    b.text(24.0 + w + 16.0, 50.0, 21.0, "教研", Blue, false);
    for (i, (t, m)) in [("Warm-up", "5 min"), ("Pizza", "15 min"), ("Practice", "20 min")].into_iter().enumerate() {
        let x = 24.0 + i as f64 * 136.0;
        b.rect(x, 92.0, 104.0, 66.0, None);
        b.text(x + 52.0, 122.0, 21.0, t, Black, true);
        b.text(x + 52.0, 146.0, 16.0, m, Blue, true);
        if i < 2 {
            b.arrow(x + 110.0, 125.0, x + 132.0, 125.0);
        }
    }
    let ew = b.text(34.0, 214.0, 23.0, "1/2 + 1/3 = 2/5", Black, false);
    b.circle(34.0 + ew / 2.0, 206.0, ew / 2.0 + 18.0, 27.0);
    b.text(34.0 + ew + 34.0, 212.0, 18.0, "common", Red, false);
    b.text(34.0 + ew + 34.0, 232.0, 18.0, "mistake!", Red, false);
    b.todo(30.0, 266.0, "Worksheet - Mei, Thu", 19.0, false);
    b
}

fn scene_eng() -> Sketch {
    let mut b = Sketch::new();
    title(&mut b, 24.0, 50.0, 30.0, "Sync: two options");
    for (i, t) in ["Client", "Queue", "Worker"].into_iter().enumerate() {
        let x = 24.0 + i as f64 * 136.0;
        b.rect(x, 90.0, 104.0, 56.0, None);
        b.text(x + 52.0, 125.0, 21.0, t, Black, true);
        if i < 2 {
            b.arrow(x + 110.0, 118.0, x + 132.0, 118.0);
        }
    }
    let aw = b.text(34.0, 190.0, 20.0, "A: poll every 5 s", Black, false);
    b.line(30.0, 183.0, 34.0 + aw + 4.0, 181.0, Red, 2.4);
    let bw = b.text(34.0, 228.0, 20.0, "B: push + merge", Black, false);
    b.circle(34.0 + bw / 2.0, 221.0, bw / 2.0 + 16.0, 22.0);
    b.check(34.0 + bw + 26.0, 210.0, 18.0);
    b.text(274.0, 190.0, 16.0, "O(n log n)", Blue, false);
    b.text(274.0, 210.0, 16.0, "per batch", Blue, false);
    b.todo(30.0, 266.0, "Benchmark B - Sam", 19.0, false);
    b
}

fn scene_plan() -> Sketch {
    let mut b = Sketch::new();
    title(&mut b, 24.0, 50.0, 30.0, "Launch: who does what");
    for (i, (t, who, d)) in [("Pricing page", "Lin", "Fri"), ("Beta invites", "Omar", "Jan 8"), ("Docs pass", "Ana", "Jan 15")].into_iter().enumerate() {
        let y = 104.0 + i as f64 * 38.0;
        b.todo(28.0, y, t, 20.0, i == 0);
        b.text(214.0, y, 19.0, who, Blue, false);
        b.text(300.0, y, 19.0, d, Blue, false);
    }
    b.line(28.0, 232.0, 392.0, 230.0, Black, 2.2);
    for (x, t) in [(60.0, "beta"), (210.0, "docs"), (356.0, "launch")] {
        b.line(x, 224.0, x, 238.0, Black, 2.2);
        b.text(x, 262.0, 18.0, t, Black, true);
    }
    b.circle(356.0, 254.0, 40.0, 18.0);
    b
}

fn fig_draws() -> Sketch {
    let mut b = Sketch::new();
    let w = b.text(28.0, 48.0, 28.0, "Hiring plan", Black, false);
    b.line(24.0, 58.0, 28.0 + w + 4.0, 60.0, Red, 3.0);
    b.rect(28.0, 84.0, 120.0, 52.0, None);
    b.text(88.0, 117.0, 20.0, "Post role", Black, true);
    b.arrow(156.0, 110.0, 200.0, 110.0);
    b.rect(208.0, 84.0, 130.0, 52.0, None);
    b.text(273.0, 117.0, 20.0, "Interviews", Black, true);
    b.todo(30.0, 174.0, "Send offer - Ana", 19.0, false);
    b.text(30.0, 206.0, 19.0, "? Budget approved", Red, false);
    b.text(30.0, 238.0, 17.0, "and then we need a second", Grey, false);
    b
}

fn fig_replay() -> Sketch {
    let mut b = Sketch::new();
    let w = b.text(28.0, 46.0, 26.0, "Weekly sync", Black, false);
    b.line(24.0, 56.0, 28.0 + w + 4.0, 58.0, Red, 3.0);
    b.text(30.0, 92.0, 19.0, "1. Hiring: two more", Black, false);
    b.text(30.0, 124.0, 19.0, "2. Move demo to Friday", Black, false);
    b.text(50.0, 152.0, 16.0, "-> Ana books the room", Blue, false);
    b.text(30.0, 186.0, 19.0, "3. Budget for Q2", Grey, false);
    b
}

/// The languages section's board: what a meeting in Chinese, English and Japanese wrote, each in the words it was said in.
fn langs_mix() -> Sketch {
    let mut b = Sketch::new().with_glyphs(hanzi());
    let w = b.text(22.0, 48.0, 30.0, "Release ", Black, false);
    let w = w + b.text(22.0 + w, 48.0, 27.0, "下周五", Black, false);
    b.line(18.0, 61.0, 26.0 + w, 63.0, Red, 3.0);
    for (i, (t, d, size)) in [("API freeze", "周三", 21.0), ("テスト", "木曜日", 20.0)].into_iter().enumerate() {
        let x = 20.0 + i as f64 * 176.0;
        b.rect(x, 90.0, 144.0, 72.0, None);
        b.text(x + 72.0, 121.0, size, t, Black, true);
        b.text(x + 72.0, 150.0, 18.0, d, Blue, true);
    }
    b.arrow(170.0, 126.0, 190.0, 126.0);
    let tw = b.todo(26.0, 214.0, "写文档", 20.0, false);
    b.text(26.0 + 20.0 * 1.3 + tw + 18.0, 214.0, 18.0, "林芳", Blue, false);
    let tw = b.todo(26.0, 256.0, "Release", 20.0, false);
    b.text(26.0 + 20.0 * 1.3 + tw + 18.0, 256.0, 18.0, "下周五", Blue, false);
    b
}

/// The board the page names, if there is one by that name.
pub fn board(name: &str) -> Option<Sketch> {
    Some(match name {
        "scene-teach" => scene_teach(),
        "scene-eng" => scene_eng(),
        "scene-plan" => scene_plan(),
        "fig-draws" => fig_draws(),
        "fig-replay" => fig_replay(),
        "langs-mix" => langs_mix(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_board_is_drawn_and_the_hanzi_are_written() {
        for name in ["scene-teach", "scene-eng", "scene-plan", "fig-draws", "fig-replay", "langs-mix"] {
            assert!(super::board(name).unwrap().strokes().matches("<path ").count() > 100, "{name}");
        }
        assert!(super::board("nothing").is_none());
        let with = super::scene_teach().strokes().matches("<path ").count();
        assert!(with > 190, "教研 adds its strokes");
        // Every hanzi and kana a board writes has its strokes, and none is left to the pen's blank.
        let table = super::hanzi();
        let wanted: String = include_str!("scenes.rs").chars().filter(|c| matches!(*c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF)).collect();
        let missing: String = wanted.chars().filter(|c| !table.contains_key(c)).collect();
        assert!(missing.is_empty(), "no strokes for {missing}");
    }
}
