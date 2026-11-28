//! Host tests for the firmware's `gesture` module: telling taps, long
//! presses, and swipes apart. `cargo test` runs them.
//!
//! Touches take time, so these run on embassy's mock clock, moved by hand.
//! It's one clock for the whole process, which the tests take turns with
//! (see `clock`): they run on threads of their own, and one moving it
//! during another's touch would lengthen that touch.

#[path = "../../../src/gesture.rs"]
#[allow(dead_code)]
mod gesture;

/// What `gesture` needs from the canvas: its size, and the panel's
/// pixels to each of its own.
mod canvas {
    pub const WIDTH: usize = 80;
    pub const SCALE: usize = 3;
}

fn main() {
    println!("run `cargo test`");
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard};

    use embassy_time::{Duration, MockDriver};

    use super::gesture::*;

    /// The clock, to this test alone until the guard drops.
    fn clock() -> MutexGuard<'static, ()> {
        static CLOCK: Mutex<()> = Mutex::new(());
        // A test that failed holding it doesn't spoil the clock.
        CLOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn wait(ms: u64) {
        MockDriver::get().advance(Duration::from_millis(ms));
    }

    /// A finger that goes down at `from`, moves to `to`, and lifts after
    /// `ms`: what it was, as of the lift.
    fn touch(from: (i32, i32), to: (i32, i32), ms: u64) -> Touch {
        let mut tracking = Tracking::new(from);
        wait(ms / 2);
        tracking.moved_to(to);
        wait(ms - ms / 2);
        tracking.classify()
    }

    #[test]
    fn a_short_touch_in_place_is_a_tap() {
        let _clock = clock();
        let tap = touch((120, 120), (120, 120), 80);
        assert_eq!(tap.gesture, Gesture::Tap);
        // In canvas pixels, from where it started.
        assert_eq!((tap.x, tap.y), (40, 40));
        assert_eq!(tap.held_ms, 80);
        // Taps drift a little.
        let drift = SWIPE_DISTANCE - 1;
        assert_eq!(
            touch((120, 120), (120 + drift, 120 - drift), 80).gesture,
            Gesture::Tap
        );
    }

    #[test]
    fn swipes_are_named_for_the_way_the_finger_moved() {
        let _clock = clock();
        let far = SWIPE_DISTANCE;
        assert_eq!(
            touch((120, 120), (120 - far, 120), 150).gesture,
            Gesture::SwipeLeft
        );
        assert_eq!(
            touch((120, 120), (120 + far, 120), 150).gesture,
            Gesture::SwipeRight
        );
        assert_eq!(
            touch((120, 120), (120, 120 - far), 150).gesture,
            Gesture::SwipeUp
        );
        assert_eq!(
            touch((120, 120), (120, 120 + far), 150).gesture,
            Gesture::SwipeDown
        );
        // Mostly sideways is sideways.
        assert_eq!(touch((120, 120), (60, 90), 150).gesture, Gesture::SwipeLeft);
        // Exactly as far sideways as up or down is up or down, as
        // `any_touch_is_told_apart_as_documented` has it.
        for (to, swipe) in [
            ((120 - far, 120 - far), Gesture::SwipeUp),
            ((120 + far, 120 - far), Gesture::SwipeUp),
            ((120 - far, 120 + far), Gesture::SwipeDown),
            ((120 + far, 120 + far), Gesture::SwipeDown),
        ] {
            assert_eq!(touch((120, 120), to, 150).gesture, swipe, "to {to:?}");
        }
    }

    /// Only a drag is one: no touch's own event is, whatever it was.
    #[test]
    fn only_a_drag_is_a_drag() {
        let _clock = clock();
        let far = SWIPE_DISTANCE;
        let tap = touch((120, 120), (120, 120), 80);
        let swipe = touch((120, 120), (120, 120 + far), 150);
        let long_press = touch((120, 120), (120, 120), LONG_PRESS.as_millis());
        for event in [tap, swipe, long_press] {
            assert!(!event.is_drag(), "{:?}", event.gesture);
        }
        let mut tracking = Tracking::new((120, 120));
        tracking.moved_to((120, 120 + 3 * far));
        let drag = tracking.drag().expect("on its way down");
        assert!(drag.is_drag());
        assert!(!tracking.release().is_drag());
    }

    /// A touch's times are the clock's as the touch saw it: it started
    /// when the finger landed, and ended as long after as it was held,
    /// wrapping with the milliseconds since boot.
    #[test]
    fn a_touch_is_timed_as_it_happened() {
        let _clock = clock();
        // Well into the run, so that a touch at boot (0) proves nothing.
        wait(12_345);
        let landed = embassy_time::Instant::now();
        let tap = touch((120, 120), (120, 120), 80);
        assert_eq!(tap.start_ms, landed.as_millis() as u32);
        assert_eq!(millis(landed), tap.start_ms);
        assert_eq!(tap.end_ms(), tap.start_ms + 80);
        // A touch across the wrap, 49 days after boot, ends after it.
        let across = Touch {
            start_ms: u32::MAX - 9,
            ..tap
        };
        assert_eq!(across.end_ms(), 70);
    }

    #[test]
    fn a_long_press_is_due_once_held_still_long_enough() {
        let _clock = clock();
        let mut tracking = Tracking::new((120, 120));
        let due = tracking
            .long_press_at()
            .expect("a still finger can become one");
        assert_eq!(due - tracking.since, LONG_PRESS);
        wait(LONG_PRESS.as_millis());
        // The touch task reports it then, while the finger is down, and
        // marks the touch spent.
        assert_eq!(tracking.classify().gesture, Gesture::LongPress);
        tracking.held = true;
        assert_eq!(tracking.long_press_at(), None);
        // Its lift is a release, from where it started, after all the
        // time it was down.
        wait(900);
        tracking.moved_to((150, 150));
        let release = tracking.release();
        assert_eq!(release.gesture, Gesture::Release);
        assert_eq!((release.x, release.y), (40, 40));
        assert_eq!(u64::from(release.held_ms), LONG_PRESS.as_millis() + 900);
    }

    #[test]
    fn a_lift_that_beat_the_timer_is_still_a_long_press() {
        let _clock = clock();
        assert_eq!(
            touch((120, 120), (121, 120), LONG_PRESS.as_millis()).gesture,
            Gesture::LongPress
        );
    }

    /// What a touch's lift reports, by gesture: none but a long press's
    /// has a release.
    fn lifted(tracking: &Tracking) -> (Gesture, Option<Gesture>) {
        let (event, release) = tracking.lifted();
        (event.gesture, release.map(|release| release.gesture))
    }

    #[test]
    fn a_long_press_is_released_whenever_it_was_seen() {
        let _clock = clock();
        // Reported while held: the lift is only its release.
        let mut held = Tracking::new((120, 120));
        wait(LONG_PRESS.as_millis());
        held.held = true;
        wait(900);
        assert_eq!(lifted(&held), (Gesture::Release, None));
        // A lift that beat the timer (the touch task's lift report read
        // just after it was due): the long press, then its release, from
        // where it started, after all the time it was down. This once
        // sent no release, and a button grid hold never ended.
        let beaten = Tracking::new((120, 120));
        wait(LONG_PRESS.as_millis() + 5);
        assert_eq!(
            lifted(&beaten),
            (Gesture::LongPress, Some(Gesture::Release))
        );
        let (_, release) = beaten.lifted();
        let release = release.expect("a long press has one");
        assert_eq!((release.x, release.y), (40, 40));
        assert_eq!(u64::from(release.held_ms), LONG_PRESS.as_millis() + 5);
        // Anything else has none.
        let tap = Tracking::new((120, 120));
        wait(LONG_PRESS.as_millis() - 10);
        assert_eq!(lifted(&tap), (Gesture::Tap, None));
        let mut swipe = Tracking::new((120, 120));
        swipe.moved_to((120, 120 + SWIPE_DISTANCE));
        wait(LONG_PRESS.as_millis() + 100);
        assert_eq!(lifted(&swipe), (Gesture::SwipeDown, None));
    }

    #[test]
    fn a_touch_cut_short_reports_only_a_long_press_release() {
        let _clock = clock();
        // Put to sleep before it was anything: nothing to say.
        let short = Tracking::new((120, 120));
        wait(LONG_PRESS.as_millis() + 5);
        assert!(short.lost().is_none());
        // A long press reported while held (a button grid hold, past the
        // screen's timeout in the quiet night): its release goes now, as
        // its lift never will. This once sent nothing, and the hold ran
        // on.
        let mut held = Tracking::new((120, 120));
        wait(LONG_PRESS.as_millis());
        held.held = true;
        wait(10_000);
        let release = held.lost().expect("a long press is released");
        assert_eq!(release.gesture, Gesture::Release);
        assert_eq!((release.x, release.y), (40, 40));
        assert_eq!(u64::from(release.held_ms), LONG_PRESS.as_millis() + 10_000);
    }

    #[test]
    fn a_finger_that_strayed_is_never_a_long_press() {
        let _clock = clock();
        let mut tracking = Tracking::new((120, 120));
        tracking.moved_to((120 + SWIPE_DISTANCE, 120));
        assert_eq!(tracking.long_press_at(), None);
        // Back where it started: not a swipe, and not a long press either.
        tracking.moved_to((120, 120));
        wait(LONG_PRESS.as_millis() + 100);
        assert_eq!(tracking.long_press_at(), None);
        assert_eq!(tracking.classify().gesture, Gesture::Tap);
    }

    /// A finger the touch controller reports: down at a place, or lifted.
    #[derive(Clone, Copy)]
    enum Report {
        At(i32, i32),
        Lifted,
    }

    /// Drives a touch as `touch::touch_task` does, through `reports`, each
    /// after waiting its milliseconds (from the one before), then lets
    /// time run out: what it sends, in order. The long press's timer and
    /// the end of a lift's wait for the finger to come back fire between
    /// reports, when they're due.
    fn drive(reports: &[(u64, Report)]) -> Vec<Touch> {
        let mut sent = Vec::new();
        let mut tracking: Option<Tracking> = None;
        // Whatever's due before `until` (ms from now), in order; then
        // `until` itself.
        let run_until = |tracking: &mut Option<Tracking>, sent: &mut Vec<Touch>, ms: u64| {
            let until = embassy_time::Instant::now() + Duration::from_millis(ms);
            loop {
                let due = tracking
                    .as_ref()
                    .and_then(|touch| touch.over_at().or(touch.long_press_at()));
                match due {
                    Some(at) if at <= until => {
                        MockDriver::get().advance(at - embassy_time::Instant::now());
                        let touch = tracking.as_mut().expect("only due while tracking");
                        if touch.over_at().is_some() {
                            let (event, release) = touch.lifted();
                            sent.extend([Some(event), release].into_iter().flatten());
                            *tracking = None;
                        } else {
                            touch.held = true;
                            sent.push(touch.classify());
                        }
                    }
                    _ => {
                        MockDriver::get().advance(until - embassy_time::Instant::now());
                        return;
                    }
                }
            }
        };
        for &(ms, report) in reports {
            run_until(&mut tracking, &mut sent, ms);
            match (&mut tracking, report) {
                (None, Report::At(x, y)) => tracking = Some(Tracking::new((x, y))),
                (Some(touch), Report::At(x, y)) => {
                    if !touch.pressed((x, y)) {
                        let (event, release) = touch.lifted();
                        sent.extend([Some(event), release].into_iter().flatten());
                        tracking = Some(Tracking::new((x, y)));
                    }
                }
                (Some(touch), Report::Lifted) if touch.over_at().is_none() => touch.lift(),
                (_, Report::Lifted) => {}
            }
        }
        run_until(&mut tracking, &mut sent, 10_000);
        assert!(tracking.is_none(), "a touch never over");
        sent
    }

    fn gestures(sent: &[Touch]) -> Vec<(Gesture, u16)> {
        sent.iter()
            .map(|touch| (touch.gesture, touch.held_ms))
            .collect()
    }

    /// A tap: down at `at` for `ms`, with its reports every 10 ms, as the
    /// controller sends them; then the lift, and its one more report
    /// after it.
    fn tap(at: (i32, i32), ms: u64) -> Vec<(u64, Report)> {
        let mut reports = vec![(0, Report::At(at.0, at.1))];
        reports.extend((0..ms / 10).map(|_| (10, Report::At(at.0, at.1))));
        reports.push((ms % 10, Report::Lifted));
        reports.push((10, Report::Lifted));
        reports
    }

    /// Pieces of a finger held at `at`, each `(gap, ms)`: pressed `gap`
    /// ms after the last report, and down for `ms`. The controller's
    /// chopped holds: `tap`s, each pressed again in place of the report
    /// after the lift before (or after it, from the second on).
    fn chopped(at: (i32, i32), pieces: &[(u64, u64)]) -> Vec<(u64, Report)> {
        let mut reports = Vec::new();
        for &(gap, ms) in pieces {
            let mut piece = tap(at, ms);
            piece.pop();
            piece[0].0 = gap;
            reports.extend(piece);
        }
        reports
    }

    /// The sealed watch's chopped hold (0.10.0-rc.6's field log, uptime
    /// 42879.7–42880.6): six pieces, each pressed again 7–11 ms after
    /// the last lifted, as one 0.9 s touch. Held still long enough, it's
    /// a long press, reported while held, and released at the end.
    #[test]
    fn a_hold_the_controller_chopped_is_one_long_press() {
        let _clock = clock();
        let pieces = [
            (0, 321),
            (10, 107),
            (11, 67),
            (10, 155),
            (10, 102),
            (7, 103),
        ];
        assert_eq!(
            gestures(&drive(&chopped((121, 107), &pieces))),
            [(Gesture::LongPress, 600), (Gesture::Release, 903)]
        );
        // One pressed again 20 ms after (a report missed, as on the dev
        // kit), and one that drifted a pixel.
        let mut reports = chopped((121, 107), &[(0, 321), (20, 400)]);
        reports.extend(chopped((122, 108), &[(10, 100)]));
        assert_eq!(
            gestures(&drive(&reports)),
            [(Gesture::LongPress, 600), (Gesture::Release, 851)]
        );
    }

    /// A tap, then a hold the controller chopped: the tap, then the long
    /// press (the next track, with a phone), not a double tap.
    #[test]
    fn a_tap_then_a_chopped_hold_is_a_tap_and_a_long_press() {
        let _clock = clock();
        let mut reports = tap((126, 130), 67);
        reports.extend(chopped((123, 127), &[(70, 200), (10, 150), (10, 400)]));
        assert_eq!(
            gestures(&drive(&reports)),
            [
                (Gesture::Tap, 67),
                (Gesture::LongPress, 600),
                (Gesture::Release, 770)
            ]
        );
    }

    /// The wearer's quickest double tap in the field logs, 41 ms between
    /// the taps, 3 px apart: two taps, the window long since closed.
    /// And a tap's time down is to its lift, not counting the wait.
    #[test]
    fn a_quick_double_tap_is_still_two_taps() {
        let _clock = clock();
        assert!(REJOIN_WINDOW < Duration::from_millis(41));
        let mut reports = tap((124, 134), 76);
        let mut second = tap((121, 131), 76);
        second[0].0 = 41 - 10;
        reports.extend(second);
        assert_eq!(
            gestures(&drive(&reports)),
            [(Gesture::Tap, 76), (Gesture::Tap, 76)]
        );
        // A double tap whose taps the controller chopped too: still two.
        let mut reports = chopped((124, 134), &[(0, 40), (10, 30)]);
        reports.extend(chopped((121, 131), &[(80, 20), (10, 50)]));
        assert_eq!(
            gestures(&drive(&reports)),
            [(Gesture::Tap, 80), (Gesture::Tap, 80)]
        );
    }

    /// How far the finger has dragged, as [`Tracking::drag`] says it, if
    /// it says anything.
    fn dragged(tracking: &mut Tracking) -> Option<i8> {
        tracking.drag().map(|drag| match drag.gesture {
            Gesture::Drag(by) => by,
            other => panic!("a drag that's a {other:?}"),
        })
    }

    #[test]
    fn a_drag_is_how_far_the_finger_went_past_a_taps_drift() {
        let _clock = clock();
        let mut tracking = Tracking::new((120, 120));
        // Within a tap's drift: nothing yet.
        tracking.moved_to((120, 120 - (DRAG_SLACK - 1)));
        assert_eq!(dragged(&mut tracking), None);
        // On its way to a swipe, but not a canvas pixel past the slack.
        tracking.moved_to((120, 120 - DRAG_SLACK - 2));
        assert_eq!(dragged(&mut tracking), None);
        // A canvas pixel (3 of the panel's) past it: up is negative.
        wait(40);
        tracking.moved_to((120, 120 - DRAG_SLACK - 3));
        let drag = tracking.drag().expect("it moved a canvas pixel");
        assert_eq!(drag.gesture, Gesture::Drag(-1));
        assert!(drag.is_drag());
        // From where the touch started, and as long as it's been down.
        assert_eq!((drag.x, drag.y, drag.held_ms), (40, 40, 40));
        // Said once: nothing more until the finger's somewhere else.
        assert_eq!(dragged(&mut tracking), None);
        tracking.moved_to((120, 120 - DRAG_SLACK - 4));
        assert_eq!(dragged(&mut tracking), None);
        // The whole distance each time, not a step: positions nobody
        // asked about aren't missed.
        tracking.moved_to((120, 30));
        tracking.moved_to((120, 60));
        assert_eq!(dragged(&mut tracking), Some(-13));
        // Back near its start, it's back at nothing, and that's news;
        // then on down the other side.
        tracking.moved_to((120, 125));
        assert_eq!(dragged(&mut tracking), Some(0));
        tracking.moved_to((120, 239));
        assert_eq!(dragged(&mut tracking), Some(33));
        assert_eq!(tracking.drags, 4);
        // Its lift is still the touch's one event.
        assert_eq!(lifted(&tracking), (Gesture::SwipeDown, None));
    }

    #[test]
    fn only_a_touch_going_up_or_down_drags() {
        let _clock = clock();
        // Sideways: a swipe, but never a drag.
        let mut sideways = Tracking::new((120, 120));
        sideways.moved_to((200, 120 + DRAG_SLACK + 2));
        assert_eq!(dragged(&mut sideways), None);
        assert_eq!(sideways.drags, 0);
        // A long press is spent: moving it then does nothing more.
        let mut held = Tracking::new((120, 120));
        wait(LONG_PRESS.as_millis());
        held.held = true;
        held.moved_to((120, 200));
        assert_eq!(dragged(&mut held), None);
        // From either edge to the other, it fits its `i8`.
        let mut down = Tracking::new((0, 0));
        down.moved_to((0, 239));
        assert_eq!(dragged(&mut down), Some(73));
        let mut up = Tracking::new((239, 239));
        up.moved_to((239, 0));
        assert_eq!(dragged(&mut up), Some(-73));
    }

    #[test]
    fn a_lift_is_over_unless_the_finger_comes_back_soon_and_near() {
        let _clock = clock();
        let near = REJOIN_DISTANCE - 1;
        // Back in time, nearly where it lifted: the same touch, from
        // where it started.
        let mut tracking = Tracking::new((120, 120));
        wait(100);
        tracking.lift();
        let over = tracking.over_at().expect("lifted");
        assert_eq!(
            over - tracking.since,
            Duration::from_millis(100) + REJOIN_WINDOW
        );
        // The controller's report after a lift doesn't move that.
        wait(10);
        tracking.lift();
        assert_eq!(tracking.over_at(), Some(over));
        wait(REJOIN_WINDOW.as_millis() - 10);
        assert!(tracking.pressed((120 + near, 120 - near)));
        assert_eq!(tracking.over_at(), None);
        assert_eq!(tracking.rejoined, 1);
        assert_eq!(tracking.start, (120, 120));
        // Too late: over, as of the lift.
        tracking.lift();
        wait(REJOIN_WINDOW.as_millis() + 1);
        assert!(!tracking.pressed((120, 120)));
        let (tap, _) = tracking.lifted();
        assert_eq!((tap.gesture, tap.held_ms), (Gesture::Tap, 130));
        // Too far: over, as of the lift; a swipe's the same.
        for far in [(120 + SWIPE_DISTANCE, 120), (120, 120 - REJOIN_DISTANCE)] {
            let mut tracking = Tracking::new((120, 120));
            wait(50);
            tracking.lift();
            wait(10);
            assert!(!tracking.pressed(far));
            assert_eq!(tracking.rejoined, 0);
            let (tap, _) = tracking.lifted();
            assert_eq!((tap.gesture, tap.held_ms), (Gesture::Tap, 50));
        }
        // Near where it lifted, not where it started: a swipe's finger,
        // dropped and back, is still the swipe.
        let mut swipe = Tracking::new((120, 120));
        wait(50);
        swipe.moved_to((150, 120));
        swipe.lift();
        wait(10);
        assert!(swipe.pressed((155, 120)));
        wait(50);
        swipe.lift();
        wait(REJOIN_WINDOW.as_millis());
        assert_eq!(swipe.lifted().0.gesture, Gesture::SwipeRight);
    }

    /// A finger down at `from` that slides to `to` and lifts there after
    /// `ms`, with its reports every 10 ms, as the controller sends them.
    /// It gets there steadily over its first 200 ms (or all of `ms`, if
    /// less) and stays: the field logs have only where a touch started
    /// and ended, and a touch they call a swipe was past a tap's drift
    /// before a long press was due.
    fn slide(from: (i32, i32), to: (i32, i32), ms: u64) -> Vec<(u64, Report)> {
        let steps = (ms.min(200) / 10).max(1) as i32;
        let mut reports = vec![(0, Report::At(from.0, from.1))];
        reports.extend((1..=ms / 10).map(|step| {
            let step = (step as i32).min(steps);
            let along = |from: i32, to: i32| from + (to - from) * step / steps;
            (10, Report::At(along(from.0, to.0), along(from.1, to.1)))
        }));
        // Too brief for a second report: its lift says where it got to.
        if ms < 10 {
            reports.push((ms, Report::At(to.0, to.1)));
            reports.push((0, Report::Lifted));
        } else {
            reports.push((ms % 10, Report::Lifted));
        }
        reports
    }

    /// A `slide`, as a field log has a touch: how long after the touch
    /// before lifted it started, from where to where, and how long it
    /// was down.
    type Logged = (u64, (i32, i32), (i32, i32), u64);

    /// Slides (see `slide`), one after another: what the controller
    /// makes of one slide it cuts, or two touches, by how far apart they
    /// are.
    fn slides(pieces: &[Logged]) -> Vec<(u64, Report)> {
        let mut reports = Vec::new();
        for &(gap, from, to, ms) in pieces {
            let mut piece = slide(from, to, ms);
            piece[0].0 = gap;
            reports.extend(piece);
        }
        reports
    }

    /// What was sent: each touch's gesture, where it started (in canvas
    /// pixels), and how long it was down.
    fn touches(sent: &[Touch]) -> Vec<(Gesture, (i32, i32), u16)> {
        sent.iter()
            .map(|touch| (touch.gesture, (touch.x, touch.y), touch.held_ms))
            .collect()
    }

    /// The sealed watch's slides that the controller cut in two (0.12.0's
    /// and 0.12.2's field logs), each piece as logged: the second
    /// started 11 ms after the first lifted, 23–38 px from there, ahead
    /// of the finger or behind it. Each is one touch, from where the
    /// first piece started to where the last ended, down from the first
    /// press to the last lift.
    #[test]
    fn a_slide_the_controller_cut_is_one_touch() {
        let _clock = clock();
        // 0.12.0, uptime 24612.818: a slow slide down a notification,
        // which scrolled it twice (the second piece from 26 px ahead).
        let scroll = slides(&[
            (0, (105, 49), (104, 76), 1285),
            (11, (104, 102), (106, 148), 2733),
        ]);
        assert_eq!(
            touches(&drive(&scroll)),
            [(Gesture::SwipeDown, (35, 16), 1285 + 11 + 2733)]
        );
        // 0.12.0, uptime 25678.533: the second piece, from 38 px behind
        // where the first lifted, was a tap there, which the UI acted
        // on. As one touch it ends 21 px above where it started.
        let tapped = slides(&[
            (0, (87, 171), (90, 204), 544),
            (11, (90, 166), (94, 150), 1410),
        ]);
        assert_eq!(
            touches(&drive(&tapped)),
            [(Gesture::SwipeUp, (29, 57), 544 + 11 + 1410)]
        );
        // 0.12.0, uptime 86849.396: a quick swipe up, and its last 21 px
        // as a second one.
        let twice = slides(&[
            (0, (107, 238), (109, 160), 146),
            (11, (109, 137), (109, 116), 37),
        ]);
        assert_eq!(
            touches(&drive(&twice)),
            [(Gesture::SwipeUp, (35, 79), 146 + 11 + 37)]
        );
        // 0.12.2, uptime 155618.287: down the screen and back up, cut
        // where it turned (26 px behind): a swipe down, then one up.
        let turned = slides(&[
            (0, (126, 45), (123, 170), 2266),
            (11, (124, 144), (116, 21), 756),
        ]);
        assert_eq!(
            touches(&drive(&turned)),
            [(Gesture::SwipeUp, (42, 15), 2266 + 11 + 756)]
        );
    }

    /// What follows a slide and isn't the rest of it, as the same logs
    /// have it: still a touch of its own.
    #[test]
    fn a_touch_after_a_slide_is_its_own_if_late_or_far() {
        let _clock = clock();
        // 0.12.0, uptime 26020.291, in the alarm editor: a drag down the
        // panel's left edge, and a touch 19 px back up it, but 50 ms
        // after the lift. Longer than a quick double tap leaves, so a
        // touch of its own (which the editor ignores, as a tap that soon
        // after a drag: `ui::DRAG_SKIP_MS`).
        let late = slides(&[(0, (1, 48), (1, 172), 194), (50, (1, 153), (1, 145), 135)]);
        assert_eq!(
            touches(&drive(&late)),
            [
                (Gesture::SwipeDown, (0, 16), 194),
                (Gesture::Tap, (0, 51), 135)
            ]
        );
        // 0.12.0, uptime 86849.026: something else on the panel, 124 px
        // from where a swipe lifted, 30 ms after it.
        let far = slides(&[
            (0, (221, 93), (220, 116), 116),
            (30, (96, 21), (96, 21), 18),
        ]);
        assert_eq!(
            touches(&drive(&far)),
            [
                (Gesture::SwipeDown, (73, 31), 116),
                (Gesture::Tap, (32, 7), 18)
            ]
        );
        // The nearest such in the logs, 68 px off 20 ms after a lift
        // (0.12.2, uptime 78188.748, after a tap): were it after a
        // swipe, it would still be too far to be the swipe's finger.
        const { assert!(SLIDE_REJOIN_DISTANCE <= 68) };
        let near = slides(&[
            (0, (238, 100), (238, 141), 77),
            (20, (232, 209), (232, 210), 67),
        ]);
        assert_eq!(
            touches(&drive(&near)),
            [
                (Gesture::SwipeDown, (79, 33), 77),
                (Gesture::Tap, (77, 69), 67)
            ]
        );
    }

    /// A touch that hasn't moved is cut as before: what presses further
    /// than a tap drifts from where it lifted isn't its finger.
    #[test]
    fn only_a_touch_that_moved_comes_back_from_further() {
        let _clock = clock();
        const { assert!(REJOIN_DISTANCE < SLIDE_REJOIN_DISTANCE) };
        let far = (120, 120 + SLIDE_REJOIN_DISTANCE - 1);
        let mut still = Tracking::new((120, 120));
        wait(50);
        still.lift();
        wait(10);
        assert!(!still.pressed(far));
        // One that went as far as a swipe does, even if it's back where
        // it started when it's cut: on its way somewhere.
        let mut back = Tracking::new((120, 120));
        wait(50);
        back.moved_to((120, 120 + SWIPE_DISTANCE));
        back.moved_to((120, 120));
        back.lift();
        wait(10);
        assert!(back.pressed(far));
        assert_eq!((back.start, back.last, back.rejoined), ((120, 120), far, 1));
        // But no further, either way, and no later.
        for (at, ms, same) in [
            ((120, 120 + SLIDE_REJOIN_DISTANCE), 10, false),
            ((120 - SLIDE_REJOIN_DISTANCE, 120), 10, false),
            ((120 - SLIDE_REJOIN_DISTANCE + 1, 120), 10, true),
            (far, REJOIN_WINDOW.as_millis(), true),
            (far, REJOIN_WINDOW.as_millis() + 1, false),
        ] {
            let mut moved = Tracking::new((120, 120));
            moved.moved_to((120, 120 + SWIPE_DISTANCE));
            moved.moved_to((120, 120));
            moved.lift();
            wait(ms);
            assert_eq!(moved.pressed(at), same, "{at:?} after {ms} ms");
        }
    }

    /// A drag goes on across a cut, counted from where the touch started
    /// (not from where its second piece did), so the editor's time
    /// neither jumps nor starts over: the finger dragging the hours down
    /// over START, cut 33 px short of where it's next seen.
    #[test]
    fn a_drag_goes_on_from_its_start_when_the_finger_comes_back() {
        let _clock = clock();
        let mut tracking = Tracking::new((61, 91));
        wait(100);
        tracking.moved_to((61, 166));
        assert_eq!(
            dragged(&mut tracking),
            Some((166 - 91 - DRAG_SLACK) as i8 / 3)
        );
        tracking.lift();
        // Lifted, the drag is where it was: nothing new to say.
        assert_eq!(dragged(&mut tracking), None);
        wait(11);
        assert!(tracking.pressed((61, 199)));
        assert_eq!(
            dragged(&mut tracking),
            Some((199 - 91 - DRAG_SLACK) as i8 / 3)
        );
        wait(50);
        tracking.moved_to((61, 205));
        tracking.lift();
        assert_eq!(
            dragged(&mut tracking),
            Some((205 - 91 - DRAG_SLACK) as i8 / 3)
        );
        wait(REJOIN_WINDOW.as_millis());
        let (swipe, release) = tracking.lifted();
        assert_eq!(
            (swipe.gesture, (swipe.x, swipe.y), swipe.held_ms),
            (Gesture::SwipeDown, (20, 30), 161)
        );
        assert!(release.is_none());
        assert_eq!(tracking.drags, 3);
    }

    /// While lifted, the finger isn't held: no long press is due. If it
    /// comes back past the time, it's due at once, from the first press.
    #[test]
    fn a_long_press_waits_for_the_finger_to_come_back() {
        let _clock = clock();
        let mut tracking = Tracking::new((120, 120));
        wait(LONG_PRESS.as_millis() - 5);
        tracking.lift();
        assert_eq!(tracking.long_press_at(), None);
        wait(10);
        assert!(tracking.pressed((120, 120)));
        assert_eq!(tracking.long_press_at(), Some(tracking.since + LONG_PRESS));
        assert_eq!(tracking.classify().gesture, Gesture::LongPress);
        // Lifted just before it, for good: a tap, as long as it was down.
        let mut tracking = Tracking::new((120, 120));
        wait(LONG_PRESS.as_millis() - 5);
        tracking.lift();
        wait(REJOIN_WINDOW.as_millis());
        assert_eq!(
            tracking.lifted().0.gesture,
            Gesture::Tap,
            "the wait for the finger counted as held"
        );
    }

    /// A hold keeps the screen on until it's released, but no longer than
    /// [`HOLD_LIMIT`]; without one, the screen's own timeout stands.
    #[test]
    fn a_hold_keeps_the_screen_on_up_to_the_limit() {
        let ten = Duration::from_secs(10);
        assert_eq!(screen_timeout(ten, false), ten);
        assert_eq!(screen_timeout(ten, true), HOLD_LIMIT);
        // Longer timeouts (the music screen's, Home Assistant's key)
        // aren't cut short by a hold.
        let long = HOLD_LIMIT + Duration::from_secs(1);
        assert_eq!(screen_timeout(long, true), long);
        assert_eq!(screen_timeout(Duration::MAX, true), Duration::MAX);
        // Well above any hold a person means, and within what the touch
        // controller's limit (in whole seconds, a byte) can say.
        assert!(HOLD_LIMIT >= Duration::from_secs(30));
        assert!(HOLD_LIMIT.as_secs() <= u64::from(u8::MAX));
        assert_eq!(HOLD_LIMIT.as_ticks() % Duration::from_secs(1).as_ticks(), 0);
    }
}

