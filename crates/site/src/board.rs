//! The live board under the opening: a six-sentence meeting whose board writes itself in stroke order, with
//! its transcript beside it, looping while it is on screen. The same player draws the small "circle, then say
//! it" figure once when it comes into view. The letters are the app's own Excalifont centerlines (pen.rs).

use crate::pen::text_strokes;
use crate::util::{fixed, frozen, observer, q, reduced, set_style, set_text, svg_el, Pt, Rand};
use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::Element;

#[derive(Clone, Copy)]
enum Ink {
    Black,
    Red,
    Blue,
}

#[derive(Clone, Copy)]
enum Mark {
    /// Text at its baseline, centred on x when `mid`.
    Text { x: f64, y: f64, size: f64, mid: bool, s: &'static str },
    Line { x1: f64, y1: f64, x2: f64, y2: f64 },
    Rect { x: f64, y: f64, w: f64, h: f64 },
    Arrow { x1: f64, y1: f64, x2: f64, y2: f64 },
    Ellipse { cx: f64, cy: f64, rx: f64, ry: f64 },
}

struct At {
    t: f64,
    ink: Ink,
    width: Option<f64>,
    mark: Mark,
}

const fn at(t: f64, ink: Ink, mark: Mark) -> At {
    At { t, ink, width: None, mark }
}

use Ink::*;
use Mark::*;

struct Said {
    t: f64,
    d: f64,
    who: usize,
    s: &'static str,
}

const WHO: [&str; 3] = ["A", "B", "C"];
const LENGTH: f64 = 36.0;

const LINES: [Said; 6] = [
    Said { t: 0.4, d: 2.2, who: 0, s: "Okay, let’s plan the launch." },
    Said { t: 4.6, d: 2.4, who: 1, s: "Beta goes out on November 20." },
    Said { t: 8.6, d: 3.6, who: 1, s: "Two weeks of feedback, then we launch on December 12." },
    Said { t: 15.6, d: 2.4, who: 0, s: "Lin, can you take the pricing page?" },
    Said { t: 19.6, d: 3.0, who: 2, s: "Sure. And someone has to fix the export bug." },
    Said { t: 24.2, d: 3.0, who: 0, s: "Circle the launch. That date is the one that matters." },
];

const MEETING: [At; 19] = [
    at(2.8, Black, Text { x: 64.0, y: 78.0, size: 46.0, mid: false, s: "Launch plan" }),
    At { t: 4.3, ink: Red, width: Some(3.2), mark: Line { x1: 58.0, y1: 94.0, x2: 312.0, y2: 96.0 } },
    at(7.2, Black, Rect { x: 56.0, y: 140.0, w: 176.0, h: 104.0 }),
    at(7.9, Black, Text { x: 144.0, y: 190.0, size: 32.0, mid: true, s: "Beta" }),
    at(8.5, Blue, Text { x: 144.0, y: 226.0, size: 20.0, mid: true, s: "Nov 20" }),
    at(12.2, Black, Arrow { x1: 240.0, y1: 192.0, x2: 302.0, y2: 192.0 }),
    at(12.6, Black, Rect { x: 312.0, y: 140.0, w: 190.0, h: 104.0 }),
    at(13.3, Black, Text { x: 407.0, y: 190.0, size: 32.0, mid: true, s: "Feedback" }),
    at(13.9, Blue, Text { x: 407.0, y: 226.0, size: 20.0, mid: true, s: "2 weeks" }),
    at(14.3, Black, Arrow { x1: 510.0, y1: 192.0, x2: 572.0, y2: 192.0 }),
    at(14.7, Black, Rect { x: 582.0, y: 140.0, w: 170.0, h: 104.0 }),
    at(15.3, Black, Text { x: 667.0, y: 190.0, size: 32.0, mid: true, s: "Launch" }),
    at(15.8, Blue, Text { x: 667.0, y: 226.0, size: 20.0, mid: true, s: "Dec 12" }),
    at(18.4, Black, Rect { x: 64.0, y: 312.0, w: 24.0, h: 24.0 }),
    at(18.8, Black, Text { x: 104.0, y: 334.0, size: 28.0, mid: false, s: "Pricing page - Lin" }),
    at(22.8, Black, Rect { x: 64.0, y: 368.0, w: 24.0, h: 24.0 }),
    at(23.2, Black, Text { x: 104.0, y: 390.0, size: 28.0, mid: false, s: "Fix the export bug" }),
    At { t: 27.4, ink: Red, width: Some(3.2), mark: Ellipse { cx: 667.0, cy: 192.0, rx: 112.0, ry: 76.0 } },
    at(28.4, Red, Text { x: 600.0, y: 316.0, size: 26.0, mid: false, s: "matters most!" }),
];

const CIRCLE: [At; 7] = [
    at(0.0, Black, Rect { x: 30.0, y: 70.0, w: 130.0, h: 86.0 }),
    at(0.5, Black, Text { x: 95.0, y: 122.0, size: 30.0, mid: true, s: "Beta" }),
    at(1.0, Black, Arrow { x1: 170.0, y1: 113.0, x2: 226.0, y2: 113.0 }),
    at(1.3, Black, Rect { x: 236.0, y: 70.0, w: 134.0, h: 86.0 }),
    at(1.8, Black, Text { x: 303.0, y: 122.0, size: 30.0, mid: true, s: "Launch" }),
    At { t: 2.5, ink: Red, width: Some(2.8), mark: Ellipse { cx: 303.0, cy: 113.0, rx: 90.0, ry: 62.0 } },
    at(3.3, Red, Text { x: 236.0, y: 222.0, size: 20.0, mid: false, s: "circle, then say it" }),
];

struct Stroke {
    el: Element,
    start: f64,
    dur: f64,
    shown: Cell<f64>,
}

fn wobbly(a: Pt, b: Pt, r: &mut Rand, amount: f64) -> Vec<Pt> {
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

fn length(pts: &[Pt]) -> f64 {
    pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum()
}

/// A path through the points, rounded with quadratic curves through the midpoints, as a pen draws.
fn smooth(pts: &[Pt]) -> String {
    let mut d = format!("M{} {}", fixed(pts[0].0), fixed(pts[0].1));
    if pts.len() == 1 {
        return d + "l.01 0";
    }
    for i in 1..pts.len() - 1 {
        let (m0, m1) = ((pts[i].0 + pts[i + 1].0) / 2.0, (pts[i].1 + pts[i + 1].1) / 2.0);
        d += &format!("Q{} {} {} {}", fixed(pts[i].0), fixed(pts[i].1), fixed(m0), fixed(m1));
    }
    let l = pts[pts.len() - 1];
    d + &format!("L{} {}", fixed(l.0), fixed(l.1))
}

/// One mark as timed strokes: points, how long the pen takes, and its width.
fn strokes_of(m: &At, seed: u32) -> Vec<(Vec<Pt>, f64, f64)> {
    let mut r = Rand::new(seed);
    let w = m.width.unwrap_or(2.4);
    match m.mark {
        Text { x, y, size, mid, s } => {
            let x0 = if mid { x - text_strokes(s, 0.0, 0.0, size).width / 2.0 } else { x };
            text_strokes(s, x0, y, size)
                .strokes
                .into_iter()
                .map(|p| {
                    let dur = 0.035 + length(&p) / (size * 11.0);
                    (p, dur, (size * 0.075).max(1.6))
                })
                .collect()
        }
        Line { x1, y1, x2, y2 } => {
            let p = wobbly((x1, y1), (x2, y2), &mut r, 0.012);
            let dur = 0.12 + length(&p) / 900.0;
            vec![(p, dur, w)]
        }
        Rect { x, y, w: bw, h } => {
            let o = (bw * 0.06).min(6.0);
            let mut j = || (r.next() - 0.5) * o;
            let sides = [((x - o + j(), y + j()), (x + bw + o, y + j())), ((x + bw + j(), y - o), (x + bw + j(), y + h + o)), ((x + bw + o, y + h + j()), (x - o, y + h + j())), ((x + j(), y + h + o), (x + j(), y - o))];
            let small = bw < 40.0;
            sides
                .into_iter()
                .map(|(a, b)| {
                    let p = wobbly(a, b, &mut Rand::new(seed.wrapping_add((a.0 * 7.0) as u32)), 0.015);
                    let dur = 0.06 + length(&p) / 1300.0;
                    (p, dur, if small { 2.0 } else { 2.4 })
                })
                .collect()
        }
        Arrow { x1, y1, x2, y2 } => {
            let p = wobbly((x1, y1), (x2, y2), &mut r, 0.03);
            let dur = 0.1 + length(&p) / 900.0;
            let a = (y2 - y1).atan2(x2 - x1);
            let mut out = vec![(p, dur, w)];
            for s in [-0.5, 0.5] {
                out.push((vec![(x2 - 14.0 * (a + s).cos(), y2 - 14.0 * (a + s).sin()), (x2, y2)], 0.08, w));
            }
            out
        }
        Ellipse { cx, cy, rx, ry } => {
            let a0 = -2.3 + r.next() * 0.3;
            let p: Vec<Pt> = (0..=64)
                .map(|i| {
                    let u = f64::from(i) / 64.0;
                    let a = a0 + 2.0 * PI * 1.1 * u;
                    let k = 1.0 + 0.05 * u + 0.02 * (u * 9.0).sin();
                    (cx + a.cos() * rx * k, cy + a.sin() * ry * k)
                })
                .collect();
            let dur = 0.55 + length(&p) / 2600.0;
            vec![(p, dur, w)]
        }
    }
}

fn build(svg: &Element, marks: &[At]) -> Vec<Stroke> {
    svg.set_inner_html("");
    let g = svg_el("g", &[], Some(svg));
    let mut out = vec![];
    for (i, m) in marks.iter().enumerate() {
        let mut t = m.t;
        let class = match m.ink {
            Black => "stroke c-ink",
            Red => "stroke c-red",
            Blue => "stroke c-blue",
        };
        for (pts, dur, width) in strokes_of(m, i as u32 * 7919 + 13) {
            let el = svg_el("path", &[("d", smooth(&pts)), ("pathLength", "1".into()), ("class", class.into())], Some(&g));
            set_style(&el, "stroke-width", &width.to_string());
            out.push(Stroke { el, start: t, dur, shown: Cell::new(-1.0) });
            t += dur + if matches!(m.mark, Text { .. }) { 0.025 } else { 0.02 };
        }
    }
    out
}

fn render(strokes: &[Stroke], t: f64) {
    for s in strokes {
        let p = ((t - s.start) / s.dur).clamp(0.0, 1.0);
        if (p - s.shown.get()).abs() > 1e-4 {
            s.shown.set(p);
            set_style(&s.el, "visibility", if p > 0.0 { "visible" } else { "hidden" });
            set_style(&s.el, "stroke-dashoffset", &(1.0 - p).to_string());
        }
    }
}

/// The transcript as the app shows it, with the words said so far of the line being said.
fn transcript(t: f64) -> String {
    let mut out = String::new();
    let said: Vec<&Said> = LINES.iter().filter(|l| t >= l.t).collect();
    for (i, l) in said.iter().enumerate() {
        let words: Vec<&str> = l.s.split_inclusive(' ').collect();
        let p = ((t - l.t) / l.d).min(1.0);
        let n = (words.len() as f64 * p).ceil() as usize;
        let live = i + 1 == said.len() && p < 1.0;
        out += &format!(
            r#"<div class="tl{}"><div class="tl-h"><span class="who p{}">{}</span><span class="tl-t">0:{:02}</span></div><p>{}{}</p></div>"#,
            if live { " live" } else { "" },
            l.who,
            WHO[l.who],
            l.t as u32,
            words[..n].concat(),
            if live { r#"<i class="caret"></i>"# } else { "" }
        );
    }
    out
}

fn live_caption(t: f64) -> String {
    LINES.iter().rev().find(|l| t >= l.t && t < l.t + l.d).map_or_else(|| "Listening…".into(), |l| {
        let words: Vec<&str> = l.s.split_inclusive(' ').collect();
        let n = (words.len() as f64 * ((t - l.t) / l.d)).ceil() as usize;
        words[..n.min(words.len())].concat()
    })
}

/// The meeting in the app's window, looping while it shows.
pub fn live() {
    let svg = q("#board");
    let strokes = Rc::new(build(&svg, &MEETING));
    let (tx, clock, cap) = (q("#tx"), q("#clock"), q("#live-cap"));
    let last_text = RefCell::new(String::new());
    let show = move |t: f64| {
        render(&strokes, t);
        let fade = ((LENGTH - t) / 1.2).clamp(0.0, 1.0);
        set_style(&svg, "opacity", &fade.to_string());
        let text = transcript(t);
        if *last_text.borrow() != text {
            tx.set_inner_html(&text);
            *last_text.borrow_mut() = text;
        }
        set_style(&tx, "opacity", &fade.to_string());
        set_text(&clock, &format!("0:{:02}", t as u32));
        set_text(&cap, &live_caption(t));
    };
    if let Some(t) = frozen() {
        show(t.min(LENGTH - 2.2));
        return;
    }
    if reduced() {
        show(LENGTH - 2.0);
        return;
    }
    run_while_visible(q(".window"), move |elapsed| show(elapsed % LENGTH));
}

/// The small figure in the features: drawn once, the first time it comes into view.
pub fn once(svg: Element) {
    let strokes = Rc::new(build(&svg, &CIRCLE));
    let end = strokes.iter().map(|s| s.start + s.dur).fold(0.0, f64::max) + 0.05;
    if frozen().is_some() || reduced() {
        render(&strokes, end);
        return;
    }
    render(&strokes, 0.0);
    let started = Rc::new(Cell::new(false));
    let io = observer(None, Some(0.4), move |entry, io| {
        if !entry.is_intersecting() || started.get() {
            return;
        }
        started.set(true);
        io.disconnect();
        let strokes = strokes.clone();
        let t0 = crate::util::now();
        crate::util::every_frame(move |now| {
            let t = (now - t0) / 1000.0;
            render(&strokes, t.min(end));
            t < end
        });
    });
    io.observe(&svg);
}

/// Call `f` with the seconds it has been running, every frame while `el` is on screen; it picks up from
/// where it stopped when it comes back.
fn run_while_visible(el: Element, f: impl Fn(f64) + 'static) {
    let visible = Rc::new(Cell::new(false));
    let running = Rc::new(Cell::new(false));
    let clock = Rc::new(Cell::new(0.0));
    let tick: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::new(RefCell::new(None));
    let prev = Rc::new(Cell::new(f64::NAN));
    {
        let (tick2, visible, running, prev, clock) = (tick.clone(), visible.clone(), running.clone(), prev.clone(), clock.clone());
        *tick.borrow_mut() = Some(Closure::new(move |now: f64| {
            if !prev.get().is_nan() {
                clock.set(clock.get() + ((now - prev.get()) / 1000.0).min(0.1));
            }
            prev.set(now);
            f(clock.get());
            if visible.get() {
                let _ = crate::util::win().request_animation_frame(tick2.borrow().as_ref().unwrap().as_ref().unchecked_ref());
            } else {
                running.set(false);
                prev.set(f64::NAN);
            }
        }));
    }
    let io = observer(Some("100px"), None, move |entry, _| {
        visible.set(entry.is_intersecting());
        if entry.is_intersecting() && !running.get() {
            running.set(true);
            let _ = crate::util::win().request_animation_frame(tick.borrow().as_ref().unwrap().as_ref().unchecked_ref());
        }
    });
    io.observe(&el);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transcript_grows_word_by_word() {
        assert_eq!(transcript(0.0), "");
        assert!(transcript(1.5).contains("Okay, let’s") && transcript(1.5).contains("caret"));
        assert!(!transcript(30.0).contains("caret"));
        assert_eq!(transcript(30.0).matches("class=\"who").count(), 6);
        assert_eq!(live_caption(3.0), "Listening…");
    }

    #[test]
    fn every_mark_has_strokes() {
        for (i, m) in MEETING.iter().chain(CIRCLE.iter()).enumerate() {
            let s = strokes_of(m, i as u32);
            assert!(!s.is_empty() && s.iter().all(|(p, d, w)| p.len() >= 2 && *d > 0.0 && *w > 0.0));
        }
        assert!(smooth(&[(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)]).starts_with("M0.0 0.0Q1.0 1.0"));
    }
}
