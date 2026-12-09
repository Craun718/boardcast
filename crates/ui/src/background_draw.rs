//! The iPad's board going on drawing while Alcyo is away (another app in front, the floating board over it, or the
//! screen locked) and the local model draws it.
//!
//! The transcript goes on there (UIBackgroundModes: audio), and a remote model goes on drawing: its requests are
//! made from the session's own thread, and the window's pump (a timer, not the display) takes in what comes back,
//! so neither needs a frame. The local model runs on the GPU, which iPadOS forbids an app in the background, ending
//! one that tries: so it used to stop on leaving, every line queueing until the app came back, then all drawn at
//! once (TestFlight, 2026-12-06).
//!
//! What iPadOS does allow is a continued processing task that asked for the GPU (iPadOS 26+, on iPads that offer
//! it, with the Background GPU Access entitlement): crates/ui/apple/background_draw.swift. It is asked for in front,
//! as listening starts, and the local model is left running on leaving only while the system runs it; refused,
//! cancelled from the system's progress view, or not offered on this iPad, the model stops in the background as it
//! did, the lines queue in order and are drawn on return, and the floating board and the Live Activity say the board
//! will catch up then ([`Gate`]).
//!
//! The CPU is no way round it: the server inside the app is built once per process with Metal (ggml reads that once,
//! crates/agent's note_metal_check), and a 4-billion-parameter model on the CPU, slowed further in the background,
//! would take minutes a line.

/// The continued processing task, as background_draw.swift says it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    None,
    /// Submitted, not started yet.
    Waiting,
    /// Running with the GPU: the local model may draw in the background.
    Running,
    /// Refused, cancelled or expired.
    Ended,
}

impl Task {
    fn from_raw(raw: i32) -> Self {
        match raw {
            1 => Task::Waiting,
            2 => Task::Running,
            3 => Task::Ended,
            _ => Task::None,
        }
    }
}

/// What to do with the task at this pump.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    Begin,
    Progress { done: u64, total: u64 },
    End,
}

/// What the board stands at now: whether the task is wanted, and the lines heard and those still to draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    /// Listening (or lines still to draw while away), with the local model drawing the board.
    pub wanted: bool,
    /// In front, where the task may be asked for.
    pub front: bool,
    pub heard: u64,
    pub undrawn: u64,
}

/// When to ask for the task, report its progress and end it.
#[derive(Default)]
pub struct Planner {
    /// Asked for since it was last wanted: not asked again, refused or cancelled, until it is no longer wanted.
    asked: bool,
    /// The progress last reported.
    reported: Option<(u64, u64)>,
}

impl Planner {
    pub fn step(&mut self, now: Wanted, supported: bool, task: Task) -> Step {
        if !now.wanted {
            self.reported = None;
            if std::mem::take(&mut self.asked) && matches!(task, Task::Waiting | Task::Running) {
                return Step::End;
            }
            return Step::Nothing;
        }
        if !self.asked {
            // Only in front, as iPadOS asks, and where it can have the GPU: without it the task is of no use here.
            if now.front && supported {
                self.asked = true;
                return Step::Begin;
            }
            return Step::Nothing;
        }
        if task != Task::Running {
            return Step::Nothing;
        }
        // Lines drawn of those heard; one more to come while listening, so it never reads as finished.
        let total = now.heard + 1;
        let done = now.heard.saturating_sub(now.undrawn);
        if self.reported != Some((done, total)) {
            self.reported = Some((done, total));
            return Step::Progress { done, total };
        }
        Step::Nothing
    }
}

/// Whether the local model is held back: in the background without the task running it stops, and lines queue in
/// order until the app is back or the task runs again.
#[derive(Default)]
pub struct Gate {
    paused: bool,
}

impl Gate {
    /// `Some(true)`: stop the local model now (`Session::pause_local`); `Some(false)`: let it go on
    /// (`Session::resume_local`); None: as it is.
    pub fn step(&mut self, away: bool, task: Task) -> Option<bool> {
        let pause = away && task != Task::Running;
        (pause != self.paused).then(|| {
            self.paused = pause;
            pause
        })
    }

    /// Lines wait for the app to come back.
    pub fn paused(&self) -> bool {
        self.paused
    }
}

/// The task, kept in step with listening and the board.
#[derive(Default)]
pub struct BackgroundDrawing {
    planner: Planner,
    pub gate: Gate,
}

impl BackgroundDrawing {
    /// Called with every pump: asks for, reports on or ends the task. `title` and `subtitle` make the words the
    /// system shows, made only when wanted.
    pub fn sync(&mut self, now: Wanted, words: impl Fn(u64) -> (String, String)) {
        let task = self.task();
        match self.planner.step(now, platform::supported(), task) {
            Step::Nothing => {}
            Step::Begin => {
                let (title, subtitle) = words(now.undrawn);
                let begun = platform::begin(&title, &subtitle);
                alcyo_diag::event("model.background_task", serde_json::json!({ "begun": begun }));
            }
            Step::Progress { done, total } => platform::progress(done, total, &words(now.undrawn).1),
            Step::End => platform::end(),
        }
    }

    pub fn task(&self) -> Task {
        Task::from_raw(platform::state())
    }
}

#[cfg(target_os = "ios")]
mod platform {
    use std::ffi::{c_char, CString};

