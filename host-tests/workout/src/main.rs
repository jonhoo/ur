//! Host tests for the firmware's `workout` module (`cargo test`), and a
//! replay of a decoded field log through it, to tune the rules against
//! real days:
//!
//!     cargo run --release -- decoded.log...
//!
//! The log's accelerometer polls (`activity: N samples, movement M, K new
//! steps`, at `debug`) are gathered into minutes as `activity` gathers
//! them, and each minute goes through [`workout::detect`]. One line per
//! workout found: when (UTC), how long, its kinds, its steps and mean
//! movement a minute, and the heart rate readings the log has inside it
//! (how many, and their range). A log made by a build with workouts in it
//! says `workout: … started` itself; this says what the rules as they are
//! now would have made of the same wrist.

#[path = "../../../src/workout.rs"]
#[allow(dead_code)]
mod workout;

use std::collections::BTreeMap;

use workout::{Kind, Minute, NO_WALK, WINDOW, detect};

/// What a log says of one minute.
#[derive(Default, Clone, Copy)]
struct Logged {
    steps: u64,
    /// Movement summed over the polls' samples, and those samples: the
    /// minute's mean weights each poll by them, as `activity` does.
    moved: u64,
    samples: u64,
    asleep: bool,
}

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        println!("run `cargo test`, or pass decoded field logs to replay");
        return;
    }
    let mut minutes: BTreeMap<i64, Logged> = BTreeMap::new();
    // Readings by UTC second.
    let mut readings: BTreeMap<i64, u8> = BTreeMap::new();
    for path in &paths {
        let text = std::fs::read(path).expect("a readable log");
        let text = String::from_utf8_lossy(&text);
        // (uptime seconds, UTC seconds), from `clock: <utc> UTC = ...`.
        let mut anchor: Option<(f64, i64)> = None;
        let mut asleep = false;
        for line in text.lines() {
            let Some((uptime, rest)) = line.split_once(' ') else {
                continue;
            };
            let Ok(uptime) = uptime.parse::<f64>() else {
                continue;
            };
            let message = rest.trim_start_matches(|c: char| c.is_ascii_uppercase() || c == ' ');
            if message.contains("booting") {
                // Uptime starts over; the classifier starts awake.
                anchor = None;
                asleep = false;
            }
            if let Some(rest) = message.strip_prefix("clock: ") {
                if let Some(utc) = rest.split(' ').next().and_then(|u| u.parse::<i64>().ok()) {
                    anchor = Some((uptime, utc));
                }
                continue;
            }
            match message {
                "sleep: asleep now" => asleep = true,
                "sleep: awake now" => asleep = false,
                _ => {}
            }
            let Some(utc) = anchor.map(|(at, utc)| utc + (uptime - at) as i64) else {
                continue;
            };
            // "heart: 56 BPM after 24 s (...)", or "heart: 56 BPM" for a
            // watched session's later ones.
            if let Some(rest) = message.strip_prefix("heart: ")
                && let Some((bpm, _)) = rest.split_once(" BPM")
                && let Ok(bpm) = bpm.parse::<u8>()
            {
                readings.insert(utc, bpm);
                continue;
            }
            // "activity: 24 samples, movement 1653, 0 new steps (counter 0)".
            // Only these: the task's warnings carry numbers too.
            let Some(rest) = message
                .strip_prefix("activity: ")
                .filter(|rest| rest.contains(" samples, movement "))
            else {
                continue;
            };
            let numbers: Vec<u64> = rest
                .split(|c: char| !c.is_ascii_digit())
                .filter(|s| !s.is_empty())
                .filter_map(|s| s.parse().ok())
                .collect();
            let [samples, movement, steps, ..] = numbers[..] else {
                continue;
            };
            let minute = minutes.entry(utc.div_euclid(60)).or_default();
            minute.steps += steps;
            minute.moved += movement * samples;
            minute.samples += samples;
            // As of the minute's last poll: the firmware asks at the next
            // minute's first, a moment later.
            minute.asleep = asleep;
        }
    }

    let (Some((&first, _)), Some((&last, _))) =
        (minutes.first_key_value(), minutes.last_key_value())
    else {
        println!("no accelerometer polls in the log (is `ur::activity` at debug?)");
        return;
    };
    let mut recent = [Minute::default(); WINDOW];
    let mut current = None;
    let mut since_walk = NO_WALK;
    // The workout under way: the minute it was found in, and every kind
    // it has been.
    let mut under_way = None::<(i64, Vec<Kind>)>;
    let (mut workouts, mut total) = (0, 0);
    // A minute the log doesn't have is an empty one, as in `activity`'s
    // history (the watch was off, or the log has a hole).
    for minute in first..=last + 1 {
        let logged = minutes.get(&minute).copied().unwrap_or_default();
        recent.rotate_left(1);
        recent[WINDOW - 1] = Minute {
            steps: logged.steps.min(u64::from(u16::MAX)) as u16,
            movement: (logged.moved / logged.samples.max(1)).min(u64::from(u16::MAX)) as u16,
        };
        let now = if minute > last {
            None
        } else {
            detect(current, &mut since_walk, &recent, logged.asleep)
        };
        match (&mut under_way, now) {
            (None, Some(kind)) => under_way = Some((minute, vec![kind])),
            (Some((_, kinds)), Some(kind)) => {
                if kinds.last() != Some(&kind) {
                    kinds.push(kind);
                }
            }
            (Some((since, kinds)), None) => {
                // Found at the end of minute `since`, ended at the end of
                // this one.
                let span = *since + 1..=minute;
                let length = minute - *since;
                let (steps, moved, samples) = minutes.range(span.clone()).fold(
                    (0, 0, 0),
                    |(steps, moved, samples), (_, m)| {
                        (steps + m.steps, moved + m.moved, samples + m.samples)
                    },
                );
                let read: Vec<u8> = readings
                    .range((*since + 1) * 60..(minute + 1) * 60)
                    .map(|(_, &bpm)| bpm)
                    .collect();
                println!(
                    "{} UTC, {length:3} min, {kinds:?}: {} steps/min, movement {}; {} readings{}",
                    utc(*since + 1),
                    steps / length.max(1) as u64,
                    moved / samples.max(1),
                    read.len(),
                    match (read.iter().min(), read.iter().max()) {
                        (Some(low), Some(high)) => format!(", {low}-{high} BPM"),
                        _ => String::new(),
                    }
                );
                workouts += 1;
                total += length;
                under_way = None;
            }
            (None, None) => {}
        }
        current = now;
    }
    let days = minutes.len() as f64 / 1440.0;
    println!(
        "{workouts} workouts, {total} minutes, in {days:.1} days of logged minutes ({:.1} and {:.0} a day)",
        f64::from(workouts) / days,
        total as f64 / days
    );
}

/// A UTC minute as `MM-DD HH:MM` (the year is the log's business).
fn utc(minute: i64) -> String {
    // Days since 1970 to a civil date (Howard Hinnant's algorithm).
    let days = minute.div_euclid(1440);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let _ = era;
    let of_day = minute.rem_euclid(1440);
    format!("{month:02}-{day:02} {:02}:{:02}", of_day / 60, of_day % 60)
}

#[cfg(test)]
mod tests {
    use super::workout::*;

    const STILL: Minute = Minute {
        steps: 0,
        movement: 30,
    };
    const DESK: Minute = Minute {
        steps: 0,
        movement: 600,
    };
    const POTTERING: Minute = Minute {
        steps: 30,
        movement: 1400,
    };
    const WALKING: Minute = Minute {
        steps: 110,
        movement: 3800,
    };
    const LIFTING: Minute = Minute {
        steps: 12,
        movement: 2600,
    };
    /// Stop and go: steps enough to keep a walk going, at no walking
    /// pace, and the arm as busy as lifting.
    const SHUFFLING: Minute = Minute {
        steps: 50,
        movement: 2600,
    };

