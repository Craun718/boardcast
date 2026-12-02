//! The stroke field: short words in the languages Alcyo hears, written in stroke order behind the opening and in
//! the closing frame. Rows of cells at three depths drift at their own pace and thin away from a focus; each cell
//! writes a word, holds it, fades it out whole and takes another. No word shows twice at once, a cell doesn't take
//! back a word it had lately, and a word never runs into the next cell of its row. Words near the pointer lean
//! away and turn red. The field draws only while it is on screen.

use crate::util::{observer, on_passive, still, win, Pt};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, PointerEvent};

/// A word laid out in em units, y down, with its language: 0 Latin script, 1 Japanese, 2 Korean, 3 Chinese.
pub struct Word {
    lang: u8,
    width: f64,
    strokes: Vec<Vec<Pt>>,
    /// Each stroke's length, and all of them together, so the pen writes at an even pace.
    lengths: Vec<f64>,
    total: f64,
}

/// The words, from scripts/site-field-words.py: the app's own handwriting (Excalifont with its accents, KanjiVG,
/// Xiaolai Hangul, hanzi-writer-data), each glyph stored once. The page fetches them after it has painted.
pub fn parse(b: &[u8]) -> Vec<Word> {
    let at = Cell::new(0usize);
    let byte = || {
        at.set(at.get() + 1);
        b[at.get() - 1]
    };
    let u16_ = || u16::from_le_bytes([byte(), byte()]);
    let num = || f64::from(byte()) / 255.0 * 1.6 - 0.2;
    let glyphs: Vec<(f64, Vec<Vec<Pt>>)> = (0..u16_())
        .map(|_| {
            let advance = f64::from(u16_()) / 1000.0;
            let strokes = (0..byte()).map(|_| (0..byte()).map(|_| (num(), num())).collect()).collect();
            (advance, strokes)
        })
        .collect();
    (0..u16_())
        .map(|_| {
            let lang = byte();
            let mut x = 0.0;
            let mut strokes: Vec<Vec<Pt>> = vec![];
            for _ in 0..byte() {
                let (advance, s) = &glyphs[usize::from(u16_())];
                strokes.extend(s.iter().map(|st| st.iter().map(|&(px, py)| (x + px, py)).collect::<Vec<Pt>>()));
                x += advance;
            }
            let lengths: Vec<f64> = strokes.iter().map(|s| s.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum::<f64>().max(0.04)).collect();
            let total = lengths.iter().sum();
            Word { lang, width: x, strokes, lengths, total }
        })
        .collect()
}

/// How often each language is picked, out of 100: Latin-script languages, Japanese, Korean and Chinese.
const MIX: [u32; 4] = [45, 20, 20, 15];

struct Layer {
    /// The spacing of cells and rows, in pixels on a wide screen, and the em as a share of it.
    step: f64,
    size: f64,
    alpha: f64,
    width: f64,
    /// Pixels a second the rows drift left.
    drift: f64,
}

const LAYERS: [Layer; 3] = [
    Layer { step: 40.0, size: 0.5, alpha: 0.22, width: 0.9, drift: 5.0 },
    Layer { step: 58.0, size: 0.62, alpha: 0.75, width: 1.15, drift: 9.0 },
    Layer { step: 92.0, size: 0.66, alpha: 1.0, width: 1.5, drift: 14.0 },
];

/// How long a word lives, in seconds: written over the first 45 %, faded over the last 14 %.
const CYCLE: f64 = 1.0 / 0.14;

struct Slot {
    x: f64,
    y: f64,
    /// How far this cell's row runs, so the drift wraps it around.
    span: f64,
    layer: usize,
    em: f64,
    /// The widest word that fits before the next cell of the row, in ems.
    room: f64,
    seed: f64,
    hot: bool,
    word: usize,
    /// The word's life it is in, and whether it showed on the last frame.
    life: i64,
    shown: bool,
    recent: VecDeque<usize>,
}

struct Field {
    canvas: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    words: Rc<Vec<Word>>,
    by_lang: [Vec<usize>; 4],
    slots: Vec<Slot>,
    /// How many shown cells hold each word.
    showing: Vec<u8>,
    /// Where the focus sits, as a share of the width and height, on a wide screen and on a phone.
    at: [(f64, f64); 2],
    focus: (f64, f64),
    /// Whether the page's navigation floats over this field, and how far down the band kept clear for it runs.
    under_nav: bool,
    clear: f64,
    w: f64,
    h: f64,
    pointer: (f64, f64),
    rng: u32,
}