/// Proofs about telling touches apart, for every position the panel has
/// and every timing, where the tests above play chosen ones. `cargo kani`
/// runs them (one at a time with `--harness`: CBMC takes memory).
///
/// Positions are on the panel, 0–239 each way, which `touch::touch_task`
/// sees to before anything gets here (it drops the controller's misreads);
/// see `positions_off_the_panel_would_overflow` for what that's worth.
///
/// The clock is a number of the proofs' own, [`proofs::now`], stubbed in
/// for `Instant::now` (hence `stubbing` in `Cargo.toml`): embassy finds
/// its time driver, the mock one included, through an `extern "Rust"`
/// function, which Kani can't follow.
#[cfg(kani)]
mod proofs {
    use embassy_time::Instant;

    use super::gesture::*;

    /// `touch::PANEL`.
    const PANEL: i32 = 240;
    /// The longest a proof lets the clock move at once, in ticks: about
    /// 73,000 years, so a few of them can't overflow it.
    const LONGEST: u64 = u64::MAX / 8;

    fn any_position() -> (i32, i32) {
        let (x, y): (i32, i32) = kani::any();
        kani::assume((0..PANEL).contains(&x) && (0..PANEL).contains(&y));
        (x, y)
    }

    /// The time, in ticks (microseconds).
    static mut CLOCK: u64 = 0;