    /// Runs `minutes` through [`detect`] from no workout, after a still
    /// window; what it said after each.
    fn run(minutes: &[Minute]) -> Vec<Option<Kind>> {
        run_asleep(minutes, |_| false)
    }

    fn run_asleep(minutes: &[Minute], asleep: impl Fn(usize) -> bool) -> Vec<Option<Kind>> {
        let mut recent = [STILL; WINDOW];
        let mut current = None;
        let mut since_walk = NO_WALK;
        minutes
            .iter()
            .enumerate()
            .map(|(i, &minute)| {
                recent.rotate_left(1);
                recent[WINDOW - 1] = minute;
                current = detect(current, &mut since_walk, &recent, asleep(i));
                current
            })
            .collect()
    }

    /// How many hard minutes count towards an effort after `minutes`, run
    /// as [`run`] runs them.
    fn counted(minutes: &[Minute]) -> usize {
        let mut recent = [STILL; WINDOW];
        let mut current = None;
        let mut since_walk = NO_WALK;
        for &minute in minutes {
            recent.rotate_left(1);
            recent[WINDOW - 1] = minute;
            current = detect(current, &mut since_walk, &recent, false);
        }
        hard_since_walking(&recent, since_walk)
    }

    fn repeat(minute: Minute, times: usize) -> Vec<Minute> {
        vec![minute; times]
    }

    #[test]
    fn a_walk_starts_after_three_minutes_and_ends_three_after_it_stops() {
        let day = [repeat(DESK, 5), repeat(WALKING, 20), repeat(DESK, 10)].concat();
        let said = run(&day);
        // Not yet at the walk's second minute; from its third.
        assert_eq!(said[6], None);
        assert_eq!(said[7], Some(Kind::Walk));
        // Through the walk, and two minutes of the desk after it: the
        // recovery.
        assert!(said[7..27].iter().all(|&kind| kind == Some(Kind::Walk)));
        assert_eq!(said[27], None);
        assert!(said[27..].iter().all(Option::is_none));
    }

    #[test]
    fn a_red_light_does_not_end_a_walk() {
        let slow = Minute {
            steps: 20,
            movement: 900,
        };
        let day = [
            repeat(WALKING, 6),
            repeat(slow, 2),
            repeat(WALKING, 6),
            repeat(DESK, 3),
        ]
        .concat();
        let said = run(&day);
        assert!(said[2..16].iter().all(|&kind| kind == Some(Kind::Walk)));
        assert_eq!(said[16], None);
    }

    #[test]
    fn pottering_and_a_desk_are_no_workout() {
        let day = [
            repeat(DESK, 60),
            repeat(POTTERING, 60),
            // A few steps across a room at walking pace, never three
            // minutes of it.
            [WALKING, WALKING, DESK].repeat(10),
        ]
        .concat();
        assert!(run(&day).iter().all(Option::is_none));
    }

    #[test]
    fn hard_work_without_steps_starts_at_eight_minutes_of_ten() {
        let day = [repeat(DESK, 5), repeat(LIFTING, 20), repeat(STILL, 10)].concat();
        let said = run(&day);
        assert_eq!(said[11], None);
        assert_eq!(said[12], Some(Kind::Effort));
        // A rest between sets doesn't end it; five still minutes do.
        assert!(said[12..29].iter().all(|&kind| kind == Some(Kind::Effort)));
        assert_eq!(said[29], None);
    }

    #[test]
    fn rests_between_sets_keep_an_effort_going() {
        let mut day = repeat(LIFTING, 10);
        for _ in 0..5 {
            day.extend(repeat(STILL, 3));
            day.push(LIFTING);
        }
        day.extend(repeat(STILL, 5));
        let said = run(&day);
        assert!(said[7..30].iter().all(|&kind| kind == Some(Kind::Effort)));
        assert_eq!(said.last(), Some(&None));
    }

    #[test]
    fn an_effort_lapses_when_the_hard_minutes_stop_coming() {
        // Up and about after it, never quiet: over ten minutes after the
        // last hard one.
        let day = [repeat(LIFTING, 10), repeat(POTTERING, 30)].concat();
        let said = run(&day);
        assert!(said[7..19].iter().all(|&kind| kind == Some(Kind::Effort)));
        assert!(said[19..].iter().all(Option::is_none));
        // One hard minute in ten keeps it going, and one alone afterwards
        // doesn't start it again.
        let mut day = repeat(LIFTING, 10);
        for _ in 0..3 {
            day.extend(repeat(POTTERING, 9));
            day.push(LIFTING);
        }
        day.extend(repeat(POTTERING, 12));
        day.push(LIFTING);
        day.extend(repeat(POTTERING, 5));
        let said = run(&day);
        assert!(said[7..49].iter().all(|&kind| kind == Some(Kind::Effort)));
        assert!(said[49..].iter().all(Option::is_none));
    }

    /// A minute exactly at a threshold has reached it: at
    /// `EFFORT_MOVEMENT` it's hard, at `EFFORT_END_MOVEMENT` it's not
    /// quiet, and at `WALK_END_STEPS` it's still walking. So a workout
    /// whose minutes sit right on the line goes on, for as long as they
    /// do, and the minute just under it ends it.
    #[test]
    fn a_minute_at_a_threshold_has_reached_it() {
        let hard = Minute {
            steps: 0,
            movement: EFFORT_MOVEMENT,
        };
        let not_quiet = Minute {
            steps: 0,
            movement: EFFORT_END_MOVEMENT,
        };
        let quiet = Minute {
            steps: 0,
            movement: EFFORT_END_MOVEMENT - 1,
        };
        let just_walking = Minute {
            steps: WALK_END_STEPS,
            movement: 1500,
        };
        let stopped = Minute {
            steps: WALK_END_STEPS - 1,
            movement: 1500,
        };

        // Hard minutes at the line start an effort, and keep it from
        // lapsing for as long as they come; one in ten does.
        let mut day = repeat(hard, 30);
        for _ in 0..3 {
            day.extend(repeat(not_quiet, EFFORT_LAPSE_MINUTES - 1));
            day.push(hard);
        }
        let said = run(&day);
        assert_eq!(said[EFFORT_MINUTES - 1], Some(Kind::Effort));
        assert!(
            said[EFFORT_MINUTES - 1..]
                .iter()
                .all(|&kind| kind == Some(Kind::Effort))
        );
        // Minutes at the quiet line aren't quiet, however many; under it,
        // they are.
        let day = [
            repeat(hard, 10),
            repeat(not_quiet, EFFORT_LAPSE_MINUTES - 1),
        ]
        .concat();
        assert!(
            run(&day)[9..]
                .iter()
                .all(|&kind| kind == Some(Kind::Effort))
        );
        let day = [repeat(hard, 10), repeat(quiet, EFFORT_END_MINUTES)].concat();
        assert_eq!(run(&day).last(), Some(&None));

        // A walk whose steps drop to the line goes on; under it, it ends.
        let day = [repeat(WALKING, 5), repeat(just_walking, 10)].concat();
        assert!(run(&day)[2..].iter().all(|&kind| kind == Some(Kind::Walk)));
        let day = [repeat(WALKING, 5), repeat(stopped, WALK_END_MINUTES)].concat();
        assert_eq!(run(&day).last(), Some(&None));
    }

