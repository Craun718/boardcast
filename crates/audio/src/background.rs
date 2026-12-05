//! Listening while the iPad shows another app, or is locked (UIBackgroundModes: audio). Two things to keep track of,
//! kept apart from the window so they can be tested here:
//!
//! - [`Interruption`]: the system takes the microphone (a call answered, Siri, an app whose sound does not mix), so
//!   listening stops as if paused, and goes on in the same meeting when the system says it may, when the app comes
//!   back after the interruption ended, or when Resume is pressed.
//! - [`Away`]: how long the app was in the background while listening, and how many lines came meanwhile, for the
//!   quiet "Kept listening while you were away" on return.

use std::time::Duration;

/// What the window should do about listening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Nothing,
    /// Stop listening without wrapping the meeting up: it is only paused.
    Pause,
    /// Listen again, into the meeting that was paused.
    Resume,
}

/// Listening the system cut off.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Paused {
    meeting: String,
    /// Another app took the microphone, rather than the iPad turning it off (a cover closed).
    by_app: bool,
    /// The system said the interruption is over, without saying to resume: done on return to the app.
    over: bool,
}

/// Listening paused by the system, if it is.
#[derive(Clone, Debug, Default)]
pub struct Interruption {
    paused: Option<Paused>,
    /// What the last interruption was, for a resume that fails after it.
    by_app: bool,
}

impl Interruption {
    /// The system cut listening off. Only listening going on is paused; one already paused stays so, as
    /// another interruption has begun.
    pub fn began(&mut self, by_app: bool, listening: bool, meeting: &str) -> Do {
        self.by_app = by_app;
        if listening {
            self.paused = Some(Paused { meeting: meeting.to_string(), by_app, over: false });
            return Do::Pause;
        }
        if let Some(paused) = &mut self.paused {
            paused.by_app = by_app;
            paused.over = false;
        }
        Do::Nothing
    }

    /// The interruption is over. With `resume` the system says to carry on, and listening does, even in the
    /// background. Otherwise it goes on now if the app is `in_front` (it came back before the end was heard), and
    /// else waits for it to come back ([`Interruption::back`]) or for Resume.
    pub fn ended(&mut self, resume: bool, meeting: &str, in_front: bool) -> Do {
        let Some(paused) = &mut self.paused else { return Do::Nothing };
        paused.over = true;
        if resume || in_front {
            self.resume(meeting)
        } else {
            Do::Nothing
        }
    }

    /// The app is in front again: listening goes on if the interruption is over, and otherwise waits for Resume.
    pub fn back(&mut self, meeting: &str) -> Do {
        if self.paused.as_ref().is_some_and(|p| p.over) {
            self.resume(meeting)
        } else {
            Do::Nothing
        }
    }

    /// Resume was pressed, or the system said to: into the meeting that was paused, and no other. A meeting
    /// opened meanwhile has its own listening to start by hand.
    pub fn resume(&mut self, meeting: &str) -> Do {
        match self.paused.take() {
            Some(paused) if paused.meeting == meeting => Do::Resume,
            _ => Do::Nothing,
        }
    }

    /// Listening could not start again (the call still has the microphone, or iPadOS would not let it start in the
    /// background): paused again, to be tried on the way back to the app when it failed in the background, and only
    /// by Resume when it failed in front.
    pub fn resume_failed(&mut self, meeting: &str, in_front: bool) {
        self.paused = Some(Paused { meeting: meeting.to_string(), by_app: self.by_app, over: !in_front });
    }

    /// Listening was started or stopped by hand, or the meeting closed: nothing is paused any more.
    pub fn forget(&mut self) {
        self.paused = None;
    }

    /// What to say in `meeting` while it is paused: Some(true) when another app took the microphone, Some(false) when
    /// the iPad turned it off.
    pub fn paused_by_app(&self, meeting: &str) -> Option<bool> {
        self.paused.as_ref().filter(|p| p.meeting == meeting).map(|p| p.by_app)
    }
}

/// Time in the background shorter than this is not worth a word on return.
pub const AWAY_WORTH_SAYING: Duration = Duration::from_secs(60);

