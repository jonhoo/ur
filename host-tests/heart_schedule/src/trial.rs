//! Tests and proofs for the firmware's `heart_trial` module: the arms,
//! the draw, an effort's deal, and what the settings tell `heart`.

#[cfg(test)]
mod tests {
    use crate::heart_trial::*;

    const EVERY: [Live; 4] = [Live::All, Live::NoB, Live::NoE, Live::OnlyA];

    /// Seeds as unlike each other as the hardware's, and as alike as two
    /// that differ by one.
    fn seed(boot: u64) -> u64 {
        if boot.is_multiple_of(2) {
            boot
        } else {
            boot.wrapping_mul(0xD6E8_FEB8_6659_FD93)
        }
    }

    /// The arms are the three timings the trial compares: their periods,
    /// and what each lights the LED for, against the control's.
    #[test]
    fn the_arms_are_the_trials() {
        assert_eq!(ARMS, [Arm::A, Arm::B, Arm::E]);
        assert_eq!(ARMS.map(|arm| arm as usize), [0, 1, 2]);
        assert_eq!(ARMS.map(Arm::period_us), [37_500, 75_000, 62_500]);
        assert_eq!(ARMS.map(Arm::letter), ["A", "B", "E"]);
        // A minute with the sensor on is 1,600, 800 and 960 conversions:
        // lit for 40, 20 and 12 s, which is all, 1/2 and 3/10 of the
        // control's.
        let lit = ARMS.map(|arm| arm.lit_ms(60_000_000 / arm.period_us()));
        assert_eq!(lit, [40_000, 20_000, 12_000]);
        // B has A's light per sample at half its rate; E half the light.
        let conversion = |arm: Arm| arm.timing_us().0;
        assert_eq!(conversion(Arm::A), conversion(Arm::B));
        assert_eq!(Arm::B.period_us(), 2 * Arm::A.period_us());
        assert_eq!(2 * conversion(Arm::E), conversion(Arm::A));
        // Nothing overflows, however many conversions.
        assert_eq!(Arm::A.lit_ms(u32::MAX), u32::MAX);
        assert_eq!(Arm::E.lit_ms(1_000_000), 12_500_000);
    }

    /// The shares are 40%, 20% and 40%, and a dropped arm's goes half to
    /// the control and half to the arm that's left.
    #[test]
    fn a_dropped_arms_share_is_split() {
        assert_eq!(Live::All.shares(), [8, 4, 8]);
        assert_eq!(Live::NoB.shares(), [8 + 2, 0, 8 + 2]);
        assert_eq!(Live::NoE.shares(), [8 + 4, 4 + 4, 0]);
        assert_eq!(Live::OnlyA.shares(), [20, 0, 0]);
        for live in EVERY {
            assert_eq!(live.shares().iter().sum::<u32>(), PARTS);
            assert!(live.has(Arm::A));
            assert_eq!(Live::from_byte(live.to_byte()), live);
        }
        assert!(!Live::NoB.has(Arm::B) && Live::NoB.has(Arm::E));
        assert!(!Live::NoE.has(Arm::E) && Live::NoE.has(Arm::B));
        // A tap goes through every setting and comes back, and a byte
        // nobody stored is every arm.
        let mut live = Live::All;
        let mut seen = vec![];
        for _ in 0..4 {
            seen.push(live);
            live = live.next();
        }
        assert_eq!(live, Live::All);
        assert_eq!(seen, [Live::All, Live::NoB, Live::NoE, Live::OnlyA]);
        assert_eq!(Live::from_byte(0xFF), Live::All);
        assert_eq!(Live::default(), Live::All);
    }

    /// Each arm is drawn as often as its share says, whatever is live:
    /// over 64 boots of 4,096 sessions (a month's, each), to within half
    /// a percent of the draws, and within each boot too, more loosely.
    /// A dropped arm is never drawn.
    #[test]
    fn every_arm_is_drawn_by_its_share() {
        for live in EVERY {
            let mut all = [0u32; 3];
            for boot in 0..64 {
                let mut counts = [0u32; 3];
                for session in 0..4096 {
                    counts[drawn(seed(boot), session, live).arm as usize] += 1;
                }
                for (arm, (count, share)) in counts.iter().zip(live.shares()).enumerate() {
                    let expected = 4096 * share / PARTS;
                    assert!(
                        count.abs_diff(expected) < 150 && (share > 0 || *count == 0),
                        "{live:?}, boot {boot}: {count} of 4096 were arm {arm}, for {expected}"
                    );
                    all[arm] += count;
                }
            }
            for (arm, (total, share)) in all.iter().zip(live.shares()).enumerate() {
                let expected = 64 * 4096 * share / PARTS;
                assert!(
                    total.abs_diff(expected) <= 64 * 4096 / 200,
                    "{live:?}: {total} of 262,144 were arm {arm}, for {expected}"
                );
            }
        }
    }

