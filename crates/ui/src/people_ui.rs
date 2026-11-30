//! People (round 8, feature 2), as the design demo in promo/mockup/round8 shows them: who is in a meeting when it
//! starts, Settings › People with a page for each person, recording a voiceprint, and saving a meeting's speaker as
//! a person. A child of `app` beside ipad.rs; the saved people and their matching live in `alcyo_agent::people`.

use super::ipad_dialogs::{well, Look};
use super::*;
use alcyo_agent::people::{self as folk, Alias, People, Person, Problem, Voiceprint};
use gpui_kit::{AnyElement, BoxShadow, ElementId, FontWeight};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// More saved people than this, and the new meeting's grid gives way to a search and a list.
pub(super) const GRID_MOST: usize = 12;
/// The most people not saved the stepper counts to.
const OTHERS_MOST: usize = 8;

fn alpha(color: u32, a: f32) -> Hsla {
    let mut c: Hsla = rgb(color).into();
    c.a = a;
    c
}

fn name_id(prefix: &str, part: impl std::fmt::Display) -> ElementId {
    ElementId::Name(format!("{prefix}-{part}").into())
}

/// The colours an avatar takes, by the name, as the demo's: a soft fill and its letter.
fn avatar_colors(name: &str) -> (u32, u32) {
    const PAIRS: [(u32, u32); 6] = [(0xfc_e4_ec, 0xc2_18_5b), (0xe3_ec_fd, 0x3b_5b_db), (0xe2_f5_e9, 0x2f_9e_44), (0xff_f0_db, 0xd9_6f_0a), (0xee_e6_fb, 0x70_48_e8), (0xea_ea_ee, 0x55_55_5c)];
    let sum: u32 = name.chars().map(|c| c as u32).sum();
    let (soft, strong) = PAIRS[(sum as usize) % PAIRS.len()];
    if theme::is_dark() {
        (strong, 0xff_ff_ff)
    } else {
        (soft, strong)
    }
}

/// A round avatar with the person's initial.
pub(super) fn avatar(name: &str, size: f32) -> gpui_kit::Div {
    let (bg, fg) = avatar_colors(name);
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(if theme::is_dark() { alpha(bg, 0.35) } else { rgb(bg).into() })
        .text_color(rgb(fg))
        .text_size(px(size * 0.42))
        .font_weight(FontWeight::SEMIBOLD)
        .child(folk::initial(name))
}

/// A recording of someone's voice, for a voiceprint.
pub(super) struct Recorder {
    /// Whose voice: a saved person, or the person being added.
    pub(super) person: Option<String>,
    /// The first time, in a sheet of its own; afterwards in place on the person's page.
    pub(super) sheet: bool,
    pub(super) state: RecState,
    samples: Arc<Mutex<Vec<f32>>>,
    level: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    started: Instant,
    /// Adding a sample to the voiceprint there is, rather than starting over.
    pub(super) adding: bool,
    /// What the check found, once it is done.
    result: Arc<Mutex<Option<Result<Voiceprint, (Vec<Problem>, folk::Sample)>>>>,
    /// The level over time, as it was heard, for the meter.
    pub(super) meter: Vec<f32>,
    /// Why the microphone could not be opened, if it could not.
    failed: Arc<Mutex<Option<String>>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum RecState {
    Ready,
    Recording,
    Checking,
    Good,
    Poor,
}

/// The new meeting's dialog: who is ticked, and how many others.
pub(super) struct Who {
    pub(super) ticked: Vec<String>,
    pub(super) exact: bool,
    pub(super) others: usize,
}

pub(super) struct PeopleUi {
    pub(super) all: People,
    path: Option<PathBuf>,
    /// Settings › People: whose page is open.
    pub(super) open: Option<String>,
    pub(super) who: Option<Who>,
    /// The new person's sheet is out.
    pub(super) adding: bool,
    /// A meeting's speaker being saved as a person.
    pub(super) save_as: Option<String>,
    /// Into this saved person, rather than a new one.
    pub(super) save_into: Option<String>,
    pub(super) recorder: Option<Recorder>,
    /// Asking before a person's voiceprint goes.
    pub(super) deleting: Option<String>,
    /// Asking before a person goes.
    pub(super) removing: Option<String>,
    pub(super) name: Entity<InputState>,
    pub(super) note: Entity<InputState>,
    pub(super) alias: Entity<InputState>,
    pub(super) search: Entity<InputState>,
    /// The alias field is out.
    pub(super) typing_alias: bool,
    /// The name or note on a person's page is being changed.
    pub(super) editing: bool,
    /// Misheard spellings found in past meetings, by person id, once looked for.
    suggestions: HashMap<String, Vec<(String, usize)>>,
    /// Recent transcripts' lines, to look for misheard spellings in, read once.
    corpus: Option<Arc<Vec<String>>>,
}

impl PeopleUi {
    pub(super) fn new(folder: Option<PathBuf>, window: &mut Window, cx: &mut App) -> Self {
        let path = folder.map(|f| People::path(&f));
        let all = path.as_deref().map(People::load).unwrap_or_default();
        Self {
            all,
            path,
            open: None,
            who: None,
            adding: false,
            save_as: None,
            save_into: None,
            recorder: None,
            deleting: None,
            removing: None,
            name: cx.new(|cx| InputState::new(window, cx).placeholder("李翔")),
            note: cx.new(|cx| InputState::new(window, cx).placeholder(t("ppl-note-placeholder"))),
            alias: cx.new(|cx| InputState::new(window, cx).placeholder(t("ppl-alias-placeholder"))),
            search: cx.new(|cx| InputState::new(window, cx).placeholder(t("ppl-search"))),
            typing_alias: false,
            editing: false,
            suggestions: HashMap::new(),
            corpus: None,
        }
    }

    pub(super) fn save(&self) -> Result<()> {
        match &self.path {
            Some(path) => self.all.save(path),
            None => Ok(()),
        }
    }

}

/// The level meter's latest reading, kept as the bits of an f32.
fn store_level(level: &AtomicU32, v: f32) {
    level.store(v.to_bits(), Ordering::Relaxed);
}

fn read_level(level: &AtomicU32) -> f32 {
    f32::from_bits(level.load(Ordering::Relaxed))
}

impl Workbench {
    fn models(&self) -> alcyo_audio::Models {
        alcyo_audio::Models::new(self.packs.places.dirs())
    }

    /// Whether the voice pack that tells speakers apart, and makes voiceprints, is here.
    pub(super) fn voiceprints_usable(&self) -> bool {
        self.packs.usable(alcyo_models::voice::Pack::Spk)
    }

    /// The people of this meeting whose names the model hears: ticked when it started, and recognised in it.
    pub(super) fn meeting_people(&self) -> Vec<&Person> {
        folk::in_meeting(&self.people.all.people, &self.live.people(), &self.live.recognised())
    }

    /// The glossary the model hears: the user's, with this meeting's people.
    pub(super) fn meeting_glossary(&self) -> Glossary {
        folk::glossary_with(&Glossary::parse(&self.form.saved.glossary), &self.meeting_people())
    }

    /// Tell the model this meeting's people, as they change.
    pub(super) fn refresh_people(&mut self) {
        let glossary = self.meeting_glossary();
        self.session().set_glossary(glossary);
    }

    /// A saved voice this sentence is, if listening for saved voices.
    pub(super) fn recognise_person(&mut self, voiceprint: &[f32]) -> Option<String> {
        if !self.form.saved.recognise_people {
            return None;
        }
        let known = folk::known(&self.people.all.people, &self.live.people());
        let i = folk::recognise(&known, voiceprint)?;
        let name = known[i].name.clone();
        let first = !self.live.recognised().contains(&name);
        let name = self.live.join_known_voice(voiceprint, &name);
        if first {
            let id = self.live.id().to_string();
            if self.people.all.recognised(&id, &[name.clone()]) {
                let _ = self.people.save();
            }
            self.refresh_people();
        }
        Some(name)
    }

    /// Add a line as heard, its names written the way this meeting's people are saved. Gives its id.
    pub(super) fn add_heard_line(&mut self, speaker: Option<&str>, text: &str, asr_ms: Option<u128>) -> String {
        let people = self.meeting_people();
        match folk::rewrite(text, &people) {
            Some((written, fixes)) => {
                let names: Vec<serde_json::Value> = fixes.iter().map(|f| serde_json::json!({ "heard": f.heard, "name": f.name, "misheard": f.misheard })).collect();
                let heard = self.heard.clone().unwrap_or_else(|| text.to_string());
                let id = self.live.add_corrected_line(speaker, &written, &heard, serde_json::Value::from(names), asr_ms);
                id
            }
            None => self.live.add_line(speaker, text, asr_ms),
        }
    }

    /// The line's text after its names were put right, if they were.
    pub(super) fn line_text_now(&self, id: &str) -> Option<String> {
        let i = self.live.line_index(id)?;
        self.live.lines[i]["text"].as_str().map(str::to_string)
    }

    // ---------- the new meeting's dialog ----------

    /// New meeting: ask who is in it first.
    pub(super) fn ask_who(&mut self, cx: &mut Context<Self>) {
        self.people.who = Some(Who { ticked: vec![], exact: false, others: 2 });
        self.ipad.menu = None;
        cx.notify();
    }

    /// Start the meeting with the people ticked, or none when skipped.
    pub(super) fn start_with_people(&mut self, skip: bool, cx: &mut Context<Self>) {
        let Some(who) = self.people.who.take() else { return };
        self.new_meeting(cx);
        if !skip {
            self.live.set_people(&who.ticked);
            let total = who.exact.then(|| who.ticked.len() + who.others).filter(|n| *n > 0);
            self.set_participants(total.map(|n| n.min(MOST_SPEAKERS)), cx);
        }
        self.refresh_people();
        cx.notify();
    }

    fn toggle_tick(&mut self, id: &str) {
        if let Some(who) = self.people.who.as_mut() {
            if let Some(i) = who.ticked.iter().position(|x| x == id) {
                who.ticked.remove(i);
            } else {
                who.ticked.push(id.to_string());
            }
        }
    }

