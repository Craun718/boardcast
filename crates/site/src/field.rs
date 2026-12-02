//! The stroke field: short words in the languages Alcyo hears, written in stroke order behind the opening and in
//! the closing frame. Three depths drift at their own pace, the field thins away from a focus, and glyphs
//! near the pointer lean away and turn red. It draws only while it is on screen.

use crate::util::{observer, on_passive, still, win, Pt};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, Element, HtmlCanvasElement, PointerEvent};

/// The words the field writes, laid out in stroke order by scripts/site-field-words.py from the app's own
/// handwriting: Latin with its accents (Excalifont), kana (KanjiVG), Hangul (Xiaolai) and kanji and hanzi
/// (hanzi-writer-data). Each is in em units, y down, and tagged with its language.
struct Word {
    lang: u8,
    width: f64,
    strokes: Vec<Vec<Pt>>,
}

fn words() -> Vec<Word> {
    let b: &[u8] = include_bytes!("field-words.bin");
    let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let i16_at = |i: usize| f64::from(i16::from_le_bytes([b[i], b[i + 1]])) / 1000.0;
    let mut at = 1;
    let mut out = vec![];
    for _ in 0..b[0] {
        let lang = b[at];
        let width = f64::from(u16_at(at + 1)) / 1000.0;
        let strokes = u16_at(at + 3);
        at += 5;
        let mut word = Vec::with_capacity(strokes as usize);
        for _ in 0..strokes {
            let n = b[at] as usize;
            at += 1;
            word.push((0..n).map(|k| (i16_at(at + k * 4), i16_at(at + k * 4 + 2))).collect());
            at += n * 4;
        }
        out.push(Word { lang, width, strokes: word });
    }
    out
}

/// How often each language is picked, out of 100: Latin-script languages, Japanese, Korean and Chinese.
const MIX: [u32; 4] = [45, 20, 20, 15];

struct Layer {
    step: f64,
    size: f64,
    alpha: f64,
    width: f64,
    drift: f64,
}

const LAYERS: [Layer; 3] = [
    Layer { step: 40.0, size: 0.5, alpha: 0.22, width: 0.9, drift: 5.0 },
    Layer { step: 58.0, size: 0.62, alpha: 0.75, width: 1.15, drift: 9.0 },
    Layer { step: 92.0, size: 0.66, alpha: 1.0, width: 1.5, drift: 14.0 },
];

struct Cell_ {
    x: f64,
    y: f64,
    /// How far this cell's row runs, so the drift wraps it around.
    span: f64,
    word: usize,
    layer: usize,
    size: f64,
    hot: bool,
    seed: f64,
}

struct Field {
    canvas: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    words: Vec<Word>,
    by_lang: [Vec<usize>; 4],
    cells: Vec<Cell_>,
    w: f64,
    h: f64,
    focus: (f64, f64),
    /// Where the focus sits, as a share of the width and height, on a wide screen and on a phone.
    at: [(f64, f64); 2],
    pointer: (f64, f64),
}

