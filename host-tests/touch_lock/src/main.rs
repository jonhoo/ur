//! Host tests for the firmware's `touch_lock` module: when something
//! resting on the lit screen locks touch, when a burst of touches all
//! over it does, and what a lockout makes of each input until the
//! button, or two quiet minutes, end it. `cargo test` runs them.

// Used only by the tests (and the proofs).
#[path = "../../../src/touch_lock.rs"]
#[allow(dead_code)]
mod touch_lock;

fn main() {
    println!("run `cargo test`");
}

#[cfg(test)]
mod tests {
    use super::touch_lock::*;

    /// A long press on the lit screen, still down, that nothing is using.
    const RESTING: Hold = Hold {
        lit: true,
        finger_down: true,
        in_use: false,
    };

    /// Whether a hold of `held_ms` in all, from its start, locks touch,
    /// with the UI asking every `every_ms` from when it hears of the hold
    /// (its long press) until the lift, whenever in that interval the
    /// first asking falls. The UI loop's timer asks on time (every 1 ms,
    /// as near as matters); should that fail, its tick asks every second.
    fn locks(held_ms: u32, every_ms: u32) -> bool {
        (0..every_ms).all(|phase| {
            (LONG_PRESS_MS + phase..=held_ms)
                .step_by(every_ms as usize)
                .any(|at| RESTING.rests() && due(at - LONG_PRESS_MS))
        })
    }

    #[test]
    fn a_hold_is_due_three_seconds_from_its_start() {
        assert_eq!(STILL_HOLD_MS, 3_000);
        assert_eq!(AFTER_LONG_PRESS_MS, 2_400);
        assert!(!due(0));
        assert!(!due(2_399));
        assert!(due(2_400));
        assert!(due(u32::MAX));
    }

    /// The two holds that came before the harm on the sealed watch lock
    /// touch, even asked a second late (by the tick alone); the long
    /// presses around them, and the longest hold in that log that looks
    /// meant, don't.
    #[test]
    fn the_field_logs_holds_fall_either_side() {
        for harm in [4_678, 5_767, 18_900] {
            assert!(locks(harm, 1), "{harm} ms");
            assert!(locks(harm, 1_000), "{harm} ms, by the tick alone");
        }
        // 11-29's two on the clock face and the quick switch's own press;
        // 11-30's just before; the afternoon's, in the editor.
        for meant in [600, 777, 1_068, 1_389, 1_963, 2_246, 2_999] {
            assert!(!locks(meant, 1), "{meant} ms");
        }
        assert!(locks(3_000, 1));
    }

    /// Every hold the UI asks of a finger is over, or exempt, well before
    /// a hold is due: a long press is taken (and buzzes) at 0.6 s, and
    /// the button grid's long press at 1.5 s (`buttons::LONG_HOLD`), on a
    /// hold that's in use anyway.
    #[test]
    fn the_holds_the_ui_asks_for_are_shorter() {
        const GRID_LONG_HOLD_MS: u32 = 1_500;
        // A finger that lets go as much as a second after the buzz.
        assert!(!locks(LONG_PRESS_MS + 1_000, 1));
        assert!(!locks(GRID_LONG_HOLD_MS + 1_000, 1));
        // And the grid's hold, however long it lasts.
        let grid = Hold {
            in_use: true,
            ..RESTING
        };
        assert!(!grid.rests());
    }

    #[test]
    fn only_an_unused_hold_on_the_lit_screen_rests() {
        for lit in [false, true] {
            for finger_down in [false, true] {
                for in_use in [false, true] {
                    let hold = Hold {
                        lit,
                        finger_down,
                        in_use,
                    };
                    assert_eq!(hold.rests(), lit && finger_down && !in_use, "{hold:?}");
                }
            }
        }
    }

    /// A touch the watch didn't ask for, down from `start_ms` to `now_ms`.
    fn touch(start_ms: u64, now_ms: u64) -> Input {
        Input::Touch {
            asked: false,
            start_ms,
            now_ms,
        }
    }

    /// A tap at `at_ms` (its press and its lift as one).
    fn tap(at_ms: u64) -> Input {
        touch(at_ms, at_ms)
    }

