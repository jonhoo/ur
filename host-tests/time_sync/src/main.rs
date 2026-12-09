//! Host tests for the firmware's `time_sync` module, which decides
//! whether the clock takes a time the phone sends, or keeps its own
//! because the message may only be late. `cargo test` runs them.

#[path = "../../../src/time_sync.rs"]
#[allow(dead_code)]
mod time_sync;

fn main() {
    println!("run `cargo test`");
}

/// What the clock reads once it has judged a message, as `clock::sync`
/// leaves it.
#[cfg(any(test, kani))]
fn after(clock: Option<i64>, phone: i64, connected_s: u64) -> i64 {
    match (time_sync::judge(clock, phone, connected_s), clock) {
        (time_sync::Verdict::Keep { .. }, Some(clock)) => clock,
        _ => phone,
    }
}

#[cfg(test)]
mod tests {
    use super::after;
    use super::time_sync::*;

    /// 2026-12-06 16:23:47 UTC: the first sync of the field log's bad
    /// evening.
    const T: i64 = 1_796_574_227;

    /// The first sync after a boot (or after System OFF, which forgets
    /// the time): there's no clock to keep.
    #[test]
    fn a_watch_without_a_time_takes_any() {
        for connected_s in [0, 2, 20, 30, 3600, u64::MAX] {
            assert_eq!(judge(None, T, connected_s), Verdict::Take);
        }
    }

    /// A clock behind the phone's time is wrong however late the message
    /// is: lateness only makes a message read early. By a second (the
    /// crystal's drift) or by 34 (the clock resumed after the update's
    /// reset, in the field log) or by hours (the phone's clock was set).
    #[test]
    fn a_clock_behind_goes_forward() {
        for behind in [1, 2, 34, 3600, 86_400 * 365] {
            for connected_s in [0, 2, 20, 30, 3600] {
                assert_eq!(
                    judge(Some(T - behind), T, connected_s),
                    Verdict::Take,
                    "{behind} s behind, connected {connected_s} s"
                );
            }
        }
    }

    /// The field's late messages (the step back each caused, and how
    /// long the phone had been connected when it came) leave the clock
    /// alone: +10 after 15.6 s, +13 after 18.3 s, +12 after 16.1 s (all
    /// 2026-12-06), +16 after 18.3 s (12-07), and two of the small ones.
    #[test]
    fn the_fields_late_messages_are_kept() {
        for (ahead_s, connected_s) in [(10, 15), (13, 18), (12, 16), (16, 18), (4, 7), (5, 8)] {
            assert_eq!(
                judge(Some(T + ahead_s as i64), T, connected_s),
                Verdict::Keep { ahead_s },
                "{ahead_s} s ahead, connected {connected_s} s"
            );
        }
    }

    /// A clock ahead by more than the connection has lasted can't be
    /// explained by a late message: the phone's clock was set back, or
    /// ours runs fast. On a good link (a first message after 2 s) that's
    /// anything from 4 s.
    #[test]
    fn a_clock_too_far_ahead_goes_back() {
        assert_eq!(judge(Some(T + 3), T, 2), Verdict::Keep { ahead_s: 3 });
        assert_eq!(judge(Some(T + 4), T, 2), Verdict::Take);
        assert_eq!(judge(Some(T + 16), T, 2), Verdict::Take);
        assert_eq!(judge(Some(T + 3600), T, 2), Verdict::Take);
        // The phone's clock set back an hour while connected, hours in.
        assert_eq!(judge(Some(T + 3600), T, 5 * 3600), Verdict::Take);
        // And a year, or as far as times go.
        assert_eq!(judge(Some(T + 86_400 * 365), T, 5 * 3600), Verdict::Take);
        assert_eq!(judge(Some(i64::MAX), i64::MIN, u64::MAX), Verdict::Take);
        assert_eq!(judge(Some(i64::MIN), i64::MAX, u64::MAX), Verdict::Take);
    }