    /// The new meeting's dialog: saved people to tick, how many others, and a way to import a recording instead.
    pub(super) fn who_dialog(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let who = self.people.who.as_ref()?;
        let p = pal();
        let ipad = crate::platform::ipad_layout();
        let (ticked, exact, others) = (who.ticked.clone(), who.exact, who.others);
        let people = self.people.all.people.clone();
        let many = people.len() > GRID_MOST;
        let query = self.people.search.read(cx).value().trim().to_lowercase();
        let tick_mark = |on: bool| {
            div()
                .flex_none()
                .size(px(22.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .map(|d| if on { d.bg(rgb(p.accent)).text_color(rgb(0xff_ff_ff)).child(icon("ipad/check").size(px(13.))) } else { d.border(px(1.5)).border_color(rgb(if theme::is_dark() { 0x5a_5a_5e } else { 0xc7_c7_cc })) })
        };
        let sub = |person: &Person| -> String {
            if person.voice.is_none() {
                t("ppl-no-voice-yet").to_string()
            } else if !person.note.is_empty() {
                person.note.clone()
            } else {
                person.aliases.iter().find(|a| !a.misheard).map(|a| a.text.clone()).unwrap_or_default()
            }
        };
        let body: AnyElement = if people.is_empty() {
            // Nobody saved yet: say what saving people does.
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.))
                .py(px(26.))
                .px(px(20.))
                .rounded(px(18.))
                .bg(well())
                .child(div().size(px(48.)).rounded_full().flex().items_center().justify_center().bg(alpha(p.accent, 0.12)).text_color(rgb(p.accent)).child(icon("ipad/people").size(px(24.))))
                .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(t("ppl-none-saved")))
                .child(div().max_w(px(380.)).text_center().text_size(px(13.5)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.4)).child(t("ppl-none-saved-hint")))
                .child(
                    super::sheet::pill_button("who-add-people", t("ppl-add-people"), true, Some("person-plus")).on_click(cx.listener(|this, _, _, cx| {
                        this.people.who = None;
                        this.open_people_settings(None, cx);
                    })),
                )
                .into_any_element()
        } else if many {
            // Many saved: a search and a list.
            let rows = people.iter().filter(|person| query.is_empty() || person.name.to_lowercase().contains(&query) || person.aliases.iter().any(|a| a.text.to_lowercase().contains(&query))).map(|person| {
                let on = ticked.contains(&person.id);
                let id = person.id.clone();
                div()
                    .id(name_id("who-row", &person.id))
                    .min_h(px(52.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .cursor_pointer()
                    .hover(|d| d.bg(well()))
                    .child(avatar(&person.name, 32.))
                    .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(15.)).child(person.name.clone())).child(div().text_size(px(12.)).text_color(rgb(p.faint)).child(sub(person))))
                    .child(tick_mark(on))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_tick(&id);
                        cx.notify();
                    }))
            });
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().h(px(40.)).px(px(12.)).flex().items_center().gap(px(8.)).rounded(px(12.)).bg(well()).text_color(rgb(p.muted)).child(icon("ipad/search").size(px(16.))).child(div().flex_1().text_color(rgb(p.text)).child(Input::new(&self.people.search).appearance(false))))
                .child(div().id("who-list").max_h(px(300.)).overflow_y_scroll().rounded(px(16.)).bg(well()).children(rows))
                .into_any_element()
        } else {
            let tiles = people.iter().map(|person| {
                let on = ticked.contains(&person.id);
                let id = person.id.clone();
                div()
                    .id(name_id("who-tile", &person.id))
                    .relative()
                    .w(px(if ipad { 142. } else { 126. }))
                    .h(px(118.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .rounded(px(16.))
                    .cursor_pointer()
                    .map(|d| if on { d.bg(alpha(p.accent, 0.07)).border(px(2.)).border_color(rgb(p.accent)) } else { d.bg(well()).border(px(2.)).border_color(gpui_kit::transparent_black()) })
                    .child(div().absolute().top(px(8.)).right(px(8.)).child(tick_mark(on)))
                    .child(avatar(&person.name, 42.))
                    .child(div().mt(px(4.)).text_size(px(15.)).font_weight(FontWeight::MEDIUM).text_color(rgb(p.text)).max_w(px(120.)).truncate().child(person.name.clone()))
                    .child(div().text_size(px(11.5)).text_color(rgb(p.faint)).max_w(px(120.)).truncate().child(sub(person)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_tick(&id);
                        cx.notify();
                    }))
            });
            let add = div()
                .id("who-add-person")
                .w(px(if ipad { 142. } else { 126. }))
                .h(px(118.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .rounded(px(16.))
                .border_1()
                .border_color(rgb(p.line))
                .cursor_pointer()
                .text_color(rgb(p.accent))
                .child(icon("ipad/person-plus").size(px(22.)))
                .child(div().text_size(px(14.5)).font_weight(FontWeight::MEDIUM).child(t("ppl-add-person")))
                .child(div().text_size(px(11.5)).text_color(rgb(p.faint)).child(t("ppl-in-settings")))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.people.who = None;
                    this.open_people_settings(None, cx);
                    this.people.adding = true;
                    cx.notify();
                }));
            div().flex().flex_wrap().gap(px(10.)).children(tiles).child(add).into_any_element()
        };
        // Others not saved: Auto, or exactly so many.
        let stepper = div()
            .flex()
            .items_center()
            .h(px(40.))
            .rounded(px(12.))
            .bg(if theme::is_dark() { alpha(0xff_ff_ff, 0.06) } else { alpha(0x76_76_80, 0.08) })
            .child(div().id("who-less").w(px(44.)).h_full().flex().items_center().justify_center().cursor_pointer().when(others == 0, |d| d.opacity(0.35)).child(icon("minus").size(px(15.))).on_click(cx.listener(|this, _, _, cx| {
                if let Some(who) = this.people.who.as_mut() {
                    who.others = who.others.saturating_sub(1);
                }
                cx.notify();
            })))
            .child(div().w(px(40.)).text_center().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(others.to_string()))
            .child(div().id("who-more").w(px(44.)).h_full().flex().items_center().justify_center().cursor_pointer().when(others >= OTHERS_MOST, |d| d.opacity(0.35)).child(icon("plus").size(px(15.))).on_click(cx.listener(|this, _, _, cx| {
                if let Some(who) = this.people.who.as_mut() {
                    who.others = (who.others + 1).min(OTHERS_MOST);
                }
                cx.notify();
            })));
        let seg = |id: &'static str, text: &str, on: bool, exact_now: bool| {
            div()
                .id(id)
                .h(px(34.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded(px(9.))
                .text_size(px(14.))
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(if theme::is_dark() { 0x5a_5a_5e } else { p.surface })).font_weight(FontWeight::MEDIUM).shadow(vec![BoxShadow { color: alpha(0, 0.1), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.), inset: false }]))
                .child(text.to_string())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(who) = this.people.who.as_mut() {
                        who.exact = exact_now;
                    }
                    cx.notify();
                }))
        };
        let others_row = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .p(px(16.))
            .rounded(px(16.))
            .bg(well())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).child(t("ppl-others-not-saved")))
                    .child(div().text_size(px(12.5)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.35)).child(if exact { t("ppl-known-number-reliable") } else { t("ppl-tells-apart-up-to-8") })),
            )
            .child(div().flex().p(px(2.)).gap(px(2.)).rounded(px(11.)).bg(if theme::is_dark() { alpha(0xff_ff_ff, 0.06) } else { alpha(0x76_76_80, 0.12) }).child(seg("who-auto", t("ppl-auto"), !exact, false)).child(seg("who-exact", t("ppl-exactly"), exact, true)))
            .when(exact, |d| d.child(stepper));
        let total = ticked.len() + others;
        let summary = if exact {
            ta!("ppl-total", total = total, saved = ticked.len(), others = others)
        } else if ticked.is_empty() {
            t("ppl-total-auto").to_string()
        } else {
            let names: Vec<String> = ticked.iter().filter_map(|id| self.people.all.get(id).map(|p| p.name.clone())).collect();
            ta!("ppl-total-auto-named", names = names.join(if crate::i18n::chinese() { "、" } else { ", " }))
        };
        let footer = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().text_size(px(13.5)).text_color(rgb(p.muted)).child(summary))
                    .child(
                        div()
                            .id("who-import")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(13.5))
                            .text_color(rgb(p.accent))
                            .cursor_pointer()
                            .child(icon("ipad/import").size(px(13.)))
                            .child(t("ppl-import-instead"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.people.who = None;
                                this.pick_recordings(window, cx);
                            })),
                    ),
            )
            .child(super::ipad_dialogs::pill("who-skip", t("ppl-skip"), Look::Plain, None).on_click(cx.listener(|this, _, _, cx| this.start_with_people(true, cx))))
            .child(super::ipad_dialogs::pill("who-start", t("ppl-start-meeting"), Look::Main, None).on_click(cx.listener(|this, _, _, cx| this.start_with_people(false, cx))));
        let content = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().text_size(px(14.)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.4)).child(t("ppl-who-hint")))
            .child(body)
            .child(others_row)
            .child(footer);
        Some(self.r8_card("who", &t("ppl-who-title"), if ipad { 660. } else { 620. }, content, |this, cx| {
            this.people.who = None;
            cx.notify();
        }, cx))
    }

    /// A card over the whole window on a dimmed veil, its title and a close button at the top. A tap on the veil
    /// closes it.
    pub(super) fn r8_card(&self, id: &'static str, title: &str, w: f32, content: gpui_kit::Div, close: fn(&mut Self, &mut Context<Self>), cx: &mut Context<Self>) -> AnyElement {
        let p = pal();
        let dark = theme::is_dark();
        let ipad = crate::platform::ipad_layout();
        let card = div()
            .id(name_id(id, "card"))
            .occlude()
            .w(px(w))
            .max_w_full()
            .max_h(gpui_kit::relative(0.9))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.))
            .rounded(px(if ipad { 26. } else { 14. }))
            .bg(rgb(p.surface))
            .shadow(vec![
                BoxShadow { color: alpha(0, if dark { 0.6 } else { 0.24 }), offset: point(px(0.), px(24.)), blur_radius: px(70.), spread_radius: px(0.), inset: false },
                BoxShadow { color: if dark { alpha(0xff_ff_ff, 0.1) } else { alpha(0, 0.08) }, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(0.5), inset: false },
            ])
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt(px(22.))
                    .px(px(28.))
                    .child(div().text_size(px(if ipad { 23. } else { 19. })).font_weight(FontWeight::BOLD).text_color(rgb(p.text)).child(title.to_string()))
                    .child(
                        div()
                            .id(name_id(id, "close"))
                            .size(px(34.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(well())
                            .text_color(rgb(p.muted))
                            .cursor_pointer()
                            .child(icon("x").size(px(13.)))
                            .on_click(cx.listener(move |this, _, _, cx| close(this, cx))),
                    ),
            )
            .child(content.px(px(28.)).pb(px(24.)).pt(px(2.)))
            .with_animation(name_id(id, "in"), gpui_kit::Animation::new(Duration::from_millis(240)).with_easing(|t: f32| 1. - (1. - t).powi(3)), |d, t| d.opacity(t).mt(px(16. * (1. - t))));
        div()
            .id(name_id(id, "veil"))
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .p(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .bg(alpha(0x0a_0a_0a, if dark { 0.5 } else { 0.3 }))
            .on_click(cx.listener(move |this, _, _, cx| close(this, cx)))
            .child(card)
            .into_any_element()
    }

    /// A sheet as iPadOS shows a form: Cancel at the left, its title in the middle, the thing to do at the right.
    pub(super) fn r8_sheet(&self, id: &'static str, title: &str, done: Option<(String, bool, fn(&mut Self, &mut Window, &mut Context<Self>))>, w: f32, h: Option<f32>, content: gpui_kit::Div, cancel: fn(&mut Self, &mut Context<Self>), cx: &mut Context<Self>) -> AnyElement {
        let p = pal();
        let dark = theme::is_dark();
        let ipad = crate::platform::ipad_layout();
        let head = div()
            .flex_none()
            .h(px(58.))
            .flex()
            .items_center()
            .px(px(18.))
            .border_b_1()
            .border_color(rgb(p.line))
            .child(div().id(name_id(id, "cancel")).w(px(120.)).text_size(px(16.)).text_color(rgb(p.accent)).cursor_pointer().child(t("cancel")).on_click(cx.listener(move |this, _, _, cx| cancel(this, cx))))
            .child(div().flex_1().text_center().text_size(px(16.5)).font_weight(FontWeight::SEMIBOLD).child(title.to_string()))
            .child(div().w(px(120.)).flex().justify_end().when_some(done, |d, (label, enabled, act)| {
                d.child(
                    div()
                        .id(name_id(id, "done"))
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if enabled { rgb(p.accent).into() } else { alpha(p.accent, 0.4) })
                        .when(enabled, |d| d.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| act(this, window, cx))))
                        .child(label),
                )
            }));
        let card = div()
            .id(name_id(id, "sheet"))
            .occlude()
            .w(px(w))
            .max_w_full()
            .when_some(h, |d, h| d.h(px(h)))
            .max_h(gpui_kit::relative(0.92))
            .flex()
            .flex_col()
            .rounded(px(if ipad { 22. } else { 14. }))
            .overflow_hidden()
            .bg(rgb(p.surface))
            .shadow(vec![BoxShadow { color: alpha(0, if dark { 0.6 } else { 0.26 }), offset: point(px(0.), px(24.)), blur_radius: px(70.), spread_radius: px(0.), inset: false }])
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(head)
            .child(div().id(name_id(id, "body")).flex_1().min_h_0().overflow_y_scroll().child(content.px(px(26.)).py(px(18.))))
            .with_animation(name_id(id, "in"), gpui_kit::Animation::new(Duration::from_millis(260)).with_easing(|t: f32| 1. - (1. - t).powi(3)), |d, t| d.opacity(t).mt(px(30. * (1. - t))));
        div()
            .id(name_id(id, "veil"))
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .p(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .bg(alpha(0x0a_0a_0a, if dark { 0.45 } else { 0.25 }))
            .child(card)
            .into_any_element()
    }

    // ---------- Settings › People ----------

    /// Settings on People, on someone's page or the list.
    pub(super) fn open_people_settings(&mut self, person: Option<String>, cx: &mut Context<Self>) {
        self.settings_tab = SettingsTab::People;
        self.people.open = person;
        self.people.editing = false;
        self.people.typing_alias = false;
        if self.panel != Panel::Settings {
            self.toggle_panel(Panel::Settings, cx);
        }
        cx.notify();
    }

    fn sorted_people(&self) -> Vec<Person> {
        self.people.all.people.clone()
    }

    /// The line under a person's name in the list: their other names.
    fn aka(person: &Person) -> String {
        person.aliases.iter().filter(|a| !a.misheard).map(|a| a.text.as_str()).collect::<Vec<_>>().join(" · ")
    }

    /// The badge at a person's row: their voice, or none.
    fn voice_badge(person: &Person) -> gpui_kit::Div {
        let p = pal();
        let (text, color) = match &person.voice {
            Some(v) if v.spread < 0.45 && v.samples < 2 => (format!("{} · {}", t("ppl-voice"), t("ppl-re-record").to_lowercase()), p.warning),
            Some(_) => (t("ppl-voice").to_string(), 0x2f_9e_44),
            None => (t("ppl-no-voice").to_string(), p.faint),
        };
        div().flex().items_center().gap(px(5.)).text_size(px(12.5)).text_color(rgb(color)).child(icon("ipad/waveform").size(px(12.))).child(text)
    }

    /// Settings › People on the iPad: the list, or a person's page over it.
    pub(super) fn sheet_people(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if let Some(id) = self.people.open.clone() {
            if self.people.all.get(&id).is_some() {
                return self.person_page(&id, cx);
            }
            self.people.open = None;
        }
        self.people_list(cx)
    }

    fn people_list(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = pal();
        let people = self.sorted_people();
        let ipad = crate::platform::ipad_layout();
        let mut out = vec![];
        if people.is_empty() {
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .pt(px(60.))
                    .px(px(30.))
                    .child(div().size(px(64.)).rounded_full().flex().items_center().justify_center().bg(alpha(p.accent, 0.12)).text_color(rgb(p.accent)).child(icon("ipad/people").size(px(30.))))
                    .child(div().text_size(px(19.)).font_weight(FontWeight::SEMIBOLD).child(t("ppl-empty-title")))
                    .child(div().max_w(px(380.)).text_center().text_size(px(14.)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.45)).child(t("ppl-empty-hint")))
                    .child(super::ipad_dialogs::pill("ppl-empty-add", t("ppl-add-a-person"), Look::Main, Some("ipad/person-plus")).on_click(cx.listener(|this, _, window, cx| this.start_adding(window, cx))))
                    .into_any_element(),
            );
            return out;
        }
        let add = div().id("ppl-add").text_size(px(13.)).text_color(rgb(p.accent)).cursor_pointer().child(t("ppl-plus-add-person")).on_click(cx.listener(|this, _, window, cx| this.start_adding(window, cx)));
        out.push(super::sheet::label(&ta!("ppl-count", n = people.len()), Some(add.into_any_element())).into_any_element());
        let rows: Vec<AnyElement> = people
            .iter()
            .map(|person| {
                let id = person.id.clone();
                let open = self.people.open.as_deref() == Some(person.id.as_str());
                let latin: Option<String> = person.aliases.iter().find(|a| !a.misheard && a.text.is_ascii() && person.name.chars().any(|c| !c.is_ascii())).map(|a| a.text.clone());
                div()
                    .id(name_id("ppl-row", &person.id))
                    .min_h(px(62.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(16.))
                    .cursor_pointer()
                    .when(open, |d| d.bg(alpha(p.accent, 0.08)))
                    .hover(|d| d.bg(well()))
                    .child(avatar(&person.name, 30.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().flex().items_baseline().gap(px(6.)).child(div().text_size(px(15.5)).child(person.name.clone())).when_some(latin, |d, l| d.child(div().text_size(px(12.5)).text_color(rgb(p.faint)).child(l))))
                            .child(div().text_size(px(12.5)).text_color(rgb(p.muted)).truncate().child(Self::aka(person))),
                    )
                    .child(Self::voice_badge(person))
                    .when(ipad, |d| d.child(div().text_color(rgb(p.faint)).child(icon("ipad/chevron-right").size(px(15.)))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.people.open = Some(id.clone());
                        this.people.editing = false;
                        this.people.typing_alias = false;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        out.push(super::sheet::group(rows).into_any_element());
        out.push(div().px(px(6.)).text_size(px(12.5)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.4)).child(t("ppl-list-hint")).into_any_element());
        let on = self.form.saved.recognise_people;
        out.push(
            super::sheet::group(vec![div()
                .id("ppl-recognise")
                .min_h(px(60.))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(16.))
                .cursor_pointer()
                .child(div().flex_1().flex().flex_col().gap(px(2.)).child(div().text_size(px(15.)).child(t("ppl-recognise"))).child(div().text_size(px(12.5)).text_color(rgb(p.muted)).child(t("ppl-recognise-hint"))))
                .child(super::sheet::switch("ppl-recognise-switch", on))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.form.saved.recognise_people = !this.form.saved.recognise_people;
                    let _ = this.form.saved.save();
                    cx.notify();
                }))
                .into_any_element()])
            .into_any_element(),
        );
        let kb = (self.people.all.voiceprint_bytes() as f64 / 1024.0).ceil() as u64;
        out.push(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(6.))
                .text_size(px(12.5))
                .text_color(rgb(p.muted))
                .child(icon("ipad/lock").size(px(12.)))
                .child(div().flex_1().min_w_0().child(if ipad { ta!("ppl-stay-ipad", n = self.people.all.voiceprints(), kb = kb) } else { ta!("ppl-stay-computer", n = self.people.all.voiceprints(), kb = kb) }))
                .into_any_element(),
        );
        out
    }

    /// A person's page: their name and note, their voice, and the other names they go by.
    fn person_page(&mut self, id: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = pal();
        let Some(person) = self.people.all.get(id).cloned() else { return vec![] };
        let editing = self.people.editing;
        let mut out = vec![];
        let edit_pen = div()
            .id("ppl-edit")
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .text_color(rgb(p.muted))
            .cursor_pointer()
            .hover(|d| d.bg(well()))
            .child(icon(if editing { "ipad/check" } else { "pencil" }).size(px(14.)))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_person_edit(window, cx)));
        let name_row = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .px(px(18.))
            .py(px(14.))
            .child(avatar(&person.name, 44.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(if editing { div().text_size(px(18.)).child(Input::new(&self.people.name).appearance(false)).into_any_element() } else { div().text_size(px(19.)).font_weight(FontWeight::SEMIBOLD).child(person.name.clone()).into_any_element() })
                    .child(div().text_size(px(12.5)).text_color(rgb(p.muted)).child(t("ppl-name-written"))),
            )
            .child(edit_pen);
        let note_row = div()
            .min_h(px(50.))
            .flex()
            .items_center()
            .justify_between()
            .px(px(18.))
            .text_size(px(15.))
            .child(t("ppl-role-note"))
            .child(if editing { div().w(px(220.)).text_color(rgb(p.muted)).child(Input::new(&self.people.note).appearance(false)).into_any_element() } else { div().text_color(rgb(p.muted)).child(if person.note.is_empty() { "—".to_string() } else { person.note.clone() }).into_any_element() });
        out.push(super::sheet::group(vec![name_row.into_any_element(), note_row.into_any_element()]).into_any_element());
        out.push(super::sheet::label(t("ppl-voice"), Some(div().text_size(px(10.5)).child(t("ppl-used-to-recognise")).into_any_element())).into_any_element());
        out.push(self.voice_card(&person, cx));
        out.push(super::sheet::label(t("ppl-also-called"), Some(div().text_size(px(10.5)).child(t("ppl-nicknames")).into_any_element())).into_any_element());
        out.push(self.alias_card(&person, cx));
        out.push(self.board_note(&person.name));
        out.push(
            div()
                .flex()
                .justify_center()
                .pt(px(6.))
                .child(
                    div()
                        .id("ppl-remove")
                        .text_size(px(14.))
                        .text_color(rgb(p.danger))
                        .cursor_pointer()
                        .child(ta!("ppl-delete-person", name = person.name.clone()))
                        .on_click({
                            let id = person.id.clone();
                            cx.listener(move |this, _, _, cx| {
                                this.people.removing = Some(id.clone());
                                cx.notify();
                            })
                        }),
                )
                .into_any_element(),
        );
        out
    }

    /// The note on where a person's names go.
    fn board_note(&self, name: &str) -> AnyElement {
        let p = pal();
        div()
            .flex()
            .gap(px(10.))
            .p(px(16.))
            .rounded(px(16.))
            .bg(alpha(p.accent, if theme::is_dark() { 0.14 } else { 0.06 }))
            .child(div().pt(px(2.)).text_color(rgb(p.accent)).child(icon("ipad/sparkle").size(px(14.))))
            .child(div().flex_1().min_w_0().text_size(px(13.)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.45)).child(ta!("ppl-board-note", name = name.to_string())))
            .into_any_element()
    }

    fn toggle_person_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.people.open.clone() else { return };
        if self.people.editing {
            let name = self.people.name.read(cx).value().trim().to_string();
            let note = self.people.note.read(cx).value().trim().to_string();
            let old = self.people.all.get(&id).map(|p| p.name.clone()).unwrap_or_default();
            if let Some(person) = self.people.all.get_mut(&id) {
                if !name.is_empty() {
                    person.name = name.clone();
                }
                person.note = note;
            }
            // This meeting knows them by their old name: it follows.
            if !name.is_empty() && name != old && self.live.speakers().contains(&old) {
                self.rename_speaker_quietly(&old, &name, window, cx);
            }
            let _ = self.people.save();
            self.refresh_people();
            self.people.editing = false;
        } else if let Some(person) = self.people.all.get(&id) {
            let (name, note) = (person.name.clone(), person.note.clone());
            self.people.name.update(cx, |s, cx| s.set_value(name, window, cx));
            self.people.note.update(cx, |s, cx| s.set_value(note, window, cx));
            self.people.editing = true;
        }
        cx.notify();
    }

    fn rename_speaker_quietly(&mut self, from: &str, to: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.rename_speaker_to(from, to, window, cx);
    }

    /// A person's voice: none yet, recording in place, or ready with how good it is.
    fn voice_card(&mut self, person: &Person, cx: &mut Context<Self>) -> AnyElement {
        let p = pal();
        let ipad = crate::platform::ipad_layout();
        let usable = self.voiceprints_usable();
        let recording_here = self.people.recorder.as_ref().is_some_and(|r| !r.sheet && r.person.as_deref() == Some(person.id.as_str()));
        let card = div().flex().flex_col().gap(px(14.)).p(px(18.)).rounded(px(16.)).bg(rgb(pal().chrome));
        if recording_here {
            return card.child(self.recorder_body(true, cx)).into_any_element();
        }
        let id = person.id.clone();
        let Some(voice) = person.voice.clone() else {
            let record = if usable {
                super::sheet::pill_button("ppl-record", t("ppl-record"), true, Some("mic")).on_click(cx.listener(move |this, _, _, cx| this.start_recorder(Some(id.clone()), true, false, cx))).into_any_element()
            } else {
                super::sheet::pill_button("ppl-get-spk", &ta!("vp-download-size", size = super::voice_packs::mb(alcyo_models::voice::Pack::Spk.size())), true, Some("download")).on_click(cx.listener(|this, _, _, cx| this.packs_download(&[alcyo_models::voice::Pack::Spk], cx))).into_any_element()
            };
            return card
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .child(div().size(px(40.)).rounded_full().flex().items_center().justify_center().bg(well()).text_color(rgb(p.muted)).child(icon("ipad/mic").size(px(18.))))
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(div().text_size(px(15.5)).font_weight(FontWeight::SEMIBOLD).child(t("ppl-no-voiceprint"))).child(div().text_size(px(12.5)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.4)).child(if usable { ta!("ppl-record-hint", name = person.name.clone()) } else { t("vp-needs-spk").to_string() })))
                        .child(record),
                )
                .child(div().flex().gap(px(8.)).text_size(px(12.)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.4)).child(div().pt(px(2.)).child(icon("ipad/lock").size(px(12.)))).child(div().flex_1().min_w_0().child(if ipad { t("ppl-privacy-ipad") } else { t("ppl-privacy-computer") })))
                .into_any_element();
        };
        let short = voice.seconds < folk::MIN_SECONDS + 4.0;
        let quiet = voice.level_db < folk::QUIET_DB + 6.0;
        let others = voice.spread < folk::OTHER_VOICE + 0.1;
        let met = person.recognised_in.len();
        let fact = |label: &str, value: String, ok: bool| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(12.))
                .bg(rgb(p.surface))
                .child(div().text_size(px(12.)).text_color(rgb(p.muted)).child(label.to_string()))
                .child(div().flex().items_center().gap(px(5.)).text_size(px(14.)).text_color(rgb(if ok { 0x2f_9e_44 } else { p.warning })).child(icon(if ok { "ipad/check" } else { "info" }).size(px(12.))).child(value))
        };
        let id2 = person.id.clone();
        let id3 = person.id.clone();
        let id4 = person.id.clone();
        card.child(
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .child(div().size(px(40.)).rounded_full().flex().items_center().justify_center().bg(alpha(0x2f_9e_44, 0.14)).text_color(rgb(0x2f_9e_44)).child(icon("ipad/check").size(px(18.))))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(div().text_size(px(15.5)).font_weight(FontWeight::SEMIBOLD).child(t("ppl-voiceprint-ready"))).child(div().text_size(px(12.5)).text_color(rgb(p.muted)).child(ta!("ppl-voice-facts", s = voice.seconds.round() as u64, when = when_short(voice.recorded), met = met))))
                .child(div().id("ppl-voice-delete").size(px(36.)).flex().items_center().justify_center().rounded_full().text_color(rgb(p.danger)).cursor_pointer().hover(|d| d.bg(well())).child(icon("ipad/trash").size(px(17.))).on_click(cx.listener(move |this, _, _, cx| {
                    this.people.deleting = Some(id2.clone());
                    cx.notify();
                }))),
        )
        .when(!voice.bars.is_empty(), |d| d.child(bars_view(&voice.bars, rgb(p.accent).into(), 30.)))
        .child(div().flex().gap(px(10.)).child(fact(t("ppl-length"), ta!("ppl-seconds", s = voice.seconds.round() as u64), !short)).child(fact(t("ppl-loudness"), if quiet { t("ppl-too-quiet").to_string() } else { t("ppl-good").to_string() }, !quiet)).child(fact(t("ppl-one-voice"), if others { t("ppl-others-heard").to_string() } else { t("ppl-yes").to_string() }, !others)))
        .child(
            div()
                .flex()
                .gap(px(10.))
                .child(super::sheet::pill_button("ppl-rerecord", t("ppl-re-record"), false, Some("refresh")).on_click(cx.listener(move |this, _, _, cx| this.start_recorder(Some(id3.clone()), false, false, cx))))
                .child(super::sheet::pill_button("ppl-add-sample", t("ppl-add-sample"), false, Some("plus")).on_click(cx.listener(move |this, _, _, cx| this.start_recorder(Some(id4.clone()), false, true, cx)))),
        )
        .into_any_element()
    }

    /// The other names someone goes by, as chips, misheard ones marked, with spellings heard in past meetings.
    fn alias_card(&mut self, person: &Person, cx: &mut Context<Self>) -> AnyElement {
        let p = pal();
        let id = person.id.clone();
        let chips = person.aliases.iter().enumerate().map(|(i, alias)| {
            let id = id.clone();
            alias_chip(&format!("ppl-alias-{i}"), alias).child(div().id(name_id("ppl-alias-x", i)).text_color(rgb(p.faint)).cursor_pointer().child(icon("x").size(px(11.))).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(person) = this.people.all.get_mut(&id) {
                    if i < person.aliases.len() {
                        person.aliases.remove(i);
                    }
                }
                let _ = this.people.save();
                this.people.suggestions.clear();
                this.refresh_people();
                cx.notify();
            })))
        });
        let typing = self.people.typing_alias;
        let add: AnyElement = if typing {
            div()
                .h(px(34.))
                .w(px(180.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded_full()
                .border_1()
                .border_color(rgb(p.accent))
                .bg(rgb(p.surface))
                .child(Input::new(&self.people.alias).appearance(false))
                .into_any_element()
        } else {
            div()
                .id("ppl-alias-add")
                .h(px(34.))
                .px(px(14.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded_full()
                .border_1()
                .border_dashed()
                .border_color(alpha(p.accent, 0.5))
                .text_color(rgb(p.accent))
                .text_size(px(14.))
                .cursor_pointer()
                .child(icon("plus").size(px(12.)))
                .child(t("add"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.people.typing_alias = true;
                    this.people.alias.update(cx, |s, cx| {
                        s.set_value("", window, cx);
                        s.focus(window, cx);
                    });
                    cx.notify();
                }))
                .into_any_element()
        };
        let suggestions = self.suggestions_for(&person.id);
        let suggest = (!suggestions.is_empty()).then(|| {
            let id = person.id.clone();
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .pt(px(4.))
                .child(div().text_size(px(12.5)).text_color(rgb(p.muted)).child(ta!("ppl-heard-close", name = person.name.clone())))
                .children(suggestions.into_iter().map(|(text, n)| {
                    let id = id.clone();
                    let t2 = text.clone();
                    div()
                        .id(name_id("ppl-suggest", &text))
                        .h(px(30.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded_full()
                        .bg(alpha(p.warning, 0.12))
                        .text_size(px(13.5))
                        .cursor_pointer()
                        .child(icon("plus").size(px(11.)))
                        .child(text.clone())
                        .child(div().text_size(px(11.)).text_color(rgb(p.muted)).child(format!("{n}×")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(person) = this.people.all.get_mut(&id) {
                                person.aliases.push(Alias { text: t2.clone(), misheard: true });
                            }
                            let _ = this.people.save();
                            this.people.suggestions.clear();
                            this.refresh_people();
                            cx.notify();
                        }))
                }))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(16.))
            .rounded(px(16.))
            .bg(rgb(pal().chrome))
            .child(div().flex().flex_wrap().gap(px(8.)).children(chips).child(add))
            .when_some(suggest, |d, s| d.child(s))
            .into_any_element()
    }

    /// Enter in the alias field: add it, as a nickname unless it sounds like the name.
    pub(super) fn submit_alias(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.people.alias.read(cx).value().trim().to_string();
        let target = if self.people.adding { Some(String::new()) } else { self.people.open.clone() };
        if text.is_empty() {
            self.people.typing_alias = false;
            cx.notify();
            return;
        }
        let draft_name = self.people.name.read(cx).value().trim().to_string();
        let push = |person: &mut Person| {
            if person.name != text && !person.aliases.iter().any(|a| a.text == text) {
                let misheard = !folk::suggest_misheard(person, &[], [text.as_str()]).is_empty();
                person.aliases.push(Alias { text: text.clone(), misheard });
            }
        };
        match target.as_deref() {
            Some("") => {
                let draft = self.adding_draft.get_or_insert_with(Person::default);
                draft.name = draft_name;
                push(draft);
            }
            Some(id) => {
                if let Some(person) = self.people.all.get_mut(id) {
                    push(person);
                }
                let _ = self.people.save();
                self.refresh_people();
            }
            None => {}
        }
        self.people.suggestions.clear();
        self.people.alias.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    /// Misheard spellings of a person's name heard in recent meetings, looked for once.
    fn suggestions_for(&mut self, id: &str) -> Vec<(String, usize)> {
        if let Some(found) = self.people.suggestions.get(id) {
            return found.clone();
        }
        let Some(person) = self.people.all.get(id).cloned().or_else(|| (id.is_empty()).then(|| self.adding_draft.clone()).flatten()) else { return vec![] };
        let corpus = self.corpus();
        let others: Vec<&str> = self.people.all.people.iter().filter(|p| p.id != person.id).map(|p| p.name.as_str()).collect();
        let found = folk::suggest_misheard(&person, &others, corpus.iter().map(String::as_str));
        self.people.suggestions.insert(id.to_string(), found.clone());
        found
    }

    /// What was said in recent meetings, from their files, read once a session.
    fn corpus(&mut self) -> Arc<Vec<String>> {
        if let Some(c) = &self.people.corpus {
            return c.clone();
        }
        let mut lines = vec![];
        if let Some(store) = &self.store {
            if let Ok(list) = store.list() {
                for info in list.iter().take(60) {
                    if let Ok(Some(loaded)) = store.load(&info.id) {
                        if let Some(said) = loaded.raw.get("lines").and_then(serde_json::Value::as_array) {
                            lines.extend(said.iter().filter(|l| !l["manual"].as_bool().unwrap_or(false)).filter_map(|l| alcyo_meetings::edit::heard_text(l).to_string().into()));
                        }
                    }
                }
            }
        }
        lines.extend(self.live.lines.iter().map(|l| alcyo_meetings::edit::heard_text(l).to_string()));
        let corpus = Arc::new(lines);
        self.people.corpus = Some(corpus.clone());
        corpus
    }

    // ---------- adding someone ----------

    pub(super) fn start_adding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.people.adding = true;
        self.adding_draft = Some(Person::default());
        self.people.typing_alias = false;
        for field in [&self.people.name, &self.people.note, &self.people.alias] {
            field.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.people.name.update(cx, |s, cx| s.focus(window, cx));
        self.people.suggestions.remove("");
        cx.notify();
    }

    fn finish_adding(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let name = self.people.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let mut person = self.adding_draft.take().unwrap_or_default();
        person.name = name;
        person.note = self.people.note.read(cx).value().trim().to_string();
        let id = self.people.all.add(person, now_ms_ui());
        let _ = self.people.save();
        self.people.adding = false;
        self.people.open = Some(id);
        self.people.suggestions.clear();
        self.refresh_people();
        cx.notify();
    }

    /// The new person's sheet (Settings path): name, note, other names with spellings heard, and a voice.
    pub(super) fn adding_sheet(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.people.adding {
            return None;
        }
        let p = pal();
        let ipad = crate::platform::ipad_layout();
        let name = self.people.name.read(cx).value().trim().to_string();
        // The draft follows the name field, for its suggestions.
        if let Some(d) = self.adding_draft.as_mut() {
            if d.name != name {
                d.name = name.clone();
                self.people.suggestions.remove("");
            }
        }
        let draft = self.adding_draft.clone().unwrap_or_default();
        let suggestions = if name.is_empty() { vec![] } else { self.suggestions_for("") };
        let field = |label: &str, input: &Entity<InputState>| div().flex().flex_col().gap(px(4.)).px(px(18.)).py(px(12.)).child(div().text_size(px(12.5)).text_color(rgb(p.muted)).child(label.to_string())).child(div().text_size(px(17.)).child(Input::new(input).appearance(false)));
        let chips = draft.aliases.iter().enumerate().map(|(i, a)| {
            alias_chip(&format!("add-alias-{i}"), a).child(div().id(name_id("add-alias-x", i)).text_color(rgb(p.faint)).cursor_pointer().child(icon("x").size(px(11.))).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = this.adding_draft.as_mut() {
                    if i < d.aliases.len() {
                        d.aliases.remove(i);
                    }
                }
                cx.notify();
            })))
        });
        let typing = self.people.typing_alias;
        let add_chip: AnyElement = if typing {
            div().h(px(34.)).w(px(180.)).px(px(12.)).flex().items_center().rounded_full().border_1().border_color(rgb(p.accent)).bg(rgb(p.surface)).child(Input::new(&self.people.alias).appearance(false)).into_any_element()
        } else {
            div()
                .id("add-alias-add")
                .h(px(34.))
                .px(px(14.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded_full()
                .border_1()
                .border_dashed()
                .border_color(alpha(p.accent, 0.5))
                .text_color(rgb(p.accent))
                .text_size(px(14.))
                .cursor_pointer()
                .child(icon("plus").size(px(12.)))
                .child(t("add"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.people.typing_alias = true;
                    this.people.alias.update(cx, |s, cx| s.focus(window, cx));
                    cx.notify();
                }))
                .into_any_element()
        };
        let suggest_row = if suggestions.is_empty() {
            div().px(px(6.)).text_size(px(12.5)).text_color(rgb(p.muted)).child(if name.is_empty() { t("ppl-suggest-later").to_string() } else { t("ppl-suggest-none").to_string() })
        } else {
            div().flex().flex_wrap().items_center().gap(px(8.)).px(px(6.)).child(div().text_size(px(12.5)).text_color(rgb(p.muted)).child(t("ppl-heard-in-meetings"))).children(suggestions.into_iter().map(|(text, n)| {
                let t2 = text.clone();
                div()
                    .id(name_id("add-suggest", &text))
                    .h(px(30.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded_full()
                    .bg(alpha(p.warning, 0.12))
                    .text_size(px(13.5))
                    .cursor_pointer()
                    .child(icon("plus").size(px(11.)))
                    .child(text.clone())
                    .child(div().text_size(px(11.)).text_color(rgb(p.muted)).child(format!("{n}×")))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(d) = this.adding_draft.as_mut() {
                            d.aliases.push(Alias { text: t2.clone(), misheard: true });
                        }
                        this.people.suggestions.remove("");
                        cx.notify();
                    }))
            }))
        };
        let usable = self.voiceprints_usable();
        let has_voice = draft.voice.is_some();
        let voice = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .rounded(px(16.))
            .bg(rgb(p.chrome))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(div().size(px(40.)).rounded_full().flex().items_center().justify_center().bg(if has_voice { alpha(0x2f_9e_44, 0.14) } else { well() }).text_color(rgb(if has_voice { 0x2f_9e_44 } else { p.muted })).child(icon(if has_voice { "ipad/check" } else { "ipad/mic" }).size(px(18.))))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(div().text_size(px(15.5)).font_weight(FontWeight::SEMIBOLD).child(if has_voice { t("ppl-voiceprint-ready") } else { t("ppl-no-voiceprint") })).child(div().text_size(px(12.5)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.4)).child(if usable { ta!("ppl-record-hint", name = if name.is_empty() { "…".to_string() } else { name.clone() }) } else { t("vp-needs-spk").to_string() })))
                    .child(if usable {
                        super::sheet::pill_button("add-record", if has_voice { t("ppl-re-record") } else { t("ppl-record") }, true, Some("mic")).on_click(cx.listener(|this, _, _, cx| this.start_recorder(None, true, false, cx))).into_any_element()
                    } else {
                        super::sheet::pill_button("add-get-spk", &ta!("vp-download-size", size = super::voice_packs::mb(alcyo_models::voice::Pack::Spk.size())), true, Some("download")).on_click(cx.listener(|this, _, _, cx| this.packs_download(&[alcyo_models::voice::Pack::Spk], cx))).into_any_element()
                    }),
            )
            .child(div().flex().gap(px(8.)).text_size(px(12.)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.4)).child(div().pt(px(2.)).child(icon("ipad/lock").size(px(12.)))).child(div().flex_1().min_w_0().child(if ipad { t("ppl-privacy-ipad") } else { t("ppl-privacy-computer") })));
        let content = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().flex().justify_center().child(avatar(if name.is_empty() { "?" } else { &name }, 76.)))
            .child(div().flex().flex_col().rounded(px(16.)).bg(rgb(p.chrome)).child(field(t("ppl-name-field"), &self.people.name)).child(div().mx(px(18.)).h(px(1.)).bg(rgb(p.line))).child(field(t("ppl-note-field"), &self.people.note)))
            .child(super::sheet::label(t("ppl-also-called"), None))
            .child(div().flex().flex_wrap().gap(px(8.)).p(px(14.)).rounded(px(16.)).bg(rgb(p.chrome)).children(chips).child(add_chip))
            .child(suggest_row)
            .child(super::sheet::label(t("ppl-voice"), Some(div().text_size(px(10.5)).child(t("ppl-optional")).into_any_element())))
            .child(voice)
            .child(div().px(px(6.)).text_size(px(12.5)).text_color(rgb(p.muted)).child(t("ppl-or-later")));
        let enabled = !name.is_empty();
        Some(self.r8_sheet("add-person", t("ppl-new-person"), Some((t("add").to_string(), enabled, |this, window, cx| this.finish_adding(window, cx))), 610., Some(840.), content, |this, cx| {
            this.people.adding = false;
            this.adding_draft = None;
            this.people.recorder = None;
            cx.notify();
        }, cx))
    }

    // ---------- recording a voiceprint ----------

    /// Get ready to record someone's voice (`None`: the person being added), in a sheet of its own or in place.
    pub(super) fn start_recorder(&mut self, person: Option<String>, sheet: bool, adding: bool, cx: &mut Context<Self>) {
        if self.pipeline.listening() {
            self.info = Some(t("ppl-stop-listening-first").to_string());
            cx.notify();
            return;
        }
        self.people.recorder = Some(Recorder {
            person,
            sheet,
            state: RecState::Ready,
            samples: Arc::default(),
            level: Arc::new(AtomicU32::new(0)),
            stop: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            adding,
            result: Arc::default(),
            meter: vec![],
            failed: Arc::default(),
        });
        // In place it starts at once; the sheet waits for its button, so the text can be read first.
        if !sheet {
            self.record_now(cx);
        }
        cx.notify();
    }

    fn record_now(&mut self, cx: &mut Context<Self>) {
        let mut sources = self.sources();
        sources.listen = alcyo_audio::Listen::Microphone;
        let Some(r) = self.people.recorder.as_mut() else { return };
        r.state = RecState::Recording;
        r.started = Instant::now();
        r.stop.store(false, Ordering::Relaxed);
        r.samples.lock().unwrap_or_else(|e| e.into_inner()).clear();
        r.meter.clear();
        let (samples, level, stop) = (r.samples.clone(), r.level.clone(), r.stop.clone());
        let failed = r.failed.clone();
        // ALCYO_VOICEPRINT_WAV reads a recording in place of the microphone, in real time, for checking off-screen.
        let wav = std::env::var_os("ALCYO_VOICEPRINT_WAV").map(PathBuf::from);
        std::thread::spawn(move || {
            let (tx, rx) = std::sync::mpsc::channel::<Vec<f32>>();
            if let Some(wav) = wav {
                let keep = std::thread::spawn(move || {
                    while let Ok(piece) = rx.recv() {
                        store_level(&level, alcyo_audio::loudness(piece.iter().fold(0.0_f32, |m, x| m.max(x.abs()))));
                        samples.lock().unwrap_or_else(|e| e.into_inner()).extend(piece);
                    }
                });
                if let Ok(decoded) = alcyo_audio::file::decode(&wav) {
                    for piece in decoded.samples.chunks(alcyo_audio::SAMPLE_RATE as usize / 10) {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let _ = tx.send(piece.to_vec());
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                drop(tx);
                let _ = keep.join();
                return;
            }
            let keep = std::thread::spawn(move || {
                while let Ok(piece) = rx.recv() {
                    store_level(&level, alcyo_audio::loudness(piece.iter().fold(0.0_f32, |m, x| m.max(x.abs()))));
                    samples.lock().unwrap_or_else(|e| e.into_inner()).extend(piece);
                }
            });
            if let Err(e) = alcyo_audio::capture(&stop, &tx, &sources, |_| {}) {
                eprintln!("recording a voiceprint: {e:#}");
                *failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{e:#}"));
            }
            drop(tx);
            let _ = keep.join();
        });
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(80)).await;
            let more = this
                .update(cx, |this, cx| {
                    let Some(r) = this.people.recorder.as_mut() else { return false };
                    if r.state != RecState::Recording {
                        return false;
                    }
                    if let Some(e) = r.failed.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        // No microphone to record with: say so, and stay ready to try again.
                        r.state = RecState::Ready;
                        this.notice = Some(ta!("ppl-mic-failed", error = e));
                        cx.notify();
                        return false;
                    }
                    r.meter.push(read_level(&r.level));
                    if r.started.elapsed().as_secs_f64() >= folk::READ_SECONDS + 3.0 {
                        this.stop_recorder(cx);
                        return false;
                    }
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !more {
                break;
            }
        })
        .detach();
    }

    /// Stop recording, and check what was heard.
    pub(super) fn stop_recorder(&mut self, cx: &mut Context<Self>) {
        let models = self.models();
        let Some(r) = self.people.recorder.as_mut() else { return };
        r.stop.store(true, Ordering::Relaxed);
        r.state = RecState::Checking;
        let have = if r.adding { r.person.as_deref().and_then(|id| self.people.all.get(id)).and_then(|p| p.voice.clone()) } else { None };
        let (samples, result) = (r.samples.clone(), r.result.clone());
        let task = cx.background_executor().spawn(async move {
            // The microphone's last piece arrives after the stop.
            std::thread::sleep(Duration::from_millis(250));
            let heard = samples.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let measured = match alcyo_audio::file::Voiceprinter::load(models) {
                Some(printer) => printer.measure(&heard),
                None => alcyo_audio::file::measure_level(&heard),
            };
            let sample = folk::Sample { prints: measured.prints, seconds: measured.seconds, level_db: measured.level_db, envelope: measured.envelope };
            let got = folk::enrol(have.as_ref(), &sample, now_ms_ui()).map_err(|problems| (problems, sample));
            *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(got);
        });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(r) = this.people.recorder.as_mut() {
                    let good = matches!(&*r.result.lock().unwrap_or_else(|e| e.into_inner()), Some(Ok(_)));
                    r.state = if good { RecState::Good } else { RecState::Poor };
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Keep the voiceprint recorded, even one not good enough when asked to.
    pub(super) fn keep_recording(&mut self, anyway: bool, cx: &mut Context<Self>) {
        let Some(r) = self.people.recorder.take() else { return };
        let got = r.result.lock().unwrap_or_else(|e| e.into_inner()).take();
        let voice = match got {
            Some(Ok(v)) => Some(v),
            Some(Err((_, sample))) if anyway && !sample.prints.is_empty() => {
                let centroid = {
                    let mut sum = vec![0.0_f32; sample.prints[0].len()];
                    for p in &sample.prints {
                        for (s, x) in sum.iter_mut().zip(p) {
                            *s += x;
                        }
                    }
                    let len = sum.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
                    sum.iter().map(|x| x / len).collect()
                };
                Some(Voiceprint { centroid, samples: 1, seconds: sample.seconds, level_db: sample.level_db, spread: 0.0, recorded: now_ms_ui(), bars: folk::bars(&sample.envelope) })
            }
            _ => None,
        };
        if let Some(voice) = voice {
            match r.person.as_deref() {
                Some(id) => {
                    if let Some(p) = self.people.all.get_mut(id) {
                        p.voice = Some(voice);
                    }
                    let _ = self.people.save();
                }
                None => {
                    if let Some(d) = self.adding_draft.as_mut() {
                        d.voice = Some(voice);
                    }
                }
            }
        }
        cx.notify();
    }

    /// What recording shows: the text to read, the level, how far it is, and then how it went.
    fn recorder_body(&mut self, inline: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = pal();
        let Some(r) = self.people.recorder.as_ref() else { return div().into_any_element() };
        let state = r.state;
        let elapsed = r.started.elapsed().as_secs_f64();
        let ipad = crate::platform::ipad_layout();
        let meter = r.meter.clone();
        let problems: Vec<Problem> = match &*r.result.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(Err((p, _))) => p.clone(),
            _ => vec![],
        };
        let seconds = match &*r.result.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(Ok(v)) => v.seconds,
            Some(Err((_, s))) => s.seconds,
            None => elapsed,
        };
        let text = t("ppl-read-text").to_string();
        let progress = if state == RecState::Ready { 0.0 } else { (elapsed / folk::READ_SECONDS).clamp(0.0, 1.0) as f32 };
        let read_chars = if state == RecState::Recording { (text.chars().count() as f32 * progress) as usize } else if state == RecState::Ready { 0 } else { text.chars().count() };
        let (done, rest): (String, String) = (text.chars().take(read_chars).collect(), text.chars().skip(read_chars).collect());
        let mut out = div().flex().flex_col().gap(px(14.));
        if !inline {
            out = out
                .child(div().flex().items_center().gap(px(8.)).child(div().font_family(theme::MONO).text_size(px(10.5)).text_color(rgb(p.faint)).child(t("ppl-read-aloud").to_uppercase())).children((0..3).map(|i| div().w(px(26.)).h(px(3.)).rounded_full().bg(if (i as f32) < progress * 3.0 || state != RecState::Recording && state != RecState::Ready { rgb(p.text) } else { rgb(p.line) }))))
                .child(div().text_size(px(13.5)).text_color(rgb(p.muted)).child(if ipad { t("ppl-read-hint-ipad") } else { t("ppl-read-hint-computer") }));
        }
        out = out.child(
            div()
                .p(px(20.))
                .rounded(px(14.))
                .border_1()
                .border_color(rgb(p.line))
                .bg(rgb(p.surface))
                .text_size(px(if inline { 17. } else { 24. }))
                .line_height(gpui_kit::relative(1.5))
                .child(div().child(gpui_kit::StyledText::new(format!("{done}{rest}")).with_highlights(vec![(done.len()..done.len() + rest.len(), gpui_kit::HighlightStyle { color: Some(rgb(p.faint).into()), ..Default::default() })]))),
        );
        match state {
            RecState::Ready => {
                out = out.child(
                    div().flex().flex_col().items_center().gap(px(10.)).pt(px(10.)).child(div().id("rec-start").size(px(64.)).rounded_full().flex().items_center().justify_center().bg(rgb(p.recording)).cursor_pointer().child(div().size(px(24.)).rounded_full().bg(rgb(0xff_ff_ff))).on_click(cx.listener(|this, _, _, cx| this.record_now(cx)))).child(div().text_size(px(13.)).text_color(rgb(p.muted)).child(t("ppl-tap-then-read"))),
                );
            }
            RecState::Recording | RecState::Checking => {
                let bars: Vec<u8> = meter.iter().rev().take(48).rev().map(|v| (v * 100.0) as u8).collect();
                out = out
                    .child(div().flex().justify_center().child(bars_view(&bars, rgb(p.recording).into(), 44.)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(18.))
                            .child(div().font_family(theme::MONO).text_size(px(22.)).child(crate::import_audio::clock(elapsed)))
                            .child(div().id("rec-stop").size(px(64.)).rounded_full().flex().items_center().justify_center().bg(rgb(p.recording)).cursor_pointer().child(div().size(px(22.)).rounded(px(4.)).bg(rgb(0xff_ff_ff))).on_click(cx.listener(|this, _, _, cx| this.stop_recorder(cx))))
                            .child(div().font_family(theme::MONO).text_size(px(13.)).text_color(rgb(p.muted)).child(format!("/ {}", crate::import_audio::clock(folk::READ_SECONDS)))),
                    )
                    .child(div().h(px(5.)).rounded_full().bg(rgb(p.line)).child(div().h_full().rounded_full().bg(rgb(p.accent)).w(gpui_kit::relative(progress))));
            }
            RecState::Good => {
                out = out
                    .child(div().flex().items_center().gap(px(12.)).p(px(14.)).rounded(px(14.)).bg(alpha(0x2f_9e_44, 0.1)).child(div().text_color(rgb(0x2f_9e_44)).child(icon("ipad/check").size(px(18.)))).child(div().flex_1().flex().flex_col().child(div().font_weight(FontWeight::SEMIBOLD).child(t("ppl-voiceprint-ready"))).child(div().text_size(px(12.5)).text_color(rgb(p.muted)).child(ta!("ppl-recorded-now", s = seconds.round() as u64)))))
                    .child(div().flex().gap(px(10.)).child(super::sheet::pill_button("rec-again", t("ppl-record-again"), false, Some("refresh")).on_click(cx.listener(|this, _, _, cx| this.record_now(cx)))).child(super::sheet::pill_button("rec-save", t("ppl-save-voiceprint"), true, Some("check")).on_click(cx.listener(|this, _, _, cx| this.keep_recording(false, cx)))));
            }
            RecState::Poor => {
                let reasons: Vec<String> = problems
                    .iter()
                    .map(|pb| match pb {
                        Problem::TooShort => ta!("ppl-too-short", s = seconds.round() as u64),
                        Problem::TooQuiet => t("ppl-too-quiet-why").to_string(),
                        Problem::OtherVoices => t("ppl-others-why").to_string(),
                    })
                    .collect();
                out = out
                    .child(
                        div()
                            .flex()
                            .gap(px(12.))
                            .p(px(14.))
                            .rounded(px(14.))
                            .bg(alpha(p.warning, 0.12))
                            .child(div().pt(px(2.)).text_color(rgb(p.warning)).child(icon("info").size(px(18.))))
                            .child(div().flex_1().flex().flex_col().gap(px(4.)).child(div().font_weight(FontWeight::SEMIBOLD).child(t("ppl-not-good-enough"))).children(reasons.into_iter().map(|r| div().text_size(px(13.)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.4)).child(r)))),
                    )
                    .child(div().flex().gap(px(10.)).child(super::sheet::pill_button("rec-retry", t("ppl-record-again"), true, Some("refresh")).on_click(cx.listener(|this, _, _, cx| this.record_now(cx)))).child(super::sheet::pill_button("rec-anyway", t("ppl-keep-anyway"), false, None).on_click(cx.listener(|this, _, _, cx| this.keep_recording(true, cx)))));
            }
        }
        if inline {
            out = out.child(div().id("rec-cancel").text_size(px(13.5)).text_color(rgb(p.accent)).cursor_pointer().child(t("cancel")).on_click(cx.listener(|this, _, _, cx| {
                if let Some(r) = this.people.recorder.take() {
                    r.stop.store(true, Ordering::Relaxed);
                }
                cx.notify();
            })));
        }
        out.into_any_element()
    }

    /// The first recording of someone's voice, in a sheet of its own.
    pub(super) fn recorder_sheet(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.people.recorder.as_ref().is_some_and(|r| r.sheet) {
            return None;
        }
        let r = self.people.recorder.as_ref()?;
        let who = match r.person.as_deref() {
            Some(id) => self.people.all.get(id).map(|p| p.name.clone()).unwrap_or_default(),
            None => self.people.name.read(cx).value().trim().to_string(),
        };
        let good = r.state == RecState::Good;
        let body = div().child(self.recorder_body(false, cx));
        Some(self.r8_sheet("voice", &ta!("ppl-voice-of", name = who), Some((t("save").to_string(), good, |this, _, cx| this.keep_recording(false, cx))), 610., Some(750.), body, |this, cx| {
            if let Some(r) = this.people.recorder.take() {
                r.stop.store(true, Ordering::Relaxed);
            }
            cx.notify();
        }, cx))
    }

    /// Asking before a voiceprint, or a person, goes.
    pub(super) fn people_confirm(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = pal();
        let (id, whole) = match (&self.people.deleting, &self.people.removing) {
            (Some(id), _) => (id.clone(), false),
            (_, Some(id)) => (id.clone(), true),
            _ => return None,
        };
        let name = self.people.all.get(&id).map(|p| p.name.clone()).unwrap_or_default();
        let content = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().text_size(px(14.)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.45)).child(if whole { t("ppl-delete-person-hint") } else { t("ppl-delete-voice-hint") }))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(10.))
                    .child(super::ipad_dialogs::pill("ppl-confirm-cancel", t("cancel"), Look::Plain, None).on_click(cx.listener(|this, _, _, cx| {
                        this.people.deleting = None;
                        this.people.removing = None;
                        cx.notify();
                    })))
                    .child(super::ipad_dialogs::pill("ppl-confirm-delete", t("delete"), Look::Ending, None).on_click(cx.listener(move |this, _, _, cx| {
                        if whole {
                            this.people.all.remove(&id);
                            this.people.open = None;
                        } else if let Some(p) = this.people.all.get_mut(&id) {
                            p.voice = None;
                        }
                        let _ = this.people.save();
                        this.people.deleting = None;
                        this.people.removing = None;
                        this.refresh_people();
                        cx.notify();
                    }))),
            );
        let title = if whole { ta!("ppl-delete-person-q", name = name) } else { ta!("ppl-delete-voice-q", name = name) };
        Some(self.r8_card("ppl-confirm", &title, 440., content, |this, cx| {
            this.people.deleting = None;
            this.people.removing = None;
            cx.notify();
        }, cx))
    }

    // ---------- saving a meeting's speaker as a person ----------

    pub(super) fn ask_save_as(&mut self, speaker: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.people.save_as = Some(speaker.to_string());
        self.people.save_into = None;
        let guess = if speaker.chars().count() <= 2 && speaker.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) { String::new() } else { speaker.to_string() };
        self.people.name.update(cx, |s, cx| {
            s.set_value(guess, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    /// Save the speaker: a new person, or a voice added to someone saved; this meeting's lines and board follow.
    fn finish_save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(speaker) = self.people.save_as.take() else { return };
        let (print, n) = self.live.voice_of(&speaker).unwrap_or_default();
        let lines = self.live.speaker_impact(&speaker).0;
        let voice = (!print.is_empty()).then(|| Voiceprint {
            centroid: print.iter().map(|x| *x as f32).collect(),
            samples: n.max(1),
            // About four seconds a line, as people speak.
            seconds: (lines as f64 * 4.0).min(600.0),
            level_db: -24.0,
            spread: 0.6,
            recorded: now_ms_ui(),
            bars: vec![],
        });
        let id = match self.people.save_into.take() {
            Some(id) => {
                if let Some(p) = self.people.all.get_mut(&id) {
                    if let (Some(old), Some(new)) = (p.voice.clone(), voice.clone()) {
                        let joined: Vec<f32> = old.centroid.iter().zip(&new.centroid).map(|(a, b)| a + b).collect();
                        let len = joined.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
                        p.voice = Some(Voiceprint { centroid: joined.iter().map(|x| x / len).collect(), samples: old.samples + 1, seconds: old.seconds + new.seconds, ..old });
                    } else if p.voice.is_none() {
                        p.voice = voice;
                    }
                }
                id
            }
            None => {
                let name = self.people.name.read(cx).value().trim().to_string();
                if name.is_empty() {
                    return;
                }
                let mut person = Person { name, voice, ..Default::default() };
                // A name this meeting wrote for them, as recognition heard it, is how they may be misheard.
                if speaker != person.name && !(speaker.chars().count() <= 2 && speaker.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())) {
                    person.aliases.push(Alias { text: speaker.clone(), misheard: true });
                }
                self.people.all.add(person, now_ms_ui())
            }
        };
        let Some(person) = self.people.all.get(&id).cloned() else { return };
        let _ = self.people.save();
        // This meeting: the speaker takes the name, counts as recognised, and its lines write the name the person's way.
        if speaker != person.name {
            self.rename_speaker_to(&speaker, &person.name, window, cx);
        }
        self.live.add_recognised(&person.name);
        let mut ticked = self.live.people();
        if !ticked.contains(&id) {
            ticked.push(id.clone());
            self.live.set_people(&ticked);
        }
        self.correct_meeting_names(&person);
        self.people.suggestions.clear();
        self.refresh_people();
        cx.notify();
    }

    /// Write a person's names their way in every line of this meeting, each as an edit that can be undone.
    fn correct_meeting_names(&mut self, person: &Person) {
        let fixes: Vec<(usize, String, serde_json::Value)> = alcyo_meetings::shown(&self.live.lines)
            .filter(|(_, l)| alcyo_meetings::edit::editable(l))
            .filter_map(|(i, l)| {
                let (text, fixes) = folk::rewrite(l["text"].as_str()?, &[person])?;
                let names: Vec<serde_json::Value> = fixes.iter().map(|f| serde_json::json!({ "heard": f.heard, "name": f.name, "misheard": f.misheard })).collect();
                Some((i, text, serde_json::Value::from(names)))
            })
            .collect();
        for (i, text, names) in fixes {
            self.live.correct_names(i, &text, names);
        }
    }

    /// Save a meeting's speaker as a person: their name, and the voice from this meeting.
    pub(super) fn save_as_sheet(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let speaker = self.people.save_as.clone()?;
        let p = pal();
        let (_, n) = self.live.voice_of(&speaker).unwrap_or_default();
        let lines = self.live.speaker_impact(&speaker).0;
        let shown = if speaker.chars().count() <= 2 && speaker.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) { ta!("speaker-letter", name = speaker.clone()) } else { speaker.clone() };
        let name = self.people.name.read(cx).value().trim().to_string();
        let into = self.people.save_into.clone();
        let others: Vec<Person> = self.people.all.people.clone();
        let fact = |label: &str, value: String| div().flex_1().flex().flex_col().gap(px(2.)).px(px(12.)).py(px(8.)).rounded(px(12.)).bg(rgb(p.surface)).child(div().text_size(px(12.)).text_color(rgb(p.muted)).child(label.to_string())).child(div().text_size(px(14.)).child(value));
        let content = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().flex().justify_center().child(avatar(if name.is_empty() { &shown } else { &name }, 70.)))
            .child(div().flex().flex_col().gap(px(4.)).px(px(18.)).py(px(12.)).rounded(px(16.)).bg(rgb(p.chrome)).child(div().text_size(px(12.5)).text_color(rgb(p.muted)).child(t("ppl-name-field"))).child(div().text_size(px(17.)).child(Input::new(&self.people.name).appearance(false))))
            .when(!others.is_empty(), |d| {
                d.child(div().px(px(6.)).text_size(px(12.5)).text_color(rgb(p.muted)).child(t("ppl-or-add-voice"))).child(div().flex().flex_wrap().gap(px(8.)).children(others.iter().map(|o| {
                    let id = o.id.clone();
                    let on = into.as_deref() == Some(o.id.as_str());
                    div()
                        .id(name_id("save-into", &o.id))
                        .h(px(34.))
                        .pl(px(4.))
                        .pr(px(12.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded_full()
                        .border_1()
                        .border_color(if on { rgb(p.accent) } else { rgb(p.line) })
                        .when(on, |d| d.bg(alpha(p.accent, 0.08)))
                        .cursor_pointer()
                        .child(avatar(&o.name, 26.))
                        .child(div().text_size(px(13.5)).child(o.name.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.people.save_into = if this.people.save_into.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) };
                            cx.notify();
                        }))
                })))
            })
            .child(super::sheet::label(t("ppl-voice-from-meeting"), None))
            .child(div().flex().flex_col().gap(px(10.)).p(px(16.)).rounded(px(16.)).bg(rgb(p.chrome)).child(div().flex().gap(px(10.)).child(fact(t("ppl-taken-from"), ta!("ppl-lines-of", n = lines, name = shown.clone()))).child(fact(t("ppl-clean-speech"), ta!("ppl-sentences", n = n as usize))).child(fact(t("ppl-overlap"), t("ppl-left-out").to_string()))))
            .child(div().px(px(6.)).text_size(px(12.5)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.4)).child(ta!("ppl-save-fixes", name = if name.is_empty() { "…".to_string() } else { name.clone() }, n = lines)));
        let enabled = !name.is_empty() || into.is_some();
        Some(self.r8_sheet("save-as", &ta!("ppl-who-is", name = shown), Some((t("save").to_string(), enabled, |this, window, cx| this.finish_save_as(window, cx))), 600., None, content, |this, cx| {
            this.people.save_as = None;
            cx.notify();
        }, cx))
    }

    // ---------- in a meeting ----------

    /// What the transcript says under a line whose names were put right: "heard as 李想", or an alias.
    pub(super) fn names_note(&self, line: &serde_json::Value) -> Option<AnyElement> {
        let names = line["names"].as_array().filter(|n| !n.is_empty())?;
        let p = pal();
        let parts: Vec<String> = names
            .iter()
            .filter_map(|n| {
                let (heard, name) = (n["heard"].as_str()?, n["name"].as_str()?);
                Some(if n["misheard"].as_bool().unwrap_or(false) { ta!("ppl-heard-as", heard = heard.to_string()) } else { ta!("ppl-said-alias", heard = heard.to_string(), name = name.to_string()) })
            })
            .collect();
        Some(div().flex().items_center().gap(px(5.)).mt(px(3.)).text_size(px(12.)).text_color(rgb(p.faint)).child(icon("ipad/sparkle").size(px(11.))).child(parts.join(" · ")).into_any_element())
    }

    /// Whether a speaker of this meeting is a saved person recognised by voice.
    pub(super) fn recognised_here(&self, name: &str) -> bool {
        self.live.recognised().iter().any(|n| n == name)
    }

    /// People ticked for this meeting who have not spoken yet.
    pub(super) fn expected_not_heard(&self) -> Vec<Person> {
        let speakers = self.live.speakers();
        self.live.people().iter().filter_map(|id| self.people.all.get(id)).filter(|p| !speakers.contains(&p.name)).cloned().collect()
    }

    /// Everything of the people's that goes over the window.
    pub(super) fn people_overlays(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![];
        out.extend(self.who_dialog(cx));
        out.extend(self.adding_sheet(cx));
        out.extend(self.save_as_sheet(cx));
        out.extend(self.recorder_sheet(cx));
        out.extend(self.people_confirm(cx));
        out
    }
}