    #[test]
    fn without_a_lockout_every_input_passes() {
        let mut lockout = Lockout::new();
        assert_eq!(lockout, Lockout::default());
        let asked = Input::Touch {
            asked: true,
            start_ms: 3,
            now_ms: 3,
        };
        for input in [tap(1), Input::Button, asked, tap(4), Input::Button] {
            assert_eq!(lockout.input(input), Verdict::Pass);
            assert!(!lockout.locked());
        }
    }

    #[test]
    fn locking_is_news_once() {
        let mut lockout = Lockout::new();
        assert!(lockout.lock(5_000));
        assert!(lockout.locked());
        assert!(!lockout.lock(6_000));
        assert!(lockout.locked());
    }

    /// No number of touches ends a lockout while they keep coming within
    /// [`QUIET_MS`] of each other, whatever they are; the button does,
    /// once, and is then a press like any other.
    #[test]
    fn touches_that_keep_coming_keep_a_lockout() {
        let mut lockout = Lockout::new();
        lockout.lock(0);
        for i in 1..=1_000 {
            let at = i * (QUIET_MS - 1);
            assert_eq!(lockout.input(tap(at)), Verdict::Ignored, "{at}");
            assert!(lockout.locked());
        }
        assert_eq!(lockout.input(Input::Button), Verdict::Unlocked);
        assert!(!lockout.locked());
        assert_eq!(lockout.input(Input::Button), Verdict::Pass);
        assert_eq!(lockout.input(tap(10_000_000)), Verdict::Pass);
    }

    /// Two minutes with nothing on the screen, and the next touch ends a
    /// lockout, and does what it does: the wearer, back at the watch
    /// later, needn't know there was one.
    #[test]
    fn a_touch_after_two_quiet_minutes_ends_a_lockout() {
        let mut lockout = Lockout::new();
        lockout.lock(10_000);
        assert_eq!(lockout.input(tap(10_000 + QUIET_MS - 1)), Verdict::Ignored);
        let last = 10_000 + QUIET_MS - 1;
        assert_eq!(lockout.input(tap(last + QUIET_MS)), Verdict::Lapsed);
        assert!(!lockout.locked());
        assert_eq!(lockout.input(tap(last + QUIET_MS + 500)), Verdict::Pass);
    }

    /// A hold that goes on through the quiet doesn't end the lockout when
    /// it lifts, however long it was: it was down all along. The quiet
    /// counts from that lift.
    #[test]
    fn a_long_hold_lifting_is_no_quiet() {
        let mut lockout = Lockout::new();
        lockout.lock(3_000);
        // Its long press, at 0.6 s, then its release ten minutes later.
        assert_eq!(lockout.input(touch(4_000, 4_600)), Verdict::Ignored);
        let lifted = 4_000 + 10 * 60_000;
        assert_eq!(lockout.input(touch(4_000, lifted)), Verdict::Ignored);
        assert!(lockout.locked());
        assert_eq!(lockout.input(tap(lifted + QUIET_MS - 1)), Verdict::Ignored);
        let last = lifted + QUIET_MS - 1;
        assert_eq!(lockout.input(tap(last + QUIET_MS)), Verdict::Lapsed);
    }

    /// A call's or a ringing alarm's touch goes through a lockout, which
    /// stays for after (unless the quiet was over anyway).
    #[test]
    fn a_touch_the_watch_asked_for_passes_a_lockout_and_leaves_it() {
        let mut lockout = Lockout::new();
        lockout.lock(0);
        let asked = Input::Touch {
            asked: true,
            start_ms: 1_000,
            now_ms: 1_000,
        };
        assert_eq!(lockout.input(asked), Verdict::Pass);
        assert!(lockout.locked());
        assert_eq!(lockout.input(tap(2_000)), Verdict::Ignored);
    }

    /// A night's touches, as the UI takes them: each a still hold of so
    /// many milliseconds (0 for a tap or a swipe, which is never a hold),
    /// a second after the last lifted, through a lockout that begins when
    /// one rests too long. Returns which of them did anything.
    fn night(holds: &[u32]) -> Vec<bool> {
        let mut lockout = Lockout::new();
        let mut at = 0;
        holds
            .iter()
            .map(|&held_ms| {
                let start = at + 1_000;
                at = start + u64::from(held_ms);
                let acted = lockout.input(touch(start, at)) == Verdict::Pass;
                if acted && locks(held_ms, 1) {
                    lockout.lock(start + u64::from(STILL_HOLD_MS));
                }
                acted
            })
            .collect()
    }

