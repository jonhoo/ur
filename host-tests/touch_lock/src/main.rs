//! Host tests for the firmware's `touch_lock` module: when something
//! resting on the lit screen locks touch, and what a lockout makes of
//! each input until the button ends it. `cargo test` runs them.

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

    const TOUCH: Input = Input::Touch { asked: false };
    const ASKED: Input = Input::Touch { asked: true };

    #[test]
    fn without_a_lockout_every_input_passes() {
        let mut lockout = Lockout::new();
        assert_eq!(lockout, Lockout::default());
        for input in [TOUCH, Input::Button, ASKED, TOUCH, Input::Button] {
            assert_eq!(lockout.input(input), Verdict::Pass);
            assert!(!lockout.locked());
        }
    }

    #[test]
    fn locking_is_news_once() {
        let mut lockout = Lockout::new();
        assert!(lockout.lock());
        assert!(lockout.locked());
        assert!(!lockout.lock());
        assert!(lockout.locked());
    }

    /// No number of touches ends a lockout, whatever they are; the button
    /// does, once, and is then a press like any other.
    #[test]
    fn only_the_button_ends_a_lockout() {
        let mut lockout = Lockout::new();
        lockout.lock();
        for _ in 0..1_000 {
            assert_eq!(lockout.input(TOUCH), Verdict::Ignored);
            assert!(lockout.locked());
        }
        assert_eq!(lockout.input(Input::Button), Verdict::Unlocked);
        assert!(!lockout.locked());
        assert_eq!(lockout.input(Input::Button), Verdict::Pass);
        assert_eq!(lockout.input(TOUCH), Verdict::Pass);
    }

    /// A call's or a ringing alarm's touch goes through a lockout, which
    /// stays for after.
    #[test]
    fn a_touch_the_watch_asked_for_passes_a_lockout_and_leaves_it() {
        let mut lockout = Lockout::new();
        lockout.lock();
        assert_eq!(lockout.input(ASKED), Verdict::Pass);
        assert!(lockout.locked());
        assert_eq!(lockout.input(TOUCH), Verdict::Ignored);
    }

    /// A night's touches, as the UI takes them: each a still hold of so
    /// many milliseconds (0 for a tap or a swipe, which is never a hold),
    /// through a lockout that begins when one rests too long. Returns
    /// which of them did anything.
    fn night(holds: &[u32]) -> Vec<bool> {
        let mut lockout = Lockout::new();
        holds
            .iter()
            .map(|&held_ms| {
                let acted = lockout.input(TOUCH) == Verdict::Pass;
                if acted && locks(held_ms, 1) {
                    lockout.lock();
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
    /// does nothing, nor what followed.
    #[test]
    fn the_second_nights_done_is_ignored() {
        let acted = night(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 4_678, 0, 0, 18_900]);
        assert_eq!(acted[..10], [true; 10]);
        assert_eq!(acted[10..], [false; 3]);
    }
}

/// Kani proofs (`cargo kani` here, one at a time with `--harness`): what
/// the tests above try for chosen holds and inputs, for all of them.
#[cfg(kani)]
mod proofs {
    use super::touch_lock::*;

    fn any_input() -> Input {
        match kani::any::<u8>() % 3 {
            0 => Input::Button,
            1 => Input::Touch { asked: false },
            _ => Input::Touch { asked: true },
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
    /// again at any point between them: only the button ends a lockout
    /// (and always does); a touch is ignored exactly when touch is locked
    /// and the watch didn't ask for it, and never changes whether it is;
    /// and nothing but [`Lockout::lock`] starts one.
    #[kani::proof]
    #[kani::unwind(5)]
    fn only_the_button_ends_a_lockout() {
        let mut lockout = Lockout::new();
        if kani::any() {
            lockout.lock();
        }
        for _ in 0..4 {
            if kani::any() {
                let was = lockout.locked();
                assert_eq!(lockout.lock(), !was);
                assert!(lockout.locked());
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
                }
                Input::Touch { asked } => {
                    assert_eq!(lockout.locked(), was);
                    let expected = if was && !asked {
                        Verdict::Ignored
                    } else {
                        Verdict::Pass
                    };
                    assert_eq!(verdict, expected);
                }
            }
            kani::cover!(verdict == Verdict::Ignored, "a touch ignored");
            kani::cover!(verdict == Verdict::Unlocked, "the button ending one");
            kani::cover!(
                was && verdict == Verdict::Pass,
                "an asked-for touch through one"
            );
        }
    }
}
