//! Small helpers shared by the page: the document, timers and frames as futures, motion preferences,
//! easing, and hand-drawn lines as point lists.

use std::cell::OnceCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{CssStyleDeclaration, Document, Element, Event, HtmlElement, Node, SvgElement, Window};

pub type Pt = (f64, f64);

pub fn win() -> Window {
    web_sys::window().expect("a window")
}

pub fn doc() -> Document {
    win().document().expect("a document")
}

pub fn now() -> f64 {
    win().performance().map_or(0.0, |p| p.now())
}

thread_local! {
    static REDUCED: OnceCell<bool> = const { OnceCell::new() };
}

/// Whether the reader asked for less motion.
pub fn reduced() -> bool {
    REDUCED.with(|r| *r.get_or_init(|| win().match_media("(prefers-reduced-motion: reduce)").ok().flatten().is_some_and(|m| m.matches())))
}

/// The moment `?t=` asks the page to hold, for screenshots: everything is drawn still at that time.
pub fn frozen() -> Option<f64> {
    let search = win().location().search().ok()?;
    let t = search.trim_start_matches('?').split('&').find_map(|kv| kv.strip_prefix("t="))?;
    t.parse().ok()
}

/// Whether the page holds still: less motion was asked for, or a moment is frozen.
pub fn still() -> bool {
    reduced() || frozen().is_some()
}

/// The first element matching `sel`; the page's own markup always has it.
pub fn q(sel: &str) -> Element {
    doc().query_selector(sel).ok().flatten().unwrap_or_else(|| panic!("no {sel} on the page"))
}

pub fn qa(sel: &str) -> Vec<Element> {
    list(doc().query_selector_all(sel).ok())
}

fn list(nodes: Option<web_sys::NodeList>) -> Vec<Element> {
    let Some(nodes) = nodes else { return vec![] };
    (0..nodes.length()).filter_map(|i| nodes.item(i)?.dyn_into::<Element>().ok()).collect()
}

/// The inline style of an HTML or SVG element.
pub fn style(e: &Element) -> CssStyleDeclaration {
    if let Some(h) = e.dyn_ref::<HtmlElement>() {
        h.style()
    } else {
        e.unchecked_ref::<SvgElement>().style()
    }
}

pub fn set_style(e: &Element, name: &str, value: &str) {
    let _ = style(e).set_property(name, value);
}

pub fn toggle(e: &Element, class: &str, on: bool) {
    let _ = e.class_list().toggle_with_force(class, on);
}

pub fn add_class(e: &Element, class: &str) {
    let _ = e.class_list().add_1(class);
}

pub fn set_text(e: &Element, s: &str) {
    e.set_text_content(Some(s));
}

pub fn append(parent: &Element, child: &Node) {
    let _ = parent.append_child(child);
}

const NS: &str = "http://www.w3.org/2000/svg";

/// An SVG element with its attributes, added to `parent` when given.
pub fn svg_el(name: &str, attrs: &[(&str, String)], parent: Option<&Element>) -> Element {
    let e = doc().create_element_ns(Some(NS), name).expect("an SVG element");
    for (k, v) in attrs {
        let _ = e.set_attribute(k, v);
    }
    if let Some(p) = parent {
        append(p, &e);
    }
    e
}

pub fn on_passive(target: &web_sys::EventTarget, event: &str, f: impl FnMut(Event) + 'static) {
    let f = Closure::<dyn FnMut(Event)>::new(f);
    let options = web_sys::AddEventListenerOptions::new();
    options.set_passive(true);
    let _ = target.add_event_listener_with_callback_and_add_event_listener_options(event, f.as_ref().unchecked_ref(), &options);
    f.forget();
}

/// Resolves on the next animation frame, with its time.
pub async fn frame() -> f64 {
    let promise = js_sys::Promise::new(&mut |done, _| {
        let _ = win().request_animation_frame(&done);
    });
    JsFuture::from(promise).await.ok().and_then(|t| t.as_f64()).unwrap_or_else(now)
}

/// Run `f` on every animation frame for as long as it returns true.
pub fn every_frame(mut f: impl FnMut(f64) -> bool + 'static) {
    wasm_bindgen_futures::spawn_local(async move {
        loop {
            let t = frame().await;
            if !f(t) {
                break;
            }
        }
    });
}

/// Watch elements come into view.
pub fn observer(margin: Option<&str>, threshold: Option<f64>, mut f: impl FnMut(web_sys::IntersectionObserverEntry, &web_sys::IntersectionObserver) + 'static) -> web_sys::IntersectionObserver {
    let callback = Closure::<dyn FnMut(js_sys::Array, web_sys::IntersectionObserver)>::new(move |entries: js_sys::Array, io: web_sys::IntersectionObserver| {
        for entry in entries.iter() {
            f(entry.unchecked_into(), &io);
        }
    });
    let options = web_sys::IntersectionObserverInit::new();
    if let Some(m) = margin {
        options.set_root_margin(m);
    }
    if let Some(t) = threshold {
        options.set_threshold(&JsValue::from_f64(t));
    }
    let io = web_sys::IntersectionObserver::new_with_options(callback.as_ref().unchecked_ref(), &options).expect("an observer");
    callback.forget();
    io
}

/// The same small generator as the page always used, so the drawings keep their shapes.
pub struct Rand(f64);

impl Rand {
    pub fn new(seed: u32) -> Self {
        let s = f64::from(seed) % 2_147_483_647.0;
        Self(if s == 0.0 { 7.0 } else { s })
    }

    pub fn next(&mut self) -> f64 {
        self.0 = (self.0 * 16807.0) % 2_147_483_647.0;
        self.0 / 2_147_483_647.0
    }
}

/// One decimal, written as JavaScript's toFixed writes it.
pub fn fixed(x: f64) -> String {
    let s = format!("{x:.1}");
    if s == "-0.0" { "0.0".into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generator_matches_the_old_page() {
        let mut r = Rand::new(3);
        // 3 * 16807 = 50421, then 50421 * 16807 = 847425747.
        assert!((r.next() - 50421.0 / 2_147_483_647.0).abs() < 1e-15);
        assert!((r.next() - 847_425_747.0 / 2_147_483_647.0).abs() < 1e-15);
        assert_eq!(Rand::new(0).next(), 7.0 * 16807.0 / 2_147_483_647.0);
    }

    #[test]
    fn numbers_are_written_with_one_decimal() {
        assert_eq!(fixed(1.26), "1.3");
        assert_eq!(fixed(-0.04), "0.0");
    }
}