    // ------------------------------------------------------------------
    // The strength session of 2026-11-22
    // ------------------------------------------------------------------
    //
    // The one strength session a field log has (0.12.0-rc.1, the sealed
    // watch): each minute's mean movement and steps from 19:12 UTC, 85
    // minutes, as this crate's replay gathers them from the log.
    //
    // - 19:19-19:27 (from index 7): arriving and setting up, nine hard
    //   minutes. The watch said Effort as 19:26 ended.
    // - 19:27:44-19:54:13 (15 to 42): the session, by the training app's
    //   record. Sets and rests: 9 minutes of 27 are hard.
    // - 19:55-20:02 (43 to 50): packing up and leaving, all hard.
    // - 20:03 on (51): moving about at 540-1900 with one hard minute
    //   (20:22, index 70), then sitting down at 20:28 (76). The watch,
    //   which then ended an effort only on five quiet minutes in a row,
    //   was still measuring at 20:36, where the log ends.

    /// The session's first minute, and its last.
    const SESSION: std::ops::RangeInclusive<usize> = 15..=42;
    /// The last hard minute of leaving.
    const LEFT: usize = 50;

    /// As the watch cut the minutes. The longest stretch without a hard
    /// minute in the session is 4.
    #[rustfmt::skip]
    const STRENGTH: [(u16, u16); 85] = [
        (893, 16), (378, 0), (779, 0), (1515, 8), (1233, 0), (1085, 0),
        (1232, 6), (3103, 30), (3535, 26), (2647, 26), (2753, 64), (4621, 74),
        (4987, 128), (3944, 56), (5459, 52), (2567, 56), (1784, 22), (879, 10),
        (1794, 28), (2028, 10), (900, 0), (1050, 0), (1040, 16), (806, 6),
        (2057, 12), (2565, 46), (1246, 40), (600, 0), (2450, 28), (2212, 36),
        (1120, 12), (2613, 12), (1777, 6), (616, 0), (2674, 38), (1486, 10),
        (1645, 30), (1513, 40), (2601, 24), (1890, 28), (1749, 42), (1325, 6),
        (2285, 30), (2834, 80), (4034, 38), (6310, 42), (3608, 66), (4440, 116),
        (2672, 80), (2934, 18), (3247, 2), (1164, 22), (1189, 0), (1238, 20),
        (782, 0), (1236, 0), (539, 0), (1635, 24), (1463, 18), (1186, 6),
        (867, 0), (1011, 0), (803, 0), (1049, 12), (1094, 8), (1431, 16),
        (1581, 0), (1506, 0), (980, 0), (1078, 14), (4356, 42), (1349, 28),
        (1857, 12), (1865, 18), (1854, 26), (1101, 26), (555, 0), (679, 0),
        (416, 0), (247, 0), (1455, 0), (268, 0), (317, 0), (315, 0),
        (313, 0),
    ];

    /// The same polls with each minute cut 4 s earlier, which is as
    /// likely a place for the watch's clock to put them: the borderline
    /// minutes fall the other way (2028 becomes 1914, 2057 becomes 1773),
    /// and the session's first nine minutes have no hard one.
    #[rustfmt::skip]
    const STRENGTH_CUT_EARLIER: [(u16, u16); 85] = [
        (969, 22), (418, 0), (783, 0), (1419, 8), (1315, 0), (990, 0),
        (1243, 6), (3070, 30), (3410, 26), (2826, 24), (2357, 58), (4720, 72),
        (5026, 132), (4033, 60), (5293, 52), (2861, 58), (1918, 22), (793, 10),
        (1781, 28), (1914, 10), (961, 0), (1177, 0), (988, 16), (790, 6),
        (1773, 10), (2793, 48), (1409, 40), (476, 0), (2432, 28), (2248, 30),
        (1099, 18), (2662, 12), (1858, 6), (542, 0), (2649, 34), (1508, 14),
        (1575, 30), (1579, 40), (2568, 24), (1885, 22), (1677, 48), (1328, 6),
        (2393, 30), (2767, 74), (3749, 38), (6400, 44), (3650, 62), (4504, 116),
        (2747, 88), (2956, 12), (3205, 8), (1224, 22), (1204, 0), (1283, 20),
        (727, 0), (1280, 0), (469, 0), (1770, 24), (1187, 18), (1421, 6),
        (840, 0), (1044, 0), (836, 0), (1033, 12), (1078, 8), (1368, 16),
        (1558, 0), (1516, 0), (1075, 0), (1024, 14), (4393, 42), (1254, 28),
        (1937, 12), (1801, 18), (1837, 26), (1237, 26), (537, 0), (692, 0),
        (412, 0), (182, 0), (1477, 0), (312, 0), (320, 0), (313, 0),
        (314, 0),
    ];

    /// What [`detect`] says of a field log's minutes, each its mean
    /// movement and its steps.
    fn replay(minutes: &[(u16, u16)]) -> Vec<Option<Kind>> {
        let minutes: Vec<Minute> = minutes
            .iter()
            .map(|&(movement, steps)| Minute { steps, movement })
            .collect();
        run(&minutes)
    }

    #[test]
    fn the_strength_session_starts_as_the_watch_started_it() {
        for minutes in [&STRENGTH, &STRENGTH_CUT_EARLIER] {
            let said = replay(minutes);
            // Not on the way in; as 19:26 ends, a minute before the first
            // set. Never a walk: 128 steps came in one minute, not three.
            assert!(said[..14].iter().all(Option::is_none));
            assert_eq!(said[14], Some(Kind::Effort));
            assert!(!said.contains(&Some(Kind::Walk)));
        }
    }

    #[test]
    fn the_strength_session_lasts_through_its_rests() {
        for minutes in [&STRENGTH, &STRENGTH_CUT_EARLIER] {
            let said = replay(minutes);
            assert!(
                said[SESSION].iter().all(|&kind| kind == Some(Kind::Effort)),
                "{said:?}"
            );
        }
    }

    #[test]
    fn the_strength_session_ends_ten_minutes_after_the_wearer_leaves() {
        for minutes in [&STRENGTH, &STRENGTH_CUT_EARLIER] {
            let said = replay(minutes);
            // Packing up is as hard as lifting, and part of it; then ten
            // minutes of moving about, none of them quiet enough to have
            // ended it before.
            assert!(
                said[*SESSION.end()..LEFT + EFFORT_LAPSE_MINUTES]
                    .iter()
                    .all(|&kind| kind == Some(Kind::Effort))
            );
            // And over from there on: the hard minute at 20:22 doesn't
            // start another.
            assert!(
                said[LEFT + EFFORT_LAPSE_MINUTES..]
                    .iter()
                    .all(Option::is_none),
                "{said:?}"
            );
        }
    }

    #[test]
    fn a_walk_takes_over_from_an_effort_which_starts_afresh_after_it() {
        // Working, then a walk, then working on.
        let day = [
            repeat(LIFTING, 10),
            repeat(WALKING, 10),
            repeat(LIFTING, 10),
        ]
        .concat();
        let said = run(&day);
        assert_eq!(said[9], Some(Kind::Effort));
        assert!(said[12..22].iter().all(|&kind| kind == Some(Kind::Walk)));
        // The walk's steps have stopped for three minutes. Its own
        // minutes moved hard enough to count, and don't: three of lifting
        // aren't an effort yet.
        assert!(said[22..27].iter().all(Option::is_none), "{said:?}");
        // Eight are, as from a desk.
        assert!(said[27..].iter().all(|&kind| kind == Some(Kind::Effort)));
    }

    #[test]
    fn a_walk_then_hard_work_without_steps_becomes_an_effort() {
        // Walking to the gym, then lifting: the effort is found by its
        // own minutes, eight after the walking, with the walk over three
        // minutes after its steps.
        let day = [repeat(DESK, 5), repeat(WALKING, 15), repeat(LIFTING, 30)].concat();
        let said = run(&day);
        assert!(said[7..22].iter().all(|&kind| kind == Some(Kind::Walk)));
        assert!(said[22..27].iter().all(Option::is_none), "{said:?}");
        assert!(said[27..].iter().all(|&kind| kind == Some(Kind::Effort)));
        // A walk that slows to a stop-and-go shuffle and never pauses is
        // still under way, and the shuffle is the walk's, hard as it is:
        // the effort is found eight minutes after that.
        let day = [
            repeat(WALKING, 10),
            repeat(SHUFFLING, 8),
            repeat(LIFTING, 12),
        ]
        .concat();
        let said = run(&day);
        assert!(said[2..20].iter().all(|&kind| kind == Some(Kind::Walk)));
        assert!(said[20..25].iter().all(Option::is_none), "{said:?}");
        assert!(said[25..].iter().all(|&kind| kind == Some(Kind::Effort)));
    }

