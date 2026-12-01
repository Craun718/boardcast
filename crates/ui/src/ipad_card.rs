//! The iPad's transcript and circle cards (#341): the transcript as the panel of round 9b (a card, a side or bottom
//! sheet, or a tab at the edge, placed by `ipad_panels`), or in a narrow window as a sheet along the bottom with
//! three heights; and the card that comes up under a Pencil circle with what was caught, what is being said
//! about it, and the common things to do to it. A child of `app` beside ipad.rs, whose frame and glass it uses.

use super::ipad::{arrive, glass, spring, who, Frame, Grab, Mode, DOCK_H, MOVE};
use super::ipad_panels as panels;
use super::*;
use gpui_kit::{AnyElement, BoxShadow, FontWeight};

/// The circle card's width at most, and how far below the circle it comes up.
const CIRCLE_CARD_W: f32 = 612.0;
const CIRCLE_CARD_H: f32 = 182.0;

fn alpha(color: u32, a: f32) -> Hsla {
    let mut c: Hsla = rgb(color).into();
    c.a = a;
    c
}

fn soft(strength: f32) -> Hsla {
    if theme::is_dark() { alpha(0xff_ff_ff, 0.1 * strength) } else { alpha(0x00_00_00, 0.06 * strength) }
}

/// What glass the card is: the same as the card's own fill, for the fade over its scrolled lines.
/// How tall a tab of the transcript's segmented control is: a whole finger's (or the Pencil's) target.
const TAB_H: f32 = 44.0;

fn card_fill() -> Hsla {
    if theme::is_dark() { alpha(0x18_18_1a, 0.88) } else { alpha(0xff_ff_ff, 0.88) }
}

