//! Telling apart what fingers do on the iPad's board: a two-finger tap that undoes, and two fingers that pan and
//! pinch it. iPadOS reports both at once, and the board must not take one for the other.
//!
//! A two-finger tap undoes and a three-finger tap redoes, as in Notes. UIKit's tap recognizer runs beside the
//! pinch and lets its fingers wander tens of points, so a quick pinch that zoomed the board also ended as a tap:
//! every pinch undid the last stroke, until the board was empty. A tap is now only a tap when the board saw no
//! pinch or two-finger pan in the moments before, and never while a stroke is being drawn.
//!
//! Two fingers pan the board by their centroid. When one of them lifted first, iPadOS reported the centroid at
//! the finger left behind, half their spread away, and the board jumped there as the fingers came off. Our
//! gpui-pre-ios fork now sends no steps once fewer than two fingers remain, so every step is followed as it comes:
//! guessing jumps here would also catch a real fast pan.

use gpui_kit::{Pixels, Point};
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

/// Two fingers panning and pinching the board: where their centroid is while they are down.
#[derive(Debug, Default)]
pub(crate) struct TwoFingers {
    at: Option<Point<Pixels>>,
}

impl TwoFingers {
    pub(crate) fn start(&mut self, at: Point<Pixels>) {
        self.at = Some(at);
    }

    pub(crate) fn end(&mut self) {
        self.at = None;
    }

    /// Where the fingers' centroid is, while they are down.
    pub(crate) fn at(&self) -> Option<Point<Pixels>> {
        self.at
    }

    /// The centroid moved to `to`: how far the board should follow, or None before a start. The pinch's and the
    /// pan's recognizers both report it, so a step after either has ended starts from where the other is.
    pub(crate) fn step(&mut self, to: Point<Pixels>) -> Option<Point<Pixels>> {
        let from = self.at.replace(to)?;
        Some(to - from)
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
    fn two_fingers_pan_the_board_by_their_centroid_however_fast() {
        let mut f = TwoFingers::default();
        assert_eq!(f.step(at(10., 10.)), None, "nothing before a start");
        f.start(at(100., 100.));
        assert_eq!(f.step(at(103., 104.)), Some(at(3., 4.)));
        // A flick from rest: every step followed in full, the first as much as the rest.
        assert_eq!(f.step(at(163., 104.)), Some(at(60., 0.)));
        assert_eq!(f.step(at(223., 104.)), Some(at(60., 0.)));
        assert_eq!(f.at(), Some(at(223., 104.)));
        // One recognizer ended: the other's next step starts from where it is, without a jump.
        f.end();
        assert_eq!(f.step(at(300., 104.)), None);
        assert_eq!(f.step(at(302., 105.)), Some(at(2., 1.)));
    }
}