impl Field {
    fn random(&mut self) -> f64 {
        // xorshift32 from a fixed seed: the same field each time the page opens, which screenshots rely on.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        f64::from(self.rng) / f64::from(u32::MAX)
    }

    fn lang(&mut self) -> usize {
        let mut pick = (self.random() * 100.0) as u32;
        MIX.iter().position(|&m| if pick < m { true } else { pick -= m; false }).unwrap_or(0)
    }

    fn setup(&mut self) {
        let r = self.canvas.get_bounding_client_rect();
        let dpr = win().device_pixel_ratio().min(2.0);
        (self.w, self.h) = (r.width(), r.height());
        self.canvas.set_width((self.w * dpr) as u32);
        self.canvas.set_height((self.h * dpr) as u32);
        let _ = self.ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
        let phone = self.w < 700.0;
        let (fx, fy) = self.at[usize::from(phone)];
        self.focus = (self.w * fx, self.h * fy);
        // No word draws behind the navigation, which is see-through at the top of the page.
        self.clear = if self.under_nav { crate::util::q("header.nav").get_bounding_client_rect().bottom() - r.top() - win().scroll_y().unwrap_or(0.0) + 10.0 } else { f64::NEG_INFINITY };
        self.rng = 0x9e37_79b9;
        self.slots.clear();
        self.showing = vec![0; self.words.len()];
        let mut n: u32 = 0;
        for (layer, l) in LAYERS.iter().enumerate() {
            let step = l.step * if phone { 0.8 } else { 1.0 };
            let em = step * l.size;
            let mut y = step * 0.5;
            while y < self.h + step {
                let first = self.slots.len();
                // Each row starts somewhere new, so the words don't line up in columns.
                let mut x = -step * (1.0 + f64::from((n * 29) % 7) / 7.0);
                while x < self.w + step {
                    // The cell is as wide as a word picked the way the field picks them, so the room varies as
                    // the words do.
                    let lang = self.lang();
                    let r = self.random();
                    let list = &self.by_lang[lang];
                    let sample = list[(r * list.len() as f64) as usize % list.len()];
                    let room = self.words[sample].width;
                    let gap = step * (1.5 + self.random() * 1.1);
                    let jy = self.random() - 0.5;
                    let (seed, hot) = (self.random(), self.random() < 0.07);
                    self.slots.push(Slot { x, y: y + jy * step * 0.4, span: 0.0, layer, em, room: room + gap * 0.5 / em, seed, hot, word: usize::MAX, life: i64::MIN, shown: false, recent: VecDeque::new() });
                    x += room * em + gap;
                    n += 1;
                }
                let span = x + step;
                for c in &mut self.slots[first..] {
                    c.span = span;
                }
                y += step * 1.5;
            }
        }
    }

    /// Where cell `c` is at time `t`, how strongly it shows (0 is not at all), and how far into its life it is.
    fn place(&self, c: &Slot, t: f64) -> (f64, f64, f64, f64) {
        let l = &LAYERS[c.layer];
        let x = ((c.x + 2.0 * l.step - t * l.drift) % c.span + c.span) % c.span - 2.0 * l.step;
        let y = c.y + (t * 0.3 + c.seed * 6.0).sin() * 3.0 * (c.layer as f64 + 1.0);
        let dist = ((x - self.focus.0) / self.w).hypot((y - self.focus.1) / self.h);
        // The word's top, with room for the lean near the pointer, stays below the clear band.
        let fall = if y - 0.7 * c.em - 14.0 < self.clear { 0.0 } else { (1.0 - dist * 1.55).max(0.0) };
        let life = t / CYCLE + c.seed * 0.35 - dist * 1.4;
        (x, y, if fall <= 0.015 { 0.0 } else { fall }, life)
    }

