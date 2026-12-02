//! The stroke field: Latin and Chinese glyphs writing themselves in stroke order behind the opening, and in
//! the closing frame. Three depths drift at their own pace, the field thins away from a focus, and glyphs
//! near the pointer lean away and turn red. It draws only while it is on screen.

use crate::pen;
use crate::util::{observer, on_passive, still, win, Pt};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, Element, HtmlCanvasElement, PointerEvent};

const LATIN: &str = "AaBbCcDdEeFfGgHhKkLlMmNnPpRrSsTtWwYy";

/// The Chinese strokes build.rs cut from the web demo's glyph pack, in 0..=1000 em units.
fn hanzi() -> Vec<Vec<Vec<Pt>>> {
    let b: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/cover-hanzi.bin"));
    let mut at = 1;
    let mut glyphs = vec![];
    for _ in 0..b[0] {
        at += 4;
        let strokes = b[at];
        at += 1;
        let mut g = vec![];
        for _ in 0..strokes {
            let n = b[at] as usize;
            at += 1;
            let mut s = Vec::with_capacity(n);
            for _ in 0..n {
                let x = u16::from_le_bytes([b[at], b[at + 1]]);
                let y = u16::from_le_bytes([b[at + 2], b[at + 3]]);
                at += 4;
                s.push((f64::from(x) / 1000.0, f64::from(y) / 1000.0));
            }
            g.push(s);
        }
        glyphs.push(g);
    }
    glyphs
}

struct Layer {
    step: f64,
    size: f64,
    alpha: f64,
    width: f64,
    drift: f64,
}

const LAYERS: [Layer; 3] = [
    Layer { step: 40.0, size: 0.5, alpha: 0.32, width: 0.9, drift: 5.0 },
    Layer { step: 58.0, size: 0.62, alpha: 0.75, width: 1.15, drift: 9.0 },
    Layer { step: 92.0, size: 0.66, alpha: 1.0, width: 1.5, drift: 14.0 },
];

struct Cell_ {
    x: f64,
    y: f64,
    glyph: usize,
    layer: usize,
    size: f64,
    hot: bool,
    seed: f64,
}

struct Field {
    canvas: HtmlCanvasElement,
    ctx: CanvasRenderingContext2d,
    glyphs: Vec<Vec<Vec<Pt>>>,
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
        let (han, lat) = (self.glyphs.len() - LATIN.len(), LATIN.len());
        self.cells.clear();
        let mut n: u32 = 0;
        for (li, l) in LAYERS.iter().enumerate() {
            let step = l.step * if phone { 0.8 } else { 1.0 };
            let mut y = step * 0.5;
            while y < self.h + step {
                let mut x = -step;
                while x < self.w + step {
                    let h = (n + 1).wrapping_mul(2_654_435_761);
                    let glyph = if h % 3 != 0 && han > 0 { (h >> 3) as usize % han } else { han + (h >> 5) as usize % lat };
                    let jx = f64::from((n * 37) % 17) / 17.0 - 0.5;
                    let jy = f64::from((n * 53) % 13) / 13.0 - 0.5;
                    self.cells.push(Cell_ { x: x + jx * step * 0.5, y: y + jy * step * 0.5, glyph, layer: li, size: step * l.size, hot: (h >> 11) % 14 == 0, seed: (f64::from(n) * 0.618) % 1.0 });
                    n += 1;
                    x += step;
                }
                y += step;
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
            let span = self.w + 2.4 * l.step;
            let mut x = ((c.x - t * l.drift) % span + span) % span - l.step;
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
            let strokes = &self.glyphs[c.glyph];
            let shown = if near > 0.2 { 1.0 } else { p } * strokes.len() as f64;
            for (i, s) in strokes.iter().enumerate() {
                if i as f64 > shown {
                    break;
                }
                let m = ((s.len() as f64 * (shown - i as f64).min(1.0)).ceil() as usize).clamp(2, s.len());
                ctx.begin_path();
                for (k, &(px, py)) in s.iter().take(m).enumerate() {
                    let (cx, cy) = (x - c.size / 2.0 + px * c.size, y - c.size / 2.0 + py * c.size);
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
    let mut glyphs = hanzi();
    // Excalifont's letters, in the same em box as the hanzi.
    let font = pen::font();
    glyphs.extend(LATIN.chars().map(|ch| font[&ch].strokes.clone()));
    let field = Rc::new(RefCell::new(Field { canvas: canvas.clone(), ctx, glyphs, cells: vec![], w: 0.0, h: 0.0, focus: (0.0, 0.0), at: [wide, phone], pointer: (-1e4, -1e4) }));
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