    /// `Instant::now`, by [`CLOCK`]. (Only named in `kani::stub`s, which
    /// the compiler doesn't count as a use.)
    #[allow(dead_code)]
    fn now() -> Instant {
        // SAFETY: a proof is one thread.
        Instant::from_ticks(unsafe { CLOCK })
    }

    /// Any time passes; returns how much, in ticks.
    fn wait_any() -> u64 {
        let ticks: u64 = kani::any();
        kani::assume(ticks <= LONGEST);
        // SAFETY: a proof is one thread.
        unsafe { CLOCK += ticks };
        ticks
    }

    /// Whether a finger from `start`, now at `at`, is past the tap
    /// tolerance: as far as a swipe, either way.
    fn strayed(start: (i32, i32), at: (i32, i32)) -> bool {
        let (dx, dy) = (at.0 - start.0, at.1 - start.1);
        dx <= -SWIPE_DISTANCE
            || dx >= SWIPE_DISTANCE
            || dy <= -SWIPE_DISTANCE
            || dy >= SWIPE_DISTANCE
    }

    /// A finger that goes down anywhere, moves anywhere three times at
    /// any pace, and lifts whenever. Nothing panics or overflows, and
    /// what it's told apart as is what the module docs say:
    ///
    /// - a swipe exactly when it ends as far as [`SWIPE_DISTANCE`] from
    ///   where it started, named for the way it went furthest (so a tap
    ///   or a long press is never also a swipe);
    /// - else a long press exactly when it lasted [`LONG_PRESS`] and never
    ///   strayed that far on the way, not even if it came back;
    /// - else a tap.
    ///
    /// And the touch is where it started, in canvas pixels (on the
    /// canvas, so `buttons::at` and the like get what they expect), with
    /// how long it lasted in whole milliseconds, saturating.
    #[kani::proof]
    #[kani::stub(Instant::now, now)]
    #[kani::unwind(4)]
    fn any_touch_is_told_apart_as_documented() {
        let start = any_position();
        let mut tracking = Tracking::new(start);
        let mut lasted: u64 = 0;
        let mut ever_strayed = false;
        let mut last = start;
        for _ in 0..3 {
            lasted += wait_any();
            last = any_position();
            tracking.moved_to(last);
            ever_strayed |= strayed(start, last);
        }
        lasted += wait_any();
        let touch = tracking.classify();

        let (dx, dy) = (last.0 - start.0, last.1 - start.1);
        let long_enough = lasted >= LONG_PRESS.as_ticks();
        // (In blocks: Kani's `assert!` isn't an expression.)
        match touch.gesture {
            Gesture::SwipeLeft => {
                assert!(dx <= -SWIPE_DISTANCE && -dx > dy && -dx > -dy);
            }
            Gesture::SwipeRight => {
                assert!(dx >= SWIPE_DISTANCE && dx > dy && dx > -dy);
            }
            Gesture::SwipeUp => {
                assert!(dy <= -SWIPE_DISTANCE && -dy >= dx && -dy >= -dx);
            }
            Gesture::SwipeDown => {
                assert!(dy >= SWIPE_DISTANCE && dy >= dx && dy >= -dx);
            }
            Gesture::LongPress => {
                assert!(!ever_strayed && long_enough);
            }
            Gesture::Tap => {
                assert!(!strayed(start, last) && (ever_strayed || !long_enough));
            }
            Gesture::Release => panic!("only `release` says so"),
            Gesture::Drag(_) => panic!("only `drag` says so"),
        }
        kani::cover!(touch.gesture == Gesture::LongPress, "a long press");
        kani::cover!(
            touch.gesture == Gesture::Tap && ever_strayed && long_enough,
            "a tap that went away and came back"
        );

        assert_eq!((touch.x, touch.y), (start.0 / 3, start.1 / 3));
        assert!((0..80).contains(&touch.x) && (0..80).contains(&touch.y));
        // Whole milliseconds, rounded down, or all a `u16` holds.
        let ms = u64::from(touch.held_ms);
        assert!(ms * 1000 <= lasted);
        assert!(lasted < (ms + 1) * 1000 || touch.held_ms == u16::MAX);
    }