    /// Give cell `i` a word that fits it, that no shown cell holds and that it hasn't had lately.
    fn choose(&mut self, i: usize) {
        let lang = self.lang();
        let room = self.slots[i].room;
        let fits = |f: &Self, w: usize| f.words[w].width <= room && f.showing[w] == 0 && !f.slots[i].recent.contains(&w);
        let mut free: Vec<usize> = self.by_lang[lang].iter().copied().filter(|&w| fits(self, w)).collect();
        if free.is_empty() {
            free = (0..self.words.len()).filter(|&w| fits(self, w)).collect();
        }
        if free.is_empty() {
            free = (0..self.words.len()).filter(|&w| self.showing[w] == 0).collect();
        }
        let word = free[(self.random() * free.len() as f64) as usize % free.len()];
        let s = &mut self.slots[i];
        s.word = word;
        s.recent.push_back(word);
        if s.recent.len() > 8 {
            s.recent.pop_front();
        }
    }

    /// Advance every cell to time `t`: a cell that comes into view, or starts a new life, takes a new word.
    fn step(&mut self, t: f64) {
        for i in 0..self.slots.len() {
            let (_, _, fall, life) = self.place(&self.slots[i], t);
            let (shown, life) = (fall > 0.0, life.floor() as i64);
            let s = &self.slots[i];
            if s.shown && (!shown || life != s.life) {
                self.showing[s.word] -= 1;
            }
            if shown && (!s.shown || life != s.life) {
                self.choose(i);
                self.showing[self.slots[i].word] += 1;
            }
            let s = &mut self.slots[i];
            (s.shown, s.life) = (shown, life);
        }
    }

    fn draw(&self, t: f64, still: bool) {
        let ctx = &self.ctx;
        ctx.clear_rect(0.0, 0.0, self.w, self.h);
        ctx.set_line_cap("round");
        ctx.set_line_join("round");
        let (mx, my) = self.pointer;
        for c in &self.slots {
            if !c.shown {
                continue;
            }
            let (mut x, mut y, fall, life) = self.place(c, t);
            if fall <= 0.0 {
                continue;
            }
            let word = &self.words[c.word];
            let layer = &LAYERS[c.layer];
            let local = life - life.floor();
            let written = if still { 1.0 } else { (local / 0.45).min(1.0) };
            let fade = if still || local <= 0.86 { 1.0 } else { 1.0 - (local - 0.86) / 0.14 };
            let (dx, dy) = (x + word.width * c.em / 2.0 - mx, y - my);
            let d = dx.hypot(dy).max(1.0);
            let near = (1.0 - d / 150.0).max(0.0);
            x += dx / d * near * 14.0;
            y += dy / d * near * 14.0;
            ctx.set_global_alpha(((0.1 + 0.85 * fall) * fade * layer.alpha + near * 0.6 * fade).min(1.0));
            let ink = if c.hot || near > 0.45 { "#dc4420" } else { "#37302a" };
            ctx.set_stroke_style_str(ink);
            ctx.set_fill_style_str(ink);
            let lw = layer.width + near * 0.6;
            ctx.set_line_width(lw);
            // The pen moves at an even pace through the strokes, in order; near the pointer the word is whole.
            let mut left = if near > 0.2 { 1.0 } else { written } * word.total;
            let top = y - c.em / 2.0;
            for (st, &len) in word.strokes.iter().zip(&word.lengths) {
                if left <= 0.0 {
                    break;
                }
                let part = (left / len).min(1.0);
                left -= len;
                let pts: Vec<Pt> = st.iter().map(|&(px, py)| (x + px * c.em, top + py * c.em)).collect();
                // A dot, as an umlaut's, is too short to show as a line at a small size: it is filled.
                if len * c.em < 2.5 {
                    ctx.begin_path();
                    let _ = ctx.arc(pts[0].0, pts[0].1, lw * 0.8, 0.0, std::f64::consts::TAU);
                    ctx.fill();
                    continue;
                }
                let n = ((pts.len() as f64 * part).ceil() as usize).clamp(2, pts.len());
                ctx.begin_path();
                ctx.move_to(pts[0].0, pts[0].1);
                for p in &pts[1..n] {
                    ctx.line_to(p.0, p.1);
                }
                ctx.stroke();
            }
        }
        ctx.set_global_alpha(1.0);
    }
}

/// Fetch the words from `url`, after the page's first paint.
pub async fn load(url: &str) -> Option<Rc<Vec<Word>>> {
    crate::util::frame().await;
    let response: web_sys::Response = JsFuture::from(win().fetch_with_str(url)).await.ok()?.dyn_into().ok()?;
    if !response.ok() {
        return None;
    }
    let buffer = JsFuture::from(response.array_buffer().ok()?).await.ok()?;
    Some(Rc::new(parse(&js_sys::Uint8Array::new(&buffer).to_vec())))
}

