//! The Home Screen's quick actions, a long press on Alcyo's icon (TestFlight 0.36.1, item 3): Start listening, New
//! meeting and Import, which Info.plist lists (UIApplicationShortcutItems, their titles in each language's
//! InfoPlist.strings), and the meeting last worked on, which the app keeps up to date here as meetings change.
//!
//! iOS hands a chosen action to the window scene's delegate: in `scene:willConnectToSession:options:` when it
//! launches the app for it, and in `windowScene:performActionForShortcutItem:completionHandler:` when the app was
//! already running. The delegate is GPUI's (GPUIIosSceneDelegate), so the app adds the second to it and wraps the
//! first, at the moment GPUI names it as the scene's delegate class and before any scene connects. What was chosen
//! waits in [`take`] for the window, which acts on it at its next pump (`Workbench::pump_quick_actions`).

use std::sync::Mutex;

/// The actions' types, as Info.plist names the fixed ones; the meeting's carries its id after the prefix.
pub const LISTEN: &str = "app.alcyo.board.listen";
pub const NEW_MEETING: &str = "app.alcyo.board.new-meeting";
pub const IMPORT: &str = "app.alcyo.board.import";
pub const OPEN: &str = "app.alcyo.board.open:";

/// A quick action chosen on the Home Screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Listen,
    NewMeeting,
    Import,
    /// The meeting with this id.
    Open(String),
}

impl Action {
    /// The action's type, as iOS hands it back.
    pub fn kind(&self) -> String {
        match self {
            Action::Listen => LISTEN.into(),
            Action::NewMeeting => NEW_MEETING.into(),
            Action::Import => IMPORT.into(),
            Action::Open(id) => format!("{OPEN}{id}"),
        }
    }

    /// The action of that type; none for one the app does not know (an older build's).
    pub fn parse(kind: &str) -> Option<Self> {
        match kind {
            LISTEN => Some(Action::Listen),
            NEW_MEETING => Some(Action::NewMeeting),
            IMPORT => Some(Action::Import),
            _ => kind.strip_prefix(OPEN).filter(|id| !id.is_empty()).map(|id| Action::Open(id.to_string())),
        }
    }
}

/// What the window does for an action, given whether it is listening and whether the meeting on screen has
/// anything in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Already listening: the app comes forward, and nothing else.
    Nothing,
    /// Start listening: in a new meeting first when the one on screen has something in it.
    Listen { new_meeting: bool },
    /// The new meeting's dialog, as the meetings list's New meeting opens it.
    NewMeeting,
    Import,
    Open(String),
}

pub fn route(action: &Action, listening: bool, has_content: bool) -> Step {
    match action {
        Action::Listen if listening => Step::Nothing,
        Action::Listen => Step::Listen { new_meeting: has_content },
        Action::NewMeeting => Step::NewMeeting,
        Action::Import => Step::Import,
        Action::Open(id) => Step::Open(id.clone()),
    }
}

/// The meeting last worked on, as its quick action shows it: its title, and when it began and who spoke.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub id: String,
    pub title: String,
    pub subtitle: String,
}

static CHOSEN: Mutex<Vec<Action>> = Mutex::new(Vec::new());

/// Note an action chosen, for the window.
pub fn chosen(kind: &str) {
    if let Some(action) = Action::parse(kind) {
        CHOSEN.lock().unwrap_or_else(|e| e.into_inner()).push(action);
    }
}