    /// A session's arm says nothing of the next one's: after each arm,
    /// the next is each arm as often as its share says (a rota, or a
    /// draw that avoided repeats, would fail this). Of 262,144 pairs, to
    /// within 3% of each of the nine counts.
    #[test]
    fn a_draw_says_nothing_of_the_next() {
        let mut pairs = [[0u32; 3]; 3];
        for boot in 0..64 {
            for session in 0..4096 {
                let first = drawn(seed(boot), session, Live::All).arm;
                let second = drawn(seed(boot), session + 1, Live::All).arm;
                pairs[first as usize][second as usize] += 1;
            }
        }
        let shares = Live::All.shares();
        for (row, a) in pairs.iter().zip(shares) {
            for (count, b) in row.iter().zip(shares) {
                let expected = 64 * 4096 * a * b / (PARTS * PARTS);
                assert!(
                    count.abs_diff(expected) < expected * 3 / 100,
                    "{count} pairs, for {expected}"
                );
            }
        }
    }

    /// A third of every arm's sessions read again, and which ones says
    /// nothing of the session's own arm or the next one's.
    #[test]
    fn a_third_of_every_arms_readings_are_read_again() {
        let (mut of, mut again, mut after) = ([0u32; 3], [0u32; 3], [0u32; 3]);
        for boot in 0..64 {
            for session in 0..4096 {
                let draw = drawn(seed(boot), session, Live::All);
                of[draw.arm as usize] += 1;
                if draw.reread {
                    again[draw.arm as usize] += 1;
                    after[drawn(seed(boot), session + 1, Live::All).arm as usize] += 1;
                }
            }
        }
        for (arm, (again, of)) in again.iter().zip(of).enumerate() {
            let expected = of / REREAD_ONE_IN;
            assert!(
                again.abs_diff(expected) < expected * 3 / 100,
                "{again} of arm {arm}'s {of} sessions, for {expected}"
            );
        }
        let total: u32 = again.iter().sum();
        for (count, share) in after.iter().zip(Live::All.shares()) {
            let expected = total * share / PARTS;
            assert!(count.abs_diff(expected) < expected * 3 / 100);
        }
    }

    /// Two boots draw differently: a new seed is a new sequence, and the
    /// same seed the same one. And a boot's name tells them apart
    /// without being its seed.
    #[test]
    fn boots_differ() {
        let of =
            |seed: u64| -> Vec<Session> { (0..64).map(|n| drawn(seed, n, Live::All)).collect() };
        assert_eq!(of(7), of(7));
        assert_ne!(of(7), of(8));
        assert_ne!(of(0), of(u64::MAX));
        assert_eq!(boot_tag(7), boot_tag(7));
        let tags: std::collections::HashSet<u16> = (0..1000).map(|n| boot_tag(seed(n))).collect();
        assert!(tags.len() > 980, "{} names for 1,000 boots", tags.len());
    }

    /// Every run of an effort's on-periods holds each arm in its share:
    /// of five, the control twice, B once and E twice, and likewise for
    /// what's left when an arm is dropped.
    #[test]
    fn every_run_of_an_effort_holds_the_hand() {
        for live in EVERY {
            let hand = live.hand();
            for boot in 0..32 {
                for effort in [0, 1, 977, 86_400, u32::MAX] {
                    for run in 0..4u32 {
                        let mut dealt_arms = vec![];
                        for place in 0..hand.len() as u32 {
                            let period = run * hand.len() as u32 + place;
                            let (arm, at, of) = dealt(seed(boot), effort, period, live);
                            assert_eq!((u32::from(at), usize::from(of)), (place + 1, hand.len()));
                            dealt_arms.push(arm as usize);
                        }
                        let mut held: Vec<usize> = hand.iter().map(|&arm| arm as usize).collect();
                        dealt_arms.sort_unstable();
                        held.sort_unstable();
                        assert_eq!(dealt_arms, held, "{live:?}, effort {effort}, run {run}");
                    }
                }
            }
        }
    }

