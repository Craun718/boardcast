//! The website's interactions. crates/site-gen renders every page at build time, landing/site.css sets its
//! look, and this brings the home page to life: the stroke field, the live board, and figures that move
//! while they are on screen. Trunk builds it.

mod board;
mod field;
mod pen;
mod util;

use util::{add_class, doc, observer, on_passive, q, qa, set_style, still, toggle, win};
use wasm_bindgen::prelude::*;

/// The navigation firms up once the page has scrolled.
fn nav() {
    let Some(nav) = doc().get_element_by_id("nav") else { return };
    let set = move || toggle(&nav, "solid", win().scroll_y().unwrap_or(0.0) > 40.0);
    set();
    on_passive(&win(), "scroll", move |_| set());
}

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

#[wasm_bindgen(start)]
pub fn start() {
    for e in qa("[data-version]") {
        util::set_text(&e, env!("CARGO_PKG_VERSION"));
    }
    nav();
    reveals();
    if let Some(c) = doc().get_element_by_id("field") {
        field::start(c, (0.8, 0.44), (0.75, 0.08));
    }
    if let Some(c) = doc().get_element_by_id("field2") {
        field::start(c, (0.55, 0.5), (0.55, 0.5));
    }
    if doc().get_element_by_id("board").is_some() {
        board::live();
    }
    for svg in qa("svg[data-fig]") {
        board::once(svg);
    }
}
