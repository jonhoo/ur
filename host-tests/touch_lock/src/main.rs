//! Host tests for the firmware's `touch_lock` module: when something
//! resting on the lit screen locks touch, and what a lockout makes of
//! each input until the button, or two quiet minutes, end it. `cargo
//! test` runs them.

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
}