    /// However long the phone has been connected, a message is taken to
    /// be at most `MAX_LATE_S` late: so a time set mid-connection is
    /// kept only that close.
    #[test]
    fn an_old_connection_allows_no_more_than_the_cap() {
        let edge = MAX_LATE_S + 1;
        for connected_s in [MAX_LATE_S, MAX_LATE_S + 1, 3600, 86_400 * 30, u64::MAX] {
            assert_eq!(
                judge(Some(T + edge as i64), T, connected_s),
                Verdict::Keep { ahead_s: edge }
            );
            assert_eq!(
                judge(Some(T + edge as i64 + 1), T, connected_s),
                Verdict::Take
            );
        }
        // The cap is above the slowest first message of the field logs
        // (20.3 s), with room, and under a minute.
        const { assert!(MAX_LATE_S >= 20 + 10 && MAX_LATE_S < 60) };
    }

    /// The rule, for every clock within a minute of the phone's time and
    /// every connection up to a minute old: taken if behind, or ahead by
    /// more than the connection's age (capped) and a second's rounding.
    #[test]
    fn the_rule_exhaustively_near_the_edges() {
        for ahead in -60i64..=60 {
            for connected_s in 0u64..=60 {
                let keep = ahead >= 0 && ahead as u64 <= connected_s.min(MAX_LATE_S) + 1;
                let expected = if keep {
                    Verdict::Keep {
                        ahead_s: ahead as u64,
                    }
                } else {
                    Verdict::Take
                };
                assert_eq!(
                    judge(Some(T + ahead), T, connected_s),
                    expected,
                    "{ahead} s ahead, connected {connected_s} s"
                );
            }
        }
    }

    /// The watch's clock as `clock` keeps it: a time, and the uptime it
    /// was set at, read in whole seconds since.
    #[derive(Clone, Copy)]
    struct Clock {
        utc: i64,
        at_ms: i64,
    }

    impl Clock {
        fn read(self, uptime_ms: i64) -> i64 {
            self.utc + (uptime_ms - self.at_ms) / 1000
        }
    }

    /// The sealed watch's evening of 2026-12-06 (0.12.3-rc.1's field
    /// log, 17:23 to 18:16 local, 24 syncs), as logged: the uptime each
    /// time arrived at (ms), the time, and the whole seconds since its
    /// connect.
    const EVENING: [(i64, i64, u64); 24] = [
        (59690469, 1796574227, 3),
        (59774709, 1796574307, 7),
        (59860897, 1796574393, 7),
        (59909257, 1796574443, 5),
        (59982283, 1796574506, 15),
        (60641929, 1796575178, 2),
        (60665313, 1796575197, 7),
        (60817849, 1796575349, 8),
        (60969119, 1796575506, 2),
        (61086995, 1796575622, 4),
        (61165336, 1796575700, 4),
        (61263175, 1796575784, 18),
        (61377397, 1796575908, 8),
        (61492738, 1796576029, 3),
        (61645519, 1796576169, 16),
        (61727919, 1796576266, 1),
        (61828428, 1796576365, 2),
        (61972773, 1796576508, 4),
        (62059305, 1796576596, 2),
        (62208868, 1796576744, 4),
        (62415809, 1796576952, 2),
        (62753936, 1796577285, 8),
        (62808146, 1796577339, 8),
        (62862209, 1796577399, 2),
    ];