/// What the window says on return after listening in the background: for how many minutes, and how many lines
/// came meanwhile. None when the time away was short.
pub fn away_note(away: Duration, lines_before: usize, lines_now: usize) -> Option<(u64, usize)> {
    if away < AWAY_WORTH_SAYING {
        return None;
    }
    let minutes = (away.as_secs() + 30) / 60;
    Some((minutes.max(1), lines_now.saturating_sub(lines_before)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_pauses_listening_and_its_end_resumes_it_in_the_same_meeting() {
        let mut i = Interruption::default();
        assert_eq!(i.began(true, true, "m1"), Do::Pause);
        assert_eq!(i.paused_by_app("m1"), Some(true));
        assert_eq!(i.ended(true, "m1", false), Do::Resume);
        assert_eq!(i.paused_by_app("m1"), None);
    }

    #[test]
    fn without_should_resume_listening_waits_for_the_return_to_the_app() {
        let mut i = Interruption::default();
        i.began(true, true, "m1");
        assert_eq!(i.ended(false, "m1", false), Do::Nothing);
        assert_eq!(i.paused_by_app("m1"), Some(true));
        assert_eq!(i.back("m1"), Do::Resume);
        // Coming back is said twice (foreground, then active): the second time finds nothing to do.
        assert_eq!(i.back("m1"), Do::Nothing);
    }

    #[test]
    fn an_end_heard_after_coming_back_resumes_at_once() {
        let mut i = Interruption::default();
        i.began(true, true, "m1");
        assert_eq!(i.back("m1"), Do::Nothing);
        assert_eq!(i.ended(false, "m1", true), Do::Resume);
    }

    #[test]
    fn coming_back_during_the_call_waits_for_resume() {
        let mut i = Interruption::default();
        i.began(true, true, "m1");
        assert_eq!(i.back("m1"), Do::Nothing);
        assert_eq!(i.paused_by_app("m1"), Some(true));
        assert_eq!(i.resume("m1"), Do::Resume);
    }

    #[test]
    fn nothing_listening_is_nothing_to_pause() {
        let mut i = Interruption::default();
        assert_eq!(i.began(true, false, "m1"), Do::Nothing);
        assert_eq!(i.ended(true, "m1", false), Do::Nothing);
        assert_eq!(i.back("m1"), Do::Nothing);
    }

    #[test]
    fn another_meeting_is_never_resumed_into() {
        let mut i = Interruption::default();
        i.began(true, true, "m1");
        // Nor told it is paused.
        assert_eq!(i.paused_by_app("m2"), None);
        assert_eq!(i.ended(true, "m2", false), Do::Nothing);
        assert_eq!(i.paused_by_app("m1"), None);
    }

    #[test]
    fn a_second_interruption_while_paused_starts_the_wait_again() {
        let mut i = Interruption::default();
        i.began(true, true, "m1");
        i.ended(false, "m1", false);
        // Siri, say, then the cover closed: still paused, now by the iPad, and the end is not yet said.
        assert_eq!(i.began(false, false, "m1"), Do::Nothing);
        assert_eq!(i.paused_by_app("m1"), Some(false));
        assert_eq!(i.back("m1"), Do::Nothing);
    }

    #[test]
    fn a_failed_resume_is_tried_again_on_return_only_if_it_failed_away() {
        let mut i = Interruption::default();
        i.began(true, true, "m1");
        assert_eq!(i.ended(true, "m1", false), Do::Resume);
        i.resume_failed("m1", false);
        assert_eq!(i.paused_by_app("m1"), Some(true));
        assert_eq!(i.back("m1"), Do::Resume);
        i.resume_failed("m1", true);
        assert_eq!(i.back("m1"), Do::Nothing);
        assert_eq!(i.resume("m1"), Do::Resume);
    }

    #[test]
    fn listening_by_hand_forgets_the_pause() {
        let mut i = Interruption::default();
        i.began(true, true, "m1");
        i.forget();
        assert_eq!(i.ended(true, "m1", false), Do::Nothing);
    }

    #[test]
    fn the_time_away_is_said_in_whole_minutes_once_it_is_worth_saying() {
        assert_eq!(away_note(Duration::from_secs(59), 3, 9), None);
        assert_eq!(away_note(Duration::from_secs(60), 3, 9), Some((1, 6)));
        assert_eq!(away_note(Duration::from_secs(12 * 60 + 29), 0, 38), Some((12, 38)));
        assert_eq!(away_note(Duration::from_secs(12 * 60 + 30), 0, 38), Some((13, 38)));
        // Lines deleted meanwhile are not counted below none.
        assert_eq!(away_note(Duration::from_secs(120), 5, 2), Some((2, 0)));
    }
}
