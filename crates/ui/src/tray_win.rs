//! The tray on Windows: a notification area icon (`Shell_NotifyIconW`) with the menu from `menu`, a red dot on the
//! taskbar button (`ITaskbarList3::SetOverlayIcon`) and Pause and Stop under its thumbnail (`ThumbBarAddButtons`).
//!
//! The icon's messages go to a message-only window of ours; the taskbar's go to the main window, which GPUI owns,
//! through a subclass (`SetWindowSubclass`). Both are on the app's thread, whose message loop GPUI runs.

use super::super::float::Record;
use super::{glyph_rgba, icon_rgba, menu, tooltip, Command, Entry, Glyph, State};
use anyhow::{bail, Result};
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::mpsc::Sender;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, SetWindowSubclass, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW,
    NOTIFYICON_VERSION_4, THBN_CLICKED,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, GetCursorPos, GetSystemMetrics, PostMessageW, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, TrackPopupMenu, HICON, HWND_MESSAGE, ICONINFO, MF_GRAYED, MF_SEPARATOR, MF_STRING, SM_CXSMICON, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_COMMAND,
    WM_CONTEXTMENU, WM_NULL, WNDCLASSW,
};

/// The icon's messages to our window.
const CALLBACK: u32 = WM_APP + 0x41;
/// Our one icon.
const ICON_ID: u32 = 1;
/// The subclass of the main window.
const SUBCLASS_ID: usize = 0xA1C0;
/// The thumbnail's buttons.
const THUMB_PAUSE: u32 = 1;
const THUMB_STOP: u32 = 2;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Copy `text` into a fixed field, cut short to fit with its ending zero.
fn fill<const N: usize>(field: &mut [u16; N], text: &str) {
    let w: Vec<u16> = text.encode_utf16().take(N - 1).collect();
    field[..w.len()].copy_from_slice(&w);
    field[w.len()] = 0;
}

/// A Windows icon from RGBA pixels, `px` square.
fn hicon(px: u32, rgba: &[u8]) -> HICON {
    unsafe {
        let mut header: BITMAPINFOHEADER = std::mem::zeroed();
        header.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        header.biWidth = px as i32;
        // From the top down.
        header.biHeight = -(px as i32);
        header.biPlanes = 1;
        header.biBitCount = 32;
        header.biCompression = BI_RGB;
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = header;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let color = CreateDIBSection(std::ptr::null_mut(), &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if color.is_null() || bits.is_null() {
            return std::ptr::null_mut();
        }
        let out = std::slice::from_raw_parts_mut(bits as *mut u8, (px * px * 4) as usize);
        for (o, p) in out.chunks_mut(4).zip(rgba.chunks(4)) {
            o.copy_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
        let mask = CreateBitmap(px as i32, px as i32, 1, 1, std::ptr::null());
        let icon = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let made = CreateIconIndirect(&icon);
        DeleteObject(color as _);
        DeleteObject(mask as _);
        made
    }
}

/// The taskbar is light (Windows' light theme) and wants a dark mark, or dark and wants a light one.
fn light_taskbar() -> bool {
    let key = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let value = wide("SystemUsesLightTheme");
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut data as *mut u32 as *mut c_void, &mut size) };
    found == 0 && data == 1
}

/// What the window procedures share, on the app's thread.
struct Shared {
    tx: Sender<Command>,
    entries: Vec<Entry>,
    record: Record,
    /// Explorer started again and wants its icons back.
    taskbar_created: u32,
    /// The main window's taskbar button came, and its thumbnail buttons can be added.
    button_created: u32,
    main: Option<HWND>,
    taskbar: Option<windows::Win32::UI::Shell::ITaskbarList3>,
    thumbs_added: bool,
    /// Explorer started again: the icon goes back in, and the taskbar button's state is set again.
    readd: bool,
    retaskbar: bool,
}

thread_local! {
    static SHARED: RefCell<Option<Shared>> = const { RefCell::new(None) };
}

