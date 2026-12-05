//! The menu bar item on a Mac: an `NSStatusItem` with the mark, a red dot and the time while listening, and the menu
//! from `menu`. Its items call one small Objective-C object of ours, which sends the command chosen back.

use super::super::float::Record;
use super::{icon_rgba, menu, tooltip, Command, Entry, State};
use anyhow::{bail, Result};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{define_class, msg_send, sel, AllocAnyThread as _, DefinedClass as _, MainThreadMarker, MainThreadOnly as _};
use objc2_app_kit::{NSCellImagePosition, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::{NSData, NSSize, NSString};
use std::sync::mpsc::Sender;

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Target` does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "AlcyoMenuBarTarget"]
    #[ivars = Sender<Command>]
    struct Target;

    impl Target {
        #[unsafe(method(choose:))]
        fn choose(&self, item: &NSMenuItem) {
            if let Some(command) = Command::from_tag(item.tag() as u32) {
                let _ = self.ivars().send(command);
            }
        }
    }
);

impl Target {
    fn new(tx: Sender<Command>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(tx);
        unsafe { msg_send![super(this), init] }
    }
}

/// The mark as a picture for the menu bar, 18 points high from 36 pixels. Not listening it is a template, drawn in
/// the menu bar's own colour; listening it keeps its red dot.
fn picture(record: Record) -> Option<Retained<NSImage>> {
    let px = 36;
    let template = record != Record::Listening;
    let ink = if template { [0, 0, 0] } else { [0x80, 0x80, 0x80] };
    let rgba = icon_rgba(px, record, ink);
    let mut png = std::io::Cursor::new(vec![]);
    image::RgbaImage::from_raw(px, px, rgba)?.write_to(&mut png, image::ImageFormat::Png).ok()?;
    let data = NSData::with_bytes(png.get_ref());
    let image = NSImage::initWithData(NSImage::alloc(), &data)?;
    image.setSize(NSSize::new(18.0, 18.0));
    image.setTemplate(template);
    Some(image)
}

pub(crate) struct System {
    mtm: MainThreadMarker,
    item: Retained<NSStatusItem>,
    target: Retained<Target>,
}

impl System {
    pub(crate) fn start(tx: Sender<Command>) -> Result<Self> {
        let Some(mtm) = MainThreadMarker::new() else { bail!("the menu bar is made on the main thread") };
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let this = Self { mtm, item, target: Target::new(tx) };
        if let Some(button) = this.item.button(mtm) {
            button.setImagePosition(NSCellImagePosition::ImageLeading);
            button.setImage(picture(Record::Stopped).as_deref());
            button.setToolTip(Some(&NSString::from_str("Alcyo")));
        }
        Ok(this)
    }

    pub(crate) fn shown(&self) -> bool {
        true
    }

    pub(crate) fn update(&mut self, state: &State, before: Option<&State>) {
        let mtm = self.mtm;
        if let Some(button) = self.item.button(mtm) {
            if before.is_none_or(|b| b.record != state.record) {
                button.setImage(picture(state.record).as_deref());
            }
            // The time beside the mark while a meeting listens or is paused.
            let title = if state.record.in_session() { format!(" {}", state.elapsed) } else { String::new() };
            button.setTitle(&NSString::from_str(&title));
            button.setToolTip(Some(&NSString::from_str(&tooltip(state))));
        }
        // A new menu for each change: AppKit shows the new one the next time it opens.
        let entries = menu(state);
        if before.is_some_and(|b| menu(b) == entries) {
            return;
        }
        let bar = NSMenu::new(mtm);
        bar.setAutoenablesItems(false);
        for entry in entries {
            let item = match entry {
                Entry::Separator => NSMenuItem::separatorItem(mtm),
                Entry::Label(text) => {
                    let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(&text), None, &NSString::from_str("")) };
                    item.setEnabled(false);
                    item
                }
                Entry::Item(command, text) => {
                    let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(&text), Some(sel!(choose:)), &NSString::from_str("")) };
                    unsafe { item.setTarget(Some(&self.target as &AnyObject)) };
                    item.setTag(command.tag() as isize);
                    item
                }
            };
            bar.addItem(&item);
        }
        self.item.setMenu(Some(&bar));
    }

    pub(crate) fn tick(&mut self) {}

    pub(crate) fn notify(&mut self, _text: &str) {}

    pub(crate) fn attach(&mut self, _window: &gpui_kit::Window) {}
}

impl Drop for System {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}
