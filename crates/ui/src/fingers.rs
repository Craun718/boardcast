//! Telling apart what fingers do on the iPad's board: a two-finger tap that undoes, and two fingers that pan and
//! pinch it. iPadOS reports both at once, and the board must not take one for the other.
//!
//! A two-finger tap undoes and a three-finger tap redoes, as in Notes. UIKit's tap recognizer runs beside the
//! pinch and lets its fingers wander tens of points, so a quick pinch that zoomed the board also ended as a tap:
//! every pinch undid the last stroke, until the board was empty. A tap is now only a tap when the board saw no
//! pinch or two-finger pan in the moments before, and never while a stroke is being drawn.
//!
//! Two fingers pan the board by their centroid. When one of them lifts first, iPadOS reports the centroid at
//! the finger left behind, half their spread away, and the board jumped there as the fingers came off, the
//! two recognizers giving the two places in turn for a frame or two. A step out of all proportion to the steps
//! before it is now taken as such a jump: the board stays, and follows from the new place on.

use gpui_kit::{Pixels, Point};
use std::collections::VecDeque;
use std::time::Duration;

/// How long after the last pinch or two-finger pan a multi-finger tap is still taken as part of it. The tap ends
/// as the fingers lift, a moment after the pinch's last step.
pub(crate) const TAP_AFTER_PINCH: Duration = Duration::from_millis(600);

/// What a tap with `fingers` fingers does: Some(false) undoes, Some(true) redoes, None does nothing. `since_pinch`
/// is how long ago the board last heard of two fingers panning or pinching it, if ever; `stroking` is whether a
/// stroke is being drawn, as by the Pencil while fingers rest on the screen.
pub(crate) fn tap_step(fingers: u8, since_pinch: Option<Duration>, stroking: bool) -> Option<bool> {
    if stroking || since_pinch.is_some_and(|d| d < TAP_AFTER_PINCH) {
        return None;
    }
    match fingers {
        2 => Some(false),
        3 => Some(true),
        _ => None,
    }
}

/// A step smaller than this is never a jump, however still the fingers were before.
const JUMP_FLOOR: f32 = 24.0;
/// How many times the usual step a step must be to count as a jump.
const JUMP_RATIO: f32 = 4.0;
/// The usual step before any is known: fingers just set moving.
const FIRST_STEPS: f32 = 6.0;
/// How many recent steps make the usual one.
const KEPT: usize = 4;

/// Two fingers panning and pinching the board: where their centroid is, and how far it went at each recent step.
#[derive(Debug, Default)]
pub(crate) struct TwoFingers {
    at: Option<Point<Pixels>>,
    steps: VecDeque<f32>,
    /// The last step, when it was taken for a jump: a second one the same way is the fingers really moving fast.
    held: Option<Point<Pixels>>,
}

impl TwoFingers {
    pub(crate) fn start(&mut self, at: Point<Pixels>) {
        *self = Self { at: Some(at), ..Self::default() };
    }

    pub(crate) fn end(&mut self) {
        *self = Self::default();
    }

    /// Where the fingers' centroid is, while they are down.
    pub(crate) fn at(&self) -> Option<Point<Pixels>> {
        self.at
    }

    /// The centroid moved to `to`: how far the board should follow, or None when it should not, as at a jump or
    /// before a start.
    pub(crate) fn step(&mut self, to: Point<Pixels>) -> Option<Point<Pixels>> {
        let from = self.at.replace(to)?;
        let d = to - from;
        let length = f32::from(d.x).hypot(f32::from(d.y));
        let usual = if self.steps.is_empty() { FIRST_STEPS } else { self.steps.iter().sum::<f32>() / self.steps.len() as f32 };
        let jump = length > JUMP_FLOOR && length > usual * JUMP_RATIO;
        let held = self.held.take();
        if jump {
            // Two big steps the same way, of much the same length, are a fast move rather than a jump; a jump and
            // the jump back are not.
            let fast = held.is_some_and(|h| {
                let (hx, hy) = (f32::from(h.x), f32::from(h.y));
                let along = hx * f32::from(d.x) + hy * f32::from(d.y);
                let h_length = hx.hypot(hy);
                along > 0.0 && length < h_length * 2.0 && h_length < length * 2.0
            });
            if !fast {
                self.held = Some(d);
                return None;
            }
            self.steps.clear();
        }
        self.steps.push_back(length);
        while self.steps.len() > KEPT {
            self.steps.pop_front();
        }
        Some(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px};

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    #[test]
    fn a_tap_undoes_only_when_no_pinch_came_just_before() {
        assert_eq!(tap_step(2, None, false), Some(false), "two fingers undo");
        assert_eq!(tap_step(3, None, false), Some(true), "three redo");
        assert_eq!(tap_step(4, None, false), None);
        assert_eq!(tap_step(2, Some(Duration::from_secs(5)), false), Some(false), "a pinch long ago is over");
        // A quick pinch ends as a tap too, the moment its fingers lift.
        assert_eq!(tap_step(2, Some(Duration::from_millis(5)), false), None, "the pinch's own fingers lifting");
        assert_eq!(tap_step(3, Some(Duration::from_millis(300)), false), None);
        // The Pencil drawing while fingers rest or tap: the stroke is left alone.
        assert_eq!(tap_step(2, None, true), None);
    }

    #[test]
    fn two_fingers_pan_the_board_by_their_centroid() {
        let mut f = TwoFingers::default();
        assert_eq!(f.step(at(10., 10.)), None, "nothing before a start");
        f.start(at(100., 100.));
        assert_eq!(f.step(at(103., 104.)), Some(at(3., 4.)));
        assert_eq!(f.step(at(110., 104.)), Some(at(7., 0.)));
        assert_eq!(f.at(), Some(at(110., 104.)));
        f.end();
        assert_eq!(f.step(at(120., 104.)), None, "nothing after the end");
    }

    #[test]
    fn a_finger_lifting_first_does_not_throw_the_board() {
        let mut f = TwoFingers::default();
        f.start(at(400., 300.));
        // Spreading apart about a still centroid, as a pinch does.
        for i in 1..=10 {
            assert!(f.step(at(400. + i as f32 * 0.5, 300.)).is_some());
        }
        // One finger lifts: the centroid is suddenly the other finger's, 120 pt away...
        assert_eq!(f.step(at(525., 300.)), None, "the jump is not followed");
        // ...and the two recognizers may report the old and the new place in turn.
        assert_eq!(f.step(at(405., 300.)), None, "nor the jump back");
        assert_eq!(f.step(at(525., 300.)), None);
        // The finger left behind moving on slowly pans from where it is.
        assert_eq!(f.step(at(527., 301.)), Some(at(2., 1.)));
    }

    #[test]
    fn fast_fingers_are_followed_however_fast() {
        let mut f = TwoFingers::default();
        f.start(at(0., 0.));
        // A flick from the start: steps of 40 pt from the first one.
        let followed: Vec<Option<Point<Pixels>>> = (1..=6).map(|i| f.step(at(i as f32 * 40., 0.))).collect();
        assert_eq!(followed[0], None, "the first big step waits to see whether it is a jump");
        assert!(followed[1..].iter().all(|d| *d == Some(at(40., 0.))), "{followed:?}");
        // Speeding up steadily never looks like a jump.
        let mut f = TwoFingers::default();
        f.start(at(0., 0.));
        let mut x = 0.;
        for i in 1..=20 {
            x += 4. * i as f32;
            assert!(f.step(at(x, 0.)).is_some(), "step {i}");
        }
    }
}