    /// 11-29: the 5767 ms hold locks touch, so the 1389 ms press on the
    /// alarm's row after it (the quick switch) does nothing.
    #[test]
    fn the_first_nights_quick_switch_is_ignored() {
        let acted = night(&[0, 1_068, 777, 0, 5_767, 1_389]);
        assert_eq!(acted, [true, true, true, true, true, false]);
    }

    /// 11-30: the 4678 ms hold locks touch, so the tap on DONE after it
    /// does nothing, nor what followed; and the wearer's tap ten minutes
    /// after the last of it works.
    #[test]
    fn the_second_nights_done_is_ignored() {
        let acted = night(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 4_678, 0, 0, 18_900]);
        assert_eq!(acted[..10], [true; 10]);
        assert_eq!(acted[10..], [false; 3]);

        let mut lockout = Lockout::new();
        lockout.lock(0);
        assert_eq!(lockout.input(touch(2_000, 20_900)), Verdict::Ignored);
        assert_eq!(lockout.input(tap(20_900 + 10 * 60_000)), Verdict::Lapsed);
    }

    // ==========================================================================
    // A scattered burst
    // ==========================================================================

    /// A touch as a field log has it: how long after the burst's first
    /// it started (ms), where (canvas pixels), and whether it woke the
    /// screen.
    type Logged = (u32, i32, i32, bool);

    /// What a [`Burst`] makes of `touches`, asked after each as the UI
    /// asks, with the first starting at `from_ms`: the first that makes
    /// them a scattered burst, if any does.
    fn burst_from(from_ms: u32, touches: &[Logged]) -> Option<Scattered> {
        let mut burst = Burst::new();
        touches.iter().find_map(|&(after_ms, x, y, woke)| {
            burst.touch(from_ms.wrapping_add(after_ms), x, y);
            if woke {
                burst.woke();
            }
            burst.scattered()
        })
    }

    fn burst(touches: &[Logged]) -> Option<Scattered> {
        burst_from(203_815_710, touches)
    }

    #[test]
    fn a_burst_is_four_touches_within_700_ms_half_the_screen_apart() {
        assert_eq!(BURST_TOUCHES, 4);
        assert_eq!(BURST_MS, 700);
        // Of the panel's 80 canvas pixels.
        assert_eq!(BURST_SPREAD, 40);
    }

    /// 12-04, the sealed watch being washed. 21:10:11 UTC: five taps in
    /// the dark, the last of which woke the screen. Its last four alone
    /// are too close together; the first makes it a burst.
    #[test]
    fn the_wash_locks_as_its_last_tap_wakes_the_screen() {
        let taps = [
            (0, 18, 73, false),
            (48, 31, 41, false),
            (98, 44, 71, false),
            (146, 69, 44, false),
            (486, 45, 70, true),
        ];
        assert_eq!(burst(&taps[..4]), None, "in the dark");
        assert_eq!(burst(&taps[1..]), None, "114 px");
        let scattered = Scattered {
            touches: 5,
            spread_px: 176,
            span_ms: 486,
        };
        assert_eq!(burst(&taps), Some(scattered));
    }

    /// And 21:11:09: four taps, the third waking the screen, so it locks
    /// at the fourth.
    #[test]
    fn the_wash_locks_again_a_tap_after_the_wake() {
        let taps = [
            (0, 34, 11, false),
            (78, 63, 65, false),
            (312, 49, 66, true),
            (507, 72, 63, false),
        ];
        assert_eq!(burst(&taps[..3]), None);
        let scattered = burst(&taps).expect("a scattered burst");
        assert_eq!((scattered.touches, scattered.span_ms), (4, 507));
        assert_eq!(scattered.spread_px, 193);
    }

    /// The sealed watch's other scattered bursts that woke its screen
    /// (0.12.0 to 0.12.2's field logs, UTC), each to the touch that
    /// locks: several past local midnight, in bed.
    #[test]
    fn the_field_logs_scattered_wakes_lock() {
        let bursts: [&[Logged]; 6] = [
            // 11-24 22:52:21
            &[
                (0, 69, 69, true),
                (185, 12, 20, false),
                (322, 62, 68, false),
                (565, 79, 71, false),
            ],
            // 11-24 23:43:11, two swipes among them.
            &[
                (0, 37, 9, false),
                (175, 79, 53, false),
                (340, 25, 30, true),
                (506, 2, 13, false),
            ],
            // 11-26 08:54:06, the narrowest: 149 px.
            &[
                (0, 40, 59, true),
                (234, 51, 53, false),
                (439, 31, 19, false),
                (594, 67, 53, false),
            ],
            // 11-28 19:20:46, the last a long press, reported 0.6 s in.
            &[
                (0, 76, 9, false),
                (68, 33, 42, false),
                (126, 38, 67, true),
                (389, 42, 11, false),
            ],
            // 11-28 23:16:39, the slowest: 662 ms.
            &[
                (0, 16, 8, true),
                (370, 30, 45, false),
                (477, 41, 70, false),
                (662, 71, 76, false),
            ],
            // 12-01 18:21:10, the first of six taps within a second.
            &[
                (0, 72, 5, false),
                (204, 58, 15, false),
                (292, 45, 49, true),
                (623, 43, 9, false),
            ],
        ];
        for touches in bursts {
            assert_eq!(burst(&touches[..3]), None, "{touches:?}");
            let scattered = burst(touches).expect("a scattered burst");
            assert_eq!(scattered.touches, 4, "{touches:?}");
            assert!(scattered.spread_px >= 147, "{touches:?}");
        }
    }

    /// The wearer tapping fast stays on one spot, and locks nothing,
    /// though a tap of theirs woke the screen: 11-30, four taps in 690
    /// ms from the wake; later that minute, eight in a row (never more
    /// than six within 0.7 s) no more than 11 px apart; and 12-02, six
    /// in 457 ms, 22 px apart.
    #[test]
    fn fast_taps_on_one_spot_never_lock() {
        let bursts: [&[Logged]; 3] = [
            &[
                (0, 33, 8, true),
                (184, 30, 8, false),
                (360, 31, 7, false),
                (690, 31, 5, false),
            ],
            &[
                (0, 34, 8, true),
                (116, 35, 7, false),
                (301, 35, 6, false),
                (379, 34, 6, false),
                (544, 36, 5, false),
                (652, 36, 5, false),
                (807, 35, 6, false),
                (904, 35, 7, false),
            ],
            &[
                (0, 40, 7, true),
                (48, 36, 8, false),
                (78, 43, 6, false),
                (272, 42, 7, false),
                (399, 43, 7, false),
                (457, 41, 7, false),
            ],
        ];
        for touches in bursts {
            assert_eq!(burst(touches), None, "{touches:?}");
        }
        // Nor however many, wherever on the screen the spot is, each
        // tap as much as 13 canvas pixels (39 px) off it either way.
        for (x, y) in [(0, 0), (40, 40), (79, 79), (79, 0)] {
            let taps: Vec<Logged> = (0..50)
                .map(|i| {
                    (
                        i * 90,
                        x + (i as i32 % 3 - 1) * 13,
                        y + (i as i32 % 5 - 2) * 6,
                        true,
                    )
                })
                .collect();
            assert_eq!(burst(&taps), None, "at ({x},{y})");
        }
    }

    /// The widest burst on one spot in the field logs, 28 px (three taps
    /// and a swipe up from the clock face's top), is well short; 39
    /// canvas pixels apart is just short, and 40 is a burst.
    #[test]
    fn a_burst_must_be_half_the_screen_wide() {
        let widest = [
            (0, 38, 7, true),
            (126, 39, 9, false),
            (233, 41, 0, false),
            (272, 41, 8, false),
        ];
        assert_eq!(burst(&widest), None);
        let across = |apart| {
            burst(&[
                (0, 20, 40, true),
                (100, 20, 40, false),
                (200, 20 + apart, 40, false),
                (300, 20, 40, false),
            ])
        };
        assert_eq!(across(39), None);
        assert_eq!(across(40).map(|scattered| scattered.spread_px), Some(120));
        // Either way, and aslant: 24 across and 32 down are 40 apart.
        let aslant = [
            (0, 50, 10, true),
            (100, 50, 10, false),
            (200, 26, 42, false),
            (300, 50, 10, false),
        ];
        assert_eq!(
            burst(&aslant).map(|scattered| scattered.spread_px),
            Some(120)
        );
    }

    /// Scattered touches that come too slowly are no burst: the fourth
    /// must start within 0.7 s of the first. (The field logs have
    /// four in 749 ms, one of them pressing a button on the grid.)
    #[test]
    fn a_burst_outside_the_window_never_locks() {
        let over = |ms| {
            burst(&[
                (0, 10, 10, true),
                (200, 70, 70, false),
                (400, 10, 70, false),
                (ms, 70, 10, false),
            ])
        };
        assert!(over(700).is_some());
        assert_eq!(over(701), None);
        assert_eq!(over(749), None);
        // Nor do touches a second apart, however many, however far.
        let slow: Vec<Logged> = (0..20)
            .map(|i| (i * 1_000, (i as i32 % 2) * 79, (i as i32 % 3) * 39, true))
            .collect();
        assert_eq!(burst(&slow), None);
        // What came before the window isn't part of the burst after it:
        // three touches of it are still only three.
        let late = [
            (0, 0, 0, true),
            (701, 79, 79, false),
            (800, 0, 79, false),
            (900, 79, 0, false),
        ];
        assert_eq!(burst(&late), None);
    }

    /// In the dark (nothing woke the screen), or with the wake too long
    /// before the burst to be one of its touches, nothing locks.
    #[test]
    fn a_burst_without_the_wake_never_locks() {
        let dark = [
            (0, 10, 10, false),
            (100, 70, 70, false),
            (200, 10, 70, false),
            (300, 70, 10, false),
            (400, 40, 40, false),
            (500, 5, 75, false),
        ];
        assert_eq!(burst(&dark), None);
        // 11-26 15:28:53: four taps 261 px apart, 3.2 s after the tap
        // that woke the screen.
        let lit = [
            (0, 40, 40, true),
            (3_209, 5, 10, false),
            (3_400, 75, 70, false),
            (3_600, 20, 60, false),
            (3_792, 60, 5, false),
        ];
        assert_eq!(burst(&lit), None);
    }

    /// The button, or a lock, starts the next burst afresh.
    #[test]
    fn a_cleared_burst_forgets_its_touches() {
        let mut burst = Burst::new();
        assert_eq!(burst, Burst::default());
        // Nothing to mark, and nothing to find.
        burst.woke();
        assert_eq!(burst.scattered(), None);
        for (i, (x, y)) in [(10, 10), (70, 70), (10, 70)].into_iter().enumerate() {
            burst.touch(1_000 + 100 * i as u32, x, y);
            burst.woke();
        }
        burst.clear();
        burst.touch(1_300, 70, 10);
        assert_eq!(burst.scattered(), None);
        burst.touch(1_400, 10, 10);
        burst.touch(1_500, 70, 70);
        assert_eq!(burst.scattered(), None, "none of these woke it");
        burst.touch(1_600, 10, 70);
        burst.woke();
        assert_eq!(
            burst.scattered().map(|scattered| scattered.touches),
            Some(4)
        );
    }

    /// The touch task's clock wraps every 49 days: a burst across the
    /// wrap is one all the same, and a touch that seems to start before
    /// the one before it (should that ever happen) is no part of it.
    #[test]
    fn a_bursts_clock_may_wrap() {
        let taps = [
            (0, 18, 73, false),
            (48, 31, 41, false),
            (98, 44, 71, false),
            (146, 69, 44, false),
            (486, 45, 70, true),
        ];
        let expected = burst(&taps);
        assert!(expected.is_some());
        for from in [u32::MAX - 486, u32::MAX - 100, u32::MAX, 0] {
            assert_eq!(burst_from(from, &taps), expected, "from {from}");
        }
        let mut burst = Burst::new();
        burst.touch(5_000, 10, 10);
        burst.woke();
        burst.touch(5_100, 70, 70);
        burst.touch(5_200, 10, 70);
        burst.touch(4_900, 70, 10);
        assert_eq!(burst.scattered(), None);
    }

    /// A touch off the panel (the controller's noise) counts as at its
    /// edge, rather than wrapping to the far side.
    #[test]
    fn a_touch_off_the_panel_is_at_its_edge() {
        let near = [
            (0, -200, 5, true),
            (100, 3, -1_000, false),
            (200, -1, -1, false),
            (300, 5, 5, false),
        ];
        assert_eq!(burst(&near), None);
        let far = [
            (0, 100_000, 0, true),
            (100, 0, 0, false),
            (200, 0, 0, false),
            (300, 0, 0, false),
        ];
        assert_eq!(burst(&far).map(|scattered| scattered.spread_px), Some(765));
    }
}