impl Workbench {
    /// The transcript sheet's height now: where it rests, or where a finger has it, stretched past its ends
    /// with some resistance.
    pub(super) fn ipad_sheet_height(&self, f: &Frame) -> f32 {
        let detents = f.detents();
        match self.ipad.drag.as_ref().filter(|d| d.grab == Grab::Sheet && d.moved) {
            Some(drag) => {
                let h = drag.start.0 - drag.delta().1;
                let (low, high) = (detents[0], detents[2]);
                if h > high {
                    high + (h - high) * 0.3
                } else if h < low {
                    low - (low - h) * 0.3
                } else {
                    h
                }
            }
            None => {
                let at = self.ipad.sheet;
                detents.into_iter().min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs())).unwrap_or(detents[1])
            }
        }
    }

    /// Transcript, Summary and Speakers as the system's segmented control. Each part is a full 44 pt for a finger or
    /// the Pencil, edge to edge of its share of the control, and nothing that moves the card listens there: a tap on
    /// a part always switches to it (the card is moved by its grip, `ipad_grip`).
    fn ipad_tabs(&self, wide: bool, cx: &mut Context<Self>) -> gpui_kit::Div {
        let side_panel = if self.panel.beside_board() { self.panel } else { Panel::Transcript };
        let dark = theme::is_dark();
        let count = self.live.speakers().len();
        div()
            .flex_1()
            .flex()
            .px(px(3.))
            .gap(px(2.))
            .rounded(px(12.))
            .bg(alpha(0x76_76_80, if dark { 0.24 } else { 0.12 }))
            .children([(Panel::Transcript, "ipad-tab-transcript", t("transcript-2").to_string()), (Panel::Summary, "ipad-tab-summary", t("summary-2").to_string()), (Panel::Speakers, "ipad-tab-speakers", if wide && count > 0 { format!("{} {count}", t("speakers")) } else { t("speakers").to_string() })].map(|(panel, id, label)| {
                let on = side_panel == panel;
                // The part as it is touched, the whole height of the control; what shows it chosen sits inside.
                let face = div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(10.))
                    .rounded(px(9.))
                    .when(on, |d| {
                        if dark {
                            d.bg(rgb(0x5a_5a_5e))
                        } else {
                            d.bg(rgb(pal().surface)).shadow(vec![
                                BoxShadow { color: alpha(0, 0.12), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.), inset: false },
                                BoxShadow { color: alpha(0, 0.04), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(0.5), inset: false },
                            ])
                        }
                    })
                    .child(label);
                div()
                    .id(id)
                    .flex_1()
                    .min_w_0()
                    .h(px(TAB_H))
                    .py(px(4.))
                    .text_ui()
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .child(face)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.panel = panel;
                        this.transcript_open = true;
                        cx.notify();
                    }))
            }))
    }

    /// The grip along the top of the transcript card or sheet: the one place a drag moves it. A strip the width of the
    /// card, with the system's grabber in its middle, so the tabs under it are only ever tapped.
    fn ipad_grip(&self, grab: Grab, h: f32, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(h))
            .flex()
            .items_center()
            .justify_center()
            .cursor_grab()
            .child(div().w(px(40.)).h(px(5.)).rounded(px(3.)).bg(soft(2.3)))
            .child(self.ipad_drag_area(grab, cx))
    }

    /// The box to type a line for the board, with who it goes in as beside it.
    fn ipad_typing(&self, named: bool, cx: &mut Context<Self>) -> gpui_kit::Div {
        let dark = theme::is_dark();
        let speakers = self.live.speakers();
        let chip = self.speaker.clone().map(|name| {
            let picked = name.clone();
            div()
                .id("ipad-typing-as")
                .flex_none()
                .h(px(32.))
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(4.))
                .pr(px(10.))
                .rounded_full()
                .bg(rgb(pal().surface))
                .shadow(vec![BoxShadow { color: if dark { alpha(0xff_ff_ff, 0.12) } else { alpha(0, 0.08) }, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(0.5), inset: false }])
                .text_color(rgb(pal().text))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .child(who(&speakers, &name, 22., true))
                .when(named, |d| d.child(ta!("typing-as", name = name.clone())))
                .child(icon("ipad/chevron-down").size(px(14.)))
                .on_click(cx.listener(move |this, _, window, cx| this.choose_speaker(picked.clone(), window, cx)))
        });
        div()
            .h(px(44.))
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(14.))
            .pr(px(6.))
            .rounded(px(14.))
            .bg(alpha(0x76_76_80, 0.1))
            .child(div().flex_1().min_w_0().child(Input::new(&self.input).appearance(false)))
            .when_some(chip, |d, chip| d.child(chip))
    }

    /// The body of the transcript, summary or speakers, with the transcript's oldest lines fading under the
    /// top edge as they scroll away.
    fn ipad_card_body(&self, transcript: AnyElement, summary: Option<AnyElement>, speakers: Option<AnyElement>) -> Option<gpui_kit::Div> {
        let side_panel = if self.panel.beside_board() { self.panel } else { Panel::Transcript };
        let body = match side_panel {
            Panel::Summary => summary,
            Panel::Speakers => speakers,
            _ => Some(transcript),
        }?;
        let fill = card_fill();
        let mut clear = fill;
        clear.a = 0.0;
        Some(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(body)
                .when(side_panel == Panel::Transcript, |d| d.child(div().absolute().top_0().left_0().right_0().h(px(36.)).bg(gpui_kit::linear_gradient(180., gpui_kit::linear_color_stop(fill, 0.), gpui_kit::linear_color_stop(clear, 1.))))),
        )
    }

    /// The transcript: in landscape and upright the panel of round 9b (direction M-A), a card that snaps to a
    /// corner, a side sheet or a bottom sheet, resized from its edges and folded into a tab at the edge; in a narrow
    /// window a sheet along the bottom.
    pub(super) fn ipad_transcript(&self, f: &Frame, transcript: AnyElement, summary: Option<AnyElement>, speakers: Option<AnyElement>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if matches!(f.mode, Mode::Compact { .. }) {
            return self.ipad_sheet(f, transcript, summary, speakers, window, cx);
        }
        let Some((s, l)) = self.ipad_panels_now() else { return div().into_any_element() };
        if s.folded {
            return self.ipad_panel_tab(s, l, cx);
        }
        let p = l.panel;
        let moving = self.ipad.drag.as_ref().filter(|d| d.grab == Grab::Card && d.moved);
        let resizing = self.ipad.drag.as_ref().is_some_and(|d| matches!(d.grab, Grab::Resize(_)));
        let r = match moving {
            Some(drag) => self.ipad_panel_dragged(drag),
            None => panels::panel_rect(s, &p),
        };
        let tabs = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .pr(px(10.))
            .pb(px(8.))
            .pl(px(14.))
            .child(self.ipad_tabs(r.w >= 400.0, cx))
            .child(
                div()
                    .id("ipad-card-collapse")
                    .flex_none()
                    .size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .hover(|d| d.bg(soft(1.)))
                    .child(icon("ipad/chevron-down").size(px(18.)))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_side(cx))),
            );
        // The grip carries the panel: a drag on it moves it. The tabs below only switch, and give way to Cancel and
        // Done while a line is edited or lines are picked (#362).
        let side_panel = if self.panel.beside_board() { self.panel } else { Panel::Transcript };
        let on_transcript = side_panel == Panel::Transcript;
        let edit_bar = self.ipad_edit_header(cx).filter(|_| on_transcript);
        let header = div().flex_none().flex().flex_col().child(self.ipad_grip(Grab::Card, 20., cx)).map(|d| match edit_bar {
            Some(bar) => d.child(bar),
            None => d.child(tabs),
        });
        let typing = match self.ipad_select_bar(cx).filter(|_| on_transcript) {
            Some(bar) => Some(bar),
            None => (on_transcript && self.editable() && self.edit.editing.is_none()).then(|| div().flex_none().p(px(12.)).child(self.ipad_typing(r.w >= 400.0, cx))),
        };
        let card = div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .when_some(self.ipad_card_body(transcript, summary, speakers), |d, body| d.child(body))
            .when_some(typing, |d, typing| d.child(typing));
        // Hovered or touched on its glass, or on a handle, the handles show.
        let surface = self.ipad_reveal_on(glass(div(), true).id("ipad-card").occlude().size_full().overflow_hidden().rounded(px(26.)).child(card), false, cx);
        // The handles: hidden until the panel is hovered or touched, then faded in; a resize keeps them.
        let handles = if moving.is_some() { None } else { Some(self.ipad_panel_handles(p.mode, p.side, self.ipad.panel_reveal.shown() || resizing, cx)) };
        let boxed = div().relative().size_full().child(surface).when_some(handles, |d, h| d.child(h));
        let sized = div().h_full().child(boxed).with_spring("ipad-card-w", spring(MOVE, r.w, moving.is_some() || resizing), |d, v| d.w(px(v)));
        let sized = div().child(sized).with_spring("ipad-card-h", spring(MOVE, r.h, moving.is_some() || resizing), |d, v| d.h(px(v)));
        let snap = moving.is_some() || resizing;
        // While moved it lies over everything else, with a deeper shadow.
        let lifted = moving.is_some().then(|| BoxShadow { color: alpha(0, 0.45), offset: point(px(0.), px(16.)), blur_radius: px(40.), spread_radius: px(0.), inset: false });
        div()
            .absolute()
            .top_0()
            .left_0()
            .child(div().child(arrive("ipad-card-in", div().when_some(lifted, |d, s| d.rounded(px(26.)).shadow(vec![s])).child(sized), 24., 0., 0.12)).with_spring("ipad-card-y", spring(MOVE, r.y, snap), |d, v| d.relative().top(px(v))))
            .with_spring("ipad-card-x", spring(MOVE, r.x, snap), |d, v| d.left(px(v)))
            .into_any_element()
    }

    /// The panel's handles, each a drag area over a finger's width with a small mark on it: a card has bars on its
    /// sides and bottom and brackets at its bottom corners, a side sheet a bar on its inner edge, a bottom sheet one
    /// on its top. They show only when `shown`, fading in and out; hidden, they still take a drag.
    fn ipad_panel_handles(&self, mode: panels::Mode, side: panels::Side, shown: bool, cx: &mut Context<Self>) -> AnyElement {
        use panels::Handle;
        let dark = theme::is_dark();
        let bar_ink = match (dark, mode == panels::Mode::Sheet) {
            (true, true) => alpha(0xff_ff_ff, 0.35),
            (true, false) => alpha(0xff_ff_ff, 0.22),
            (false, _) => alpha(0, 0.18),
        };
        let bracket_ink = if dark { alpha(0xff_ff_ff, 0.32) } else { alpha(0, 0.25) };
        let handles: Vec<Handle> = match mode {
            panels::Mode::Float => vec![Handle::Left, Handle::Right, Handle::Bottom, Handle::BottomLeft, Handle::BottomRight],
            panels::Mode::Sheet if side == panels::Side::Left => vec![Handle::Right],
            panels::Mode::Sheet => vec![Handle::Left],
            panels::Mode::Bottom => vec![Handle::Top],
        };
        let mut marks = div().absolute().inset_0();
        let mut areas = div().absolute().inset_0();
        for handle in handles {
            // Where it is taken hold of, 4 outside the edge; and the mark on it.
            let (area, mark, cursor) = match handle {
                Handle::Left | Handle::Right => {
                    let area = div().absolute().top(px(24.)).bottom(px(24.)).w(px(14.)).map(|d| if handle == Handle::Left { d.left(px(-4.)) } else { d.right(px(-4.)) });
                    let mark = div().absolute().top(px(24.)).bottom(px(24.)).w(px(14.)).map(|d| if handle == Handle::Left { d.left(px(-4.)) } else { d.right(px(-4.)) }).flex().items_center().justify_center().child(div().w(px(4.)).h(px(40.)).rounded(px(2.)).bg(bar_ink));
                    (area, mark, gpui_kit::CursorStyle::ResizeLeftRight)
                }
                Handle::Bottom | Handle::Top => {
                    let area = div().absolute().left(px(24.)).right(px(24.)).h(px(14.)).map(|d| if handle == Handle::Bottom { d.bottom(px(-4.)) } else { d.top(px(-4.)) });
                    let mark = div().absolute().left(px(24.)).right(px(24.)).h(px(14.)).map(|d| if handle == Handle::Bottom { d.bottom(px(-4.)) } else { d.top(px(-4.)) }).flex().items_center().justify_center().child(div().w(px(40.)).h(px(4.)).rounded(px(2.)).bg(bar_ink));
                    (area, mark, gpui_kit::CursorStyle::ResizeUpDown)
                }
                Handle::BottomLeft | Handle::BottomRight => {
                    let left = handle == Handle::BottomLeft;
                    let area = div().absolute().size(px(26.)).bottom(px(-4.)).map(|d| if left { d.left(px(-4.)) } else { d.right(px(-4.)) });
                    let bracket = div().absolute().size(px(10.)).bottom(px(9.)).border_b(px(2.5)).border_color(bracket_ink).map(|d| if left { d.left(px(9.)).border_l(px(2.5)).rounded_bl(px(8.)) } else { d.right(px(9.)).border_r(px(2.5)).rounded_br(px(8.)) });
                    let mark = div().absolute().size(px(26.)).bottom(px(-4.)).map(|d| if left { d.left(px(-4.)) } else { d.right(px(-4.)) }).child(bracket);
                    (area, mark, if left { gpui_kit::CursorStyle::ResizeUpRightDownLeft } else { gpui_kit::CursorStyle::ResizeUpLeftDownRight })
                }
            };
            marks = marks.child(mark);
            // Over the board at the panel's edge, it keeps a press there from drawing.
            let area = area.id(gpui_kit::ElementId::Name(format!("ipad-panel-{handle:?}").into())).occlude().cursor(cursor).child(self.ipad_drag_area(Grab::Resize(handle), cx));
            areas = areas.child(self.ipad_reveal_on(area, false, cx));
        }
        div().absolute().inset_0().child(Self::ipad_reveal_fade("ipad-panel-handles-fade", marks, shown)).child(areas).into_any_element()
    }

    /// The panel folded into its tab at the edge: the transcript's icon and how many lines it has. A tap opens it;
    /// a drag slides it along the edge, or across to the other.
    fn ipad_panel_tab(&self, s: &panels::Stage, l: &panels::Layout, cx: &mut Context<Self>) -> AnyElement {
        let r = panels::tab_rect(s, &l.panel);
        let sliding = self.ipad.drag.as_ref().is_some_and(|d| d.grab == Grab::Tab && d.moved);
        let lines = self.live.lines.iter().filter(|l| !alcyo_meetings::is_gone(l)).count();
        // Latin words cannot be turned on their side here, so only a language that can be written downwards says it.
        let word = Some(t("ipad-panel-tab-word").to_string()).filter(|w| !w.chars().any(|c| c.is_ascii_alphabetic())).unwrap_or_default();
        let accent = pal().accent;
        let tab = glass(div(), false)
            .id("ipad-panel-tab")
            .occlude()
            .relative()
            .w(px(panels::TAB_W))
            .h(px(panels::TAB_H))
            .rounded(px(20.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .cursor_grab()
            .text_color(rgb(pal().text))
            .child(icon("ipad/transcript").size(px(18.)))
            .when(!word.is_empty(), |d| d.child(div().flex().flex_col().items_center().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).line_height(px(15.)).children(word.chars().map(|c| div().child(c.to_string())))))
            .child(div().min_w(px(18.)).h(px(18.)).px(px(5.)).rounded(px(9.)).bg(rgb(accent)).text_color(rgb(0x0b_0b_0b)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).flex().items_center().justify_center().child(lines.to_string()))
            .child(self.ipad_drag_area(Grab::Tab, cx));
        div()
            .absolute()
            .top_0()
            .left_0()
            .child(div().child(arrive("ipad-tab-in", tab, if l.panel.tab_side == panels::Side::Left { -24. } else { 24. }, 0., 0.)).with_spring("ipad-tab-y", spring(MOVE, r.y, sliding), |d, v| d.relative().top(px(v))))
            .with_spring("ipad-tab-x", spring(MOVE, r.x, false), |d, v| d.left(px(v)))
            .into_any_element()
    }

    /// In a narrow window: the transcript as a sheet along the bottom with a grabber, resting at a
    /// one-line peek, half, or nearly the whole height, sprung between them and stretched with resistance
    /// past its ends. The dock rides its top edge.
    fn ipad_sheet(&self, f: &Frame, transcript: AnyElement, summary: Option<AnyElement>, speakers: Option<AnyElement>, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let compact = matches!(f.mode, Mode::Compact { .. });
        // In a narrow window the sheet comes out from the speech bubble, and otherwise the newest line shows.
        if compact && !self.side_shown() {
            return div().into_any_element();
        }
        let height = self.ipad_sheet_height(f) + f.keyboard;
        let dragging = self.ipad.drag.as_ref().is_some_and(|d| d.grab == Grab::Sheet && d.moved);
        let side_panel = if self.panel.beside_board() { self.panel } else { Panel::Transcript };
        let on_transcript = side_panel == Panel::Transcript;
        let edit_bar = self.ipad_edit_header(cx).filter(|_| on_transcript);
        let typing = match self.ipad_select_bar(cx).filter(|_| on_transcript) {
            Some(bar) => Some(bar.pb(px(f.dock_bottom().max(30.0)))),
            None => (on_transcript && self.editable() && self.edit.editing.is_none()).then(|| div().flex_none().pt(px(12.)).px(px(16.)).pb(px(f.dock_bottom().max(30.0) + f.keyboard)).child(self.ipad_typing(true, cx))),
        };
        let sheet = glass(div(), true)
            .id("ipad-sheet")
            .occlude()
            .size_full()
            .rounded_t(px(30.))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .flex_none()
                    .flex()
                    .flex_col()
                    // Moved by its grip only, a strip over the tabs, so a tap on a tab is never taken for a drag.
                    .child(self.ipad_grip(Grab::Sheet, if compact { 24. } else { 34. }, cx))
                    .when_some(edit_bar, |d, bar| d.child(bar))
                    .child(div().flex().items_center().gap(px(10.)).pb(px(4.)).px(px(16.)).when(self.ipad_edit_header_shown() && on_transcript, |d| d.hidden()).child(self.ipad_tabs(true, cx)).when(compact, |d| {
                        d.child(
                            div()
                                .id("ipad-sheet-close")
                                .flex_none()
                                .size(px(36.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .cursor_pointer()
                                .child(icon("ipad/chevron-down").size(px(18.)))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_side(cx))),
                        )
                    })),
            )
            .when_some(self.ipad_card_body(transcript, summary, speakers), |d, body| d.child(div().flex_1().min_h_0().flex().flex_col().px(px(6.)).child(body)))
            .when_some(typing, |d, typing| d.child(typing));
        // In a narrow window it sits on the bottom bar.
        let above = if compact { 68.0 + (f.dock_bottom() - 16.0).max(0.0) } else { 0.0 };
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(above))
            .child(arrive("ipad-sheet-in", div().size_full().child(sheet), 0., 40., 0.1))
            .with_spring("ipad-sheet-h", spring(MOVE, height, dragging), |d, v| d.h(px(v)))
            .into_any_element()
    }

    /// The card that comes up under a Pencil circle: how many were caught and which, what is being said now as
    /// the command for them, and the common things to do: highlight, group, a note, a board of their own, or
    /// away. It rises from the circle's lowest point, or opens above it where there is no room below.
    pub(super) fn ipad_circle_card(&self, f: &Frame, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (bounds, pointed) = {
            let ink = self.ink.borrow();
            if !ink.circling || ink.pointed.is_empty() {
                return None;
            }
            let v = ink.shown();
            let loop_ = ink.loops.last()?;
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for p in loop_ {
                let sx = f32::from(ink.canvas.origin.x) + (p[0] - v.x) * v.k;
                let sy = f32::from(ink.canvas.origin.y) + (p[1] - v.y) * v.k;
                (x0, y0, x1, y1) = (x0.min(sx), y0.min(sy), x1.max(sx), y1.max(sy));
            }
            ((x0, y0, x1, y1), ink.pointed.clone())
        };
        let names: Vec<String> = pointed.iter().filter_map(|id| self.live.graph.nodes.iter().find(|n| &n.id == id)).map(|n| n.label.clone()).collect();
        let w = CIRCLE_CARD_W.min(f.w - 2.0 * f.margin);
        let floor = f.h - f.dock_bottom() - DOCK_H - 12.0;
        let below = bounds.3 + 16.0;
        let (top, rises) = if below + CIRCLE_CARD_H <= floor { (below, 18.0) } else { ((bounds.1 - 16.0 - CIRCLE_CARD_H).max(f.top() + 70.0), -18.0) };
        let left = ((bounds.0 + bounds.2) / 2.0 - w / 2.0).clamp(f.margin, f.w - f.margin - w);
        let listening = self.pipeline.listening();
        let said = self.draft.as_ref().map(|d| d.text.clone());
        let accent = pal().accent;
        let level = self.ipad.level;
        let button = |id: &'static str, icon_name: &'static str, label: &'static str, danger: bool| {
            div()
                .id(id)
                .flex_none()
                .h(px(44.))
                .flex()
                .items_center()
                .gap(px(7.))
                .px(px(14.))
                .rounded_full()
                .bg(soft(1.))
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .cursor_pointer()
                .active(|d| d.bg(soft(2.2)))
                .when(danger, |d| d.text_color(rgb(pal().danger)).ml_auto())
                .child(icon(&format!("ipad/{icon_name}")).size(px(16.)))
                .child(label)
        };
        let ids = pointed.clone();
        // Over ink, so a touch more solid than the other glass: what is under it must not read through.
        let mut solid = card_fill();
        solid.a = 0.96;
        let card = glass(div(), true)
            .bg(solid)
            .id("ipad-circle-card")
            .occlude()
            .w(px(w))
            .p(px(16.))
            .rounded(px(24.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(14.))
                    .text_color(rgb(pal().muted))
                    .child(div().text_color(rgb(accent)).child(icon("ipad/circle").size(px(16.))))
                    .child(div().text_color(rgb(pal().text)).font_weight(FontWeight::SEMIBOLD).child(ta!("ipad-circled", n = pointed.len())))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(names.join(", ")))
                    // Put away: the circle goes, the circle tool stays in hand.
                    .child(
                        div()
                            .id("ipad-circle-close")
                            .flex_none()
                            .size(px(32.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|d| d.bg(soft(1.)))
                            .child(icon("ipad/x").size(px(16.)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let mut ink = this.ink.borrow_mut();
                                ink.clear_circles();
                                ink.circling = true;
                                drop(ink);
                                cx.notify();
                            })),
                    ),
            )
            // What is being said now is the command; it types in as the words arrive.
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(12.))
                    .rounded(px(16.))
                    .bg(alpha(accent, 0.1))
                    .text_color(rgb(accent))
                    .text_size(px(16.))
                    .child(div().flex().items_center().gap(px(2.5)).h(px(16.)).children((0..4).map(|i| {
                        let h = if listening { 4.0 + level * 12.0 * (0.55 + 0.45 * ((i as f32) * 1.9).sin().abs()) } else { 4.0 };
                        div().w(px(3.)).h(px(h.min(16.))).rounded(px(2.)).bg(rgb(accent))
                    })))
                    .child(match said {
                        Some(text) => div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(format!("“{text}”▍")).into_any_element(),
                        None => div().opacity(0.75).child(if listening { t("ipad-say-what-to-do") } else { t("ipad-listen-to-say") }).into_any_element(),
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(button("ipad-circle-highlight", "mark", t("ipad-highlight"), false).on_click(cx.listener({
                        let ids = ids.clone();
                        move |this, _, _, cx| {
                            let ops: Vec<Op> = ids.iter().map(|id| Op::M(Ref::Id(id.clone()), "高亮".into(), None)).collect();
                            this.ipad_circle_done(&ops, cx);
                        }
                    })))
                    .child(button("ipad-circle-group", "tidy", t("ipad-group"), false).on_click(cx.listener({
                        let ids = ids.clone();
                        move |this, _, _, cx| {
                            let ops = vec![Op::G(t("ipad-group-name").to_string(), ids.iter().map(|id| Ref::Id(id.clone())).collect())];
                            this.ipad_circle_done(&ops, cx);
                        }
                    })))
                    .child(button("ipad-circle-note", "transcript", t("ipad-note"), false).on_click(cx.listener({
                        let ids = ids.clone();
                        move |this, _, window, cx| {
                            let Some(first) = ids.first().cloned() else { return };
                            let note = t("ipad-note-text").to_string();
                            this.ipad_circle_done(&[Op::K(Ref::Id(first.clone()), note.clone())], cx);
                            // The note is written straight away, in its own words.
                            let made = this.live.graph.nodes.iter().find(|n| n.label == note && n.parent.as_deref() == Some(first.as_str())).map(|n| n.id.clone());
                            if let Some(id) = made {
                                this.ink.borrow_mut().selected = Some(id.clone());
                                this.start_label(&id, window, cx);
                            }
                        }
                    })))
                    .child(button("ipad-circle-board", "crop", t("ipad-new-board"), false).on_click(cx.listener({
                        let ids = ids.clone();
                        move |this, _, _, cx| {
                            if !this.editable() || this.replay.is_some() {
                                return;
                            }
                            let label = ids.iter().filter_map(|id| this.live.graph.nodes.iter().find(|n| &n.id == id)).map(|n| n.label.clone()).collect::<Vec<_>>().join(", ");
                            this.ink.borrow_mut().clear_circles();
                            if this.live.split_nodes(&ids, &crate::note!("note-moved-to-new-board", t = label)) {
                                this.show_new_board(cx);
                            }
                            this.ink.borrow_mut().circling = true;
                            cx.notify();
                        }
                    })))
                    .child(button("ipad-circle-remove", "x", t("ipad-remove"), true).on_click(cx.listener({
                        let ids = ids.clone();
                        move |this, _, _, cx| {
                            let ops: Vec<Op> = ids.iter().map(|id| Op::D(Ref::Id(id.clone()))).collect();
                            this.ipad_circle_done(&ops, cx);
                        }
                    }))),
            );
        Some(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .child(arrive(gpui_kit::ElementId::Name(format!("ipad-circle-card-{}", pointed.join("-")).into()), div().child(card), 0., rises, 0.08))
                .into_any_element(),
        )
    }

    /// A button on the circle card did its work: the board changes, and the circle goes, the Pencil still
    /// holding the circle tool for the next.
    fn ipad_circle_done(&mut self, ops: &[Op], cx: &mut Context<Self>) {
        self.edit_board(ops, cx);
        let mut ink = self.ink.borrow_mut();
        ink.clear_circles();
        ink.circling = true;
        drop(ink);
        cx.notify();
    }
}