    /// When the touch driver's long press timer fires, the touch *is* a
    /// long press. `touch::touch_task` waits for [`Tracking::long_press_at`]
    /// and then sends whatever [`Tracking::classify`] says, as the
    /// touch's one event while it's still down, and its lift as a
    /// release: were that ever a tap or a swipe, it would be acted on
    /// with the finger still down, and followed by a release nothing
    /// expects.
    ///
    /// For a finger that has moved anywhere twice, at any pace: the timer
    /// is only offered while the touch can still be a long press (it
    /// hasn't strayed, nor been reported), it's [`LONG_PRESS`] after the
    /// touch started, and any time from then on the touch classifies as
    /// one.
    #[kani::proof]
    #[kani::stub(Instant::now, now)]
    #[kani::unwind(3)]
    fn the_long_press_timer_fires_on_a_long_press() {
        let start = any_position();
        let mut tracking = Tracking::new(start);
        let since = Instant::now();
        let (mut ever_strayed, mut moved) = (false, false);
        for _ in 0..2 {
            wait_any();
            let at = any_position();
            tracking.moved_to(at);
            ever_strayed |= strayed(start, at);
            moved |= at != start;
        }
        wait_any();
        let due = tracking.long_press_at();
        assert_eq!(due, (!ever_strayed).then_some(since + LONG_PRESS));
        if let Some(due) = due {
            kani::assume(Instant::now() >= due);
            assert_eq!(tracking.classify().gesture, Gesture::LongPress);
            // Once reported, it's spent: no second timer, and the lift
            // is a release, from where the touch started.
            tracking.held = true;
            assert_eq!(tracking.long_press_at(), None);
            let release = tracking.release();
            assert_eq!(release.gesture, Gesture::Release);
            assert_eq!((release.x, release.y), (start.0 / 3, start.1 / 3));
            kani::cover!(moved, "a long press that moved, but not far");
        }
        kani::cover!(ever_strayed, "strayed, so no timer");
    }