/// Kani proofs (`cargo kani` here, one at a time with `--harness`): what
/// the tests above try for chosen holds and inputs, for all of them.
#[cfg(kani)]
mod proofs {
    use super::touch_lock::*;

    fn any_input() -> Input {
        if kani::any() {
            Input::Button
        } else {
            let (start_ms, now_ms): (u64, u64) = (kani::any(), kani::any());
            kani::assume(start_ms <= now_ms);
            Input::Touch {
                asked: kani::any(),
                start_ms,
                now_ms,
            }
        }
    }

    /// A hold is due exactly from [`STILL_HOLD_MS`] after it started, for
    /// any time since its long press (nothing overflows), and stays due:
    /// asking later never unlocks what asking sooner would have locked.
    #[kani::proof]
    fn a_hold_is_due_from_three_seconds_on() {
        let since: u32 = kani::any();
        let from_start = u64::from(since) + u64::from(LONG_PRESS_MS);
        assert_eq!(due(since), from_start >= u64::from(STILL_HOLD_MS));
        let later: u32 = kani::any();
        kani::assume(later >= since);
        assert!(!due(since) || due(later));
        kani::cover!(due(since), "a hold that's due");
        kani::cover!(!due(since), "a hold that isn't yet");
        // The holds either side of it, from the field log.
        assert!(!due(1_963 - LONG_PRESS_MS));
        assert!(due(4_678 - LONG_PRESS_MS));
    }

