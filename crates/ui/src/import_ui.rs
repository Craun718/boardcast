//! A new meeting from a recording (round 8, feature 3), as the design demo in promo/mockup/round8 shows it: the
//! recordings chosen, a form for who is in them, the languages and what to do with the board, then the import:
//! a progress card on the board and lines filling the transcript, or a fast replay drawing the board as it goes,
//! which ends as the meeting's normal replay. The hearing itself is in import_audio.rs.

use crate::import_audio::{self as imp, Mode, Pace, Running, Said as Heard};
use super::ipad_dialogs::{well, Look};
use super::people_ui::{avatar, now_ms_ui};
use super::*;
use alcyo_agent::people as folk;
use alcyo_audio::Sentence;
use alcyo_models::voice::Pack;
use gpui_kit::{AnyElement, BoxShadow, ElementId, FontWeight};
use std::collections::VecDeque;

fn alpha(color: u32, a: f32) -> Hsla {
    let mut c: Hsla = rgb(color).into();
    c.a = a;
    c
}

fn name_id(prefix: &str, part: impl std::fmt::Display) -> ElementId {
    ElementId::Name(format!("{prefix}-{part}").into())
}

/// A recording chosen to import.
#[derive(Clone, Debug)]
pub(super) struct Recording {
    pub(super) path: PathBuf,
    pub(super) name: String,
    pub(super) seconds: f64,
    pub(super) bytes: u64,
    pub(super) on: bool,
}

/// The languages a recording may be in, with the voice pack that hears each.
pub(super) const LANGUAGES: [(&str, &str, Pack); 4] = [("zh", "中文", Pack::Zh), ("en", "English", Pack::En), ("ja", "日本語", Pack::Ja), ("ko", "한국어", Pack::Zh)];

/// The form before an import.
pub(super) struct Form {
    pub(super) files: Vec<Recording>,
    pub(super) ticked: Vec<String>,
    pub(super) exact: bool,
    pub(super) others: usize,
    pub(super) languages: Vec<&'static str>,
    pub(super) mode: Mode,
    /// Several recordings as one meeting, one after another.
    pub(super) join: bool,
}

/// A sentence heard, or a line kept from before, waiting for the replay to reach it.
pub(super) enum Item {
    Heard(Sentence),
    /// A line already in the meeting, by its place, at this many seconds in, to be drawn.
    Kept(usize, f64),
    /// A stretch that could not be heard, from and to, in seconds.
    Gap(f64, f64),
    /// Where the next of several recordings joined into one meeting begins: its number, name, and seconds in.
    Part(usize, String, f64),
}

impl Item {
    fn start(&self) -> f64 {
        match self {
            Self::Heard(s) => s.start,
            Self::Kept(_, at) => *at,
            Self::Gap(at, _) => *at,
            Self::Part(_, _, at) => *at,
        }
    }
}

/// One meeting being imported.
pub(super) struct Job {
    pub(super) meeting: String,
    pub(super) title: String,
    pub(super) file: String,
    pub(super) mode: Mode,
    /// When its sound starts, in ms since the epoch: its own timeline.
    pub(super) t0: u64,
    pub(super) seconds: f64,
    /// Heard so far, in seconds.
    pub(super) heard: f64,
    pub(super) heard_all: bool,
    pub(super) running: Option<Running>,
    pub(super) pending: VecDeque<Item>,
    /// Where the importing replay is, in seconds.
    pub(super) playhead: f64,
    pub(super) playing: bool,
    pub(super) pace: Pace,
    pub(super) lines: usize,
    pub(super) error: Option<String>,
    pub(super) missing: Vec<(f64, f64)>,
    /// Slots of the diarization model, by name, for this recording.
    slots: HashMap<usize, String>,
    started: Instant,
    last_tick: Instant,
    /// The recordings, for trying a stretch again.
    parts: Vec<(PathBuf, f64)>,
    /// Whose turn it is to run: jobs wait for the one before.
    pub(super) queued: bool,
    /// The language heard, as the card names it.
    pub(super) language: String,
    speech: crate::pipeline::Speech,
}

#[derive(Default)]
pub(super) struct ImportUi {
    pub(super) form: Option<Form>,
    pub(super) jobs: Vec<Job>,
    /// A finished import said over the meetings page.
    pub(super) toast: Option<(String, String, Instant)>,
}

impl Job {
    pub(super) fn percent(&self) -> u32 {
        let done = if self.mode == Mode::DrawWhileImporting { self.playhead.min(self.heard) } else { self.heard };
        ((done / self.seconds.max(1.0)) * 100.0).clamp(0.0, 100.0) as u32
    }

    fn rate(&self) -> f64 {
        let secs = self.started.elapsed().as_secs_f64().max(0.5);
        self.heard / secs
    }

    /// Seconds left, about.
    pub(super) fn left(&self) -> f64 {
        let hear_left = (self.seconds - self.heard) / self.rate().max(0.5);
        if self.mode == Mode::DrawWhileImporting {
            hear_left.max((self.seconds - self.playhead) / self.pace.effective.max(1.0))
        } else {
            hear_left
        }
    }

    pub(super) fn done(&self) -> bool {
        self.heard_all && self.pending.is_empty()
    }
}

fn mb_of(bytes: u64) -> String {
    format!("{:.0} MB", (bytes as f64 / 1_000_000.0).max(1.0))
}

