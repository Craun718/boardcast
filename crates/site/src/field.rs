//! The stroke field: short words in the languages Alcyo hears, written in stroke order behind the opening and in
//! the closing frame. A few slots at three depths each hold one word at a time: it is placed where it overlaps no
//! other word, written stroke by stroke, held, faded out whole, and the slot rests before it takes another word.
//! No word shows twice at once, and a slot doesn't take back a word it had lately. Words near the pointer lean
//! away and turn red. The field draws only while it is on screen.

use crate::util::{observer, on_passive, still, win, Pt};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, PointerEvent};

/// A word laid out in em units, y down, with its language: 0 Latin script, 1 Japanese, 2 Korean, 3 Chinese.
struct Word {
    lang: u8,
    width: f64,
    strokes: Vec<Vec<Pt>>,
    /// Each stroke's length, and all of them together, so the pen writes at an even pace.
    lengths: Vec<f64>,
    total: f64,
}

/// The words, from scripts/site-field-words.py: the app's own handwriting (Excalifont with its accents, KanjiVG
/// kana, Xiaolai Hangul, hanzi-writer-data), each glyph stored once.
fn words() -> Vec<Word> {
    let b: &[u8] = include_bytes!("field-words.bin");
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
    /// The em in pixels on a wide screen.
    em: f64,
    alpha: f64,
    width: f64,
    /// Pixels a second the word drifts left while it shows.
    drift: f64,
}

const LAYERS: [Layer; 3] = [
    Layer { em: 17.0, alpha: 0.3, width: 0.9, drift: 1.5 },
    Layer { em: 28.0, alpha: 0.62, width: 1.2, drift: 2.5 },
    Layer { em: 44.0, alpha: 0.95, width: 1.6, drift: 4.0 },
];

/// Seconds a word takes to fade out.
const FADE: f64 = 0.9;

/// Where a field puts its words and how many: a region (x, y, width, height as shares of the canvas), a focus
/// they gather towards, and how many slots each depth has; on a wide screen, then on a phone.
pub struct Plan {
    pub region: [(f64, f64, f64, f64); 2],
    pub focus: [(f64, f64); 2],
    pub slots: [[usize; 3]; 2],
}

#[derive(Default)]
struct Slot {
    layer: usize,
    word: Option<usize>,
    x: f64,
    y: f64,
    em: f64,
    born: f64,
    write: f64,
    hold: f64,
    hot: bool,
    /// When the slot looks for its next word.
    next: f64,
    recent: VecDeque<usize>,
}

impl Slot {
    fn end(&self) -> f64 {
        self.born + self.write + self.hold + FADE
    }
}

/// A word's box on the canvas, with room for its drift.
fn rect(x: f64, y: f64, width: f64, em: f64) -> (f64, f64, f64, f64) {
    (x - 44.0, y - 0.1 * em - 6.0, width * em + 52.0, 1.05 * em + 12.0)
}

struct Field {
    canvas: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    words: Vec<Word>,
    by_lang: [Vec<usize>; 4],
    slots: Vec<Slot>,
    plan: Plan,
    phone: bool,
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

    fn setup(&mut self) {
        let r = self.canvas.get_bounding_client_rect();
        let dpr = win().device_pixel_ratio().min(2.0);
        (self.w, self.h) = (r.width(), r.height());
        self.canvas.set_width((self.w * dpr) as u32);
        self.canvas.set_height((self.h * dpr) as u32);
        let _ = self.ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
        self.phone = self.w < 700.0;
        self.rng = 0x9e37_79b9;
        let counts = self.plan.slots[usize::from(self.phone)];
        self.slots = (0..3).flat_map(|layer| (0..counts[layer]).map(move |_| layer)).map(|layer| Slot { layer, ..Default::default() }).collect();
        // Slots start one after another, so the field fills in rather than appearing at once.
        let n = self.slots.len().max(1);
        for (i, s) in self.slots.iter_mut().enumerate() {
            s.next = i as f64 * 6.0 / n as f64;
        }
    }

    /// Give slot `i` a word no slot is showing and it hasn't had lately, in a place no other word covers.
    fn spawn(&mut self, i: usize, t: f64) {
        let mut pick = (self.random() * 100.0) as u32;
        let lang = MIX.iter().position(|&m| if pick < m { true } else { pick -= m; false }).unwrap_or(0);
        let showing: Vec<usize> = self.slots.iter().filter_map(|s| s.word).collect();
        let free: Vec<usize> = self.by_lang[lang].iter().copied().filter(|w| !showing.contains(w) && !self.slots[i].recent.contains(w)).collect();
        if free.is_empty() {
            self.slots[i].next = t + 0.5;
            return;
        }
        let word = free[(self.random() * free.len() as f64) as usize % free.len()];
        let em = LAYERS[self.slots[i].layer].em * if self.phone { 0.8 } else { 1.0 };
        let which = usize::from(self.phone);
        let (rx, ry, rw, rh) = self.plan.region[which];
        let (fx, fy) = self.plan.focus[which];
        let width = self.words[word].width;
        let others: Vec<(f64, f64, f64, f64)> = self.slots.iter().enumerate().filter(|(j, o)| *j != i && o.word.is_some()).map(|(_, o)| rect(o.x, o.y, self.words[o.word.unwrap()].width, o.em)).collect();
        for _ in 0..40 {
            let x = (rx + self.random() * rw) * self.w;
            let y = (ry + self.random() * rh) * self.h;
            if x + width * em > self.w - 8.0 || y + em > self.h - 4.0 {
                continue;
            }
            // Words gather towards the focus and thin out away from it.
            let dist = ((x + width * em / 2.0) / self.w - fx).hypot((y + em / 2.0) / self.h - fy);
            if self.random() > (1.0 - dist * 1.6).max(0.0).powf(1.5) {
                continue;
            }
            let mine = rect(x, y, width, em);
            let clear = others.iter().all(|r| mine.0 + mine.2 < r.0 || r.0 + r.2 < mine.0 || mine.1 + mine.3 < r.1 || r.1 + r.3 < mine.1);
            if !clear {
                continue;
            }
            let write = (0.9 + self.words[word].strokes.len() as f64 * 0.07).min(2.6);
            let hold = 4.5 + self.random() * 4.0;
            let hot = self.random() < 0.1;
            let s = &mut self.slots[i];
            (s.word, s.x, s.y, s.em, s.born, s.write, s.hold, s.hot) = (Some(word), x, y, em, t, write, hold, hot);
            s.recent.push_back(word);
            if s.recent.len() > 6 {
                s.recent.pop_front();
            }
            return;
        }
        self.slots[i].next = t + 0.4;
    }