    extern "C" {
        fn alcyo_draw_task_supported() -> bool;
        fn alcyo_draw_task_begin(title: *const c_char, subtitle: *const c_char) -> bool;
        fn alcyo_draw_task_progress(done: i64, total: i64, subtitle: *const c_char);
        fn alcyo_draw_task_end();
        fn alcyo_draw_task_state() -> i32;
    }

    fn c(text: &str) -> CString {
        CString::new(text.replace('\0', "")).unwrap_or_default()
    }

    pub fn supported() -> bool {
        // SAFETY: a plain call.
        unsafe { alcyo_draw_task_supported() }
    }

    pub fn begin(title: &str, subtitle: &str) -> bool {
        let (title, subtitle) = (c(title), c(subtitle));
        // SAFETY: the strings live across the call, which copies them.
        unsafe { alcyo_draw_task_begin(title.as_ptr(), subtitle.as_ptr()) }
    }

    pub fn progress(done: u64, total: u64, subtitle: &str) {
        let subtitle = c(subtitle);
        // SAFETY: as above.
        unsafe { alcyo_draw_task_progress(done as i64, total as i64, subtitle.as_ptr()) }
    }

    pub fn end() {
        // SAFETY: a plain call.
        unsafe { alcyo_draw_task_end() }
    }

    pub fn state() -> i32 {
        // SAFETY: a plain call.
        unsafe { alcyo_draw_task_state() }
    }
}

#[cfg(not(target_os = "ios"))]
mod platform {
    pub fn supported() -> bool {
        false
    }
    pub fn begin(_: &str, _: &str) -> bool {
        false
    }
    pub fn progress(_: u64, _: u64, _: &str) {}
    pub fn end() {}
    pub fn state() -> i32 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(front: bool, heard: u64, undrawn: u64) -> Wanted {
        Wanted { wanted: true, front, heard, undrawn }
    }

    #[test]
    fn asked_for_once_in_front_as_listening_starts_and_ended_when_it_stops() {
        let mut p = Planner::default();
        assert_eq!(p.step(Wanted::default(), true, Task::None), Step::Nothing);
        assert_eq!(p.step(wanted(true, 0, 0), true, Task::None), Step::Begin);
        assert_eq!(p.step(wanted(true, 0, 0), true, Task::Waiting), Step::Nothing, "not asked again while it waits");
        assert_eq!(p.step(wanted(true, 0, 0), true, Task::Running), Step::Progress { done: 0, total: 1 });
        assert_eq!(p.step(wanted(true, 0, 0), true, Task::Running), Step::Nothing, "the same progress is not said again");
        assert_eq!(p.step(Wanted::default(), true, Task::Running), Step::End);
        assert_eq!(p.step(Wanted::default(), true, Task::None), Step::Nothing);
        assert_eq!(p.step(wanted(true, 5, 0), true, Task::None), Step::Begin, "the next listening asks again");
    }

    #[test]
    fn never_asked_from_the_background_nor_where_the_gpu_is_not_offered() {
        let mut p = Planner::default();
        assert_eq!(p.step(wanted(false, 0, 0), true, Task::None), Step::Nothing, "away");
        assert_eq!(p.step(wanted(true, 0, 0), false, Task::None), Step::Nothing, "no GPU in the background on this iPad");
        assert_eq!(p.step(Wanted::default(), false, Task::None), Step::Nothing, "nothing to end");
    }

    #[test]
    fn refused_or_cancelled_it_is_not_asked_again_until_listening_starts_again() {
        let mut p = Planner::default();
        assert_eq!(p.step(wanted(true, 0, 0), true, Task::None), Step::Begin);
        assert_eq!(p.step(wanted(true, 3, 1), true, Task::Ended), Step::Nothing);
        assert_eq!(p.step(wanted(true, 4, 0), true, Task::Ended), Step::Nothing);
        assert_eq!(p.step(Wanted::default(), true, Task::Ended), Step::Nothing, "nothing left to end");
        assert_eq!(p.step(wanted(true, 4, 0), true, Task::Ended), Step::Begin);
    }

    #[test]
    fn progress_is_lines_drawn_of_lines_heard_and_never_finished_while_wanted() {
        let mut p = Planner::default();
        p.step(wanted(true, 0, 0), true, Task::None);
        assert_eq!(p.step(wanted(false, 4, 3), true, Task::Running), Step::Progress { done: 1, total: 5 });
        assert_eq!(p.step(wanted(false, 4, 0), true, Task::Running), Step::Progress { done: 4, total: 5 });
        assert_eq!(p.step(wanted(false, 9, 0), true, Task::Running), Step::Progress { done: 9, total: 10 });
    }

    #[test]
    fn the_local_model_stops_away_unless_the_task_runs_and_goes_on_when_back() {
        let mut g = Gate::default();
        assert_eq!(g.step(false, Task::None), None, "in front, as it is");
        assert_eq!(g.step(true, Task::Running), None, "away with the task: it goes on drawing");
        assert!(!g.paused());
        assert_eq!(g.step(true, Task::Ended), Some(true), "cancelled away: it stops at once");
        assert!(g.paused());
        assert_eq!(g.step(true, Task::Ended), None, "and is not stopped twice");
        assert_eq!(g.step(false, Task::Ended), Some(false), "back: the queued lines are drawn");
        assert_eq!(g.step(true, Task::None), Some(true), "away without a task: it stops");
        assert_eq!(g.step(true, Task::Waiting), None, "a task not yet running is no leave to use the GPU");
        assert_eq!(g.step(false, Task::Waiting), Some(false));
    }
}
