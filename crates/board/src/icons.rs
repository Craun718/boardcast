//! The little drawings the board model can put on a thing (`I n3 人`), drawn by the board's own pen: a person
//! beside a name, a phone, a server, a cylinder for a database, and the check box of a to-do. Each is a few
//! strokes in a square, so it reads at the size of a line of writing and still on a thumbnail.

use crate::glyphs::{Pt, Stroke};
use crate::pen::{circle_mark, line, Rng};

/// What `I` may put on a thing, as the model writes it. The first nine were in the older app; a to-do's box and
/// a done one came with the scene packs (#389).
pub const ICONS: [&str; 11] = ["数据库", "表格", "手机", "人", "服务器", "文档", "云", "图表", "消息", "待办", "完成"];

/// The icons that stand in for an item's number: a box to tick, or one ticked.
pub fn is_check(icon: &str) -> bool {
    matches!(icon, "待办" | "完成")
}

/// The English the Markdown and the English prompt give an icon.
pub fn english(icon: &str) -> &str {
    match icon {
        "数据库" => "database",
        "表格" => "table",
        "手机" => "phone",
        "人" => "person",
        "服务器" => "server",
        "文档" => "document",
        "云" => "cloud",
        "图表" => "chart",
        "消息" => "message",
        "待办" => "to-do",
        "完成" => "done",
        other => other,
    }
}

fn arc(cx: f32, cy: f32, rx: f32, ry: f32, from: f32, to: f32, steps: usize) -> Stroke {
    (0..=steps)
        .map(|i| {
            let t = from + (to - from) * i as f32 / steps as f32;
            [cx + t.cos() * rx, cy + t.sin() * ry]
        })
        .collect()
}

/// A rectangle as one stroke, its corners a little off, starting and ending at the top left.
fn rect(x: f32, y: f32, w: f32, h: f32, r: &mut Rng) -> Stroke {
    let j = |r: &mut Rng| (r.next() - 0.5) * w.min(h) * 0.06;
    vec![[x + j(r), y + j(r)], [x + w + j(r), y + j(r)], [x + w + j(r), y + h + j(r)], [x + j(r), y + h + j(r)], [x + j(r) * 0.5, y + j(r) * 0.5]]
}

/// A database's cylinder filling the box: the top ellipse whole, the sides, and the front of the bottom.
pub fn cylinder(x: f32, y: f32, w: f32, h: f32, r: &mut Rng) -> Vec<Stroke> {
    use std::f32::consts::PI;
    let ry = (h * 0.16).clamp(3.0, 12.0);
    let (cx, top, bottom) = (x + w / 2.0, y + ry, y + h - ry);
    let start = r.next() * 0.6;
    vec![
        arc(cx, top, w / 2.0, ry, start, start + PI * 2.08, 28),
        line([x, top], [x + (r.next() - 0.5) * 2.0, bottom], r, 0.01),
        line([x + w, top], [x + w + (r.next() - 0.5) * 2.0, bottom], r, 0.01),
        arc(cx, bottom, w / 2.0, ry, PI, 0.0, 18),
    ]
}

/// An icon's strokes in the square of side `s` whose top left is `x`, `y`.
pub fn strokes(icon: &str, x: f32, y: f32, s: f32, r: &mut Rng) -> Vec<Stroke> {
    use std::f32::consts::PI;
    let p = |u: f32, v: f32| -> Pt { [x + u * s, y + v * s] };
    match icon {
        "人" => {
            // A stick figure: head, body, arms a little bowed, two legs.
            let head = circle_mark(x + s * 0.5, y + s * 0.17, s * 0.15, s * 0.15, r);
            vec![head, line(p(0.5, 0.33), p(0.5, 0.68), r, 0.02), vec![p(0.24, 0.48), p(0.5, 0.44), p(0.76, 0.48)], line(p(0.5, 0.68), p(0.32, 0.98), r, 0.02), line(p(0.5, 0.68), p(0.68, 0.98), r, 0.02)]
        }
        "手机" => vec![rect(x + s * 0.24, y + s * 0.02, s * 0.52, s * 0.96, r), line(p(0.42, 0.86), p(0.58, 0.86), r, 0.0)],
        "数据库" => cylinder(x + s * 0.12, y + s * 0.06, s * 0.76, s * 0.88, r),
        "服务器" => vec![
            rect(x + s * 0.1, y + s * 0.1, s * 0.8, s * 0.36, r),
            rect(x + s * 0.1, y + s * 0.54, s * 0.8, s * 0.36, r),
            line(p(0.22, 0.28), p(0.3, 0.28), r, 0.0),
            line(p(0.22, 0.72), p(0.3, 0.72), r, 0.0),
        ],
        "文档" => vec![
            vec![p(0.62, 0.04), p(0.2, 0.04), p(0.2, 0.96), p(0.8, 0.96), p(0.8, 0.22), p(0.62, 0.04), p(0.62, 0.22), p(0.8, 0.22)],
            line(p(0.32, 0.46), p(0.68, 0.46), r, 0.0),
            line(p(0.32, 0.62), p(0.68, 0.62), r, 0.0),
            line(p(0.32, 0.78), p(0.56, 0.78), r, 0.0),
        ],
        "云" => {
            let mut c = arc(x + s * 0.3, y + s * 0.6, s * 0.2, s * 0.2, PI * 0.5, PI * 1.45, 8);
            c.extend(arc(x + s * 0.52, y + s * 0.42, s * 0.24, s * 0.24, PI * 1.1, PI * 1.95, 9));
            c.extend(arc(x + s * 0.74, y + s * 0.62, s * 0.18, s * 0.18, PI * 1.5, PI * 2.5, 8));
            c.push(c[0]);
            vec![c]
        }
        "图表" => vec![
            vec![p(0.08, 0.06), p(0.08, 0.92), p(0.94, 0.92)],
            line(p(0.28, 0.9), p(0.28, 0.6), r, 0.0),
            line(p(0.5, 0.9), p(0.5, 0.3), r, 0.0),
            line(p(0.72, 0.9), p(0.72, 0.48), r, 0.0),
        ],
        "消息" => vec![vec![p(0.1, 0.12), p(0.9, 0.12), p(0.9, 0.7), p(0.46, 0.7), p(0.24, 0.92), p(0.28, 0.7), p(0.1, 0.7), p(0.1, 0.12)]],
        "表格" => vec![
            rect(x + s * 0.06, y + s * 0.14, s * 0.88, s * 0.72, r),
            line(p(0.06, 0.38), p(0.94, 0.38), r, 0.0),
            line(p(0.06, 0.62), p(0.94, 0.62), r, 0.0),
            line(p(0.4, 0.14), p(0.4, 0.86), r, 0.0),
        ],
        "待办" => vec![rect(x + s * 0.14, y + s * 0.14, s * 0.72, s * 0.72, r)],
        "完成" => vec![rect(x + s * 0.14, y + s * 0.14, s * 0.72, s * 0.72, r), vec![p(0.26, 0.5), p(0.44, 0.7), p(0.86, 0.12)]],
        _ => vec![],
    }
}