    /// What `touch::touch_task`'s check that a position is on the panel
    /// is worth: without it, [`Tracking::moved_to`] overflows (a panic
    /// where overflow is checked, as in these host crates; a wrapped
    /// distance, and so a wrong gesture, in the firmware's release
    /// build). Not from anything the controller can report, whose
    /// positions are 12 bits each: this only says the arithmetic isn't
    /// safe for every `i32`, should another caller ever feed it. With
    /// debug assertions on, as here, [`Tracking`] refuses such a position
    /// itself, before the arithmetic gets to it: either way, a panic.
    #[kani::proof]
    #[kani::stub(Instant::now, now)]
    #[kani::should_panic]
    fn positions_off_the_panel_would_overflow() {
        let mut tracking = Tracking::new(kani::any());
        tracking.moved_to(kani::any());
    }

    /// A drag, wherever on the panel the finger started and has got to:
    /// its distance fits the `i8` it's sent in (the cast in
    /// [`Tracking::drag`] loses nothing), is nothing within
    /// [`DRAG_SLACK`] of the start's height, and otherwise has the sign
    /// of the way the finger went and counts whole canvas pixels past the
    /// slack. And only a touch that strayed has one.
    #[kani::proof]
    #[kani::stub(Instant::now, now)]
    #[kani::unwind(3)]
    fn a_drag_fits_and_counts_from_the_slack() {
        let (start, at) = (any_position(), any_position());
        let mut tracking = Tracking::new(start);
        tracking.moved_to(at);
        let Some(drag) = tracking.drag() else {
            return;
        };
        let Gesture::Drag(by) = drag.gesture else {
            panic!("a drag that isn't one");
        };
        assert!(strayed(start, at));
        // Said because it's news: the first is never nothing.
        assert!(by != 0);
        let dy = at.1 - start.1;
        let past = dy.abs() - DRAG_SLACK;
        assert!(past >= 3);
        assert!(i32::from(by).abs() == past / 3);
        assert!((by > 0) == (dy > 0));
        kani::cover!(by < 0, "upwards");
        kani::cover!(past % 3 != 0, "part of a pixel past the slack, left out");
    }

