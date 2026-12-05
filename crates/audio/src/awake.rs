//! Staying awake while listening. A meeting can run an hour with nobody touching the computer, and the system
//! would rather save power: a Mac puts an app it thinks idle into App Nap (an app making sound is spared, one
//! listening is not), Windows 11 runs it on efficiency cores under EcoQoS, and every system sleeps when idle.
//! While listening, and only then, [`Awake`] asks each not to:
//!
//! - macOS: `NSProcessInfo beginActivityWithOptions:reason:` with `NSActivityUserInitiated` (which includes
//!   `NSActivityIdleSystemSleepDisabled`), ended with `endActivity:`.
//! - Windows: `SetProcessInformation(ProcessPowerThrottling)` to opt out of EcoQoS, and
//!   `SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED)` against idle sleep, both undone after.
//! - Linux: a logind inhibitor lock, `Inhibit("sleep:idle", …)` on the system bus, held as a file descriptor
//!   and released by closing it; failing that, the desktop portal's `Inhibit`, released by closing its request.
//!
//! The screen may still dim and lock: listening does not need it. Each is best effort: one the system refuses is
//! a line in the log, and listening goes on. All of them end with the process too, so an app that quits, or
//! is ended, holds nothing.

use anyhow::Result;

/// Why the system is asked to stay awake, as it shows in Activity Monitor, `systemd-inhibit --list` and the like.
pub const REASON: &str = "Listening to a meeting";

/// What holds a system awake, from [`Backend::begin`] until the token it gave back is handed to [`Backend::end`].
pub trait Backend {
    type Token;
    fn begin(&mut self, reason: &str) -> Result<Self::Token>;
    fn end(&mut self, token: Self::Token);
}

/// Held while listening: the system stays awake from when it is made until it is dropped. One the system
/// refused holds nothing, and dropping it does nothing.
pub struct Awake<B: Backend = Platform> {
    backend: B,
    token: Option<B::Token>,
}

impl Awake {
    /// Ask this system to stay awake, until the guard is dropped.
    pub fn while_listening() -> Self {
        Self::with(Platform::default())
    }
}

impl<B: Backend> Awake<B> {
    pub fn with(mut backend: B) -> Self {
        let token = match backend.begin(REASON) {
            Ok(token) => Some(token),
            Err(e) => {
                eprintln!("staying awake while listening: {e:#}");
                alcyo_diag::event("awake", serde_json::json!({ "held": false, "error": format!("{e:#}") }));
                None
            }
        };
        Self { backend, token }
    }

    /// Whether the system agreed.
    pub fn held(&self) -> bool {
        self.token.is_some()
    }
}

impl<B: Backend> Drop for Awake<B> {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            self.backend.end(token);
        }
    }
}

/// This system's way of staying awake.
#[derive(Default)]
pub struct Platform;

#[cfg(target_os = "macos")]
mod platform {
    use anyhow::Result;
    use objc2::rc::Retained;
    use objc2::runtime::{NSObjectProtocol, ProtocolObject};
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

    /// The activity NSProcessInfo gave, to end it with.
    pub struct Token(Retained<ProtocolObject<dyn NSObjectProtocol>>);

    impl super::Backend for super::Platform {
        type Token = Token;

        fn begin(&mut self, reason: &str) -> Result<Token> {
            // User initiated: no App Nap, no throttled timers, and no idle sleep of the system (the display may sleep).
            let options = NSActivityOptions::UserInitiated | NSActivityOptions::IdleSystemSleepDisabled;
            let activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &NSString::from_str(reason));
            Ok(Token(activity))
        }

        fn end(&mut self, token: Token) {
            // SAFETY: the token is the one beginActivityWithOptions:reason: returned, ended once.
            unsafe { NSProcessInfo::processInfo().endActivity(&token.0) };
        }
    }
}