    /// Advance every slot to time `t`: retire words that have faded, give resting slots new ones.
    fn step(&mut self, t: f64) {
        for i in 0..self.slots.len() {
            if self.slots[i].word.is_some() && t >= self.slots[i].end() {
                let pause = 1.0 + self.random() * 2.5;
                let s = &mut self.slots[i];
                s.word = None;
                s.next = t + pause;
            } else if self.slots[i].word.is_none() && t >= self.slots[i].next {
                self.spawn(i, t);
            }
        }
    }

    /// Every slot showing a whole word, as the still page does under reduced motion and in screenshots.
    fn settle(&mut self) {
        for _ in 0..3 {
            for i in 0..self.slots.len() {
                if self.slots[i].word.is_none() {
                    self.spawn(i, -20.0);
                }
            }
        }
        for s in &mut self.slots {
            (s.born, s.hold) = (-s.write - 1.0, 1e9);
        }
    }

    fn draw(&self, t: f64) {
        let ctx = &self.ctx;
        ctx.clear_rect(0.0, 0.0, self.w, self.h);
        ctx.set_line_cap("round");
        ctx.set_line_join("round");
        let (mx, my) = self.pointer;
        for s in &self.slots {
            let Some(wi) = s.word else { continue };
            let word = &self.words[wi];
            let layer = &LAYERS[s.layer];
            let age = (t - s.born).max(0.0);
            let mut x = s.x - age.min(30.0) * layer.drift;
            let mut y = s.y;
            let written = if s.write > 0.0 { (age / s.write).clamp(0.0, 1.0) } else { 1.0 };
            let fade = ((s.end() - t) / FADE).clamp(0.0, 1.0);
            let (cx, cy) = (x + word.width * s.em / 2.0, y + s.em / 2.0);
            let (dx, dy) = (cx - mx, cy - my);
            let d = dx.hypot(dy).max(1.0);
            let near = (1.0 - d / 160.0).max(0.0);
            x += dx / d * near * 12.0;
            y += dy / d * near * 12.0;
            ctx.set_global_alpha((layer.alpha * fade + near * 0.5 * fade).min(1.0));
            let ink = if s.hot || near > 0.45 { "#dc4420" } else { "#37302a" };
            ctx.set_stroke_style_str(ink);
            ctx.set_fill_style_str(ink);
            let lw = layer.width + near * 0.6;
            ctx.set_line_width(lw);
            // The pen moves at an even pace through the strokes, in order.
            let mut left = written * word.total;
            for (st, &len) in word.strokes.iter().zip(&word.lengths) {
                if left <= 0.0 {
                    break;
                }
                let part = (left / len).min(1.0);
                left -= len;
                let pts: Vec<Pt> = st.iter().map(|&(px, py)| (x + px * s.em, y + py * s.em)).collect();
                // A dot, as an umlaut's, is too short to show as a line at a small size: it is filled.
                if len * s.em < 2.5 {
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

/// Start a field on `canvas`, laid out by `plan`.
pub fn start(canvas: web_sys::Element, plan: Plan) {
    let Ok(canvas) = canvas.dyn_into::<HtmlCanvasElement>() else { return };
    let Some(ctx) = canvas.get_context("2d").ok().flatten().and_then(|c| c.dyn_into::<CanvasRenderingContext2d>().ok()) else { return };
    let words = words();
    let mut by_lang: [Vec<usize>; 4] = Default::default();
    for (i, w) in words.iter().enumerate() {
        by_lang[usize::from(w.lang.min(3))].push(i);
    }
    let field = Rc::new(RefCell::new(Field { canvas: canvas.clone(), ctx, words, by_lang, slots: vec![], plan, phone: false, w: 0.0, h: 0.0, pointer: (-1e4, -1e4), rng: 1 }));
    field.borrow_mut().setup();
    if still() {
        let settle = {
            let f = field.clone();
            move || {
                let mut f = f.borrow_mut();
                f.setup();
                f.settle();
                f.draw(0.0);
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
                f.step(clock.get());
                f.draw(clock.get());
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
        let words = super::words();
        assert!(words.len() >= 150);
        let per = |l: u8| words.iter().filter(|w| w.lang == l).count();
        assert!(per(0) >= 60 && per(1) >= 25 && per(2) >= 25 && per(3) >= 20);
        assert!(words.iter().all(|w| w.width > 0.3 && !w.strokes.is_empty() && w.total > 0.0));
        assert!(words.iter().flat_map(|w| w.strokes.iter().flatten()).all(|p| p.0 > -0.2 && p.1 > -0.2 && p.1 < 1.4));
    }
}