    /// A touch that lifted, wherever it started and had got to, and
    /// whatever presses next, whenever: that's the same touch exactly
    /// when it's within [`REJOIN_WINDOW`] of the lift and near where the
    /// finger lifted, and near is [`SLIDE_REJOIN_DISTANCE`] exactly for
    /// a touch that had strayed as far as a swipe ([`REJOIN_DISTANCE`]
    /// for one that hadn't).
    ///
    /// The touch then goes on as if it had never lifted: from the same
    /// start, at the press, no longer waiting to be over, and with its
    /// drag (if it says one) counted from that start, as
    /// `a_drag_fits_and_counts_from_the_slack` has it for a touch never
    /// cut. Otherwise it's left as it lifted, still due to be over.
    #[kani::proof]
    #[kani::stub(Instant::now, now)]
    #[kani::unwind(3)]
    fn a_lifted_touch_goes_on_only_for_its_finger_come_back() {
        let (start, lifted, at) = (any_position(), any_position(), any_position());
        let mut tracking = Tracking::new(start);
        wait_any();
        tracking.moved_to(lifted);
        tracking.lift();
        let over = tracking.over_at();
        assert!(over.is_some());
        let waited = wait_any();

        let (dx, dy) = (at.0 - lifted.0, at.1 - lifted.1);
        let slid = strayed(start, lifted);
        let reach = if slid {
            SLIDE_REJOIN_DISTANCE
        } else {
            REJOIN_DISTANCE
        };
        let near = -reach < dx && dx < reach && -reach < dy && dy < reach;
        let soon = waited <= REJOIN_WINDOW.as_ticks();
        let same = tracking.pressed(at);
        assert_eq!(same, soon && near);
        assert_eq!(tracking.start, start);
        if same {
            assert_eq!(tracking.last, at);
            assert_eq!(tracking.over_at(), None);
            assert_eq!(tracking.rejoined, 1);
            if let Some(drag) = tracking.drag() {
                let Gesture::Drag(by) = drag.gesture else {
                    panic!("a drag that isn't one");
                };
                let down = at.1 - start.1;
                assert!(i32::from(by).abs() == (down.abs() - DRAG_SLACK) / 3);
                assert!((by > 0) == (down > 0));
                assert_eq!((drag.x, drag.y), (start.0 / 3, start.1 / 3));
            }
        } else {
            assert_eq!(tracking.last, lifted);
            assert_eq!(tracking.over_at(), over);
            assert_eq!(tracking.rejoined, 0);
        }
        let far = dx >= REJOIN_DISTANCE || dy >= REJOIN_DISTANCE;
        kani::cover!(same && slid && far, "a slide, come back from further");
        kani::cover!(!same && !slid && soon && far, "too far for a still one");
        kani::cover!(!same && slid && soon, "too far even for a slide");
        kani::cover!(!same && near, "too late");
    }