/// A chip for another name: misheard ones outlined in the warning colour and marked.
fn alias_chip(id: &str, alias: &Alias) -> gpui_kit::Stateful<gpui_kit::Div> {
    let p = pal();
    div()
        .id(ElementId::Name(id.to_string().into()))
        .h(px(34.))
        .pl(px(12.))
        .pr(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded_full()
        .bg(rgb(p.surface))
        .border_1()
        .border_color(if alias.misheard { alpha(p.warning, 0.6) } else { rgb(p.line).into() })
        .text_size(px(14.))
        .child(alias.text.clone())
        .when(alias.misheard, |d| d.child(div().font_family(theme::MONO).text_size(px(9.5)).text_color(rgb(p.muted)).child(t("ppl-heard-tag").to_uppercase())))
}

/// A row of bars, each from 0 to 100, as the picture of a voice.
pub(super) fn bars_view(bars: &[u8], color: Hsla, h: f32) -> gpui_kit::Div {
    div().h(px(h)).flex().items_center().gap(px(2.)).children(bars.iter().map(move |b| div().w(px(3.)).rounded_full().bg(color).h(px((f32::from(*b) / 100.0 * h).max(3.0)))))
}

/// When a voice was recorded, said briefly: today, yesterday, or how many days ago.
fn when_short(ms: u64) -> String {
    let days = now_ms_ui().saturating_sub(ms) / 86_400_000;
    match days {
        0 => t("ppl-today").to_string(),
        1 => t("ppl-yesterday").to_string(),
        n => ta!("ppl-days-ago", n = n),
    }
}

pub(super) fn now_ms_ui() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

impl Workbench {
    /// Settings › People on the desktop: the list at the left, the person chosen at the right.
    pub(super) fn desktop_people(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal();
        if self.people.all.people.is_empty() {
            return div().pt(px(20.)).flex().flex_col().gap(px(14.)).children(self.people_list(cx)).into_any_element();
        }
        // The first person is shown until another is chosen; the choice itself stays the iPad's, which pushes a page.
        let id = self.people.open.clone().filter(|id| self.people.all.get(id).is_some()).or_else(|| self.people.all.people.first().map(|p| p.id.clone())).unwrap_or_default();
        let list = self.people_list(cx);
        let page = self.person_page(&id, cx);
        div()
            .pt(px(20.))
            .flex()
            .gap(px(28.))
            .child(div().w(px(340.)).flex_none().flex().flex_col().gap(px(14.)).children(list))
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(14.)).pl(px(28.)).border_l_1().border_color(rgb(p.line)).children(page))
            .into_any_element()
    }
}
