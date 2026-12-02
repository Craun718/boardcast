//! The website's interactions. crates/site-gen renders every page at build time, landing/site.css sets its
//! look, and this brings the home page to life: the stroke field, the live board, and figures that move
//! while they are on screen. Trunk builds it.

mod board;
mod field;
mod pen;
mod util;

use util::{add_class, doc, observer, on_passive, qa, set_style, still, win};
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
    // The word fields wait for their words, which load once the page has painted.
    if let Some(c) = doc().get_element_by_id("field") {
        let url = c.get_attribute("data-glyphs").unwrap_or_default();
        wasm_bindgen_futures::spawn_local(async move {
            let Some(words) = field::load(&url).await else { return };
            if let Some(c2) = doc().get_element_by_id("field2") {
                field::start(c2, None, &field::FULL, words.clone(), (0.55, 0.5), (0.55, 0.5), false);
            }
            // For review only: `?field=b` shows the lighter field without the blurred layer behind.
            let light = win().location().search().is_ok_and(|s| s.contains("field=b"));
            let back = doc().get_element_by_id("field-back");
            if light {
                if let Some(b) = &back {
                    let _ = b.set_attribute("hidden", "");
                }
            }
            field::start(c, back, if light { &field::LIGHT } else { &field::DEPTH }, words, (0.8, 0.44), (0.75, 0.08), true);
        });
    }
    if doc().get_element_by_id("board").is_some() {
        board::live();
    }
    for svg in qa("svg[data-fig]") {
        board::once(svg);
    }
}