/// What the window procedures share, unless it is in use: a call to the taskbar can bring a message in.
fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> Option<R> {
    SHARED.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

pub(crate) struct System {
    window: HWND,
    icons: Icons,
    tip: String,
}

/// The pictures, made once.
struct Icons {
    quiet: HICON,
    listening: HICON,
    paused: HICON,
    dot: HICON,
    pause: HICON,
    play: HICON,
    stop: HICON,
}

impl Icons {
    fn make() -> Self {
        let px = (unsafe { GetSystemMetrics(SM_CXSMICON) }).clamp(16, 64) as u32;
        let ink = if light_taskbar() { [0x1f, 0x1f, 0x1f] } else { [0xf2, 0xf2, 0xf2] };
        let glyph = |g: Glyph| hicon(px, &glyph_rgba(px, g));
        Self {
            quiet: hicon(px, &icon_rgba(px, Record::Stopped, ink)),
            listening: hicon(px, &icon_rgba(px, Record::Listening, ink)),
            paused: hicon(px, &icon_rgba(px, Record::Paused, ink)),
            dot: glyph(Glyph::Dot),
            pause: glyph(Glyph::Pause),
            play: glyph(Glyph::Play),
            stop: glyph(Glyph::Stop),
        }
    }

    fn of(&self, record: Record) -> HICON {
        match record {
            Record::Listening => self.listening,
            Record::Paused => self.paused,
            Record::Stopped => self.quiet,
        }
    }
}

impl Drop for Icons {
    fn drop(&mut self) {
        for icon in [self.quiet, self.listening, self.paused, self.dot, self.pause, self.play, self.stop] {
            if !icon.is_null() {
                unsafe { DestroyIcon(icon) };
            }
        }
    }
}

impl System {
    pub(crate) fn start(tx: Sender<Command>) -> Result<Self> {
        unsafe {
            let class = wide("AlcyoTray");
            let instance = GetModuleHandleW(std::ptr::null());
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(tray_proc);
            wc.hInstance = instance;
            wc.lpszClassName = class.as_ptr();
            // A second registration fails harmlessly: the class is the same.
            RegisterClassW(&wc);
            let window = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, std::ptr::null_mut(), instance, std::ptr::null());
            if window.is_null() {
                bail!("the tray's window: {}", std::io::Error::last_os_error());
            }
            let taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
            let button_created = RegisterWindowMessageW(wide("TaskbarButtonCreated").as_ptr());
            SHARED.with(|s| *s.borrow_mut() = Some(Shared { tx, entries: vec![], record: Record::Stopped, taskbar_created, button_created, main: None, taskbar: None, thumbs_added: false, readd: false, retaskbar: false }));
            let this = Self { window, icons: Icons::make(), tip: "Alcyo".into() };
            this.add()?;
            Ok(this)
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.window;
        data.uID = ICON_ID;
        data
    }

    /// Put the icon in the notification area, as it is now.
    fn add(&self) -> Result<()> {
        let record = with(|s| s.record).unwrap_or(Record::Stopped);
        let mut data = self.data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = CALLBACK;
        data.hIcon = self.icons.of(record);
        fill(&mut data.szTip, &self.tip);
        unsafe {
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                bail!("the notification area took no icon");
            }
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
        Ok(())
    }

    pub(crate) fn shown(&self) -> bool {
        true
    }

    /// From each pump: what Explorer asked for since.
    pub(crate) fn tick(&mut self) {
        let (readd, retaskbar, record) = with(|s| (std::mem::take(&mut s.readd), std::mem::take(&mut s.retaskbar), s.record)).unwrap_or((false, false, Record::Stopped));
        if readd {
            let _ = self.add();
        }
        if readd || retaskbar {
            self.taskbar_state(record);
        }
    }

    pub(crate) fn update(&mut self, state: &State, before: Option<&State>) {
        self.tip = tooltip(state);
        let record_changed = before.is_none_or(|b| b.record != state.record);
        with(|s| {
            s.entries = menu(state);
            s.record = state.record;
        });
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.hIcon = self.icons.of(state.record);
        fill(&mut data.szTip, &self.tip);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
        if record_changed {
            self.taskbar_state(state.record);
        }
    }

    /// The red dot on the main window's taskbar button, and its thumbnail's buttons, for `record`.
    fn taskbar_state(&self, record: Record) {
        let icons = &self.icons;
        let Some((Some(main), Some(taskbar), added)) = with(|s| (s.main, s.taskbar.clone(), s.thumbs_added)) else { return };
        let hwnd = windows::Win32::Foundation::HWND(main);
        let words = wide(super::t("listening"));
        let buttons = thumb_buttons(record, icons.pause, icons.play, icons.stop);
        let added = unsafe {
            let _ = match record {
                Record::Listening => taskbar.SetOverlayIcon(hwnd, windows::Win32::UI::WindowsAndMessaging::HICON(icons.dot), windows::core::PCWSTR(words.as_ptr())),
                _ => taskbar.SetOverlayIcon(hwnd, windows::Win32::UI::WindowsAndMessaging::HICON::default(), windows::core::PCWSTR::null()),
            };
            if added {
                let _ = taskbar.ThumbBarUpdateButtons(hwnd, &buttons);
                true
            } else {
                taskbar.ThumbBarAddButtons(hwnd, &buttons).is_ok()
            }
        };
        with(|s| s.thumbs_added = added);
    }

    /// A balloon from the icon, once.
    pub(crate) fn notify(&mut self, text: &str) {
        let mut data = self.data();
        data.uFlags = NIF_INFO;
        fill(&mut data.szInfo, text);
        fill(&mut data.szInfoTitle, "Alcyo");
        data.dwInfoFlags = NIIF_INFO;
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    /// Follow the main window's taskbar button: its red dot and its thumbnail's buttons.
    pub(crate) fn attach(&mut self, window: &gpui_kit::Window) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(RawWindowHandle::Win32(h)) = HasWindowHandle::window_handle(window).map(|h| h.as_raw()) else { return };
        let main = h.hwnd.get() as HWND;
        let taskbar = unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
            windows::Win32::System::Com::CoCreateInstance::<_, windows::Win32::UI::Shell::ITaskbarList3>(&windows::Win32::UI::Shell::TaskbarList, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER).ok()
        };
        if let Some(taskbar) = &taskbar {
            let _ = unsafe { taskbar.HrInit() };
        }
        with(|s| {
            s.main = Some(main);
            s.taskbar = taskbar;
        });
        unsafe { SetWindowSubclass(main, Some(main_proc), SUBCLASS_ID, 0) };
        // The button may be there already, or comes with `TaskbarButtonCreated`.
        let record = with(|s| s.record).unwrap_or(Record::Stopped);
        self.taskbar_state(record);
    }
}