/// Start a field on `canvas`, its focus at `wide` (or `phone` on a narrow screen) as shares of its size.
pub fn start(canvas: web_sys::Element, words: Rc<Vec<Word>>, wide: (f64, f64), phone: (f64, f64), under_nav: bool) {
    let Ok(canvas) = canvas.dyn_into::<HtmlCanvasElement>() else { return };
    let Some(ctx) = canvas.get_context("2d").ok().flatten().and_then(|c| c.dyn_into::<CanvasRenderingContext2d>().ok()) else { return };
    let mut by_lang: [Vec<usize>; 4] = Default::default();
    for (i, w) in words.iter().enumerate() {
        by_lang[usize::from(w.lang.min(3))].push(i);
    }
    let field = Rc::new(RefCell::new(Field { canvas: canvas.clone(), ctx, words, by_lang, slots: vec![], showing: vec![], at: [wide, phone], focus: (0.0, 0.0), under_nav, clear: f64::NEG_INFINITY, w: 0.0, h: 0.0, pointer: (-1e4, -1e4), rng: 1 }));
    field.borrow_mut().setup();
    if still() {
        // Every cell in view shows a whole word.
        let settle = {
            let f = field.clone();
            move || {
                let mut f = f.borrow_mut();
                f.setup();
                f.step(20.0);
                f.draw(20.0, true);
            }
        };
        settle();
        on_passive(&win(), "resize", move |_| settle());
        return;
    }
    {
        let f = field.clone();
        on_passive(&win(), "resize", move |_| f.borrow_mut().setup());
    }
    if let Some(host) = canvas.parent_element() {
        let f = field.clone();
        on_passive(&host, "pointermove", move |e| {
            let e: PointerEvent = e.unchecked_into();
            let r = f.borrow().canvas.get_bounding_client_rect();
            f.borrow_mut().pointer = (f64::from(e.client_x()) - r.left(), f64::from(e.client_y()) - r.top());
        });
        let f = field.clone();
        on_passive(&host, "pointerleave", move |_| f.borrow_mut().pointer = (-1e4, -1e4));
    }
    // A loop that runs only while the canvas shows, at about thirty frames a second; its clock stops meanwhile.
    let visible = Rc::new(Cell::new(false));
    let running = Rc::new(Cell::new(false));
    let tick: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::new(RefCell::new(None));
    let (clock, last) = (Cell::new(0.0), Cell::new(f64::NAN));
    {
        let (tick2, visible, running, field) = (tick.clone(), visible.clone(), running.clone(), field.clone());
        *tick.borrow_mut() = Some(Closure::new(move |now: f64| {
            if last.get().is_nan() || now - last.get() > 30.0 {
                if !last.get().is_nan() {
                    clock.set(clock.get() + ((now - last.get()) / 1000.0).min(0.1));
                }
                last.set(now);
                let mut f = field.borrow_mut();
                f.step(clock.get() + 20.0);
                f.draw(clock.get() + 20.0, false);
            }
            if visible.get() {
                let _ = win().request_animation_frame(tick2.borrow().as_ref().unwrap().as_ref().unchecked_ref());
            } else {
                running.set(false);
                last.set(f64::NAN);
            }
        }));
    }
    let io = observer(None, None, move |entry, _| {
        visible.set(entry.is_intersecting());
        if entry.is_intersecting() && !running.get() {
            running.set(true);
            let _ = win().request_animation_frame(tick.borrow().as_ref().unwrap().as_ref().unchecked_ref());
        }
    });
    io.observe(&canvas);
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_vocabulary_spans_the_languages() {
        let words = super::parse(include_bytes!("../../../landing/field-words.bin"));
        assert!(words.len() >= 450);
        let per = |l: u8| words.iter().filter(|w| w.lang == l).count();
        assert!(per(0) >= 200 && per(1) >= 90 && per(2) >= 90 && per(3) >= 65);
        assert!(words.iter().all(|w| w.width > 0.3 && !w.strokes.is_empty() && w.total > 0.0));
        assert!(words.iter().flat_map(|w| w.strokes.iter().flatten()).all(|p| p.0 > -0.2 && p.1 > -0.2 && p.1 < 1.4));
    }
}
