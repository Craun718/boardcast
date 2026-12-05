//! The iPad's share sheet for an export that has a copy for chats beside it (alcyo_export::share): a PNG beside an
//! SVG, the MP4 beside the WebM video. Chat apps' share extensions take pictures as PNG, JPEG or GIF and video as MP4
//! or MOV, and call an SVG or a WebM an unsupported file; so the sheet is given one item, a `UIActivityItemSource`,
//! that answers each target with what it takes: Save to Files, AirDrop and Mail the file as chosen, chat apps,
//! Messages and the rest the copy. The copy also stands for the item while the sheet decides which targets to list,
//! so the chat apps are among them.
//!
//! The item's class is made at run time from plain Objective-C functions, as the few calls needed don't warrant
//! UIKit's bindings.

use alcyo_export::{share, Kind};
use anyhow::{anyhow, Context, Result};
use objc2::encode::{Encode, Encoding};
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Bool, ClassBuilder, Sel};
use objc2::{msg_send, sel};
use std::collections::HashMap;
use std::ffi::{c_char, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{Mutex, OnceLock};

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

unsafe impl Encode for CGPoint {
    const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}

unsafe impl Encode for CGSize {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}

unsafe impl Encode for CGRect {
    const ENCODING: Encoding = Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
}

/// Each item on offer, by its address: the file as chosen, and the copy for chats.
fn items() -> &'static Mutex<HashMap<usize, (PathBuf, PathBuf)>> {
    static ITEMS: OnceLock<Mutex<HashMap<usize, (PathBuf, PathBuf)>>> = OnceLock::new();
    ITEMS.get_or_init(Mutex::default)
}

/// The file an item gives a target: as chosen for one that keeps files, the copy for any other.
fn file_for(item: *mut AnyObject, activity: *mut AnyObject) -> Option<PathBuf> {
    let (original, copy) = items().lock().ok()?.get(&(item as usize)).cloned()?;
    let activity = unsafe { text(activity) };
    Some(if share::keeps_files(&activity) { original } else { copy })
}

/// An `NSString` as Rust text; nil as nothing.
unsafe fn text(string: *mut AnyObject) -> String {
    if string.is_null() {
        return String::new();
    }
    let utf8: *const c_char = unsafe { msg_send![string, UTF8String] };
    if utf8.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(utf8) }.to_string_lossy().into_owned()
}

unsafe fn ns_string(text: &str) -> *mut AnyObject {
    let Ok(text) = CString::new(text) else { return null_mut() };
    let Some(class) = AnyClass::get(c"NSString") else { return null_mut() };
    unsafe { msg_send![class, stringWithUTF8String: text.as_ptr()] }
}

unsafe fn file_url(path: &Path) -> *mut AnyObject {
    let Some(class) = AnyClass::get(c"NSURL") else { return null_mut() };
    let path = unsafe { ns_string(&path.to_string_lossy()) };
    if path.is_null() {
        return null_mut();
    }
    unsafe { msg_send![class, fileURLWithPath: path] }
}

/// `activityViewControllerPlaceholderItem:`: the copy for chats, so the sheet lists the targets that take it.
extern "C" fn placeholder(this: *mut AnyObject, _: Sel, _controller: *mut AnyObject) -> *mut AnyObject {
    match file_for(this, null_mut()) {
        Some(path) => unsafe { file_url(&path) },
        None => null_mut(),
    }
}

/// `activityViewController:itemForActivityType:`: the file for the target picked.
extern "C" fn item_for(this: *mut AnyObject, _: Sel, _controller: *mut AnyObject, activity: *mut AnyObject) -> *mut AnyObject {
    match file_for(this, activity) {
        Some(path) => unsafe { file_url(&path) },
        None => null_mut(),
    }
}

/// `activityViewController:dataTypeIdentifierForActivityType:`: what that file is.
extern "C" fn type_for(this: *mut AnyObject, _: Sel, _controller: *mut AnyObject, activity: *mut AnyObject) -> *mut AnyObject {
    match file_for(this, activity).and_then(|path| Kind::from_path(&path)) {
        Some(kind) => unsafe { ns_string(share::uti(kind)) },
        None => null_mut(),
    }
}

/// `activityViewController:subjectForActivityType:`: the file's name, for Mail's subject line.
extern "C" fn subject_for(this: *mut AnyObject, _: Sel, _controller: *mut AnyObject, activity: *mut AnyObject) -> *mut AnyObject {
    match file_for(this, activity).and_then(|path| Some(path.file_stem()?.to_string_lossy().into_owned())) {
        Some(name) => unsafe { ns_string(&name) },
        None => null_mut(),
    }
}