fn thumb_buttons(record: Record, pause: HICON, play: HICON, stop: HICON) -> [windows::Win32::UI::Shell::THUMBBUTTON; 2] {
    use windows::Win32::UI::Shell::{THB_FLAGS, THB_ICON, THB_TOOLTIP, THBF_ENABLED, THBF_HIDDEN, THUMBBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::HICON as WHICON;
    let flags = if record.in_session() { THBF_ENABLED } else { THBF_HIDDEN };
    let mut first = THUMBBUTTON { dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS, iId: THUMB_PAUSE, iBitmap: 0, hIcon: WHICON(if record == Record::Paused { play } else { pause }), szTip: [0; 260], dwFlags: flags };
    fill(&mut first.szTip, if record == Record::Paused { super::t("float-resume") } else { super::t("pause") });
    let mut second = THUMBBUTTON { dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS, iId: THUMB_STOP, iBitmap: 0, hIcon: WHICON(stop), szTip: [0; 260], dwFlags: flags };
    fill(&mut second.szTip, super::t("stop-listening"));
    [first, second]
}

impl Drop for System {
    fn drop(&mut self) {
        let data = self.data();
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &data);
            DestroyWindow(self.window);
        }
        with(|s| {
            if let (Some(main), Some(taskbar)) = (s.main, s.taskbar.take()) {
                let _ = unsafe { taskbar.SetOverlayIcon(windows::Win32::Foundation::HWND(main), windows::Win32::UI::WindowsAndMessaging::HICON::default(), windows::core::PCWSTR::null()) };
            }
        });
    }
}

/// Show the menu where the pointer is, and send what was chosen.
fn show_menu(window: HWND) {
    let Some((entries, tx)) = with(|s| (s.entries.clone(), s.tx.clone())) else { return };
    unsafe {
        let popup = CreatePopupMenu();
        if popup.is_null() {
            return;
        }
        for entry in &entries {
            match entry {
                Entry::Separator => {
                    AppendMenuW(popup, MF_SEPARATOR, 0, std::ptr::null());
                }
                Entry::Label(text) => {
                    AppendMenuW(popup, MF_STRING | MF_GRAYED, 0, wide(text).as_ptr());
                }
                Entry::Item(command, text) => {
                    AppendMenuW(popup, MF_STRING, command.tag() as usize, wide(text).as_ptr());
                }
            }
        }
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        // So the menu closes when the user clicks elsewhere (KB135788).
        SetForegroundWindow(window);
        let chosen = TrackPopupMenu(popup, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, at.x, at.y, 0, window, std::ptr::null());
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(popup);
        if let Some(command) = Command::from_tag(chosen as u32) {
            let _ = tx.send(command);
        }
    }
}

unsafe extern "system" fn tray_proc(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == CALLBACK {
        // With version 4 the event is in the low word: a click (select, or Enter on the keyboard) or the menu key.
        let event = (lparam as u32) & 0xffff;
        if event == WM_CONTEXTMENU || event == NIN_SELECT || event == NIN_SELECT + 1 {
            show_menu(window);
        }
        return 0;
    }
    if with(|s| s.taskbar_created == msg).unwrap_or(false) {
        // Explorer came back: the icon goes back in at the next pump.
        with(|s| s.readd = true);
    }
    unsafe { DefWindowProcW(window, msg, wparam, lparam) }
}

unsafe extern "system" fn main_proc(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    if msg == WM_COMMAND && ((wparam >> 16) & 0xffff) as u32 == THBN_CLICKED {
        let button = (wparam & 0xffff) as u32;
        with(|s| {
            let command = match (button, s.record) {
                (THUMB_PAUSE, Record::Paused) => Some(Command::Resume),
                (THUMB_PAUSE, _) => Some(Command::Pause),
                (THUMB_STOP, _) => Some(Command::Stop),
                _ => None,
            };
            if let Some(command) = command {
                let _ = s.tx.send(command);
            }
        });
        return 0;
    }
    if with(|s| s.button_created == msg).unwrap_or(false) {
        // The button is new (the window was shown again): its buttons are added afresh at the next pump.
        with(|s| {
            s.thumbs_added = false;
            s.retaskbar = true;
        });
    }
    unsafe { DefSubclassProc(window, msg, wparam, lparam) }
}