    /// Replays that evening. Taking every message, as the watch did, the
    /// clock goes back six times by 4 s or more, by up to 13 s (the log's
    /// "clock: was off by" lines); by the rule it never goes back, only
    /// forward, and ends within 2 s of where the promptest message of
    /// the evening would have put it.
    #[test]
    fn the_fields_bad_evening_never_steps_back() {
        let (first_at_ms, first_utc, _) = EVENING[0];
        let first = Clock {
            utc: first_utc,
            at_ms: first_at_ms,
        };

        // Taking everything.
        let mut naive = first;
        let mut back = Vec::new();
        for &(at_ms, utc, _) in &EVENING[1..] {
            let off = naive.read(at_ms) - utc;
            if off > 1 {
                back.push(off);
            }
            naive = Clock { utc, at_ms };
        }
        assert_eq!(back, [4, 10, 4, 13, 12, 5]);

        // By the rule.
        let mut clock = first;
        let mut forward = 0;
        for &(at_ms, utc, connected_s) in &EVENING[1..] {
            let before = clock.read(at_ms);
            match judge(Some(before), utc, connected_s) {
                Verdict::Take => {
                    assert!(utc > before, "back by {} s at {at_ms}", before - utc);
                    forward += utc - before;
                    clock = Clock { utc, at_ms };
                }
                Verdict::Keep { ahead_s } => assert_eq!(ahead_s as i64, before - utc),
            }
        }
        // The promptest message: the one whose time less the uptime it
        // came at is greatest.
        let best = EVENING
            .iter()
            .map(|&(at_ms, utc, _)| utc * 1000 - at_ms)
            .max()
            .expect("not empty");
        let (last_at_ms, ..) = EVENING[EVENING.len() - 1];
        let ideal = (best + last_at_ms) / 1000;
        let end = clock.read(last_at_ms);
        assert!((end - ideal).abs() <= 2, "{end} for {ideal}");
        // The first message of the evening was itself 3 s old.
        assert!((1..=4).contains(&forward), "{forward} s forward");
    }

    /// A tiny generator (an LCG), for the walk below.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }
    }

    /// With a crystal that keeps time, messages that are each late by
    /// anything up to their connection's age never set the clock back,
    /// nor ahead of the true time, and the clock is never further behind
    /// than the promptest of them was late.
    #[test]
    fn late_messages_never_set_an_exact_clock_back() {
        for seed in 0..200 {
            let mut rng = Rng(seed);
            let mut now = T;
            // How far behind the true time the clock is, once it has one.
            let mut behind: Option<i64> = None;
            let mut least_late = u64::MAX;
            for _ in 0..200 {
                now += 1 + rng.below(3600) as i64;
                // Mostly prompt, sometimes on a poor link, sometimes a
                // message mid-connection (read off the phone's clock just
                // before it came).
                let (connected_s, late) = match rng.below(10) {
                    0..6 => {
                        let connected_s = 1 + rng.below(4);
                        (connected_s, rng.below(connected_s + 1))
                    }
                    6..9 => {
                        let connected_s = rng.below(MAX_LATE_S + 1);
                        (connected_s, rng.below(connected_s + 1))
                    }
                    _ => (3600 + rng.below(86_400), rng.below(3)),
                };
                least_late = least_late.min(late);
                let clock = behind.map(|behind| now - behind);
                let next = after(clock, now - late as i64, connected_s);
                if let Some(clock) = clock {
                    assert!(next >= clock, "back from {clock} to {next}");
                }
                assert!(next <= now, "ahead of the true time");
                assert!(now - next <= least_late as i64);
                behind = Some(now - next);
            }
        }
    }

    /// A crystal that runs fast (20 ppm: 1.7 s a day) is put right by a
    /// prompt sync once it's ahead by more than that sync took: the clock
    /// never gets more than a few seconds ahead, where refusing every
    /// step back under half a minute would let it run 30 s ahead.
    #[test]
    fn a_fast_clock_is_put_right_within_seconds() {
        // In milliseconds, to carry the drift's fractions.
        let mut true_ms = T * 1000;
        let mut clock_ms = T * 1000;
        let mut worst = 0;
        let mut back = 0;
        // A sync every 6 hours for 60 days, each 2 s after its connect and
        // (as Gadgetbridge reads its clock after finding our services) a
        // second old.
        for _ in 0..240 {
            let elapsed_ms = 6 * 3600 * 1000;
            true_ms += elapsed_ms;
            clock_ms += elapsed_ms + elapsed_ms * 20 / 1_000_000;
            let phone = (true_ms - 1000) / 1000;
            let before = clock_ms / 1000;
            worst = worst.max(before - true_ms / 1000);
            if judge(Some(before), phone, 2) == Verdict::Take {
                assert!(before > phone);
                back += 1;
                clock_ms = phone * 1000;
            }
        }
        assert!(worst <= 3, "{worst} s ahead");
        assert!(back >= 20, "{back} steps back in 60 days");
    }
}