    #[test]
    fn a_walks_slower_minutes_are_the_walks() {
        // Slowing down for as long as an effort takes to start, and then
        // sitting down: a walk, and nothing after it.
        let day = [
            repeat(DESK, 5),
            repeat(WALKING, 5),
            repeat(SHUFFLING, 9),
            repeat(DESK, 10),
        ]
        .concat();
        let said = run(&day);
        assert!(said[7..21].iter().all(|&kind| kind == Some(Kind::Walk)));
        assert!(said[21..].iter().all(Option::is_none), "{said:?}");
        assert_eq!(counted(&day[..19]), 0);
        // A red light among them is the walk's too, once the walk goes
        // on; what follows the last minute that kept it going is not.
        let day = [
            repeat(WALKING, 3),
            [SHUFFLING, LIFTING, LIFTING, SHUFFLING].to_vec(),
        ]
        .concat();
        assert_eq!(counted(&day), 0);
        let day = [day, repeat(LIFTING, 2)].concat();
        assert_eq!(counted(&day), 2);
        // The same shuffle with no walk before it is no walk's: it counts
        // as it always did (the errand of 2026-11-24 is still an effort).
        let day = [repeat(DESK, 5), repeat(SHUFFLING, 9)].concat();
        assert_eq!(counted(&day), 9);
        assert_eq!(run(&day).last(), Some(&Some(Kind::Effort)));
        // Nor a walk's that has ended: three minutes' pause, and steps at
        // a shuffle's rate are hard minutes like any others.
        let day = [repeat(WALKING, 5), repeat(DESK, 3), repeat(SHUFFLING, 8)].concat();
        let said = run(&day);
        assert_eq!(said[7], None);
        assert_eq!(said.last(), Some(&Some(Kind::Effort)));
    }

    #[test]
    fn hard_minutes_count_from_the_last_run_of_walking() {
        // No walking: all of them.
        assert_eq!(counted(&repeat(LIFTING, 10)), 10);
        assert_eq!(counted(&repeat(DESK, 10)), 0);
        assert_eq!(hard_since_walking(&[LIFTING; WINDOW], NO_WALK), 10);
        // A minute or two at pace is crossing a room, and counts as the
        // hard minute it is.
        let crossing = [repeat(LIFTING, 4), repeat(WALKING, 2), repeat(LIFTING, 4)].concat();
        assert_eq!(counted(&crossing), 10);
        // Three in a row is a walk: only what follows it counts.
        let walked = [repeat(LIFTING, 3), repeat(WALKING, 3), repeat(LIFTING, 4)].concat();
        assert_eq!(counted(&walked), 4);
        // The last such run, and a walk to the window's end leaves none.
        let twice = [
            repeat(WALKING, 3),
            repeat(LIFTING, 2),
            repeat(WALKING, 4),
            [LIFTING].to_vec(),
        ]
        .concat();
        assert_eq!(counted(&twice), 1);
        assert_eq!(counted(&repeat(WALKING, 10)), 0);
        // More than the window holds is the window, whatever the count
        // of minutes says.
        assert_eq!(hard_since_walking(&[LIFTING; WINDOW], u8::MAX), 10);
    }

    #[test]
    fn a_walk_that_has_partly_left_the_window_is_still_a_walk() {
        // The walk's last minutes as the window's first: one, or two, are
        // no run of three there, and were walked all the same. Seven hard
        // minutes after them are seven, at every minute as the walk slides
        // out, where looking for the run in the window made them eight
        // and nine.
        for walked in WALK_MINUTES..=WINDOW {
            for after in 0..EFFORT_MINUTES {
                let day = [repeat(WALKING, walked), repeat(LIFTING, after)].concat();
                assert_eq!(counted(&day), after, "{walked} walked, {after} after");
                assert!(!run(&day).contains(&Some(Kind::Effort)));
            }
        }
        // And once the walk is long gone, the ten count as ever.
        let day = [repeat(WALKING, 5), repeat(DESK, 4), repeat(LIFTING, 10)].concat();
        assert_eq!(counted(&day), 10);
    }

