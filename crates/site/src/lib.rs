//! The website's interactions. crates/site-gen renders every page at build time, landing/site.css sets its
//! look, and this brings the home page to life: the stroke field, the live board, and figures that move
//! while they are on screen, among them the still boards the scenes and features show. Trunk builds it.

mod board;
mod field;
mod pen;
mod scenes;
mod sketch;
mod util;

use util::{add_class, doc, observer, qa, still};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// Sections rise into place once, as they come into view.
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
    }
}

/// The iPad picture settles in once it has loaded; CSS does the fade, this says when.
fn pictures() {
    for img in qa(".ipad img") {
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

/// The still boards the page names, each drawn as it nears the screen, well before it is revealed; all at once
/// when the page holds still.
fn still_boards() {
    let draw = |svg: &web_sys::Element| {
        if let Some(board) = svg.get_attribute("data-board").as_deref().and_then(scenes::board) {
            svg.set_inner_html(&board.strokes());
        }
    };
    let boards = qa("svg[data-board]");
    if still() {
        boards.iter().for_each(draw);
        return;
    }
    let io = observer(Some("600px 0px"), None, move |entry, io| {
        if entry.is_intersecting() {
            draw(&entry.target());
            io.unobserve(&entry.target());
        }
    });
    for svg in &boards {
        io.observe(svg);
    }
}

#[wasm_bindgen(start)]
pub fn start() {
    still_boards();
    reveals();
    pictures();
    // The word fields wait for their words, which load once the page has painted.
    if let Some(c) = doc().get_element_by_id("field") {
        let url = c.get_attribute("data-glyphs").unwrap_or_default();
        wasm_bindgen_futures::spawn_local(async move {
            let Some(words) = field::load(&url).await else { return };
            if let Some(c2) = doc().get_element_by_id("field2") {
                field::start(c2, None, &field::FULL, words.clone(), (0.55, 0.5), (0.55, 0.5), false);
            }
            field::start(c, doc().get_element_by_id("field-back"), &field::DEPTH, words, (0.8, 0.44), (0.75, 0.08), true);
        });
    }
    if doc().get_element_by_id("board").is_some() {
        board::live();
    }
    for svg in qa("svg[data-fig]") {
        board::once(svg);
    }
}