/// A line broken into dashes `dash` long with `gap` between, along the given points: an option's box.
pub fn dashed(points: &[Pt], dash: f32, gap: f32) -> Vec<Stroke> {
    let mut out: Vec<Stroke> = vec![];
    let mut current: Stroke = vec![];
    let mut on = true;
    let mut left = dash;
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let mut t = 0.0;
        while t < len {
            let step = left.min(len - t);
            let at = |d: f32| [a[0] + (b[0] - a[0]) * d / len, a[1] + (b[1] - a[1]) * d / len];
            if on {
                if current.is_empty() {
                    current.push(at(t));
                }
                current.push(at(t + step));
            }
            t += step;
            left -= step;
            if left <= 1e-3 {
                if on && current.len() > 1 {
                    out.push(std::mem::take(&mut current));
                }
                current.clear();
                on = !on;
                left = if on { dash } else { gap };
            }
        }
    }
    if on && current.len() > 1 {
        out.push(current);
    }
    out
}

/// A rounded box's outline as one closed line, for [`dashed`].
pub fn rounded(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Stroke {
    use std::f32::consts::PI;
    let k = radius.min(w / 2.0).min(h / 2.0);
    let mut out = vec![];
    for (cx, cy, from) in [(x + w - k, y + k, -PI / 2.0), (x + w - k, y + h - k, 0.0), (x + k, y + h - k, PI / 2.0), (x + k, y + k, PI)] {
        out.extend(arc(cx, cy, k, k, from, from + PI / 2.0, 5));
    }
    out.push(out[0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(strokes: &[Stroke]) -> [f32; 4] {
        let pts: Vec<&Pt> = strokes.iter().flatten().collect();
        let f = |i: usize, max: bool| pts.iter().map(|p| p[i]).fold(if max { f32::MIN } else { f32::MAX }, |a, b| if max { a.max(b) } else { a.min(b) });
        [f(0, false), f(1, false), f(0, true), f(1, true)]
    }

    #[test]
    fn every_icon_is_drawn_inside_its_square() {
        for icon in ICONS {
            let s = strokes(icon, 100.0, 50.0, 30.0, &mut Rng::new(icon));
            assert!(!s.is_empty() && s.iter().all(|l| l.len() >= 2), "{icon} has strokes");
            let [x0, y0, x1, y1] = bounds(&s);
            assert!(x0 >= 97.0 && y0 >= 47.0 && x1 <= 133.0 && y1 <= 83.0, "{icon} stays in its square: {x0} {y0} {x1} {y1}");
        }
        assert!(strokes("火箭", 0.0, 0.0, 30.0, &mut Rng::new("x")).is_empty(), "an unknown icon draws nothing");
    }

    #[test]
    fn a_dashed_line_has_gaps_and_keeps_to_the_line() {
        let dashes = dashed(&[[0.0, 0.0], [100.0, 0.0]], 10.0, 5.0);
        assert_eq!(dashes.len(), 7, "{dashes:?}");
        assert!(dashes.iter().flatten().all(|p| p[1] == 0.0 && p[0] <= 100.0));
        let box_dashes = dashed(&rounded(0.0, 0.0, 200.0, 100.0, 12.0), 7.0, 6.0);
        assert!(box_dashes.len() > 30);
    }
}