    #[test]
    fn the_count_rises_only_by_the_minute_that_ended() {
        // Whatever the minutes: every sequence of nine of these four
        // kinds, after a walk and after none. As a walk slid out of the
        // window, its minutes used to come back into the count.
        let kinds = [STILL, SHUFFLING, WALKING, LIFTING];
        for lead in [repeat(STILL, 3), repeat(WALKING, 4)] {
            for pattern in 0..4usize.pow(9) {
                let mut recent = [STILL; WINDOW];
                let mut current = None;
                let mut since_walk = NO_WALK;
                let mut before = 0;
                let mut digits = pattern;
                for step in 0..lead.len() + 9 {
                    let minute = lead.get(step).copied().unwrap_or_else(|| {
                        let kind = kinds[digits % 4];
                        digits /= 4;
                        kind
                    });
                    recent.rotate_left(1);
                    recent[WINDOW - 1] = minute;
                    current = detect(current, &mut since_walk, &recent, false);
                    let now = hard_since_walking(&recent, since_walk);
                    let hard = usize::from(minute.movement >= EFFORT_MOVEMENT);
                    assert!(now <= before + hard, "pattern {pattern}, step {step}");
                    before = now;
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // The walk of 2026-11-26
    // ------------------------------------------------------------------
    //
    // A walk on the sealed watch (0.12.2-rc.1): each minute's mean
    // movement and steps from 20:24 UTC, 36 minutes, as this crate's
    // replay gathers them from the log. Five minutes at pace from 20:34
    // (index 10), eight of slowing down (18-52 steps, all but one hard),
    // and from 20:47 (23) the wearer sat at home, at 65-73 BPM.
    //
    // The watch found the walk as 20:36 ended, and as 20:46 did (22) said
    // `workout: now Effort (steps 18, 30, 22; 9/10 min moving)`: the last
    // ten minutes began with the walk's last two, which were no run of
    // three any more, and counted. That effort kept the heart rate's
    // sensor on for ten minutes, until it lapsed.
    #[rustfmt::skip]
    const WALK_EDGE: [(u16, u16); 36] = [
        (95, 0), (129, 0), (760, 0), (458, 0), (283, 0), (474, 0),
        (694, 0), (393, 0), (665, 0), (2468, 50), (5453, 114), (5532, 116),
        (4652, 116), (4993, 116), (4663, 106), (3461, 48), (3457, 26), (3289, 40),
        (4225, 52), (3673, 50), (1931, 18), (4358, 30), (2594, 22), (1262, 0),
        (306, 0), (977, 6), (1139, 8), (1438, 0), (1679, 12), (1582, 8),
        (1703, 6), (1958, 8), (1644, 0), (1983, 0), (2251, 6), (3403, 16),
    ];

    #[test]
    fn a_walk_whose_last_minutes_open_the_window_ends_as_a_walk() {
        let said = replay(&WALK_EDGE);
        assert!(said[..12].iter().all(Option::is_none));
        // From its third minute at pace until three minutes under
        // `WALK_END_STEPS`, and then nothing.
        assert!(
            said[12..22].iter().all(|&kind| kind == Some(Kind::Walk)),
            "{said:?}"
        );
        assert!(said[22..].iter().all(Option::is_none), "{said:?}");
        // What the watch's line would have said as the walk ended: two
        // of the three minutes since it last kept going, not nine of ten.
        let minutes: Vec<Minute> = WALK_EDGE[..23]
            .iter()
            .map(|&(movement, steps)| Minute { steps, movement })
            .collect();
        assert_eq!(counted(&minutes), 2);
    }

    /// The same polls with each minute cut 20 s later. The walk is six
    /// minutes at pace (from index 9), and all eight minutes of slowing
    /// down are hard: an effort by themselves as the walk ends (22), were
    /// they not the walk's. So it was at 9 of 15 cuts 4 s apart.
    #[rustfmt::skip]
    const WALK_EDGE_CUT_LATER: [(u16, u16); 36] = [
        (98, 0), (247, 0), (693, 0), (485, 0), (327, 0), (586, 0),
        (512, 0), (569, 0), (488, 0), (4177, 88), (5522, 114), (5118, 118),
        (4757, 114), (5162, 118), (4222, 80), (3560, 34), (3232, 34), (3087, 44),
        (4586, 52), (2989, 56), (3659, 8), (2394, 22), (2389, 22), (1145, 0),
        (931, 6), (362, 0), (1400, 8), (1653, 6), (1604, 6), (1560, 8),
        (1889, 6), (1820, 8), (1755, 0), (1837, 6), (4277, 8), (1591, 16),
    ];

    #[test]
    fn a_walk_that_slows_down_hard_ends_as_a_walk() {
        let said = replay(&WALK_EDGE_CUT_LATER);
        assert!(said[..11].iter().all(Option::is_none));
        assert!(
            said[11..22].iter().all(|&kind| kind == Some(Kind::Walk)),
            "{said:?}"
        );
        assert!(said[22..].iter().all(Option::is_none), "{said:?}");
        // The eight minutes since the walk's last at pace are all hard;
        // the three since it last kept going are what count.
        assert!(
            WALK_EDGE_CUT_LATER[15..23]
                .iter()
                .all(|&(movement, steps)| movement >= EFFORT_MOVEMENT && steps < WALK_STEPS)
        );
        let minutes: Vec<Minute> = WALK_EDGE_CUT_LATER[..23]
            .iter()
            .map(|&(movement, steps)| Minute { steps, movement })
            .collect();
        assert_eq!(counted(&minutes), 3);
    }

    // ------------------------------------------------------------------
    // The walk of 2026-11-23
    // ------------------------------------------------------------------
    //
    // A walk home on the sealed watch (0.12.0-rc.2): each minute's mean
    // movement and steps from 15:05 UTC, 45 minutes, as this crate's
    // replay gathers them from the log. Walking from 15:12 (index 7) to
    // 15:32 (27), slowing over the next two minutes, then sitting down.
    //
    // The watch found it as 15:16 ended, and as 15:34 did said `workout:
    // now Effort (steps 20, 20, 20; 9/10 min moving)`: seven of the walk's
    // minutes and two of slowing down. That effort kept the heart rate's
    // sensor on for another four minutes, until five quiet ones.
    #[rustfmt::skip]
    const WALK_HOME: [(u16, u16); 45] = [
        (864, 0), (675, 0), (842, 0), (751, 0), (675, 0), (406, 0),
        (1566, 0), (4805, 48), (4838, 68), (4985, 120), (5905, 128), (5620, 128),
        (5776, 126), (5767, 140), (6316, 148), (6328, 156), (6327, 146), (5641, 126),
        (6090, 142), (6169, 148), (6663, 144), (5674, 130), (5431, 130), (5638, 128),
        (5765, 132), (5563, 122), (5611, 124), (3875, 92), (2638, 20), (4819, 20),
        (848, 20), (384, 0), (128, 0), (513, 0), (259, 0), (84, 0),
        (998, 8), (1832, 12), (1624, 12), (275, 0), (46, 0), (50, 0),
        (159, 0), (151, 0), (79, 0),
    ];

    #[test]
    fn the_walk_home_ends_as_a_walk() {
        let said = replay(&WALK_HOME);
        assert!(said[..11].iter().all(Option::is_none));
        // From its third minute at pace until three minutes after its
        // last, and then nothing: no effort made of its own minutes.
        assert!(
            said[11..30].iter().all(|&kind| kind == Some(Kind::Walk)),
            "{said:?}"
        );
        assert!(said[30..].iter().all(Option::is_none), "{said:?}");
    }

    #[test]
    fn asleep_is_never_a_workout_and_ends_one() {
        let day = repeat(WALKING, 10);
        let said = run_asleep(&day, |i| i >= 6);
        assert_eq!(said[5], Some(Kind::Walk));
        assert!(said[6..].iter().all(Option::is_none));
    }

    #[test]
    fn a_workout_always_ends_once_the_wrist_is_still() {
        // From any kind, a window of still minutes says none: nothing in
        // the past holds a workout open.
        for current in [None, Some(Kind::Walk), Some(Kind::Effort)] {
            for mut since_walk in [0, 5, NO_WALK] {
                let now = detect(current, &mut since_walk, &[STILL; WINDOW], false);
                assert_eq!(now, None);
            }
        }
        // Every pattern of walking, lifting and still minutes over two
        // windows, from every kind: once followed by a still window, no
        // workout. (3^8 patterns of the first eight minutes are plenty:
        // the rules look at runs of at most ten.)
        for pattern in 0..3usize.pow(8) {
            for start in [None, Some(Kind::Walk), Some(Kind::Effort)] {
                let mut recent = [STILL; WINDOW];
                let mut current = start;
                let mut since_walk = NO_WALK;
                let mut digits = pattern;
                for _ in 0..8 {
                    recent.rotate_left(1);
                    recent[WINDOW - 1] = [STILL, WALKING, LIFTING][digits % 3];
                    digits /= 3;
                    current = detect(current, &mut since_walk, &recent, false);
                }
                for _ in 0..WINDOW {
                    recent.rotate_left(1);
                    recent[WINDOW - 1] = STILL;
                    current = detect(current, &mut since_walk, &recent, false);
                }
                assert_eq!(current, None, "pattern {pattern} from {start:?}");
            }
        }
    }

    #[test]
    fn an_effort_is_measured_through_while_it_reads() {
        let effort = Some(Kind::Effort);
        let through = |start, reading| measured_through(effort, start, reading) != Through::No;
        // From its start, read or not, until `EFFORT_DRY` after it.
        assert!(through(0, None));
        assert!(through(EFFORT_DRY - 1, None));
        assert!(!through(EFFORT_DRY, None));
        // A reading from before it began (older than its start) is as
        // good as none: the watch read at its desk an hour ago.
        assert!(through(60, Some(3600)));
        assert!(through(EFFORT_DRY - 1, Some(3600)));
        assert!(!through(EFFORT_DRY, Some(3600)));
        // One since it began counts from when it came: the strength
        // session's sixteen minutes without one aren't dry, and the
        // errand's first twenty are.
        assert!(through(3600, Some(16 * 60)));
        assert!(through(3600, Some(EFFORT_DRY - 1)));
        assert!(!through(3600, Some(EFFORT_DRY)));
        // And a reading puts the sensor back on for an effort that had
        // gone dry, however long ago that was.
        assert!(!through(4 * 3600, Some(3600)));
        assert!(through(4 * 3600, Some(0)));
        // The extremes of both counts.
        assert!(!through(u32::MAX, None));
        assert!(!through(u32::MAX, Some(u32::MAX)));
        assert!(through(u32::MAX, Some(0)));
    }

    #[test]
    fn an_effort_rests_after_a_reading_and_then_waits_for_the_next() {
        let effort = Some(Kind::Effort);
        // Unread, the sensor is on from the start.
        assert_eq!(measured_through(effort, 0, None), Through::On(0));
        assert_eq!(
            measured_through(effort, EFFORT_WAIT - 1, None),
            Through::On(EFFORT_WAIT - 1)
        );
        // A reading turns it off for `EFFORT_REST`, counted down to the
        // second: the wait is for exactly what's left, never for nothing.
        assert_eq!(
            measured_through(effort, 600, Some(0)),
            Through::Resting(EFFORT_REST)
        );
        assert_eq!(
            measured_through(effort, 600, Some(EFFORT_REST - 1)),
            Through::Resting(1)
        );
        // Then it's on again, for a wait that starts there.
        assert_eq!(
            measured_through(effort, 600, Some(EFFORT_REST)),
            Through::On(0)
        );
        assert_eq!(
            measured_through(effort, 3600, Some(EFFORT_REST + EFFORT_WAIT - 1)),
            Through::On(EFFORT_WAIT - 1)
        );
        // A reading from just before the effort began rests it too: the
        // heart rate is known. One from long before doesn't, and the wait
        // is from the effort's start.
        assert_eq!(
            measured_through(effort, 10, Some(40)),
            Through::Resting(EFFORT_REST - 40)
        );
        assert_eq!(measured_through(effort, 10, Some(3600)), Through::On(10));
        // After such a rest the wait is from the rest's end, the effort's
        // start being earlier.
        assert_eq!(
            measured_through(effort, EFFORT_REST - 30, Some(EFFORT_REST + 10)),
            Through::On(10)
        );
        // And one that revives a dry effort starts with a rest.
        assert_eq!(
            measured_through(effort, 4 * 3600, Some(5)),
            Through::Resting(EFFORT_REST - 5)
        );
    }

    #[test]
    fn a_wait_that_reads_nothing_takes_breaks() {
        let effort = Some(Kind::Effort);
        let cycle = EFFORT_WAIT + EFFORT_BREAK;
        // From the effort's start: on for `EFFORT_WAIT`, off for
        // `EFFORT_BREAK`, counted down to the second, and on again, with
        // the seconds it has been on going up over the breaks.
        assert_eq!(
            measured_through(effort, EFFORT_WAIT, None),
            Through::Break(EFFORT_BREAK)
        );
        assert_eq!(measured_through(effort, cycle - 1, None), Through::Break(1));
        assert_eq!(
            measured_through(effort, cycle, None),
            Through::On(EFFORT_WAIT)
        );
        assert_eq!(
            measured_through(effort, 3 * cycle + 7, None),
            Through::On(3 * EFFORT_WAIT + 7)
        );
        assert_eq!(
            measured_through(effort, 3 * cycle + EFFORT_WAIT + 7, None),
            Through::Break(EFFORT_BREAK - 7)
        );
        // After a reading the same, from the end of its rest: the
        // strength session's sixteen minutes without one (870 s of
        // waiting) had the sensor on for 630 s of them, and on as its
        // recovery came.
        let since = |waited| Some(EFFORT_REST + waited);
        assert_eq!(
            measured_through(effort, 3600, since(EFFORT_WAIT)),
            Through::Break(EFFORT_BREAK)
        );
        assert_eq!(
            measured_through(effort, 3600, since(cycle)),
            Through::On(EFFORT_WAIT)
        );
        assert_eq!(
            measured_through(effort, 3600, Some(16 * 60)),
            Through::On(630)
        );
        // The effort's last second before it's given up is the sensor's,
        // whichever clock that goes by.
        assert_eq!(
            measured_through(effort, EFFORT_DRY - 1, None),
            Through::On(899)
        );
        assert_eq!(
            measured_through(effort, 3600, Some(EFFORT_DRY - 1)),
            Through::On(809)
        );
    }

    /// The duty cycle as `heart` runs it, a second at a time: the sensor
    /// is on while [`measured_through`] says [`Through::On`], and reads
    /// (which is told as a reading of now) whenever `reads` allows it,
    /// given the second and how long the sensor has been on. The seconds
    /// of LED, and when each reading came.
    fn run_effort(seconds: u32, reads: impl Fn(u32, u32) -> bool) -> (u32, Vec<u32>) {
        let (mut led, mut readings) = (0, Vec::new());
        // When the sensor last came on, while it is.
        let mut on_since = None;
        for now in 0..seconds {
            let since_reading = readings.last().map(|&at| now - at);
            match measured_through(Some(Kind::Effort), now, since_reading) {
                Through::On(_) => {
                    let since = *on_since.get_or_insert(now);
                    led += 1;
                    if reads(now, now - since) {
                        readings.push(now);
                        on_since = None;
                    }
                }
                Through::Resting(_) | Through::Break(_) | Through::No => on_since = None,
            }
        }
        (led, readings)
    }

    #[test]
    fn a_wrist_that_always_reads_is_read_once_a_rest() {
        // Calm throughout: each session reads 12 s in, as a session on a
        // calm wrist does, and the next starts a rest after that. The
        // evening of 2026-12-03 was nearly this for much of its 74
        // minutes, and had the sensor on for all of them.
        let hour = 3600;
        let (led, readings) = run_effort(hour, |_, on_for| on_for >= 12);
        let cycle = EFFORT_REST + 12;
        assert_eq!(readings[0], 12);
        assert!(readings.windows(2).all(|pair| pair[1] - pair[0] == cycle));
        assert_eq!(readings.len() as u32, (hour - 12).div_ceil(cycle));
        // On for 13 s of every cycle (the second of the reading is the
        // sensor's too), where it was on for all of it.
        assert_eq!(led, readings.len() as u32 * 13);
        assert!(led * 7 < hour);
    }

    #[test]
    fn a_wrist_that_never_reads_is_waited_on_in_turns_until_the_effort_is_dry() {
        // An effort without a pause: the sensor is on for `EFFORT_WAIT`
        // in every `EFFORT_WAIT + EFFORT_BREAK` from its start until
        // `EFFORT_DRY`, fifteen minutes of the twenty, and then off.
        let (led, readings) = run_effort(2 * 3600, |_, _| false);
        let cycle = EFFORT_WAIT + EFFORT_BREAK;
        let on = (0..EFFORT_DRY).filter(|s| s % cycle < EFFORT_WAIT).count() as u32;
        assert_eq!((led, readings.len()), (on, 0));
        assert_eq!(led, 15 * 60);
        // No on-period is longer than `EFFORT_WAIT`: a wrist that reads
        // only after that long on (which a pause never takes) never does.
        let (_, readings) = run_effort(2 * 3600, |_, on_for| on_for >= EFFORT_WAIT);
        assert_eq!(readings, []);
    }

    #[test]
    fn a_pause_long_after_a_reading_is_caught_if_the_sensor_is_on_for_it() {
        // A reading two minutes in, then nothing until a moment's pause:
        // the wait began as the rest ended, and the pause reads, though
        // it lasts a second, if it falls in one of the wait's on-periods.
        let wait = 120 + EFFORT_REST;
        let cycle = EFFORT_WAIT + EFFORT_BREAK;
        let pause = wait + 3 * cycle + 120;
        let (led, readings) = run_effort(pause + 60, |now, _| now == 120 || now == pause);
        assert_eq!(readings, [120, pause]);
        // On up to the first reading, and then for three on-periods and
        // 121 s of a fourth; the run ends in the rest after the second.
        assert_eq!(led, 121 + 3 * EFFORT_WAIT + 121);
        // In a break, it isn't read: that's the break's price.
        let lost = wait + 3 * cycle + EFFORT_WAIT + 30;
        let (_, readings) = run_effort(lost + 60, |now, _| now == 120 || now == lost);
        assert_eq!(readings, [120]);
        // Unless it outlasts the break, and the 12 s that a reading takes
        // of a sensor that has just come on.
        let outlasts = |now| (lost..lost + 30 + 13).contains(&now);
        let (_, readings) = run_effort(lost + 60, |now, on_for| {
            now == 120 || (outlasts(now) && on_for >= 12)
        });
        assert_eq!(readings, [120, wait + 4 * cycle + 12]);
        // A pause that falls within the rest isn't read at all.
        let within = 120 + EFFORT_REST - 1;
        let (_, readings) = run_effort(pause, |now, _| now == 120 || now == within);
        assert_eq!(readings, [120]);
    }

    #[test]
    fn only_an_effort_is_measured_through() {
        // A walk never is, nor no workout, however fresh the reading.
        for kind in [None, Some(Kind::Walk)] {
            assert_eq!(measured_through(kind, 0, None), Through::No);
            assert_eq!(measured_through(kind, 0, Some(0)), Through::No);
            assert_eq!(measured_through(kind, 600, Some(5)), Through::No);
        }
    }

    #[test]
    fn the_logged_means_are_the_ten_minutes() {
        assert_eq!(window_means(&[STILL; WINDOW]), (30, 0));
        assert_eq!(window_means(&[WALKING; WINDOW]), (3800, 110));
        // Where in the ten they fall makes no odds; rounded down.
        let mut mixed = [DESK; WINDOW];
        mixed[0] = WALKING;
        mixed[9] = LIFTING;
        assert_eq!(window_means(&mixed), ((8 * 600 + 3800 + 2600) / 10, 12));
        // No ten minutes overflow.
        let most = Minute {
            steps: u16::MAX,
            movement: u16::MAX,
        };
        assert_eq!(window_means(&[most; WINDOW]), (u16::MAX, u16::MAX));
        // The windows that started the errand of 2026-11-24 and the
        // strength session of 2026-11-22, as the watch cut them: what
        // their start lines would have said.
        let window = |minutes: &[(u16, u16)]| -> [Minute; WINDOW] {
            core::array::from_fn(|i| Minute {
                movement: minutes[i].0,
                steps: minutes[i].1,
            })
        };
        let errand = [
            (1816, 20),
            (3386, 20),
            (2400, 40),
            (2580, 12),
            (2383, 26),
            (4804, 84),
            (3595, 76),
            (1792, 28),
            (2540, 24),
            (2146, 24),
        ];
        assert_eq!(window_means(&window(&errand)), (2744, 35));
        assert_eq!(window_means(&window(&STRENGTH[5..15])), (3336, 46));
    }

    #[test]
    fn kinds_survive_a_byte() {
        for kind in [None, Some(Kind::Walk), Some(Kind::Effort)] {
            assert_eq!(Kind::from_bits(Kind::bits(kind)), kind);
        }
        assert_eq!(Kind::from_bits(200), None);
    }

    #[test]
    fn the_arms_swing_is_only_rejected_while_walking() {
        const LIMIT: u8 = 15;
        // Stepping in a walk: a resting rate is the arm.
        assert!(swing(58.0, Some(Kind::Walk), 0, LIMIT));
        assert!(swing(69.9, Some(Kind::Walk), 14, LIMIT));
        // A walking heart rate is taken.
        assert!(!swing(70.0, Some(Kind::Walk), 0, LIMIT));
        assert!(!swing(118.0, Some(Kind::Walk), 0, LIMIT));
        // Stopped for half a minute: recovery may read anything.
        assert!(!swing(58.0, Some(Kind::Walk), 15, LIMIT));
        // Not walking: a calm wrist between sets may well be at 60.
        assert!(!swing(58.0, Some(Kind::Effort), 0, LIMIT));
        assert!(!swing(58.0, None, 0, LIMIT));
    }
}

/// Kani proofs (`cargo kani` here, one at a time with `--harness`).
#[cfg(kani)]
mod proofs {
    use super::workout::*;

    fn any_window() -> [Minute; WINDOW] {
        core::array::from_fn(|_| Minute {
            steps: kani::any(),
            movement: kani::any(),
        })
    }

    fn any_kind() -> Option<Kind> {
        match kani::any::<u8>() % 3 {
            0 => None,
            1 => Some(Kind::Walk),
            _ => Some(Kind::Effort),
        }
    }

    /// What `detect` decides, it keeps deciding on the same minutes: a
    /// workout it starts doesn't end on the next look at the same window,
    /// and one it ends doesn't start again. (A flap would send Gadgetbridge
    /// a workout of a minute, and restart the heart rate's schedule.) With
    /// the same memory of the walking, whatever that is: the second look
    /// isn't a minute later.
    #[kani::proof]
    #[kani::unwind(11)]
    fn a_decision_stands_on_the_same_minutes() {
        let recent = any_window();
        let current = any_kind();
        let since_walk: u8 = kani::any();
        let (mut first, mut second) = (since_walk, since_walk);
        let now = detect(current, &mut first, &recent, false);
        assert_eq!(detect(now, &mut second, &recent, false), now);
        assert_eq!(first, second);
        kani::cover!(
            current.is_none() && now == Some(Kind::Effort),
            "an effort starts"
        );
        kani::cover!(
            current == Some(Kind::Effort) && now.is_none(),
            "an effort ends"
        );
        kani::cover!(current == Some(Kind::Walk) && now.is_none(), "a walk ends");
    }

    /// A walk's minutes never count towards an effort, wherever in the
    /// window they are: from any window, any workout and any memory, once
    /// a minute is a walk's (it leaves a walk under way, with the steps to
    /// keep one going: the third at pace, or a slower one in a walk), no
    /// effort is under way after any of the next [`EFFORT_MINUTES`] - 1
    /// minutes, whatever they hold, asleep or not. The hard minutes that
    /// start one are all the wearer's since. (Up to 0.12.2-rc.1 two
    /// minutes of a walk at the window's start made nine hard minutes of
    /// seven, and a walk's slower minutes counted: see
    /// `hard_since_walking`.)
    #[kani::proof]
    #[kani::unwind(11)]
    fn no_effort_starts_on_a_walks_minutes() {
        let mut recent = any_window();
        let mut since_walk: u8 = kani::any();
        let was = any_kind();
        let mut current = detect(was, &mut since_walk, &recent, false);
        kani::assume(current == Some(Kind::Walk));
        kani::assume(recent[WINDOW - 1].steps >= WALK_END_STEPS);
        assert_eq!(since_walk, 0);
        kani::cover!(
            was == Some(Kind::Walk) && recent[WINDOW - 1].steps < WALK_STEPS,
            "a slower minute of a walk"
        );
        kani::cover!(was.is_none(), "a walk's third minute at pace");
        let mut hard = 0;
        for _ in 0..EFFORT_MINUTES - 1 {
            let minute = Minute {
                steps: kani::any(),
                movement: kani::any(),
            };
            hard += usize::from(minute.movement >= EFFORT_MOVEMENT);
            recent.rotate_left(1);
            recent[WINDOW - 1] = minute;
            current = detect(current, &mut since_walk, &recent, kani::any());
            assert_ne!(current, Some(Kind::Effort));
            // Nor does the count hold anything but the minutes since.
            assert!(hard_since_walking(&recent, since_walk) <= hard);
        }
        kani::cover!(
            hard == EFFORT_MINUTES - 1 && current.is_none(),
            "seven hard minutes after a walk, and no effort"
        );
        kani::cover!(current == Some(Kind::Walk), "the walk goes on");
    }

    /// As the window moves on a minute, the count of hard minutes rises
    /// by that minute at the most: none that had stopped counting counts
    /// again. For any window, workout and memory, and any minute after.
    #[kani::proof]
    #[kani::unwind(11)]
    fn the_count_rises_only_by_the_minute_that_ended() {
        let mut recent = any_window();
        let mut since_walk: u8 = kani::any();
        let current = detect(any_kind(), &mut since_walk, &recent, kani::any());
        let before = hard_since_walking(&recent, since_walk);
        let minute = Minute {
            steps: kani::any(),
            movement: kani::any(),
        };
        recent.rotate_left(1);
        recent[WINDOW - 1] = minute;
        detect(current, &mut since_walk, &recent, kani::any());
        let now = hard_since_walking(&recent, since_walk);
        assert!(now <= before + usize::from(minute.movement >= EFFORT_MOVEMENT));
        kani::cover!(now == before + 1, "a hard minute counts");
        kani::cover!(before > 0 && now == 0, "a walk empties the count");
        kani::cover!(now == WINDOW, "all ten count");
    }

    /// The sensor is kept on through nothing but an effort, and through
    /// no effort for longer than [`EFFORT_DRY`] without a reading in it:
    /// for any kind and any two counts of seconds, measuring through
    /// (resting from a reading or waiting for the next) means an effort
    /// that began or read less than that long ago. And it's never lost
    /// for want of a reading that came in time. This is what bounds the
    /// LED's time on an effort that reads nothing.
    #[kani::proof]
    fn an_unread_effort_is_not_measured_through() {
        let kind = any_kind();
        let since_start: u32 = kani::any();
        let since_reading: Option<u32> = kani::any();
        let through = measured_through(kind, since_start, since_reading) != Through::No;
        let read_lately = since_reading.is_some_and(|reading| reading < EFFORT_DRY);
        let young = since_start < EFFORT_DRY;
        assert_eq!(
            through,
            kind == Some(Kind::Effort) && (young || read_lately)
        );
        kani::cover!(through && !young, "a reading keeps an old effort measured");
        kani::cover!(through && !read_lately, "a young effort is measured unread");
        kani::cover!(
            kind == Some(Kind::Effort) && !through,
            "an effort gone dry is left to the schedule"
        );
    }

    /// An effort's sensor rests exactly when a reading is younger than
    /// [`EFFORT_REST`], for exactly what's left of that, never for
    /// nothing or for longer: for any effort and any two counts of
    /// seconds. So the wait `heart` sleeps out always ends; a reading
    /// that fresh never leaves an effort to the schedule, however old the
    /// effort; and without a reading there is no rest, so a session that
    /// found no skin, or read nothing, is never waited out as one that
    /// read.
    #[kani::proof]
    fn an_effort_rests_only_after_a_reading_and_only_so_long() {
        let since_start: u32 = kani::any();
        let since_reading: Option<u32> = kani::any();
        let through = measured_through(Some(Kind::Effort), since_start, since_reading);
        let fresh = since_reading.filter(|&reading| reading < EFFORT_REST);
        match (through, fresh) {
            (Through::Resting(left), Some(reading)) => {
                assert!(0 < left && left <= EFFORT_REST);
                assert_eq!(reading + left, EFFORT_REST);
            }
            (Through::On(_) | Through::Break(_) | Through::No, None) => {}
            _ => panic!("resting without a fresh reading, or not resting with one"),
        }
        kani::cover!(through == Through::Resting(EFFORT_REST), "a rest begins");
        kani::cover!(through == Through::Resting(1), "a rest's last second");
        kani::cover!(
            through == Through::On(0) && since_reading.is_some(),
            "the sensor is on again after a rest"
        );
        kani::cover!(
            through == Through::Resting(1) && since_start >= EFFORT_DRY,
            "an old effort rests like a young one"
        );
    }

    /// An effort's sensor is never on for longer than [`EFFORT_WAIT`] at
    /// a stretch for the effort's sake, nor off for longer than
    /// [`EFFORT_BREAK`] while it waits: from any effort and any two
    /// counts of seconds at which the sensor is on, with no reading
    /// coming, it stays on (counting its seconds) up to the end of the
    /// on-period and not a second past it; and from any at which it
    /// takes a break, the break lasts exactly what it says, is never
    /// nothing or longer than [`EFFORT_BREAK`], and ends with the sensor
    /// on. Either gives way only to the effort being given up as dry. So
    /// the break `heart` sleeps out always ends, and this is what bounds
    /// the LED's share of a wait that reads nothing.
    #[kani::proof]
    fn an_effort_waits_for_a_reading_in_turns() {
        let since_start: u32 = kani::any();
        let since_reading: Option<u32> = kani::any();
        // No clock wraps over the seconds looked ahead (136 years in).
        let ahead = EFFORT_WAIT + EFFORT_BREAK;
        kani::assume(since_start <= u32::MAX - ahead);
        kani::assume(since_reading.is_none_or(|reading| reading <= u32::MAX - ahead));
        let effort = Some(Kind::Effort);
        // What it is to do `later` seconds on, if no reading comes.
        let after = |later: u32| {
            let since_reading = since_reading.map(|reading| reading + later);
            measured_through(effort, since_start + later, since_reading)
        };
        let later: u32 = kani::any();
        match measured_through(effort, since_start, since_reading) {
            Through::On(lit) => {
                // What's left of this on-period.
                let left = EFFORT_WAIT - lit % EFFORT_WAIT;
                kani::assume(later <= left);
                let then = after(later);
                assert!(
                    then == Through::No
                        || (later < left && then == Through::On(lit + later))
                        || (later == left && then == Through::Break(EFFORT_BREAK))
                );
                kani::cover!(lit == 0 && since_reading.is_some(), "a wait begins");
                kani::cover!(lit >= EFFORT_WAIT, "a later on-period");
                kani::cover!(
                    then == Through::Break(EFFORT_BREAK),
                    "an on-period ends unread"
                );
                kani::cover!(then == Through::No, "given up while on");
            }
            Through::Break(left) => {
                assert!(0 < left && left <= EFFORT_BREAK);
                kani::assume(later <= left);
                let then = after(later);
                assert!(
                    then == Through::No
                        || (later < left && then == Through::Break(left - later))
                        || (later == left && matches!(then, Through::On(_)))
                );
                kani::cover!(left == EFFORT_BREAK, "a break begins");
                kani::cover!(left == 1 && matches!(then, Through::On(_)), "a break ends");
            }
            Through::Resting(_) | Through::No => {}
        }
    }

    // No proof of `window_means`: that the mean of ten symbolic minutes
    // lies between the least and the greatest of them had CBMC still
    // solving after ten minutes (a division of a ten-term sum), and it's
    // a log line's figures, which the tests check at their extremes.

    /// An effort ends at most [`EFFORT_LAPSE_MINUTES`] minutes after its
    /// last hard one, however busy the wrist stays meanwhile: from any
    /// window and any state, that many minutes below [`EFFORT_MOVEMENT`]
    /// (asleep or not, with any steps) leave no effort under way. This is
    /// what bounds the LED's time on an effort that was never one (see
    /// the module's docs: the strength session's ran on for 40 minutes
    /// when quiet alone ended an effort).
    #[kani::proof]
    #[kani::unwind(11)]
    fn an_effort_lapses_without_hard_minutes() {
        let mut recent = any_window();
        let mut current = any_kind();
        let mut since_walk: u8 = kani::any();
        let started = current == Some(Kind::Effort);
        let (mut busy, mut awake) = (true, true);
        for _ in 0..EFFORT_LAPSE_MINUTES {
            let minute = Minute {
                steps: kani::any(),
                movement: kani::any(),
            };
            kani::assume(minute.movement < EFFORT_MOVEMENT);
            busy &= minute.movement >= EFFORT_END_MOVEMENT;
            recent.rotate_left(1);
            recent[WINDOW - 1] = minute;
            let asleep: bool = kani::any();
            awake &= !asleep;
            current = detect(current, &mut since_walk, &recent, asleep);
        }
        assert_ne!(current, Some(Kind::Effort));
        // The lapse, not the quiet nor sleep, ended it: every minute was
        // busy and awake.
        kani::cover!(
            started && busy && awake && current.is_none(),
            "an effort lapses"
        );
        kani::cover!(started && current == Some(Kind::Walk), "a walk takes over");
    }
}
