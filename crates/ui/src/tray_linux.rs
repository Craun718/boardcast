//! The tray on Linux: a StatusNotifierItem (KDE, Xfce, Cinnamon, and GNOME with its AppIndicator extension, which
//! Ubuntu has by default), through `ksni`, which speaks D-Bus itself rather than through GTK.

use super::{icon_rgba, menu, tooltip, Command, Entry, State};
use super::super::float::Record;
use anyhow::{Context as _, Result};
use ksni::blocking::TrayMethods as _;
use std::sync::mpsc::Sender;

/// What the tray service reads, on its own thread: everything worked out here, since the interface's words are
/// looked up on the app's thread.
struct Item {
    entries: Vec<Entry>,
    tip: String,
    record: Record,
    tx: Sender<Command>,
}

/// The panels of most desktops are dark; a mid grey reads on light ones too.
const INK: [u8; 3] = [0x9a, 0x9a, 0x9a];

fn pixmap(record: Record) -> Vec<ksni::Icon> {
    [22u32, 32, 48]
        .into_iter()
        .map(|px| {
            // ARGB, most significant byte first.
            let data = icon_rgba(px, record, INK).chunks(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
            ksni::Icon { width: px as i32, height: px as i32, data }
        })
        .collect()
}

impl ksni::Tray for Item {
    // A click on the icon opens the menu too, so Stop is one click away, as the notice says.
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "app.alcyo.board".into()
    }

    fn title(&self) -> String {
        "Alcyo".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    fn status(&self) -> ksni::Status {
        if self.record == Record::Listening {
            ksni::Status::NeedsAttention
        } else {
            ksni::Status::Active
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        pixmap(self.record)
    }

    fn attention_icon_pixmap(&self) -> Vec<ksni::Icon> {
        pixmap(self.record)
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: self.tip.clone(), ..Default::default() }
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        self.entries
            .iter()
            .map(|e| match e {
                Entry::Label(text) => ksni::menu::StandardItem { label: text.clone(), enabled: false, ..Default::default() }.into(),
                Entry::Item(command, text) => {
                    let command = *command;
                    ksni::menu::StandardItem {
                        label: text.clone(),
                        activate: Box::new(move |item: &mut Self| {
                            let _ = item.tx.send(command);
                        }),
                        ..Default::default()
                    }
                    .into()
                }
                Entry::Separator => ksni::MenuItem::Separator,
            })
            .collect()
    }
}

pub(crate) struct System {
    handle: ksni::blocking::Handle<Item>,
}

impl System {
    /// Fails where nothing shows a StatusNotifierItem.
    pub(crate) fn start(tx: Sender<Command>) -> Result<Self> {
        let item = Item { entries: vec![], tip: "Alcyo".into(), record: Record::Stopped, tx };
        let handle = item.spawn().context("a StatusNotifierItem")?;
        Ok(Self { handle })
    }

    pub(crate) fn shown(&self) -> bool {
        !self.handle.is_closed()
    }

    pub(crate) fn update(&mut self, state: &State, _before: Option<&State>) {
        let (entries, tip, record) = (menu(state), tooltip(state), state.record);
        self.handle.update(move |item| {
            item.entries = entries;
            item.tip = tip;
            item.record = record;
        });
    }

    pub(crate) fn tick(&mut self) {}

    pub(crate) fn notify(&mut self, _text: &str) {}

    pub(crate) fn attach(&mut self, _window: &gpui_kit::Window) {}
}

impl Drop for System {
    fn drop(&mut self) {
        self.handle.shutdown().wait();
    }
}
