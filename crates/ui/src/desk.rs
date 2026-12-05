//! What a desktop window needs from its system that GPUI does not give: keeping the floating window above others
//! on X11, where GPUI's pop-up is an override-redirect window the window manager cannot move, and hiding the main
//! window while Alcyo listens from the tray (GPUI can minimize a window but not hide one).

use gpui_kit::Window;

/// Ask the X11 window manager to keep `window` above others, on every desktop, and out of the taskbar and pager
/// (`_NET_WM_STATE`, EWMH). A request of our own on a connection of our own, rather than a change to GPUI; a window
/// manager that ignores it leaves an ordinary window.
pub fn keep_above(window: &Window) {
    #[cfg(target_os = "linux")]
    if let Err(e) = x11::keep_above(window) {
        eprintln!("keeping the floating window on top: {e:#}");
    }
    #[cfg(not(target_os = "linux"))]
    let _ = window;
}

/// Keep the floating window up while another app is in front. GPUI makes a Mac pop-up an `NSPanel`, which by
/// default hides whenever its app is not the active one: exactly when the window is wanted, over the meeting app.
pub fn stay_up(window: &Window) {
    #[cfg(target_os = "macos")]
    mac::stay_up(window);
    let _ = window;
}

/// Hide a window, keeping everything in it going, so it can come back with `show_window`: closing the main window
/// while listening leaves it in the tray. False where a window cannot be hidden this way (Wayland, where an app
/// can only minimize), and the caller minimizes instead.
pub fn hide_window(window: &Window) -> bool {
    #[cfg(target_os = "macos")]
    return mac::order(window, false);
    #[cfg(target_os = "windows")]
    return win::show(window, false);
    #[cfg(target_os = "linux")]
    return x11::map(window, false).is_ok();
    #[allow(unreachable_code)]
    {
        let _ = window;
        false
    }
}

/// Show a window that `hide_window` hid, or that was minimized, and bring it forward.
pub fn show_window(window: &Window) {
    #[cfg(target_os = "macos")]
    mac::order(window, true);
    #[cfg(target_os = "windows")]
    win::show(window, true);
    #[cfg(target_os = "linux")]
    let _ = x11::map(window, true);
    let _ = window;
}


#[cfg(target_os = "macos")]
mod mac {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    /// The `NSWindow` a GPUI window draws in: the handle gives its view.
    pub fn native(window: &gpui_kit::Window) -> Option<*mut AnyObject> {
        let Ok(RawWindowHandle::AppKit(h)) = HasWindowHandle::window_handle(window).map(|h| h.as_raw()) else { return None };
        let view = h.ns_view.as_ptr() as *mut AnyObject;
        let native: *mut AnyObject = unsafe { msg_send![view, window] };
        (!native.is_null()).then_some(native)
    }

    /// `orderOut:` to hide, `makeKeyAndOrderFront:` to show.
    pub fn order(window: &gpui_kit::Window, front: bool) -> bool {
        let Some(native) = native(window) else { return false };
        let none: *mut AnyObject = std::ptr::null_mut();
        unsafe {
            if front {
                let _: () = msg_send![native, makeKeyAndOrderFront: none];
            } else {
                let _: () = msg_send![native, orderOut: none];
            }
        }
        true
    }

    pub fn stay_up(window: &gpui_kit::Window) {
        if let Some(native) = native(window) {
            unsafe {
                let _: () = msg_send![native, setHidesOnDeactivate: Bool::NO];
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod win {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE, SW_SHOW};

    pub fn show(window: &gpui_kit::Window, show: bool) -> bool {
        let Ok(RawWindowHandle::Win32(h)) = HasWindowHandle::window_handle(window).map(|h| h.as_raw()) else { return false };
        let hwnd = h.hwnd.get() as windows_sys::Win32::Foundation::HWND;
        unsafe {
            if show {
                ShowWindow(hwnd, if IsIconic(hwnd) != 0 { SW_RESTORE } else { SW_SHOW });
                SetForegroundWindow(hwnd);
            } else {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
        true
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use anyhow::{bail, Context as _, Result};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, PropMode, UnmapNotifyEvent, UNMAP_NOTIFY_EVENT};
    use x11rb::wrapper::ConnectionExt as _;

    /// The X11 id of a GPUI window, or none on Wayland.
    pub fn window_id(window: &gpui_kit::Window) -> Option<u32> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Xcb(h) => Some(h.window.get()),
            RawWindowHandle::Xlib(h) => Some(h.window as u32),
            _ => None,
        }
    }

    /// Unmap (withdraw) or map the window again and ask the window manager to bring it forward.
    pub fn map(window: &gpui_kit::Window, show: bool) -> Result<()> {
        let Some(id) = window_id(window) else { bail!("not an X11 window") };
        let (conn, screen) = x11rb::connect(None).context("connecting to the X server")?;
        let root = conn.setup().roots[screen].root;
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        if show {
            conn.map_window(id)?;
            let active = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW")?.reply()?.atom;
            conn.send_event(false, root, mask, ClientMessageEvent::new(32, id, active, [1, 0, 0, 0, 0]))?;
        } else {
            conn.unmap_window(id)?;
            // ICCCM's withdrawal: the window manager is told by a synthetic UnmapNotify on the root as well.
            let event = UnmapNotifyEvent { response_type: UNMAP_NOTIFY_EVENT, sequence: 0, event: root, window: id, from_configure: false };
            conn.send_event(false, root, mask, event)?;
        }
        conn.flush()?;
        Ok(())
    }

    pub fn keep_above(window: &gpui_kit::Window) -> Result<()> {
        let Some(id) = window_id(window) else { bail!("not an X11 window") };
        let (conn, screen) = x11rb::connect(None).context("connecting to the X server")?;
        let root = conn.setup().roots[screen].root;
        let atom = |name: &str| -> Result<u32> { Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom) };
        let (state, above, sticky, skip_taskbar, skip_pager) = (atom("_NET_WM_STATE")?, atom("_NET_WM_STATE_ABOVE")?, atom("_NET_WM_STATE_STICKY")?, atom("_NET_WM_STATE_SKIP_TASKBAR")?, atom("_NET_WM_STATE_SKIP_PAGER")?);
        // A utility window: kept with the app, not given a taskbar entry of its own by most window managers.
        let (kind, utility) = (atom("_NET_WM_WINDOW_TYPE")?, atom("_NET_WM_WINDOW_TYPE_UTILITY")?);
        conn.change_property32(PropMode::REPLACE, id, kind, AtomEnum::ATOM, &[utility])?;
        // The window is already mapped, so the state is asked of the window manager rather than set: `1` adds, and
        // the last `1` says an application asked.
        for (a, b) in [(above, sticky), (skip_taskbar, skip_pager)] {
            let event = ClientMessageEvent::new(32, id, state, [1, a, b, 1, 0]);
            conn.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, event)?;
        }
        conn.flush()?;
        Ok(())
    }
}