/// The item's class, made once.
fn item_class() -> Result<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    let class = CLASS.get_or_init(|| {
        let name = c"AlcyoShareItem";
        let superclass = AnyClass::get(c"NSObject")?;
        let Some(mut builder) = ClassBuilder::new(name, superclass) else { return AnyClass::get(name) };
        unsafe {
            builder.add_method(sel!(activityViewControllerPlaceholderItem:), placeholder as extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) -> *mut AnyObject);
            builder.add_method(sel!(activityViewController:itemForActivityType:), item_for as extern "C" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject) -> *mut AnyObject);
            builder.add_method(sel!(activityViewController:dataTypeIdentifierForActivityType:), type_for as extern "C" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject) -> *mut AnyObject);
            builder.add_method(sel!(activityViewController:subjectForActivityType:), subject_for as extern "C" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject) -> *mut AnyObject);
        }
        if let Some(protocol) = AnyProtocol::get(c"UIActivityItemSource") {
            builder.add_protocol(protocol);
        }
        Some(builder.register())
    });
    class.context("could not make the share item's class")
}

/// The view controller to present the sheet over: the top one of the foreground scene's key window.
unsafe fn presenter() -> Result<*mut AnyObject> {
    unsafe {
        let application: *mut AnyObject = msg_send![AnyClass::get(c"UIApplication").context("no UIKit")?, sharedApplication];
        let scenes: *mut AnyObject = msg_send![application, connectedScenes];
        let scenes: *mut AnyObject = msg_send![scenes, allObjects];
        let window_scene = AnyClass::get(c"UIWindowScene").context("no UIWindowScene")?;
        let count: usize = msg_send![scenes, count];
        let mut chosen: *mut AnyObject = null_mut();
        // The key window of a scene in the foreground; failing that, any window of one.
        for want_key in [true, false] {
            for i in 0..count {
                let scene: *mut AnyObject = msg_send![scenes, objectAtIndex: i];
                let is_window_scene: Bool = msg_send![scene, isKindOfClass: window_scene];
                let state: isize = msg_send![scene, activationState];
                if !is_window_scene.as_bool() || state != 0 {
                    continue;
                }
                let windows: *mut AnyObject = msg_send![scene, windows];
                let n: usize = msg_send![windows, count];
                for w in 0..n {
                    let window: *mut AnyObject = msg_send![windows, objectAtIndex: w];
                    let key: Bool = msg_send![window, isKeyWindow];
                    if key.as_bool() || !want_key {
                        chosen = window;
                        break;
                    }
                }
                if !chosen.is_null() {
                    break;
                }
            }
            if !chosen.is_null() {
                break;
            }
        }
        if chosen.is_null() {
            return Err(anyhow!("no window to present the share sheet from"));
        }
        let mut controller: *mut AnyObject = msg_send![chosen, rootViewController];
        if controller.is_null() {
            return Err(anyhow!("the window has no view controller"));
        }
        loop {
            let presented: *mut AnyObject = msg_send![controller, presentedViewController];
            if presented.is_null() {
                break;
            }
            controller = presented;
        }
        Ok(controller)
    }
}

/// Present the share sheet for `original`, with `copy` for the targets that don't take its format. Call on the main
/// thread.
pub fn share(original: &Path, copy: &Path) -> Result<()> {
    let class = item_class()?;
    unsafe {
        let presenter = presenter()?;
        let item: *mut AnyObject = msg_send![class, new];
        if item.is_null() {
            return Err(anyhow!("could not make the share item"));
        }
        items().lock().map_err(|_| anyhow!("the share items are poisoned"))?.insert(item as usize, (original.to_path_buf(), copy.to_path_buf()));
        let list: *mut AnyObject = msg_send![AnyClass::get(c"NSArray").context("no NSArray")?, arrayWithObject: item];
        // The list holds it now.
        let _: () = msg_send![item, release];
        let sheet: *mut AnyObject = msg_send![AnyClass::get(c"UIActivityViewController").context("no UIActivityViewController")?, alloc];
        let sheet: *mut AnyObject = msg_send![sheet, initWithActivityItems: list, applicationActivities: null_mut::<AnyObject>()];
        if sheet.is_null() {
            return Err(anyhow!("could not make the share sheet"));
        }
        // On the iPad the sheet is a popover, and needs a place to point at: the middle of the window, as before.
        let popover: *mut AnyObject = msg_send![sheet, popoverPresentationController];
        let view: *mut AnyObject = msg_send![presenter, view];
        if !popover.is_null() && !view.is_null() {
            let bounds: CGRect = msg_send![view, bounds];
            let _: () = msg_send![popover, setSourceView: view];
            let middle = CGRect { origin: CGPoint { x: bounds.size.width / 2.0, y: bounds.size.height / 2.0 }, size: CGSize { width: 0.0, height: 0.0 } };
            let _: () = msg_send![popover, setSourceRect: middle];
        }
        let _: () = msg_send![presenter, presentViewController: sheet, animated: Bool::YES, completion: None::<&block2::Block<dyn Fn()>>];
        let _: () = msg_send![sheet, release];
    }
    Ok(())
}