    /// Whatever came before, and whatever the hold: it only rests on a
    /// lit screen, with the finger down, when nothing is using it.
    #[kani::proof]
    fn a_hold_in_use_or_in_the_dark_never_rests() {
        let hold = Hold {
            lit: kani::any(),
            finger_down: kani::any(),
            in_use: kani::any(),
        };
        if hold.rests() {
            assert!(hold.lit && hold.finger_down && !hold.in_use);
        }
        kani::cover!(hold.rests(), "a hold that rests");
        kani::cover!(hold.lit && hold.finger_down && !hold.rests(), "one in use");
    }

    /// Through any four inputs, from either state, with touch locked
    /// again at any point between them (at any time): the button always
    /// ends a lockout; a touch ends one exactly when it began
    /// [`QUIET_MS`] or more after every touch and lock before it (none
    /// that the lockout heard of was down later), and is otherwise
    /// ignored exactly when the watch didn't ask for it; and nothing but
    /// [`Lockout::lock`] starts one.
    #[kani::proof]
    #[kani::unwind(5)]
    fn a_lockout_ends_by_the_button_or_the_quiet() {
        let mut lockout = Lockout::new();
        // The latest time a touch or a lock was heard of, while locked.
        let mut latest: Option<u64> = None;
        for _ in 0..4 {
            if kani::any() {
                let now: u64 = kani::any();
                let was = lockout.locked();
                assert_eq!(lockout.lock(now), !was);
                assert!(lockout.locked());
                latest = Some(match latest {
                    Some(l) if was => l.max(now),
                    _ => now,
                });
            }
            let was = lockout.locked();
            let input = any_input();
            let verdict = lockout.input(input);
            match input {
                Input::Button => {
                    assert!(!lockout.locked());
                    let expected = if was {
                        Verdict::Unlocked
                    } else {
                        Verdict::Pass
                    };
                    assert_eq!(verdict, expected);
                    latest = None;
                }
                Input::Touch {
                    asked,
                    start_ms,
                    now_ms,
                } => {
                    if !was {
                        assert_eq!(verdict, Verdict::Pass);
                        assert!(!lockout.locked());
                    } else {
                        // Locked, so `latest` holds the lock's time at
                        // least: the quiet counts from the latest of it
                        // and every touch since.
                        let latest_ms = latest.expect("a lockout has a time");
                        let quiet = start_ms.saturating_sub(latest_ms) >= QUIET_MS;
                        let expected = if quiet {
                            Verdict::Lapsed
                        } else if asked {
                            Verdict::Pass
                        } else {
                            Verdict::Ignored
                        };
                        assert_eq!(verdict, expected);
                        assert_eq!(lockout.locked(), !quiet);
                        latest = if quiet {
                            None
                        } else {
                            Some(latest.map_or(now_ms, |l| l.max(now_ms)))
                        };
                    }
                }
            }
            kani::cover!(verdict == Verdict::Ignored, "a touch ignored");
            kani::cover!(verdict == Verdict::Unlocked, "the button ending one");
            kani::cover!(verdict == Verdict::Lapsed, "the quiet ending one");
            kani::cover!(
                was && verdict == Verdict::Pass,
                "an asked-for touch through one"
            );
        }
    }

