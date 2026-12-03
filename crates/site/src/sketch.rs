//! Hand-drawn marks as pen strokes: wobbly lines, boxes, arrows, loops and handwriting. The live board (board.rs)
//! times its strokes itself; the still boards (scenes.rs) are drawn whole, as SVG paths that carry their place in
//! drawing order, for the stylesheet to write in when they come into view. Nothing here touches the browser.

use crate::pen::{text_strokes_with, Glyph};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::fmt::Write;

pub type Pt = (f64, f64);

/// The same small generator as the page always used, so the drawings keep their shapes.
pub struct Rand(f64);

impl Rand {
    pub fn new(seed: u32) -> Self {
        let s = f64::from(seed) % 2_147_483_647.0;
        Self(if s == 0.0 { 7.0 } else { s })
    }

    pub fn next(&mut self) -> f64 {
        self.0 = (self.0 * 16807.0) % 2_147_483_647.0;
        self.0 / 2_147_483_647.0
    }
}

/// One decimal, written as JavaScript's toFixed writes it.
pub fn fixed(x: f64) -> String {
    let s = format!("{x:.1}");
    if s == "-0.0" { "0.0".into() } else { s }
}

/// A straight line from `a` to `b` that bows a little to one side, as a hand draws it.
pub fn wobbly(a: Pt, b: Pt, r: &mut Rand, amount: f64) -> Vec<Pt> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy).max(1.0);
    let (nx, ny) = (-dy / len, dx / len);
    let off = (r.next() - 0.5) * 2.0 * amount * len;
    (0..=8)
        .map(|i| {
            let u = f64::from(i) / 8.0;
            let bend = (PI * u).sin() * off;
            (a.0 + dx * u + nx * bend, a.1 + dy * u + ny * bend)
        })
        .collect()
}

pub fn length(pts: &[Pt]) -> f64 {
    pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum()
}

/// A path through the points, rounded with quadratic curves through the midpoints, as a pen draws.
pub fn smooth(pts: &[Pt]) -> String {
    let mut d = format!("M{} {}", fixed(pts[0].0), fixed(pts[0].1));
    if pts.len() == 1 {
        return d + "l.01 0";
    }
    for i in 1..pts.len() - 1 {
        let (m0, m1) = ((pts[i].0 + pts[i + 1].0) / 2.0, (pts[i].1 + pts[i + 1].1) / 2.0);
        let _ = write!(d, "Q{} {} {} {}", fixed(pts[i].0), fixed(pts[i].1), fixed(m0), fixed(m1));
    }
    let l = pts[pts.len() - 1];
    d + &format!("L{} {}", fixed(l.0), fixed(l.1))
}

/// A box's four sides, each overshooting its corners a little, clockwise from the top. Each side is then drawn
/// with `wobbly`, seeded from `seed` and where it starts.
pub fn box_sides(x: f64, y: f64, w: f64, h: f64, r: &mut Rand) -> [(Pt, Pt); 4] {
    let o = (w * 0.06).min(6.0);
    let mut j = || (r.next() - 0.5) * o;
    [((x - o + j(), y + j()), (x + w + o, y + j())), ((x + w + j(), y - o), (x + w + j(), y + h + o)), ((x + w + o, y + h + j()), (x - o, y + h + j())), ((x + j(), y + h + o), (x + j(), y - o))]
}

/// One side of a box from `box_sides`, as points.
pub fn box_side(side: (Pt, Pt), seed: u32) -> Vec<Pt> {
    wobbly(side.0, side.1, &mut Rand::new(seed.wrapping_add((side.0 .0 * 7.0) as u32)), 0.015)
}

/// The two short strokes of an arrow's head at `(x2, y2)`, `len` long.
pub fn arrow_head(x1: f64, y1: f64, x2: f64, y2: f64, len: f64) -> [Vec<Pt>; 2] {
    let a = (y2 - y1).atan2(x2 - x1);
    [-0.5, 0.5].map(|s| vec![(x2 - len * (a + s).cos(), y2 - len * (a + s).sin()), (x2, y2)])
}

/// A loop drawn round something: a little more than once round, opening slightly as it goes.
pub fn loop_round(cx: f64, cy: f64, rx: f64, ry: f64, r: &mut Rand) -> Vec<Pt> {
    let a0 = -2.3 + r.next() * 0.3;
    (0..=64)
        .map(|i| {
            let u = f64::from(i) / 64.0;
            let a = a0 + 2.0 * PI * 1.1 * u;
            let k = 1.0 + 0.05 * u + 0.02 * (u * 9.0).sin();
            (cx + a.cos() * rx * k, cy + a.sin() * ry * k)
        })
        .collect()
}

/// The board's inks, as the stylesheet names them.
#[derive(Clone, Copy)]
pub enum Ink {
    Black,
    Red,
    Blue,
    Grey,
}

impl Ink {
    fn class(self) -> &'static str {
        match self {
            Ink::Black => "b-ink",
            Ink::Red => "b-red",
            Ink::Blue => "b-blue",
            Ink::Grey => "b-grey",
        }
    }
}

/// A still board: marks added in the order a pen would draw them, written out as SVG paths that carry their place
/// in that order (`--i`, 0 to 1), so CSS can draw them in one after another. Its size is the page's viewBox.
pub struct Sketch {
    seed: u32,
    paths: Vec<(String, Ink, f64)>,
    glyphs: HashMap<char, Glyph>,
}

impl Sketch {
    pub fn new() -> Self {
        Self { seed: 11, paths: vec![], glyphs: HashMap::new() }
    }

    /// Letters the pen's own font does not have, such as hanzi, in its units: one unit is the font size.
    pub fn with_glyphs(mut self, glyphs: HashMap<char, Glyph>) -> Self {
        self.glyphs = glyphs;
        self
    }