impl Field {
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
        self.cells.clear();
        let mut n: u32 = 0;
        for (li, l) in LAYERS.iter().enumerate() {
            let step = l.step * if phone { 0.8 } else { 1.0 };
            let em = step * l.size;
            let mut y = step * 0.5;
            while y < self.h + step {
                let first = self.cells.len();
                // Each row starts somewhere new, so the words don't line up in columns.
                let mut x = -step * (1.0 + f64::from((n * 29) % 7) / 7.0);
                while x < self.w + step {
                    let h = (n + 1).wrapping_mul(2_654_435_761);
                    let mut pick = (h >> 7) % 100;
                    let lang = MIX.iter().position(|&m| if pick < m { true } else { pick -= m; false }).unwrap_or(0);
                    let list = &self.by_lang[lang];
                    let word = list[(h >> 13) as usize % list.len()];
                    let jy = f64::from((n * 53) % 13) / 13.0 - 0.5;
                    self.cells.push(Cell_ { x, y: y + jy * step * 0.4, span: 0.0, word, layer: li, size: em, hot: (h >> 11) % 14 == 0, seed: (f64::from(n) * 0.618) % 1.0 });
                    x += self.words[word].width * em + step * (1.5 + f64::from((h >> 17) % 7) / 6.0);
                    n += 1;
                }
                let span = x + step;
                for c in &mut self.cells[first..] {
                    c.span = span;
                }
                y += step * 1.5;
            }
        }
    }

    fn draw(&self, t: f64) {
        let ctx = &self.ctx;
        ctx.clear_rect(0.0, 0.0, self.w, self.h);
        ctx.set_line_cap("round");
        ctx.set_line_join("round");
        let (mx, my) = self.pointer;
        for c in &self.cells {
            let l = &LAYERS[c.layer];
            let mut x = ((c.x + 2.0 * l.step - t * l.drift) % c.span + c.span) % c.span - 2.0 * l.step;
            let mut y = c.y + (t * 0.3 + c.seed * 6.0).sin() * 3.0 * (c.layer as f64 + 1.0);
            let dist = ((x - self.focus.0) / self.w).hypot((y - self.focus.1) / self.h);
            let fall = (1.0 - dist * 1.55).max(0.0);
            if fall <= 0.015 {
                continue;
            }
            let local = ((t * 0.14 + c.seed * 0.35 - dist * 1.4) % 1.0 + 1.0) % 1.0;
            let p = (local / 0.45).min(1.0);
            let fade = if local > 0.86 { 1.0 - (local - 0.86) / 0.14 } else { 1.0 };
            let (dx, dy) = (x - mx, y - my);
            let d = dx.hypot(dy).max(1.0);
            let near = (1.0 - d / 150.0).max(0.0);
            if near > 0.0 {
                x += dx / d * near * 14.0;
                y += dy / d * near * 14.0;
            }
            ctx.set_global_alpha(((0.1 + 0.85 * fall) * fade * l.alpha + near * 0.6).min(1.0));
            ctx.set_stroke_style_str(if c.hot || near > 0.45 { "#dc4420" } else { "#37302a" });
            ctx.set_line_width(l.width + near * 0.6);
            let strokes = &self.words[c.word].strokes;
            let shown = if near > 0.2 { 1.0 } else { p } * strokes.len() as f64;
            for (i, s) in strokes.iter().enumerate() {
                if i as f64 > shown {
                    break;
                }
                let m = ((s.len() as f64 * (shown - i as f64).min(1.0)).ceil() as usize).clamp(2, s.len());
                ctx.begin_path();
                for (k, &(px, py)) in s.iter().take(m).enumerate() {
                    let (cx, cy) = (x + px * c.size, y - c.size / 2.0 + py * c.size);
                    if k == 0 {
                        ctx.move_to(cx, cy);
                    } else {
                        ctx.line_to(cx, cy);
                    }
                }
                ctx.stroke();
            }
        }
        ctx.set_global_alpha(1.0);
    }
}

/// Start a field on `canvas`, its focus at `wide` (or `phone` on a narrow screen) as shares of its size.
pub fn start(canvas: Element, wide: (f64, f64), phone: (f64, f64)) {
    let Ok(canvas) = canvas.dyn_into::<HtmlCanvasElement>() else { return };
    let Some(ctx) = canvas.get_context("2d").ok().flatten().and_then(|c| c.dyn_into::<CanvasRenderingContext2d>().ok()) else { return };
    let words = words();
    let mut by_lang: [Vec<usize>; 4] = Default::default();
    for (i, w) in words.iter().enumerate() {
        by_lang[usize::from(w.lang.min(3))].push(i);
    }
    let field = Rc::new(RefCell::new(Field { canvas: canvas.clone(), ctx, words, by_lang, cells: vec![], w: 0.0, h: 0.0, focus: (0.0, 0.0), at: [wide, phone], pointer: (-1e4, -1e4) }));
    field.borrow_mut().setup();
    let still = still();
    {
        let field = field.clone();
        on_passive(&win(), "resize", move |_| {
            field.borrow_mut().setup();
            if still {
                field.borrow().draw(3.6);
            }
        });
    }
    if still {
        field.borrow().draw(3.6);
        return;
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
    // A loop that runs only while the canvas shows, at about thirty frames a second.
    let visible = Rc::new(Cell::new(false));
    let running = Rc::new(Cell::new(false));
    let t0 = crate::util::now();
    let tick: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::new(RefCell::new(None));
    let last = Cell::new(0.0);
    {
        let (tick2, visible, running, field) = (tick.clone(), visible.clone(), running.clone(), field.clone());
        *tick.borrow_mut() = Some(Closure::new(move |now: f64| {
            if now - last.get() > 30.0 {
                field.borrow().draw((now - t0) / 1000.0 + 3.0);
                last.set(now);
            }
            if visible.get() {
                let _ = win().request_animation_frame(tick2.borrow().as_ref().unwrap().as_ref().unchecked_ref());
            } else {
                running.set(false);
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
    fn every_language_has_words() {
        let words = super::words();
        assert_eq!(words.len(), 36);
        for lang in 0..4 {
            assert!(words.iter().any(|w| w.lang == lang && w.width > 0.5 && !w.strokes.is_empty()));
        }
        assert!(words.iter().flat_map(|w| w.strokes.iter().flatten()).all(|p| p.0 > -0.2 && p.1 > -0.2 && p.1 < 1.4));
    }
}