    /// The order within a run is as random as a draw: each arm is dealt
    /// first as often as its share, a run says nothing of the next, and
    /// an effort nothing of another.
    #[test]
    fn a_run_is_shuffled() {
        let (mut first, mut same) = ([0u32; 3], 0u32);
        let runs = 20_000u32;
        for effort in 0..runs {
            let order = |effort: u32, run: u32| -> Vec<Arm> {
                (0..5)
                    .map(|place| dealt(seed(3), effort, run * 5 + place, Live::All).0)
                    .collect()
            };
            let (this, next) = (order(effort, 0), order(effort, 1));
            first[this[0] as usize] += 1;
            same += u32::from(this == next);
            // Dealing is repeatable: the same effort, the same order.
            assert_eq!(this, order(effort, 0));
        }
        for (count, share) in first.iter().zip(Live::All.shares()) {
            let expected = runs * share / PARTS;
            assert!(count.abs_diff(expected) < expected * 5 / 100, "{first:?}");
        }
        // 30 orders of A, A, B, E, E: two runs match one time in 30.
        let expected = runs / 30;
        assert!(
            same.abs_diff(expected) < expected / 5,
            "{same} for {expected}"
        );
    }

    /// A bout lasts three minutes from its start, takes turns at the
    /// control and E, and keeps to the control once E is dropped.
    ///
    /// One test, as the bout's state is the module's own (statics).
    #[test]
    fn bouts_take_turns() {
        set_live(Live::All);
        assert_eq!(live(), Live::All);
        assert_eq!(bout(100), None);
        start_bout(100);
        let Some((first, arm, left)) = bout(100) else {
            panic!("no bout");
        };
        assert_eq!((arm, left), (Arm::A, BOUT_SECS));
        assert_eq!(bout(100 + BOUT_SECS - 1).map(|b| b.2), Some(1));
        assert_eq!(bout(100 + BOUT_SECS), None);
        start_bout(1000);
        assert_eq!(bout(1001), Some((first + 1, Arm::E, BOUT_SECS - 1)));
        stop_bout();
        assert_eq!(bout(1001), None);
        start_bout(2000);
        assert_eq!(bout(2000).map(|b| b.1), Some(Arm::A));
        set_live(Live::NoE);
        start_bout(3000);
        assert_eq!(bout(3000).map(|b| b.1), Some(Arm::A));
        // At the very start of a boot too.
        stop_bout();
        start_bout(0);
        assert!(bout(0).is_some());
        stop_bout();
        set_live(Live::All);
    }
}

#[cfg(kani)]
mod proofs {
    use crate::heart_trial::*;

    fn any_live() -> Live {
        Live::from_byte(kani::any())
    }

    /// Whatever the seed, however many sessions the boot has had and
    /// whichever arms are live, the draw is a live arm. (That the walk
    /// over the shares ends on an arm with a share, whatever the mixed
    /// bits are, is the point: the part it starts from is below the
    /// shares' sum.)
    #[kani::proof]
    fn any_draw_is_a_live_arm() {
        let live = any_live();
        let draw = drawn(kani::any(), kani::any(), live);
        assert!(live.has(draw.arm));
        kani::cover!(draw.arm == Arm::A && draw.reread);
        kani::cover!(draw.arm == Arm::B && !draw.reread);
        kani::cover!(draw.arm == Arm::E);
    }

    /// Whatever the seed, the effort and the on-period, what's dealt is
    /// a live arm at a place within its run: the shuffle never reaches
    /// outside the hand.
    #[kani::proof]
    #[kani::unwind(6)]
    fn any_deal_is_a_live_arm() {
        let live = any_live();
        let (arm, place, of) = dealt(kani::any(), kani::any(), kani::any(), live);
        assert!(live.has(arm));
        assert!(place >= 1 && place <= of && usize::from(of) == live.hand().len());
    }

    /// The LED is lit for no longer than the sensor converted, whatever
    /// the arm and however many conversions: a conversion's length each,
    /// at most its period's.
    #[kani::proof]
    fn the_led_is_lit_no_longer_than_the_sensor_is_on() {
        let arm = ARMS[kani::any_where(|&i: &usize| i < ARMS.len())];
        let conversions: u32 = kani::any();
        let on_us = u64::from(conversions) * u64::from(arm.period_us());
        assert!(u64::from(arm.lit_ms(conversions)) * 1000 <= on_us);
        let (conversion, wait) = arm.timing_us();
        assert!(conversion > 0 && wait > 0 && conversion + wait == arm.period_us());
    }
}