    fn next_seed(&mut self) -> u32 {
        self.seed += 7919;
        self.seed
    }

    fn add(&mut self, pts: &[Pt], ink: Ink, width: f64) {
        self.paths.push((smooth(pts), ink, width));
    }

    /// How wide `s` is written at `size`.
    pub fn width(&self, s: &str, size: f64) -> f64 {
        text_strokes_with(s, 0.0, 0.0, size, &self.glyphs).width
    }

    /// Text on its baseline at `y`, starting at `x`, or centred on it when `mid`. Returns its width.
    pub fn text(&mut self, x: f64, y: f64, size: f64, s: &str, ink: Ink, mid: bool) -> f64 {
        let w = self.width(s, size);
        let x0 = if mid { x - w / 2.0 } else { x };
        for st in text_strokes_with(s, x0, y, size, &self.glyphs).strokes {
            self.add(&st, ink, (size * 0.075).max(1.5));
        }
        w
    }

    pub fn line(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, ink: Ink, w: f64) {
        let seed = self.next_seed();
        self.add(&wobbly((x1, y1), (x2, y2), &mut Rand::new(seed), 0.012), ink, w);
    }

    /// A box; its pen is thinner when it is small, like a to-do's.
    pub fn rect(&mut self, x: f64, y: f64, bw: f64, h: f64, w: Option<f64>) {
        let seed = self.next_seed();
        let w = w.unwrap_or(if bw < 40.0 { 2.0 } else { 2.4 });
        for side in box_sides(x, y, bw, h, &mut Rand::new(seed)) {
            self.add(&box_side(side, seed), Ink::Black, w);
        }
    }

    pub fn arrow(&mut self, x1: f64, y1: f64, x2: f64, y2: f64) {
        let seed = self.next_seed();
        self.add(&wobbly((x1, y1), (x2, y2), &mut Rand::new(seed), 0.03), Ink::Black, 2.2);
        for head in arrow_head(x1, y1, x2, y2, 12.0) {
            self.add(&head, Ink::Black, 2.2);
        }
    }

    /// A red loop round something, as the board circles what matters.
    pub fn circle(&mut self, cx: f64, cy: f64, rx: f64, ry: f64) {
        let seed = self.next_seed();
        self.add(&loop_round(cx, cy, rx, ry, &mut Rand::new(seed)), Ink::Red, 2.8);
    }

    /// A tick, `s` tall, from its left end.
    pub fn check(&mut self, x: f64, y: f64, s: f64) {
        self.add(&[(x, y + s * 0.5), (x + s * 0.35, y + s), (x + s * 1.1, y - s * 0.2)], Ink::Blue, 2.4);
    }

    /// A to-do: a box to tick and its line, ticked when `done`. `y` is the text's baseline.
    pub fn todo(&mut self, x: f64, y: f64, s: &str, size: f64, done: bool) -> f64 {
        self.rect(x, y - size * 0.78, size * 0.82, size * 0.82, Some(2.0));
        if done {
            self.check(x + 2.0, y - size * 0.7, size * 0.7);
        }
        self.text(x + size * 1.3, y, size, s, Ink::Black, false)
    }

    /// The board's strokes, in drawing order, as SVG paths for the page's `<svg class="bfig">` to hold.
    pub fn strokes(&self) -> String {
        let n = self.paths.len();
        let mut out = String::from("<g>");
        for (i, (d, ink, w)) in self.paths.iter().enumerate() {
            let place = i as f64 / (n.max(2) - 1) as f64;
            let _ = write!(out, r#"<path d="{d}" pathLength="1" class="{}" style="stroke-width:{};--i:{place:.3}"/>"#, ink.class(), width(*w));
        }
        out + "</g>"
    }
}

/// A pen width to one decimal, without a trailing ".0".
fn width(w: f64) -> String {
    let s = format!("{w:.1}");
    s.strip_suffix(".0").map_or(s.clone(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generator_matches_the_old_page() {
        let mut r = Rand::new(3);
        // 3 * 16807 = 50421, then 50421 * 16807 = 847425747.
        assert!((r.next() - 50421.0 / 2_147_483_647.0).abs() < 1e-15);
        assert!((r.next() - 847_425_747.0 / 2_147_483_647.0).abs() < 1e-15);
        assert_eq!(Rand::new(0).next(), 7.0 * 16807.0 / 2_147_483_647.0);
    }

    #[test]
    fn numbers_are_written_with_one_decimal() {
        assert_eq!(fixed(1.26), "1.3");
        assert_eq!(fixed(-0.04), "0.0");
        assert_eq!(width(2.4), "2.4");
        assert_eq!(width(3.0), "3");
        assert!(smooth(&[(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)]).starts_with("M0.0 0.0Q1.0 1.0"));
    }

    #[test]
    fn a_sketch_numbers_its_strokes_in_drawing_order() {
        let mut b = Sketch::new();
        let w = b.text(10.0, 40.0, 20.0, "Plan", Ink::Black, false);
        b.line(8.0, 50.0, 12.0 + w, 52.0, Ink::Red, 3.0);
        b.todo(10.0, 90.0, "Ship", 18.0, true);
        b.arrow(100.0, 20.0, 160.0, 20.0);
        b.circle(130.0, 60.0, 30.0, 14.0);
        let svg = b.strokes();
        assert!(svg.starts_with(r#"<g><path d="M"#) && svg.ends_with("/></g>"));
        assert!(svg.contains("--i:0.000\"") && svg.contains("--i:1.000\""));
        assert!(svg.contains(r#"class="b-red" style="stroke-width:3;"#) && svg.contains("b-blue"));
        assert_eq!(svg.matches("<path ").count(), b.paths.len());
    }
}