    /// Any five touches, anywhere, started at any times, any of them
    /// waking the screen, asked after each as the UI asks: they're a
    /// scattered burst only from the fourth on, only with a wake among
    /// them, only of touches started within [`BURST_MS`], and only when
    /// they reach [`BURST_SPREAD`] apart (so never on one spot, however
    /// fast). And nothing overflows.
    #[kani::proof]
    #[kani::unwind(8)]
    fn only_a_wide_quick_burst_with_a_wake_scatters() {
        let mut burst = Burst::new();
        let mut woke = false;
        // The box all the touches so far started in.
        let (mut left, mut right, mut top, mut bottom) = (u8::MAX, 0, u8::MAX, 0);
        for i in 0..5 {
            let (x, y): (u8, u8) = (kani::any(), kani::any());
            burst.touch(kani::any(), x.into(), y.into());
            if kani::any() {
                burst.woke();
                woke = true;
            }
            (left, right) = (left.min(x), right.max(x));
            (top, bottom) = (top.min(y), bottom.max(y));
            let scattered = burst.scattered();
            if let Some(scattered) = scattered {
                assert!(woke);
                assert!(i >= 3);
                assert!(scattered.touches >= 4 && scattered.touches <= i + 1);
                assert!(u32::from(scattered.span_ms) <= BURST_MS);
                assert!(scattered.spread_px >= 120);
                let (across, down) = (u32::from(right - left), u32::from(bottom - top));
                assert!(across * across + down * down >= 1_600);
            }
            kani::cover!(scattered.is_some() && i == 3, "a burst at its fourth touch");
            kani::cover!(
                scattered.is_some_and(|scattered| scattered.touches == 5),
                "a burst of five"
            );
        }
    }