#[cfg(kani)]
mod proofs {
    use super::after;
    use super::time_sync::*;

    /// For any clock (or none), any time from the phone and any
    /// connection's age: nothing panics (no difference overflows), and
    /// the verdict is the rule's. A clock that's kept is ahead of the
    /// phone's time by what the verdict says, which is no more than the
    /// connection's age and never more than the cap (plus the second's
    /// rounding); a clock that's set was behind, or further ahead.
    #[kani::proof]
    fn the_verdict_is_the_rules() {
        let clock: Option<i64> = kani::any();
        let phone: i64 = kani::any();
        let connected_s: u64 = kani::any();
        match (judge(clock, phone, connected_s), clock) {
            (Verdict::Keep { ahead_s }, Some(clock)) => {
                assert!(clock >= phone);
                assert!(clock.checked_sub(phone) == i64::try_from(ahead_s).ok());
                assert!(ahead_s <= MAX_LATE_S + 1);
                assert!(ahead_s == 0 || ahead_s - 1 <= connected_s);
                kani::cover!(ahead_s == MAX_LATE_S + 1, "kept at the cap");
                kani::cover!(ahead_s == 0, "kept by a clock that agrees");
            }
            (Verdict::Keep { .. }, None) => unreachable!("nothing to keep"),
            (Verdict::Take, Some(clock)) => {
                let behind = clock < phone;
                let too_far = clock
                    .checked_sub(phone)
                    .is_none_or(|ahead| ahead > (connected_s.min(MAX_LATE_S) + 1) as i64);
                assert!(behind || too_far);
                kani::cover!(behind, "taken by a clock that's behind");
                kani::cover!(!behind && too_far, "taken by a clock too far ahead");
            }
            (Verdict::Take, None) => {
                kani::cover!(true, "taken by a watch without a time");
            }
        }
    }

    /// The point of the rule: a clock that isn't ahead of the true time
    /// is never set back by a message that left the phone since the link
    /// came up (and within the cap), however late it is; it only ever
    /// goes forward, never past the true time, and ends no further
    /// behind than the message was late. For every true time
    /// `gb::parse_set_time` believes (2020 to 2100).
    #[kani::proof]
    fn a_late_message_never_sets_a_right_clock_back() {
        let now: i64 = kani::any();
        kani::assume((1_577_836_800..4_102_444_800).contains(&now));
        // How far behind the clock is: not at all, or by anything.
        let behind: i64 = kani::any();
        kani::assume((0..=4_000_000_000).contains(&behind));
        let clock = now - behind;
        let connected_s: u64 = kani::any();
        let late: u64 = kani::any();
        kani::assume(late <= connected_s.min(MAX_LATE_S));
        let phone = now - late as i64;

        let next = after(Some(clock), phone, connected_s);
        assert!(next >= clock);
        assert!(next <= now);
        assert!(now - next <= late as i64);
        kani::cover!(next > clock, "the clock goes forward");
        kani::cover!(next == clock && late == MAX_LATE_S, "kept at the cap");
        kani::cover!(next == clock && phone < clock, "a late message kept");
    }

    /// Whatever the verdict, the clock afterwards is never behind the
    /// phone's time (a forward correction always lands), and is either
    /// what it was or the phone's.
    #[kani::proof]
    fn the_clock_is_never_left_behind_the_phones() {
        let clock: Option<i64> = kani::any();
        let phone: i64 = kani::any();
        let next = after(clock, phone, kani::any());
        assert!(next >= phone);
        assert!(next == phone || Some(next) == clock);
        kani::cover!(next > phone, "kept ahead");
        kani::cover!(
            next == phone && clock.is_some_and(|c| c > phone),
            "set back"
        );
    }
}