/// What was chosen since last asked.
pub fn take() -> Vec<Action> {
    std::mem::take(&mut *CHOSEN.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Get ready to hear the Home Screen's actions: before the app runs, so the one it is launched for is heard too.
pub fn install() {
    #[cfg(target_os = "ios")]
    ios::install();
}

/// Show the meeting last worked on among the actions (or none), after the fixed ones.
pub fn set_recent(recent: Option<&Recent>) {
    #[cfg(target_os = "ios")]
    ios::set_recent(recent);
    #[cfg(not(target_os = "ios"))]
    let _ = recent;
}

#[cfg(target_os = "ios")]
mod ios {
    use super::Recent;
    use block2::Block;
    use objc2::ffi;
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::{msg_send, sel};
    use std::ffi::{c_char, CStr, CString};
    use std::ptr::null_mut;
    use std::sync::OnceLock;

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
        let Ok(text) = CString::new(text.replace('\0', "")) else { return null_mut() };
        let Some(class) = AnyClass::get(c"NSString") else { return null_mut() };
        unsafe { msg_send![class, stringWithUTF8String: text.as_ptr()] }
    }

    /// A shortcut item's type, noted for the window.
    unsafe fn note(item: *mut AnyObject) {
        if item.is_null() {
            return;
        }
        let kind: *mut AnyObject = unsafe { msg_send![item, type] };
        super::chosen(&unsafe { text(kind) });
    }

    type SetClass = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *const AnyClass);
    type WillConnect = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject, *mut AnyObject);

    static SET_CLASS: OnceLock<SetClass> = OnceLock::new();
    static WILL_CONNECT: OnceLock<WillConnect> = OnceLock::new();
    static HOOKED: OnceLock<()> = OnceLock::new();

    /// `-[UISceneConfiguration setDelegateClass:]`, wrapped: the class GPUI names is given the quick actions'
    /// methods before UIKit makes a delegate of it.
    unsafe extern "C-unwind" fn set_delegate_class(this: *mut AnyObject, cmd: Sel, class: *const AnyClass) {
        if let Some(original) = SET_CLASS.get() {
            unsafe { original(this, cmd, class) };
        }
        if let Some(class) = unsafe { class.as_ref() } {
            unsafe { hook(class) };
        }
    }

    /// `scene:willConnectToSession:options:`, wrapped: the action the app was launched for, if any, then GPUI's own.
    unsafe extern "C-unwind" fn will_connect(this: *mut AnyObject, cmd: Sel, scene: *mut AnyObject, session: *mut AnyObject, options: *mut AnyObject) {
        if !options.is_null() {
            let item: *mut AnyObject = unsafe { msg_send![options, shortcutItem] };
            unsafe { note(item) };
        }
        if let Some(original) = WILL_CONNECT.get() {
            unsafe { original(this, cmd, scene, session, options) };
        }
    }

    /// `windowScene:performActionForShortcutItem:completionHandler:`: an action chosen while the app runs.
    unsafe extern "C-unwind" fn perform(_this: *mut AnyObject, _cmd: Sel, _scene: *mut AnyObject, item: *mut AnyObject, done: *mut Block<dyn Fn(Bool)>) {
        unsafe { note(item) };
        if let Some(done) = unsafe { done.as_ref() } {
            done.call((Bool::YES,));
        }
    }

    /// Give the scene delegate's class the quick actions' methods, once.
    unsafe fn hook(class: &AnyClass) {
        if class.name() != c"GPUIIosSceneDelegate" || HOOKED.set(()).is_err() {
            return;
        }
        let cls = class as *const AnyClass as *mut AnyClass;
        unsafe {
            let connect = ffi::class_getInstanceMethod(cls, sel!(scene:willConnectToSession:options:));
            if !connect.is_null() {
                let ours: Imp = std::mem::transmute::<WillConnect, Imp>(will_connect);
                if let Some(original) = ffi::method_setImplementation(connect, ours) {
                    let _ = WILL_CONNECT.set(std::mem::transmute::<Imp, WillConnect>(original));
                }
            }
            let perform: Imp = std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject, *mut Block<dyn Fn(Bool)>), Imp>(perform);
            ffi::class_addMethod(cls, sel!(windowScene:performActionForShortcutItem:completionHandler:), perform, c"v@:@@@?".as_ptr());
        }
    }

    pub(super) fn install() {
        // GPUI registers its delegate's class on first use: if that has happened, hook it now; otherwise when it is
        // named as a scene's delegate class, which comes before any scene connects.
        if let Some(class) = AnyClass::get(c"GPUIIosSceneDelegate") {
            unsafe { hook(class) };
        }
        let Some(configuration) = AnyClass::get(c"UISceneConfiguration") else { return };
        let cls = configuration as *const AnyClass as *mut AnyClass;
        unsafe {
            let method = ffi::class_getInstanceMethod(cls, sel!(setDelegateClass:));
            if method.is_null() || SET_CLASS.get().is_some() {
                return;
            }
            let ours: Imp = std::mem::transmute::<SetClass, Imp>(set_delegate_class);
            if let Some(original) = ffi::method_setImplementation(method, ours) {
                let _ = SET_CLASS.set(std::mem::transmute::<Imp, SetClass>(original));
            }
        }
    }

    /// The fixed actions come from Info.plist; this sets the one dynamic action, the meeting last worked on, with
    /// the clock-and-arrow symbol. On the main thread, where the window's pump runs.
    pub(super) fn set_recent(recent: Option<&Recent>) {
        unsafe {
            let Some(app_class) = AnyClass::get(c"UIApplication") else { return };
            let app: *mut AnyObject = msg_send![app_class, sharedApplication];
            if app.is_null() {
                return;
            }
            let Some(array_class) = AnyClass::get(c"NSArray") else { return };
            let items: *mut AnyObject = match recent {
                Some(recent) => {
                    let (Some(item_class), Some(icon_class)) = (AnyClass::get(c"UIApplicationShortcutItem"), AnyClass::get(c"UIApplicationShortcutIcon")) else { return };
                    let icon: *mut AnyObject = msg_send![icon_class, iconWithSystemImageName: ns_string("clock.arrow.circlepath")];
                    let item: *mut AnyObject = msg_send![item_class, alloc];
                    let item: *mut AnyObject = msg_send![
                        item,
                        initWithType: ns_string(&super::Action::Open(recent.id.clone()).kind()),
                        localizedTitle: ns_string(&recent.title),
                        localizedSubtitle: ns_string(&recent.subtitle),
                        icon: icon,
                        userInfo: null_mut::<AnyObject>()
                    ];
                    if item.is_null() {
                        return;
                    }
                    let list: *mut AnyObject = msg_send![array_class, arrayWithObject: item];
                    ffi::objc_release(item);
                    list
                }
                None => msg_send![array_class, array],
            };
            let _: () = msg_send![app, setShortcutItems: items];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_s_type_reads_back_as_the_action() {
        for action in [Action::Listen, Action::NewMeeting, Action::Import, Action::Open("2026-12-11-1908".into())] {
            assert_eq!(Action::parse(&action.kind()), Some(action));
        }
        assert_eq!(Action::parse(OPEN), None, "a meeting's action without its id");
        assert_eq!(Action::parse("app.alcyo.board.something-new"), None);
        assert_eq!(Action::parse(""), None);
    }

    #[test]
    fn the_fixed_actions_are_the_ones_info_plist_lists() {
        let plist = include_str!("../../../packaging/ios/Info.plist.in");
        for kind in [LISTEN, NEW_MEETING, IMPORT] {
            assert!(plist.contains(&format!("<string>{kind}</string>")), "{kind} is not in Info.plist");
        }
        // At most four in all: the three fixed ones and the meeting last worked on.
        assert_eq!(plist.matches("<key>UIApplicationShortcutItemType</key>").count(), 3);
    }

    #[test]
    fn each_action_goes_where_its_name_says() {
        assert_eq!(route(&Action::Listen, false, false), Step::Listen { new_meeting: false }, "an empty meeting listens as it is");
        assert_eq!(route(&Action::Listen, false, true), Step::Listen { new_meeting: true }, "one with something in it is kept, and a new one listens");
        assert_eq!(route(&Action::Listen, true, true), Step::Nothing, "already listening");
        assert_eq!(route(&Action::NewMeeting, true, true), Step::NewMeeting);
        assert_eq!(route(&Action::Import, false, true), Step::Import);
        assert_eq!(route(&Action::Open("m1".into()), true, false), Step::Open("m1".into()));
    }

    #[test]
    fn what_was_chosen_is_taken_once_in_order() {
        let _ = take();
        chosen(IMPORT);
        chosen("not ours");
        chosen(&Action::Open("m2".into()).kind());
        assert_eq!(take(), [Action::Import, Action::Open("m2".into())]);
        assert!(take().is_empty());
    }
}