    /// And the other way: four touches in order within [`BURST_MS`], one
    /// of them waking the screen, two of them [`BURST_SPREAD`] or more
    /// apart across the screen or down it, always are one, whenever the
    /// first started (the touch task's clock may wrap among them).
    #[kani::proof]
    #[kani::unwind(8)]
    fn four_quick_touches_far_apart_with_a_wake_scatter() {
        let mut burst = Burst::new();
        let from: u32 = kani::any();
        let woke: u8 = kani::any();
        kani::assume(woke < 4);
        let (mut after, mut far) = (0u32, false);
        let (mut left, mut right, mut top, mut bottom) = (u8::MAX, 0, u8::MAX, 0);
        for i in 0..4 {
            let later: u32 = kani::any();
            kani::assume(later <= BURST_MS);
            after += later;
            let (x, y): (u8, u8) = (kani::any(), kani::any());
            burst.touch(from.wrapping_add(after), x.into(), y.into());
            if i == woke {
                burst.woke();
            }
            (left, right) = (left.min(x), right.max(x));
            (top, bottom) = (top.min(y), bottom.max(y));
            far = right - left >= BURST_SPREAD as u8 || bottom - top >= BURST_SPREAD as u8;
        }
        kani::assume(after <= BURST_MS && far);
        let scattered = burst.scattered();
        assert!(scattered.is_some_and(|scattered| scattered.touches == 4));
        kani::cover!(after == BURST_MS, "the slowest burst");
        kani::cover!(from > u32::MAX - 100, "a burst across the wrap");
    }
}