    /// Every long press gets exactly one release, and nothing else does:
    /// what the button grid's holds stand on, as whatever a hold starts
    /// (a light dimming, in Home Assistant) only stops at its release.
    /// (Two firmware bugs were a release that never came: a lift just
    /// before the long press's timer, and a touch cut short by the
    /// controller going to sleep.)
    ///
    /// The touch is driven as `touch::touch_task` drives it, with its
    /// events counted in the order it would send them. Twice over,
    /// after any wait: either a report moves the finger anywhere, or,
    /// if the long press's timer is due, it may fire (the task's
    /// `select3` can as well take a report that's ready at the same
    /// moment, so the timer firing is a choice, not a must), which
    /// reports the long press with the finger down, or the finger lifts,
    /// and after any wait, something presses anywhere: the finger come
    /// back ([`Tracking::pressed`]), and the touch goes on, or something
    /// else, and the touch is over as of its lift. Then, if not over
    /// already, the touch ends one of the two ways it can: the finger
    /// lifts ([`Tracking::lifted`]), or the controller is put to sleep
    /// under it ([`Tracking::lost`]).
    ///
    /// Whatever happens:
    ///
    /// - a release only ever follows a long press, and at most one of
    ///   each is sent;
    /// - what the timer reports is a long press;
    /// - a touch that lifts sends exactly one event that isn't a
    ///   release, and its release if (and only if) that was a long
    ///   press;
    /// - a touch cut short sends nothing but the release of a long
    ///   press already reported.
    #[kani::proof]
    #[kani::stub(Instant::now, now)]
    #[kani::unwind(3)]
    fn every_long_press_gets_exactly_one_release() {
        let mut tracking = Tracking::new(any_position());
        let (mut long_presses, mut releases, mut others) = (0u8, 0u8, 0u8);
        let mut count = |touch: Touch| match touch.gesture {
            Gesture::LongPress => {
                assert!(releases == 0, "a long press after its release");
                long_presses += 1;
            }
            Gesture::Release => {
                assert!(long_presses == 1, "a release with no long press");
                releases += 1;
            }
            _ => others += 1,
        };
        let mut over = false;
        for _ in 0..2 {
            wait_any();
            let step: u8 = kani::any();
            if step == 0 {
                tracking.moved_to(any_position());
            } else if step == 1 {
                if tracking
                    .long_press_at()
                    .is_some_and(|due| Instant::now() >= due)
                {
                    // As `touch_task` does when its timer fires.
                    tracking.held = true;
                    let event = tracking.classify();
                    assert_eq!(event.gesture, Gesture::LongPress);
                    count(event);
                }
            } else {
                tracking.lift();
                wait_any();
                if !tracking.pressed(any_position()) {
                    over = true;
                    break;
                }
            }
        }
        wait_any();
        let lifted: bool = over || kani::any();
        if lifted {
            tracking.lift();
            let (event, release) = tracking.lifted();
            count(event);
            if let Some(release) = release {
                count(release);
            }
        } else if let Some(release) = tracking.lost() {
            count(release);
        }
        assert!(long_presses <= 1 && releases <= 1);
        if lifted {
            assert_eq!(long_presses + others, 1);
            assert_eq!(releases, long_presses);
        } else {
            assert_eq!(others, 0);
            assert_eq!(releases, long_presses);
        }
        kani::cover!(
            lifted && long_presses == 1 && !tracking.held,
            "a lift that beat the timer"
        );
        kani::cover!(!lifted && releases == 1, "a hold cut short");
        kani::cover!(
            tracking.rejoined > 0 && long_presses == 1,
            "a long press the finger came back to"
        );
        kani::cover!(over && others == 1, "a touch over when another began");
        kani::cover!(lifted && others == 1, "a tap or a swipe");
    }
}