#[cfg(windows)]
mod platform {
    use anyhow::{bail, Result};
    use std::sync::mpsc::{channel, Sender};
    use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_STATE,
    };

    /// Ends the thread that holds the execution state, when dropped or sent to.
    pub struct Token(Sender<()>);

    /// Opt out of EcoQoS (`throttle` false), or leave it to the system again (true).
    fn throttling(throttle: bool) -> Result<()> {
        // Controlling execution speed with its state off is "never throttle"; controlling nothing is the default.
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: if throttle { 0 } else { PROCESS_POWER_THROTTLING_EXECUTION_SPEED },
            StateMask: 0,
        };
        // SAFETY: the pseudo-handle of this process, and a state of the size given, alive through the call.
        let ok = unsafe { SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const state).cast(), size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32) };
        if ok == 0 {
            bail!("SetProcessInformation(ProcessPowerThrottling): {}", std::io::Error::last_os_error());
        }
        Ok(())
    }

    impl super::Backend for super::Platform {
        type Token = Token;

        fn begin(&mut self, _reason: &str) -> Result<Token> {
            // Windows 10 before 1709 has no power throttling: the sleep request below still holds.
            if let Err(e) = throttling(false) {
                eprintln!("staying awake while listening: {e:#}");
            }
            // The execution state belongs to the thread that set it, so a thread of its own holds it until told.
            let (tx, rx) = channel::<()>();
            let (said, heard) = channel::<bool>();
            std::thread::Builder::new().name("awake".into()).spawn(move || {
                // SAFETY: plain flags; the call has no other effect than the state it sets.
                let held = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) } != 0;
                let _ = said.send(held);
                let _ = rx.recv();
                // SAFETY: as above, clearing what was set.
                unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
            })?;
            if !heard.recv().unwrap_or(false) {
                bail!("SetThreadExecutionState refused: {}", std::io::Error::last_os_error());
            }
            Ok(Token(tx))
        }

        fn end(&mut self, token: Token) {
            drop(token);
            if let Err(e) = throttling(true) {
                eprintln!("staying awake while listening: {e:#}");
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use anyhow::{anyhow, Context, Result};
    use std::collections::HashMap;
    use std::sync::mpsc::{channel, Sender};
    use zbus::blocking::Connection;
    use zbus::zvariant::{OwnedFd, OwnedObjectPath, Value};

    /// Ends the thread that holds the inhibitor, when dropped.
    pub struct Token(#[allow(dead_code)] Sender<()>);

    /// What keeps the system from sleeping until it is dropped.
    enum Held {
        /// logind's lock: released when the descriptor is closed.
        Logind(#[allow(dead_code)] OwnedFd),
        /// The portal's: released when its request is closed, or the connection is.
        Portal(Connection, OwnedObjectPath),
    }

    fn logind(reason: &str) -> Result<Held> {
        let bus = Connection::system().context("the system bus")?;
        let reply = bus
            .call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1", Some("org.freedesktop.login1.Manager"), "Inhibit", &("sleep:idle", "Alcyo", reason, "block"))
            .context("logind's Inhibit")?;
        Ok(Held::Logind(reply.body().deserialize::<OwnedFd>()?))
    }

    fn portal(reason: &str) -> Result<Held> {
        let bus = Connection::session().context("the session bus")?;
        // Suspend (4) and idle (8); no window to name.
        let options = HashMap::from([("reason", Value::from(reason))]);
        let reply = bus
            .call_method(Some("org.freedesktop.portal.Desktop"), "/org/freedesktop/portal/desktop", Some("org.freedesktop.portal.Inhibit"), "Inhibit", &("", 4u32 | 8u32, options))
            .context("the portal's Inhibit")?;
        let request = reply.body().deserialize::<OwnedObjectPath>()?;
        Ok(Held::Portal(bus, request))
    }

    impl Drop for Held {
        fn drop(&mut self) {
            if let Held::Portal(bus, request) = self {
                let _ = bus.call_method(Some("org.freedesktop.portal.Desktop"), request.as_str(), Some("org.freedesktop.portal.Request"), "Close", &());
            }
        }
    }

    impl super::Backend for super::Platform {
        type Token = Token;

        fn begin(&mut self, reason: &str) -> Result<Token> {
            // On a thread of its own, as a bus that does not answer would hold up the window for its timeout.
            let (tx, rx) = channel::<()>();
            let reason = reason.to_string();
            std::thread::Builder::new()
                .name("awake".into())
                .spawn(move || {
                    let held = logind(&reason).or_else(|first| portal(&reason).map_err(|second| anyhow!("{first:#}; {second:#}")));
                    match &held {
                        Ok(_) => alcyo_diag::event("awake", serde_json::json!({ "held": true })),
                        Err(e) => {
                            eprintln!("staying awake while listening: {e:#}");
                            alcyo_diag::event("awake", serde_json::json!({ "held": false, "error": format!("{e:#}") }));
                        }
                    }
                    // Until listening stops; then the lock goes with `held`.
                    let _ = rx.recv();
                    drop(held);
                })
                .context("starting the thread that keeps the system awake")?;
            Ok(Token(tx))
        }

        fn end(&mut self, token: Token) {
            drop(token);
        }
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
mod platform {
    use anyhow::Result;

    impl super::Backend for super::Platform {
        type Token = ();

        /// The iPad keeps listening in the background by its audio mode instead (UIBackgroundModes).
        fn begin(&mut self, _reason: &str) -> Result<()> {
            Ok(())
        }

        fn end(&mut self, _token: ()) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Writes down what it is asked, and refuses when told to.
    #[derive(Clone, Default)]
    struct Mock {
        said: Rc<RefCell<Vec<String>>>,
        refuse: bool,
        next: Rc<RefCell<u32>>,
    }

    impl Backend for Mock {
        type Token = u32;

        fn begin(&mut self, reason: &str) -> Result<u32> {
            if self.refuse {
                self.said.borrow_mut().push("refused".into());
                return Err(anyhow!("no"));
            }
            let token = {
                let mut next = self.next.borrow_mut();
                *next += 1;
                *next
            };
            self.said.borrow_mut().push(format!("begin {token} {reason}"));
            Ok(token)
        }

        fn end(&mut self, token: u32) {
            self.said.borrow_mut().push(format!("end {token}"));
        }
    }

    #[test]
    fn held_from_when_made_until_dropped() {
        let mock = Mock::default();
        let awake = Awake::with(mock.clone());
        assert!(awake.held());
        assert_eq!(*mock.said.borrow(), [format!("begin 1 {REASON}")]);
        drop(awake);
        assert_eq!(*mock.said.borrow(), [format!("begin 1 {REASON}"), "end 1".into()]);
    }

    #[test]
    fn listening_again_holds_again_and_each_ends_what_it_began() {
        let mock = Mock::default();
        let mut awake = Some(Awake::with(mock.clone()));
        // Stopping, then starting: the old guard is let go before the new one is made, as `Option::take` does.
        awake.take();
        awake = Some(Awake::with(mock.clone()));
        drop(awake);
        assert_eq!(*mock.said.borrow(), [format!("begin 1 {REASON}"), "end 1".into(), format!("begin 2 {REASON}"), "end 2".into()]);
    }

    #[test]
    fn replacing_a_guard_begins_the_new_one_before_ending_the_old() {
        // Assigning over a guard makes the new one first: the system is never let go in between.
        let mock = Mock::default();
        let mut awake = Awake::with(mock.clone());
        assert!(awake.held());
        awake = Awake::with(mock.clone());
        assert_eq!(*mock.said.borrow(), [format!("begin 1 {REASON}"), format!("begin 2 {REASON}"), "end 1".into()]);
        drop(awake);
        assert_eq!(mock.said.borrow().last().map(String::as_str), Some("end 2"));
    }

    #[test]
    fn a_refusal_holds_nothing_and_ends_nothing() {
        let mock = Mock { refuse: true, ..Mock::default() };
        let awake = Awake::with(mock.clone());
        assert!(!awake.held());
        drop(awake);
        assert_eq!(*mock.said.borrow(), ["refused"]);
    }

    #[test]
    fn this_system_can_be_asked_and_let_go() {
        // Best effort on whatever runs the tests (a CI machine may have no bus or no logind): it must not panic.
        drop(Awake::while_listening());
    }
}
