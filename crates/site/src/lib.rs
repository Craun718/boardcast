//! The website's interactions. crates/site-gen renders every page at build time, landing/site.css sets its
//! look, and this brings the home page to life: the stroke field, the live board, and figures that move
//! while they are on screen. Trunk builds it.

mod board;
mod field;
mod pen;
mod util;

use util::{add_class, doc, observer, on_passive, q, qa, set_style, still, toggle, win};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// Sections rise into place once, as they come into view; figures marked `data-run` animate only while seen.
fn reveals() {
    let reveal = qa("[data-reveal]");
    if still() {
        for e in &reveal {
            add_class(e, "in");
        }
    } else {
        let io = observer(Some("0px 0px -8% 0px"), None, |entry, io| {
            if entry.is_intersecting() {
                add_class(&entry.target(), "in");
                io.unobserve(&entry.target());
            }
        });
        for e in &reveal {
            io.observe(e);
        }
        let run = observer(None, None, |entry, _| toggle(&entry.target(), "run", entry.is_intersecting()));
        for e in qa("[data-run]") {
            run.observe(&e);
        }
    }
    // The phone diagram's sentence travels its own path, which CSS cannot read from the SVG.
    if let Some(path) = doc().get_element_by_id("at-path") {
        if let Some(d) = path.get_attribute("d") {
            set_style(&q("html"), "--tall-path", &format!("path('{d}')"));
        }
    }
}

/// Showcase and iPad pictures settle in once they have loaded; CSS does the fade, this says when.
fn pictures() {
    for img in qa(".sc-art img, .ipad img") {
        let Some(i) = img.dyn_ref::<web_sys::HtmlImageElement>() else { continue };
        if still() || (i.complete() && i.natural_width() > 0) {
            add_class(&img, "ld");
            continue;
        }
        for event in ["load", "error"] {
            let img = img.clone();
            util::on_passive(&img.clone(), event, move |_| add_class(&img, "ld"));
        }
    }
}

/// The statement fills word by word as it crosses the screen. CSS drives `--p` from a scroll timeline; where
/// there is none, the same mapping (cover 10% to 55%) is set here as the page scrolls.
fn statement() {
    let Some(say) = doc().query_selector(".statement").ok().flatten() else { return };
    let timeline = web_sys::css::supports("animation-timeline: view()").unwrap_or(false);
    if still() || timeline {
        return;
    }
    let fill = move || {
        let r = say.get_bounding_client_rect();
        let vh = win().inner_height().ok().and_then(|h| h.as_f64()).unwrap_or(800.0);
        let cover = (vh - r.top()) / (vh + r.height());
        set_style(&say, "--p", &format!("{:.3}", ((cover - 0.1) / 0.45).clamp(0.0, 1.0)));
    };
    fill();
    on_passive(&win(), "scroll", move |_| fill());
}

#[wasm_bindgen(start)]
pub fn start() {
    reveals();
    pictures();
    statement();
    // The opening's field keeps to the right of the headline on a wide screen, and to a faint band above it on
    // a phone; the closing frame's fills its half.
    if let Some(c) = doc().get_element_by_id("field") {
        field::start(c, field::Plan { region: [(0.66, 0.05, 0.32, 0.82), (0.02, 0.07, 0.96, 0.06)], focus: [(0.83, 0.45), (0.7, 0.1)], slots: [[4, 5, 4], [2, 2, 0]] });
    }
    if let Some(c) = doc().get_element_by_id("field2") {
        field::start(c, field::Plan { region: [(0.04, 0.06, 0.92, 0.84), (0.04, 0.06, 0.92, 0.84)], focus: [(0.5, 0.5), (0.5, 0.5)], slots: [[3, 4, 3], [2, 3, 2]] });
    }
    if doc().get_element_by_id("board").is_some() {
        board::live();
    }
    for svg in qa("svg[data-fig]") {
        board::once(svg);
    }
}