impl Workbench {
    /// Choose recordings to import: audio only, several at once.
    pub(super) fn pick_recordings(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: true, directories: false, multiple: true, prompt: None });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = answer.await else { return };
            let _ = this.update(cx, |this, cx| this.import_recordings(&paths, cx));
        })
        .detach();
    }

    /// Recordings to import, from the picker or dropped on the window: the form for them.
    pub(super) fn import_recordings(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let mut files: Vec<Recording> = self.imports.form.take().map(|f| f.files).unwrap_or_default();
        for path in paths.iter().filter(|p| alcyo_audio::file::is_audio(p)) {
            if files.iter().any(|f| &f.path == path) {
                continue;
            }
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let seconds = alcyo_audio::file::duration(path).unwrap_or(0.0);
            let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            files.push(Recording { path: path.clone(), name, seconds, bytes, on: true });
        }
        if files.is_empty() {
            self.notice = Some(t("imp-audio-only").to_string());
            cx.notify();
            return;
        }
        let language = self.form.saved.speech_language.clone();
        let mut languages: Vec<&'static str> = match language.as_str() {
            l if l.starts_with("zh") => vec!["zh", "en"],
            l if l.starts_with("ja") => vec!["ja"],
            l if l.starts_with("en") => vec!["en"],
            _ => vec!["zh", "en"],
        };
        languages.retain(|l| LANGUAGES.iter().any(|(id, ..)| id == l));
        let mode = if self.needs_model { Mode::DrawLater } else { Mode::DrawWhileImporting };
        self.imports.form = Some(Form { files, ticked: vec![], exact: false, others: 1, languages, mode, join: false });
        self.panel = if self.panel == Panel::Import { Panel::Library } else { self.panel };
        cx.notify();
    }

    fn hearing_speed(&self) -> f64 {
        if self.form.saved.system_speech || !self.packs.hears() { imp::APPLE_SPEED } else { imp::PACK_SPEED }
    }

    fn uses_apple(&self) -> bool {
        self.form.saved.system_speech || !self.packs.hears()
    }

    /// The import form: recordings, who is in them, languages, and the board.
    pub(super) fn import_form(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Without a board model only the transcript can be imported now.
        let no_model = self.needs_model;
        if let Some(form) = self.imports.form.as_mut().filter(|f| no_model && f.mode != Mode::TranscriptOnly) {
            form.mode = Mode::TranscriptOnly;
        }
        let form = self.imports.form.as_ref()?;
        let p = pal();
        let chosen: Vec<&Recording> = form.files.iter().filter(|f| f.on).collect();
        let total: f64 = chosen.iter().map(|f| f.seconds).sum();
        let speed = imp::DEFAULT_SPEED;
        let hearing = self.hearing_speed();
        let mins = |secs: f64| ((secs / 60.0).ceil() as u64).max(1);
        let rows: Vec<AnyElement> = form
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let on = f.on;
                div()
                    .id(name_id("imp-file", i))
                    .min_h(px(60.))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .px(px(16.))
                    .cursor_pointer()
                    .child(super::sheet::radio(on, 22.))
                    .child(div().size(px(36.)).rounded(px(10.)).flex().items_center().justify_center().bg(alpha(p.accent, 0.12)).text_color(rgb(p.accent)).child(icon("ipad/waveform").size(px(17.))))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(div().text_size(px(15.)).truncate().child(f.name.clone())).child(div().font_family(theme::MONO).text_size(px(12.)).text_color(rgb(p.muted)).child(format!("{} · {}", imp::clock(f.seconds), mb_of(f.bytes)))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(form) = this.imports.form.as_mut() {
                            if let Some(f) = form.files.get_mut(i) {
                                f.on = !f.on;
                            }
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .chain(std::iter::once(
                div()
                    .id("imp-add-files")
                    .min_h(px(48.))
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .px(px(16.))
                    .text_color(rgb(p.accent))
                    .cursor_pointer()
                    .child(div().w(px(22.)).flex().justify_center().child(icon("plus").size(px(15.))))
                    .child(t("imp-add-recordings"))
                    .on_click(cx.listener(|this, _, window, cx| this.pick_recordings(window, cx)))
                    .into_any_element(),
            ))
            .collect();
        let several = chosen.len() > 1;
        let join = form.join;
        let join_row = several.then(|| {
            let n = chosen.len();
            div()
                .flex()
                .gap(px(8.))
                .child(super::sheet::pill_button("imp-separate", &ta!("imp-n-meetings", n = n), !join, if !join { Some("check") } else { None }).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(f) = this.imports.form.as_mut() {
                        f.join = false;
                    }
                    cx.notify();
                })))
                .child(super::sheet::pill_button("imp-join", t("imp-join-one"), join, if join { Some("check") } else { None }).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(f) = this.imports.form.as_mut() {
                        f.join = true;
                    }
                    cx.notify();
                })))
        });
        let people: Vec<folk::Person> = self.people.all.people.clone();
        let chips = people.iter().map(|person| {
            let on = form.ticked.contains(&person.id);
            let id = person.id.clone();
            div()
                .id(name_id("imp-who", &person.id))
                .h(px(38.))
                .pl(px(5.))
                .pr(px(14.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded_full()
                .border_1()
                .border_color(if on { rgb(p.accent) } else { gpui_kit::transparent_black().into() })
                .bg(if on { alpha(p.accent, 0.08) } else { well() })
                .cursor_pointer()
                .child(avatar(&person.name, 28.))
                .child(div().text_size(px(14.5)).child(person.name.clone()))
                .when(on, |d| d.child(div().text_color(rgb(p.accent)).child(icon("ipad/check").size(px(12.)))))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(f) = this.imports.form.as_mut() {
                        if let Some(i) = f.ticked.iter().position(|x| *x == id) {
                            f.ticked.remove(i);
                        } else {
                            f.ticked.push(id.clone());
                        }
                    }
                    cx.notify();
                }))
        });
        let exact = form.exact;
        let others = form.others;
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
                .when(on, |d| d.bg(rgb(if theme::is_dark() { 0x5a_5a_5e } else { p.surface })).font_weight(FontWeight::MEDIUM))
                .child(text.to_string())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(f) = this.imports.form.as_mut() {
                        f.exact = exact_now;
                    }
                    cx.notify();
                }))
        };
        let others_row = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().flex_1().text_size(px(15.)).child(t("ppl-others-not-saved")))
            .child(div().flex().p(px(2.)).gap(px(2.)).rounded(px(11.)).bg(well()).child(seg("imp-auto", t("ppl-auto"), !exact, false)).child(seg("imp-exact", t("ppl-exactly"), exact, true)))
            .when(exact, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(38.))
                        .rounded(px(12.))
                        .bg(well())
                        .child(div().id("imp-less").w(px(40.)).h_full().flex().items_center().justify_center().cursor_pointer().child(icon("minus").size(px(14.))).on_click(cx.listener(|this, _, _, cx| {
                            if let Some(f) = this.imports.form.as_mut() {
                                f.others = f.others.saturating_sub(1);
                            }
                            cx.notify();
                        })))
                        .child(div().w(px(34.)).text_center().font_weight(FontWeight::SEMIBOLD).child(others.to_string()))
                        .child(div().id("imp-more").w(px(40.)).h_full().flex().items_center().justify_center().cursor_pointer().child(icon("plus").size(px(14.))).on_click(cx.listener(|this, _, _, cx| {
                            if let Some(f) = this.imports.form.as_mut() {
                                f.others = (f.others + 1).min(8);
                            }
                            cx.notify();
                        }))),
                )
            });
        let langs = LANGUAGES.iter().map(|(id, label, pack)| {
            let on = form.languages.contains(id);
            let here = self.packs.usable(*pack) || (*id == "en" && self.packs.usable(Pack::Zh));
            let id_s: &'static str = id;
            let pack = *pack;
            div()
                .id(name_id("imp-lang", id))
                .h(px(38.))
                .px(px(14.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded_full()
                .border_1()
                .border_color(if on { rgb(p.accent) } else { gpui_kit::transparent_black().into() })
                .bg(if on { alpha(p.accent, 0.08) } else { well() })
                .cursor_pointer()
                .when(on, |d| d.child(icon("ipad/check").size(px(12.))))
                .child(div().text_size(px(15.)).child(label.to_string()))
                .when(!here && !self.uses_apple(), |d| d.child(div().flex().items_center().gap(px(4.)).text_color(rgb(p.accent)).child(icon("download").size(px(12.))).child(div().font_family(theme::MONO).text_size(px(11.)).text_color(rgb(p.muted)).child(super::voice_packs::mb(pack.size())))))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let here = this.packs.usable(pack) || (id_s == "en" && this.packs.usable(Pack::Zh));
                    if let Some(f) = this.imports.form.as_mut() {
                        if let Some(i) = f.languages.iter().position(|l| *l == id_s) {
                            f.languages.remove(i);
                        } else {
                            f.languages.push(id_s);
                        }
                    }
                    if !here && !this.uses_apple() {
                        this.packs_download(&[pack], cx);
                    }
                    cx.notify();
                }))
        });
        let apple_note = self.uses_apple().then(|| div().px(px(6.)).text_size(px(12.5)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.4)).child(t("imp-apple-note")));
        let mode = form.mode;
        let remote = self.form.saved.enabled;
        let lines = imp::lines_in(total);
        let mode_card = |m: Mode, title: &str, hint: &str, time: String, greyed: bool| {
            let on = mode == m;
            div()
                .id(name_id("imp-mode", m.name()))
                .flex()
                .gap(px(14.))
                .p(px(16.))
                .rounded(px(16.))
                .border(px(if on { 2. } else { 1. }))
                .border_color(if on { rgb(p.accent) } else { rgb(p.line) })
                .bg(if on { alpha(p.accent, 0.05) } else { well() })
                .when(greyed, |d| d.opacity(0.45))
                .when(!greyed, |d| d.cursor_pointer())
                .child(div().pt(px(2.)).child(super::sheet::radio(on, 20.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(div().flex().justify_between().gap(px(8.)).child(div().text_size(px(15.5)).font_weight(FontWeight::SEMIBOLD).child(title.to_string())).child(div().font_family(theme::MONO).text_size(px(11.5)).text_color(rgb(p.muted)).child(time)))
                        .child(div().text_size(px(12.5)).text_color(rgb(p.muted)).line_height(gpui_kit::relative(1.4)).child(hint.to_string())),
                )
                .when(!greyed, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(f) = this.imports.form.as_mut() {
                            f.mode = m;
                        }
                        cx.notify();
                    }))
                })
        };
        let draw_time = ta!("imp-done-in", min = mins(imp::estimate(total, Mode::DrawWhileImporting, speed, hearing)), speed = speed as u64);
        let hear_time = ta!("imp-transcript-in", min = mins(imp::estimate(total, Mode::DrawLater, speed, hearing)));
        let only_time = ta!("imp-done-in-plain", min = mins(imp::estimate(total, Mode::TranscriptOnly, speed, hearing)));
        let cost = (remote && !no_model && mode == Mode::DrawWhileImporting).then(|| div().px(px(6.)).text_size(px(12.5)).text_color(rgb(p.muted)).child(ta!("imp-cost", lines = lines, tokens = format!("{:.1}", lines as f64 * imp::TOKENS_PER_LINE / 1_000_000.0))));
        let no_model_note = no_model.then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(6.))
                .text_size(px(12.5))
                .text_color(rgb(p.muted))
                .child(t("imp-no-model"))
                .child(div().id("imp-model-link").text_color(rgb(p.accent)).cursor_pointer().child(t("imp-set-up-model")).on_click(cx.listener(|this, _, _, cx| {
                    this.imports.form = None;
                    this.settings_tab = SettingsTab::Model;
                    if this.panel != Panel::Settings {
                        this.toggle_panel(Panel::Settings, cx);
                    }
                    cx.notify();
                })))
        });
        let summary = {
            let title = chosen.first().map(|f| imp::title_of(&f.name)).unwrap_or_default();
            let how = match mode {
                Mode::DrawWhileImporting => ta!("imp-sum-draw", speed = speed as u64, min = mins(imp::estimate(total, mode, speed, hearing))),
                _ => ta!("imp-sum-plain", min = mins(imp::estimate(total, mode, speed, hearing))),
            };
            if several && !join { ta!("imp-sum-several", n = chosen.len(), total = imp::clock(total), how = how) } else { format!("{title} · {} · {how}", imp::clock(total)) }
        };
        let can = !chosen.is_empty() && !form.languages.is_empty();
        let content = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(super::sheet::label(t("imp-recordings"), Some(div().text_size(px(10.5)).child(ta!("imp-in-all", total = imp::clock(total))).into_any_element())))
            .child(super::sheet::group(rows))
            .when_some(join_row, |d, r| d.child(r))
            .child(super::sheet::label(t("imp-whos-in-it"), Some(div().id("imp-people-link").text_size(px(12.5)).text_color(rgb(p.accent)).cursor_pointer().child(t("imp-add-people-settings")).on_click(cx.listener(|this, _, _, cx| {
                this.imports.form = None;
                this.open_people_settings(None, cx);
            })).into_any_element())))
            .child(div().flex().flex_wrap().gap(px(8.)).children(chips))
            .child(others_row)
            .child(super::sheet::label(t("imp-languages"), Some(div().text_size(px(10.5)).child(if self.uses_apple() { t("imp-from-apple") } else { t("imp-from-packs") }).into_any_element())))
            .child(div().flex().flex_wrap().gap(px(8.)).children(langs))
            .when_some(apple_note, |d, n| d.child(n))
            .child(super::sheet::label(t("imp-the-board"), None))
            .child(mode_card(Mode::DrawWhileImporting, t("imp-draw-while"), t("imp-draw-while-hint"), draw_time, no_model))
            .child(mode_card(Mode::DrawLater, t("imp-draw-later"), t("imp-draw-later-hint"), hear_time, no_model))
            .child(mode_card(Mode::TranscriptOnly, t("imp-transcript-only"), t("imp-transcript-only-hint"), only_time, false))
            .when_some(no_model_note, |d, n| d.child(n))
            .when_some(cost, |d, c| d.child(c))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(rgb(p.line))
                    .child(div().flex_1().min_w_0().text_size(px(13.5)).text_color(rgb(p.muted)).child(summary))
                    .child(super::ipad_dialogs::pill("imp-go", t("import"), Look::Main, Some("ipad/import")).when(!can, |d| d.opacity(0.4)).when(can, |d| d.on_click(cx.listener(|this, _, window, cx| this.begin_import(window, cx))))),
            );
        Some(self.r8_sheet("import-form", t("imp-title"), Some((t("import").to_string(), can, |this, window, cx| this.begin_import(window, cx))), 640., Some(960.), content, |this, cx| {
            this.imports.form = None;
            cx.notify();
        }, cx))
    }

    /// Import what the form says: a meeting for each recording, or one for them all.
    pub(super) fn begin_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.imports.form.take() else { return };
        let Some(store) = self.store.clone() else { return };
        let chosen: Vec<Recording> = form.files.into_iter().filter(|f| f.on).collect();
        let named: Vec<(String, f64)> = chosen.iter().map(|f| (f.name.clone(), f.seconds)).collect();
        let plans = imp::plan(&named, form.join);
        let language = match form.languages.as_slice() {
            [one] => match *one {
                "zh" => "zh-CN",
                "en" => "en-US",
                "ja" => "ja-JP",
                "ko" => "ko-KR",
                _ => "auto",
            },
            _ => "auto",
        }
        .to_string();
        let language_label = form.languages.iter().filter_map(|l| LANGUAGES.iter().find(|(id, ..)| id == l).map(|(_, label, _)| label.to_string())).collect::<Vec<_>>().join(" + ");
        let speech = crate::pipeline::Speech { helper: self.speech_helper.clone(), system: self.form.saved.system_speech, language };
        let mode = if self.needs_model && form.mode != Mode::TranscriptOnly { Mode::DrawLater } else { form.mode };
        let total = form.ticked.len() + form.others;
        let mut first = None;
        let n = plans.len();
        for (k, plan) in plans.into_iter().enumerate() {
            let t0 = now_ms_ui().saturating_sub((plan.seconds * 1000.0) as u64);
            let mut live = Live::new();
            live.set_title(&plan.title);
            live.set_people(&form.ticked);
            if form.exact && total > 0 {
                live.set_participants(Some(total.min(MOST_SPEAKERS)));
            }
            let file = chosen[plan.parts[0].0].name.clone();
            live.set_import_info(serde_json::json!({ "file": file, "state": "importing", "mode": mode.name(), "seconds": plan.seconds }));
            // Separators between the recordings joined into one meeting.
            let id = live.id().to_string();
            let audio = format!("audio-{t0}.opus");
            let keep = store.audio_path(&id, &audio).ok();
            let parts: Vec<(PathBuf, f64)> = plan.parts.iter().map(|(i, at)| (chosen[*i].path.clone(), *at)).collect();
            // Each recording after the first begins with a line naming it, in its place in time.
            let separators: VecDeque<Item> = plan.parts.iter().enumerate().skip(1).map(|(i, (f, at))| Item::Part(i + 1, chosen[*f].name.clone(), *at)).collect();
            let snapshot = live.snapshot();
            if let Err(e) = store.save(&id, snapshot, &live.origin, live.revision) {
                self.notice = Some(format!("{e:#}"));
                continue;
            }
            let job = Job {
                meeting: id.clone(),
                title: plan.title.clone(),
                file,
                mode,
                t0,
                seconds: plan.seconds,
                heard: 0.0,
                heard_all: false,
                running: None,
                pending: separators,
                playhead: 0.0,
                playing: true,
                pace: Pace::new(imp::DEFAULT_SPEED),
                lines: 0,
                error: None,
                missing: vec![],
                slots: HashMap::new(),
                started: Instant::now(),
                last_tick: Instant::now(),
                parts,
                queued: true,
                language: language_label.clone(),
                speech: speech.clone(),
            };
            let _ = keep;
            self.imports.jobs.push(job);
            if k == 0 {
                first = Some(id);
            }
        }
        self.run_next_import();
        self.refresh_library();
        // The first meeting opens; with several, the meetings page shows them all going.
        if let Some(id) = first.filter(|_| n == 1) {
            self.open_meeting(&id, cx);
            self.panel = Panel::Transcript;
        } else {
            self.panel = Panel::Library;
        }
        let _ = window;
        cx.notify();
    }

    /// The meetings page lists what is in the store now.
    fn refresh_library(&mut self) {
        if let Some(Ok(list)) = self.store.as_ref().map(|s| s.list()) {
            self.library = list;
        }
    }

    /// Start the next import waiting, one at a time.
    fn run_next_import(&mut self) {
        if self.imports.jobs.iter().any(|j| j.running.is_some()) {
            return;
        }
        let models = alcyo_audio::Models::new(self.packs.places.dirs());
        let Some(store) = self.store.clone() else { return };
        if let Some(job) = self.imports.jobs.iter_mut().find(|j| j.queued) {
            job.queued = false;
            job.started = Instant::now();
            let keep = store.audio_path(&job.meeting, &format!("audio-{}.opus", job.t0)).ok();
            job.running = Some(imp::start(imp::Job { parts: job.parts.clone(), keep, only: None }, models, job.speech.clone()));
        }
    }

    /// Take what the imports heard; release lines the replay reached. Called on every pump.
    pub(super) fn pump_imports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.imports.jobs.is_empty() {
            return;
        }
        let open = self.live.id().to_string();
        let mut finished = vec![];
        for j in 0..self.imports.jobs.len() {
            let mut got = vec![];
            if let Some(running) = &self.imports.jobs[j].running {
                while let Ok(said) = running.said.try_recv() {
                    got.push(said);
                }
            }
            for said in got {
                let job = &mut self.imports.jobs[j];
                match said {
                    Heard::Read { seconds } => {
                        job.seconds = seconds;
                        let (meeting, t0, ms) = (job.meeting.clone(), job.t0, seconds * 1000.0);
                        self.with_meeting(&meeting, |live| live.add_audio(&format!("audio-{t0}.opus"), t0 as f64, ms));
                    }
                    Heard::Sentence(s) => {
                        // Before a missing stretch that comes later, not after it.
                        let at = job.pending.iter().rposition(|i| i.start() <= s.start).map_or(0, |k| k + 1);
                        job.pending.insert(at, Item::Heard(s));
                    }
                    Heard::Heard(at) => job.heard = at.max(job.heard),
                    Heard::Missing(a, b) => {
                        // In its place in time, so the transcript reads in order.
                        job.missing.push((a, b));
                        let at = job.pending.iter().position(|i| i.start() > a).unwrap_or(job.pending.len());
                        job.pending.insert(at, Item::Gap(a, b));
                    }
                    Heard::Done => {
                        job.heard_all = true;
                        job.heard = job.seconds;
                        job.running = None;
                    }
                    Heard::Failed(e) => {
                        job.error = Some(e);
                        job.heard_all = true;
                        job.running = None;
                    }
                }
            }
            let job = &self.imports.jobs[j];
            let here = job.meeting == open;
            // Off screen, or not drawing: lines go in as they are heard.
            if job.mode != Mode::DrawWhileImporting || !here {
                if here {
                    // What was heard a while back is settled: a sentence still being heard, and told apart, may begin before.
                    let job = &self.imports.jobs[j];
                    let until = if job.heard_all { f64::INFINITY } else { job.heard - 15.0 };
                    self.release_import(j, until, false, cx);
                } else if job.heard_all {
                    self.release_offscreen(j);
                }
            } else {
                self.advance_import(j, window, cx);
            }
            // Drawing on screen, it is over once the model has drawn the last line too.
            let drawing = self.imports.jobs[j].mode == Mode::DrawWhileImporting && self.imports.jobs[j].meeting == open;
            let drawn = !drawing || self.lines_waiting() == 0;
            if drawn && (self.imports.jobs[j].done() || self.imports.jobs[j].error.is_some() && self.imports.jobs[j].pending.is_empty()) {
                finished.push(j);
            }
        }
        for j in finished.into_iter().rev() {
            self.finish_import(j, window, cx);
        }
        self.run_next_import();
        if !self.imports.jobs.is_empty() {
            window.request_animation_frame();
        }
    }

    /// Do something to an imported meeting, open or in its file.
    fn with_meeting(&mut self, id: &str, change: impl FnOnce(&mut Live)) {
        if self.live.id() == id {
            change(&mut self.live);
            return;
        }
        let Some(store) = self.store.clone() else { return };
        if let Ok(Some(loaded)) = store.load(id) {
            let mut live = Live::from_loaded(loaded);
            change(&mut live);
            let _ = store.save(id, live.snapshot(), &live.origin, live.revision);
        }
    }

    /// Add the lines heard up to `until` seconds to the open meeting; drawn by the model when `draw`.
    fn release_import(&mut self, j: usize, until: f64, draw: bool, cx: &mut Context<Self>) {
        loop {
            let Some(item) = self.imports.jobs[j].pending.front() else { break };
            if item.start() > until {
                break;
            }
            let item = self.imports.jobs[j].pending.pop_front().expect("a front");
            let t0 = self.imports.jobs[j].t0;
            match item {
                Item::Heard(s) => {
                    self.live.clock = Some(t0 + (s.start * 1000.0) as u64);
                    let speaker = self.import_speaker(j, &s);
                    let text = self.as_glossary_writes(&s.text);
                    let id = self.add_heard_line(speaker.as_deref(), &text, Some(s.asr_ms));
                    self.keep_heard_text();
                    self.imports.jobs[j].lines += 1;
                    if let Some(i) = self.live.line_index(&id) {
                        if draw {
                            self.send_import_line(i, s.ended, (s.start, s.start + s.seconds));
                        } else {
                            self.live.lines[i]["ms"] = serde_json::json!(0);
                            if self.imports.jobs[j].mode == Mode::DrawLater {
                                self.live.lines[i]["undrawn"] = serde_json::json!(true);
                            }
                        }
                    }
                }
                Item::Part(n, name, at) => {
                    self.live.add_note(&crate::note!("note-import-part", n = n, name = name));
                    if let Some(line) = self.live.lines.last_mut() {
                        line["at"] = serde_json::json!(t0 + (at * 1000.0) as u64);
                        line["part"] = serde_json::json!(n);
                    }
                }
                Item::Gap(a, b) => {
                    self.live.add_note(&crate::note!("note-import-missing", span = imp::span(a, b)));
                    if let Some(line) = self.live.lines.last_mut() {
                        line["missing"] = serde_json::json!([a, b]);
                        line["at"] = serde_json::json!(t0 + (a * 1000.0) as u64);
                    }
                }
                Item::Kept(i, at) => {
                    if draw {
                        if let Some(line) = self.live.lines.get_mut(i) {
                            line["ms"] = serde_json::Value::Null;
                            if let Some(f) = line.as_object_mut() {
                                f.remove("undrawn");
                            }
                        }
                        self.send_import_line(i, Instant::now(), (at, at));
                    }
                }
            }
        }
        self.live.clock = self.importing_clock();
        cx.notify();
    }

    /// The model's turn for a line of an import, as if it were said now.
    fn send_import_line(&mut self, i: usize, ended: Instant, span: (f64, f64)) {
        let line = &self.live.lines[i];
        let (id, speaker, text) = (line["id"].as_str().map(str::to_string), line["speaker"].as_str().map(str::to_string), line["text"].as_str().unwrap_or_default().to_string());
        let renames = self.session().renames_seen();
        let meeting = self.session().meeting();
        let line = alcyo_board::graph::Utterance { speaker, text, pointing: vec![] };
        let _ = self.pipeline.said.send(alcyo_agent::Said { id, line, ended, asr_ms: None, meeting, renames, span: Some(span) });
    }

    /// Who said a sentence of an import: a saved voice, this recording's voices, or its diarization slot.
    fn import_speaker(&mut self, j: usize, s: &Sentence) -> Option<String> {
        if !self.form.saved.diarize {
            return None;
        }
        let slot_name = s.slot.and_then(|slot| self.imports.jobs[j].slots.get(&slot)).cloned();
        let name = match s.voiceprint.as_deref() {
            Some(print) => self.recognise_person(print).or_else(|| self.live.identify_voice(print, s.seconds, slot_name.as_deref())),
            None => None,
        }
        .or(slot_name);
        if let (Some(slot), Some(name)) = (s.slot, &name) {
            self.imports.jobs[j].slots.insert(slot, name.clone());
        }
        name.or_else(|| self.live.lines.iter().rev().find_map(|l| l["speaker"].as_str().map(str::to_string)))
    }

    /// A job finished while its meeting is not open: its lines go into its file, to draw when it is opened.
    fn release_offscreen(&mut self, j: usize) {
        let Some(store) = self.store.clone() else { return };
        let job = &mut self.imports.jobs[j];
        if job.pending.is_empty() {
            return;
        }
        let Ok(Some(loaded)) = store.load(&job.meeting) else { return };
        let mut live = Live::from_loaded(loaded);
        let known = folk::known(&self.people.all.people, &live.people());
        let mut slots: HashMap<usize, String> = HashMap::new();
        let mode = job.mode;
        while let Some(item) = job.pending.pop_front() {
            let s = match item {
                Item::Heard(s) => s,
                Item::Gap(a, b) => {
                    live.add_note(&crate::note!("note-import-missing", span = imp::span(a, b)));
                    if let Some(line) = live.lines.last_mut() {
                        line["missing"] = serde_json::json!([a, b]);
                        line["at"] = serde_json::json!(job.t0 + (a * 1000.0) as u64);
                    }
                    continue;
                }
                Item::Part(n, name, at) => {
                    live.add_note(&crate::note!("note-import-part", n = n, name = name));
                    if let Some(line) = live.lines.last_mut() {
                        line["at"] = serde_json::json!(job.t0 + (at * 1000.0) as u64);
                        line["part"] = serde_json::json!(n);
                    }
                    continue;
                }
                Item::Kept(..) => continue,
            };
            live.clock = Some(job.t0 + (s.start * 1000.0) as u64);
            let slot_name = s.slot.and_then(|slot| slots.get(&slot)).cloned();
            let speaker = s.voiceprint.as_deref().and_then(|print| match (self.form.saved.recognise_people, folk::recognise(&known, print)) {
                (true, Some(i)) => Some(live.join_known_voice(print, &known[i].name)),
                _ => live.identify_voice(print, s.seconds, slot_name.as_deref()),
            });
            let speaker = speaker.or(slot_name);
            if let (Some(slot), Some(name)) = (s.slot, &speaker) {
                slots.insert(slot, name.clone());
            }
            // Too short to tell: whoever spoke last, as on screen.
            let speaker = speaker.or_else(|| live.lines.iter().rev().find_map(|l| l["speaker"].as_str().map(str::to_string)));
            let people = folk::in_meeting(&self.people.all.people, &live.people(), &live.recognised());
            let id = match folk::rewrite(&s.text, &people) {
                Some((written, fixes)) => {
                    let names: Vec<serde_json::Value> = fixes.iter().map(|f| serde_json::json!({ "heard": f.heard, "name": f.name, "misheard": f.misheard })).collect();
                    live.add_corrected_line(speaker.as_deref(), &written, &s.text, serde_json::Value::from(names), Some(s.asr_ms))
                }
                None => live.add_line(speaker.as_deref(), &s.text, Some(s.asr_ms)),
            };
            if let Some(i) = live.line_index(&id) {
                live.lines[i]["ms"] = serde_json::json!(0);
                if mode != Mode::TranscriptOnly {
                    live.lines[i]["undrawn"] = serde_json::json!(true);
                }
            }
            job.lines += 1;
        }
        live.clock = None;
        let mut info = live.import_info();
        info["state"] = serde_json::json!(if mode == Mode::TranscriptOnly { "done" } else { "later" });
        live.set_import_info(info);
        let _ = store.save(&job.meeting, live.snapshot(), &live.origin, live.revision);
    }

    /// The importing replay goes on: the playhead moves at the pace the model and the recognizer allow.
    fn advance_import(&mut self, j: usize, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = self.lines_waiting();
        let job = &mut self.imports.jobs[j];
        let now = Instant::now();
        let dt = now.duration_since(job.last_tick).as_secs_f64().min(0.5);
        job.last_tick = now;
        if !job.playing {
            return;
        }
        let lead = job.heard - job.playhead;
        let speed = job.pace.update(dt, waiting, lead, job.heard_all);
        job.playhead = (job.playhead + dt * speed).min(if job.heard_all { job.seconds } else { job.heard });
        let until = job.playhead;
        self.release_import(j, until, true, cx);
        let _ = window;
    }

    /// The clock new steps take while an import draws: where its replay is on the recording.
    pub(super) fn importing_clock(&self) -> Option<u64> {
        let id = self.live.id();
        self.imports.jobs.iter().find(|j| j.meeting == id && j.mode == Mode::DrawWhileImporting).map(|j| j.t0 + (j.playhead * 1000.0) as u64)
    }

    /// An import is over: its meeting says so, a toast says so, and a drawn one becomes the meeting's replay.
    fn finish_import(&mut self, j: usize, window: &mut Window, cx: &mut Context<Self>) {
        let job = self.imports.jobs.remove(j);
        let here = self.live.id() == job.meeting;
        let state = match (&job.error, job.mode) {
            (Some(_), _) => "failed",
            (None, Mode::DrawLater) => "later",
            _ => "done",
        };
        if here {
            let mut info = self.live.import_info();
            info["state"] = serde_json::json!(state);
            if let Some(e) = &job.error {
                info["error"] = serde_json::json!(e);
            }
            self.live.set_import_info(info);
            self.live.clock = None;
        } else {
            let e = job.error.clone();
            self.with_meeting(&job.meeting, |live| {
                let mut info = live.import_info();
                if info["state"] == "importing" {
                    info["state"] = serde_json::json!(state);
                }
                if let Some(e) = e {
                    info["error"] = serde_json::json!(e);
                }
                live.set_import_info(info);
            });
        }
        if let Some(e) = &job.error {
            self.notice = Some(ta!("imp-failed", name = job.file.clone(), error = e.clone()));
        } else {
            self.imports.toast = Some((job.meeting.clone(), ta!("imp-finished", name = job.title.clone()), Instant::now()));
        }
        self.refresh_library();
        // Drawn while importing: now the meeting's own replay, at its normal speed, with sound.
        if here && job.mode == Mode::DrawWhileImporting && job.error.is_none() {
            self.replay_speed = 1.0;
            self.start_replay(window, cx);
        }
        cx.notify();
    }

    /// Draw an imported meeting's board now, as a fast replay of the lines kept to draw later.
    pub(super) fn draw_imported(&mut self, cx: &mut Context<Self>) {
        let info = self.live.import_info();
        let Some(t0) = self.live.audio().first().map(|(_, start, _)| *start as u64) else { return };
        let seconds = info["seconds"].as_f64().unwrap_or_else(|| self.live.recorded_secs());
        let pending: VecDeque<Item> = self
            .live
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l["undrawn"].as_bool().unwrap_or(false) && !alcyo_meetings::is_gone(l))
            .map(|(i, l)| Item::Kept(i, (l["at"].as_f64().unwrap_or(t0 as f64) - t0 as f64) / 1000.0))
            .collect();
        if pending.is_empty() {
            return;
        }
        let mut info2 = info.clone();
        info2["state"] = serde_json::json!("importing");
        info2["mode"] = serde_json::json!("draw");
        self.live.set_import_info(info2);
        self.imports.jobs.push(Job {
            meeting: self.live.id().to_string(),
            title: self.live.title().to_string(),
            file: info["file"].as_str().unwrap_or_default().to_string(),
            mode: Mode::DrawWhileImporting,
            t0,
            seconds,
            heard: seconds,
            heard_all: true,
            running: None,
            pending,
            playhead: 0.0,
            playing: true,
            pace: Pace::new(imp::DEFAULT_SPEED),
            lines: 0,
            error: None,
            missing: vec![],
            slots: HashMap::new(),
            started: Instant::now(),
            last_tick: Instant::now(),
            parts: vec![],
            queued: false,
            language: String::new(),
            speech: crate::pipeline::Speech { helper: self.speech_helper.clone(), system: self.form.saved.system_speech, language: self.form.saved.speech_language.clone() },
        });
        cx.notify();
    }

    /// Try a missing stretch again: what is heard of it now joins the transcript.
    pub(super) fn retry_missing(&mut self, line: usize, cx: &mut Context<Self>) {
        let Some((a, b)) = self.live.lines.get(line).and_then(|l| Some((l["missing"][0].as_f64()?, l["missing"][1].as_f64()?))) else { return };
        let Some((file, start, _)) = self.live.audio().first().cloned() else { return };
        let Some(path) = self.store.as_ref().and_then(|s| s.audio_path(self.live.id(), &file).ok()) else { return };
        let t0 = start as u64;
        if let Some(l) = self.live.lines.get_mut(line) {
            l["retrying"] = serde_json::json!(true);
        }
        let models = alcyo_audio::Models::new(self.packs.places.dirs());
        let speech = crate::pipeline::Speech { helper: self.speech_helper.clone(), system: self.form.saved.system_speech, language: self.form.saved.speech_language.clone() };
        let running = imp::start(imp::Job { parts: vec![(path, 0.0)], keep: None, only: Some((a, b)) }, models, speech.clone());
        self.imports.jobs.push(Job {
            meeting: self.live.id().to_string(),
            title: self.live.title().to_string(),
            file: String::new(),
            mode: Mode::TranscriptOnly,
            t0,
            seconds: b,
            heard: a,
            heard_all: false,
            running: Some(running),
            pending: VecDeque::new(),
            playhead: a,
            playing: true,
            pace: Pace::new(imp::DEFAULT_SPEED),
            lines: 0,
            error: None,
            missing: vec![],
            slots: HashMap::new(),
            started: Instant::now(),
            last_tick: Instant::now(),
            parts: vec![],
            queued: false,
            language: String::new(),
            speech,
        });
        cx.notify();
    }

    /// The import of the open meeting, if one is going.
    pub(super) fn open_import(&self) -> Option<&Job> {
        let id = self.live.id();
        self.imports.jobs.iter().find(|j| j.meeting == id)
    }

    pub(super) fn import_of(&self, meeting: &str) -> Option<&Job> {
        self.imports.jobs.iter().find(|j| j.meeting == meeting)
    }

    /// Stop drawing the import of the open meeting: what is left is drawn later.
    pub(super) fn stop_import_drawing(&mut self, cx: &mut Context<Self>) {
        let id = self.live.id().to_string();
        if let Some(j) = self.imports.jobs.iter().position(|j| j.meeting == id && j.mode == Mode::DrawWhileImporting) {
            self.imports.jobs[j].mode = Mode::DrawLater;
            let mut info = self.live.import_info();
            info["mode"] = serde_json::json!("later");
            self.live.set_import_info(info);
            self.release_import(j, f64::INFINITY, false, cx);
        }
        self.live.clock = None;
        cx.notify();
    }

    pub(super) fn cancel_import(&mut self, cx: &mut Context<Self>) {
        let id = self.live.id().to_string();
        if let Some(j) = self.imports.jobs.iter().position(|j| j.meeting == id) {
            let job = self.imports.jobs.remove(j);
            if let Some(r) = &job.running {
                r.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let mut info = self.live.import_info();
            info["state"] = serde_json::json!("stopped");
            self.live.set_import_info(info);
        }
        self.live.clock = None;
        cx.notify();
    }

    // ---------- what an import shows ----------

    /// The card on the board while a recording is heard and not drawn as it goes.
    pub(super) fn import_card(&self, _: &mut Context<Self>) -> Option<AnyElement> {
        let job = self.open_import()?;
        // Drawing as it goes, the replay shows the progress once it has begun; a retry shows none.
        if job.mode == Mode::DrawWhileImporting && (job.lines > 0 || job.playhead > 0.5) || job.parts.is_empty() {
            return None;
        }
        let p = pal();
        let pct = job.percent();
        let speakers = self.live.speakers().len();
        let segments = 24;
        let filled = (pct as usize * segments) / 100;
        let stat = |label: &str, value: String| div().flex_1().flex().flex_col().gap(px(4.)).px(px(14.)).py(px(10.)).rounded(px(12.)).bg(well()).child(div().text_size(px(12.)).text_color(rgb(p.muted)).child(label.to_string())).child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(value));
        let with = if self.uses_apple() { t("imp-with-apple").to_string() } else { ta!("imp-with-pack", language = job.language.clone()) };
        Some(
            div()
                .id("import-card")
                .occlude()
                .w(px(560.))
                .flex()
                .flex_col()
                .gap(px(14.))
                .p(px(24.))
                .rounded(px(22.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.line))
                .shadow(vec![BoxShadow { color: alpha(0, 0.2), offset: point(px(0.), px(12.)), blur_radius: px(40.), spread_radius: px(0.), inset: false }])
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .child(div().size(px(38.)).rounded_full().border(px(3.)).border_color(alpha(p.accent, 0.3)).with_animation("import-spin", gpui_kit::Animation::new(Duration::from_millis(1200)).repeat(), |d, t| d.opacity(0.5 + 0.5 * (t * std::f32::consts::TAU).sin().abs())))
                        .child(div().flex().flex_col().child(div().text_size(px(19.)).font_weight(FontWeight::SEMIBOLD).child(t("imp-importing-title"))).child(div().text_size(px(13.)).text_color(rgb(p.muted)).child(format!("{} · {}", job.file, imp::clock(job.seconds))))),
                )
                .child(div().flex().items_baseline().gap(px(10.)).child(div().text_size(px(34.)).font_weight(FontWeight::SEMIBOLD).child(format!("{pct}%"))).child(div().text_size(px(14.)).text_color(rgb(p.muted)).child(ta!("imp-left-rate", min = ((job.left() / 60.0).ceil() as u64).max(1), rate = job.rate().round() as u64))))
                .child(div().flex().gap(px(3.)).children((0..segments).map(|i| div().flex_1().h(px(9.)).rounded(px(3.)).bg(if i < filled { rgb(p.accent).into() } else { well() }))))
                .child(div().flex().gap(px(10.)).child(stat(t("imp-heard-so-far"), imp::clock(job.heard))).child(stat(t("speakers"), speakers.to_string())).child(stat(t("imp-lines"), job.lines.to_string())))
                .child(div().flex().gap(px(8.)).text_size(px(12.5)).text_color(rgb(p.muted)).child(icon("ipad/waveform").size(px(12.))).child(ta!("imp-carries-on", with = with)))
                .on_click(|_, _, cx| cx.stop_propagation())
                .into_any_element(),
        )
    }

    /// The pill at the top while an import draws: "Importing · 37%", how long is left, and a stop.
    pub(super) fn import_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let job = self.open_import().filter(|j| j.mode == Mode::DrawWhileImporting)?;
        let p = pal();
        let pct = job.percent();
        Some(
            div()
                .id("import-pill")
                .h(px(38.))
                .flex()
                .items_center()
                .gap(px(10.))
                .pl(px(14.))
                .pr(px(6.))
                .rounded_full()
                .bg(rgb(if theme::is_dark() { 0x1c_1c_1e } else { p.surface }))
                .border_1()
                .border_color(rgb(p.line))
                .child(div().size(px(7.)).rounded_full().bg(rgb(p.accent)))
                .child(div().font_family(theme::MONO).text_size(px(13.)).child(ta!("imp-importing-pct", pct = pct)))
                .child(div().w(px(110.)).h(px(5.)).rounded_full().bg(well()).child(div().h_full().rounded_full().bg(rgb(p.accent)).w(gpui_kit::relative(pct as f32 / 100.0))))
                .child(div().text_size(px(12.5)).text_color(rgb(p.muted)).child(ta!("imp-min-left", min = ((job.left() / 60.0).ceil() as u64).max(1))))
                .child(div().id("import-pill-stop").size(px(26.)).rounded_full().flex().items_center().justify_center().bg(well()).cursor_pointer().child(icon("x").size(px(11.))).on_click(cx.listener(|this, _, _, cx| this.cancel_import(cx))))
                .into_any_element(),
        )
    }

    /// The dock while an import draws: the replay bar, its track striped as far as heard and solid as far as
    /// drawn, with the speeds and Exit.
    pub(super) fn import_bar(&self, bare: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let job = self.open_import()?;
        if job.mode != Mode::DrawWhileImporting {
            return None;
        }
        let p = pal();
        let total = job.seconds.max(1.0);
        let (heard, played) = ((job.heard / total).clamp(0.0, 1.0) as f32, (job.playhead / total).clamp(0.0, 1.0) as f32);
        let playing = job.playing;
        let chosen = job.pace.chosen;
        let auto = job.pace.is_auto();
        let effective = job.pace.effective;
        let track = div()
            .relative()
            .w(px(if bare { 190. } else { 300. }))
            .h(px(6.))
            .rounded_full()
            .bg(well())
            .child(div().absolute().top_0().left_0().h_full().rounded_full().w(gpui_kit::relative(heard)).bg(alpha(p.accent, 0.35)))
            .child(div().absolute().top_0().left_0().h_full().rounded_full().w(gpui_kit::relative(played)).bg(rgb(p.accent)))
            .child(div().absolute().top(px(-6.)).left(gpui_kit::relative(played)).ml(px(-9.)).size(px(18.)).rounded_full().bg(rgb(p.accent)).border_2().border_color(rgb(p.surface)));
        let chips = imp::SPEEDS.iter().map(|&s| {
            let on = (s - chosen).abs() < 0.01;
            let label = if on && auto { ta!("imp-auto-speed", speed = format!("{effective:.0}")) } else { format!("{s:.0}×") };
            div()
                .id(name_id("import-speed", s as u32))
                .h(px(34.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded_full()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .bg(if on { alpha(p.accent, 0.35) } else { well() })
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let id = this.live.id().to_string();
                    if let Some(job) = this.imports.jobs.iter_mut().find(|j| j.meeting == id) {
                        job.pace.choose(s);
                    }
                    cx.notify();
                }))
        });
        Some(
            div()
                .id("import-bar")
                .occlude()
                .h(px(60.))
                .flex()
                .items_center()
                .gap(px(12.))
                .pl(px(8.))
                .pr(px(10.))
                .when(!bare, |d| {
                    d.rounded_full()
                        .bg(rgb(if theme::is_dark() { 0x1c_1c_1e } else { p.surface }))
                        .border_1()
                        .border_color(rgb(p.line))
                        .shadow(vec![BoxShadow { color: alpha(0, 0.2), offset: point(px(0.), px(8.)), blur_radius: px(30.), spread_radius: px(0.), inset: false }])
                })
                .child(div().id("import-play").size(px(44.)).rounded_full().flex().items_center().justify_center().bg(rgb(p.paper)).cursor_pointer().child(icon(if playing { "pause" } else { "play" }).size(px(16.))).on_click(cx.listener(|this, _, _, cx| {
                    let id = this.live.id().to_string();
                    if let Some(job) = this.imports.jobs.iter_mut().find(|j| j.meeting == id) {
                        job.playing = !job.playing;
                    }
                    cx.notify();
                })))
                .child(div().font_family(theme::MONO).text_size(px(13.)).child(format!("{} / {}", imp::clock(job.playhead), imp::clock(job.seconds))))
                .child(track)
                .children(chips)
                .child(super::ipad_dialogs::pill("import-exit", t("imp-exit"), Look::Plain, None).h(px(40.)).on_click(cx.listener(|this, _, _, cx| this.stop_import_drawing(cx))))
                .into_any_element(),
        )
    }

    /// The meeting card on the meetings page while its recording is imported: how far, and what it is doing.
    pub(super) fn import_badge(&self, meeting: &str) -> Option<String> {
        let job = self.import_of(meeting)?;
        // Off its meeting the replay waits, so the card says how much is heard.
        let heard = ((job.heard / job.seconds.max(1.0)) * 100.0).clamp(0.0, 100.0) as u32;
        Some(if job.queued { t("imp-waiting").to_string() } else { ta!("imp-importing-pct-plain", pct = heard) })
    }

    /// The import menu on the meetings page: a recording, or a document or image.
    pub(super) fn import_menu_rows(&self) -> Vec<super::ipad_dialogs::MenuRow> {
        vec![
            super::ipad_dialogs::MenuRow::new(t("imp-menu-recording"), |w, window, cx| w.pick_recordings(window, cx)).glyph("ipad/waveform"),
            super::ipad_dialogs::MenuRow::new(t("imp-menu-document"), |w, _, cx| w.pick_import_file(cx)).glyph("ipad/import"),
        ]
    }

    /// A finished import, said over the meetings page for a few seconds, with a way to open it.
    pub(super) fn import_toast(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, text, at) = self.imports.toast.clone()?;
        if at.elapsed() > Duration::from_secs(6) {
            self.imports.toast = None;
            return None;
        }
        let p = pal();
        Some(
            div()
                .id("import-toast")
                .occlude()
                .h(px(48.))
                .flex()
                .items_center()
                .gap(px(12.))
                .pl(px(18.))
                .pr(px(6.))
                .rounded_full()
                .bg(rgb(p.strong))
                .text_color(rgb(p.on_strong))
                .text_size(px(14.))
                .child(icon("ipad/check").size(px(15.)))
                .child(text)
                .child(div().id("import-toast-open").h(px(36.)).px(px(14.)).flex().items_center().rounded_full().bg(alpha(0xff_ff_ff, 0.16)).cursor_pointer().child(t("imp-open")).on_click(cx.listener(move |this, _, _, cx| {
                    this.imports.toast = None;
                    this.open_meeting(&id, cx);
                    this.panel = Panel::Transcript;
                    cx.notify();
                })))
                .into_any_element(),
        )
    }

    /// The transcript's line for a missing stretch: its span, and Retry.
    pub(super) fn missing_retry(&self, i: usize, line: &serde_json::Value, cx: &mut Context<Self>) -> Option<AnyElement> {
        line["missing"].as_array()?;
        let p = pal();
        let retrying = line["retrying"].as_bool().unwrap_or(false);
        Some(
            div()
                .id(name_id("missing-retry", i))
                .mt(px(4.))
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .text_color(rgb(p.warning))
                .when(!retrying, |d| d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.retry_missing(i, cx))))
                .child(icon("refresh").size(px(12.)))
                .child(if retrying { t("imp-retrying") } else { t("imp-retry") })
                .into_any_element(),
        )
    }

    /// For an imported meeting with lines to draw later: the offer to draw the board now.
    pub(super) fn draw_later_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.open_import().is_some() || self.live.import_info()["state"] != "later" || self.needs_model {
            return None;
        }
        let p = pal();
        let n = self.live.lines.iter().filter(|l| l["undrawn"].as_bool().unwrap_or(false)).count();
        if n == 0 {
            return None;
        }
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .p(px(14.))
                .rounded(px(18.))
                .bg(rgb(p.surface))
                .border_1()
                .border_color(rgb(p.line))
                .child(icon("ipad/sparkle").size(px(16.)))
                .child(div().text_size(px(14.)).child(ta!("imp-draw-offer", n = n)))
                .child(super::sheet::pill_button("imp-draw-now", t("imp-draw-now"), true, Some("sparkle")).on_click(cx.listener(|this, _, _, cx| this.draw_imported(cx))))
                .into_any_element(),
        )
    }
}
