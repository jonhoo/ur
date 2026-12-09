//! Telling a workout from ordinary activity, by the minute, so that its
//! minutes can be marked as exercise, and the heart rate measured through
//! the kind that can be (see `heart`, which has the sensor wait for a
//! reading, rest, and wait for the next, for as long as [`detect`] says
//! an effort is under way, see [`EFFORT_REST`] and [`EFFORT_WAIT`], and
//! not through a walk: see "Walks aren't measured through" below).
//!
//! Why it's needed: the heart rate's schedule waits for a calm wrist and
//! backs off when a session fails, which suits a desk and loses exercise
//! altogether. On the sealed watch (2026-11-07 to 20, 12 days of logs, a
//! Garmin alongside until the 16th), sessions during walks read 4 times
//! in 36, and Health Connect got no reading at 110 BPM or more, though
//! the Garmin was at 100 or more for 165 minutes of it.
//!
//! (The figures here are from replaying those logs through these rules:
//! `host-tests/workout`'s binary does that for any decoded log.)
//!
//! What a workout looks like to this watch, from the same logs:
//!
//! - **Walking or running** is the step counter keeping a pace. Minutes
//!   with 100 steps or more had the Garmin at a median 123 BPM, against 60
//!   for minutes with none (see [`WALK_STEPS`]).
//! - **Effort without steps** (weights, carrying, housework) is the wrist
//!   moving hard for most of ten minutes (see [`EFFORT_MOVEMENT`]). This
//!   one is a weaker sign: it can't tell a strength session from an
//!   evening of busy hands, and it has seen one strength session
//!   (2026-11-22, 26 minutes by the training app's record). What started
//!   the effort there was the nine hard minutes of arriving and setting
//!   up, a minute before the first set. The lifting alone wouldn't have:
//!   9 of its 27 minutes were hard, the rest at 600-1900, since a wrist
//!   that holds a bar hardly moves and the rests are longer than the
//!   sets. So an effort is started by a busy stretch and kept by the odd
//!   hard minute after it (see [`EFFORT_LAPSE_MINUTES`]).
//!
//! An effort's false starts aren't cheap unless they end. The sensor is
//! on for every minute of one (that day's `power:` lines: 1128 s of
//! LED in an hour that held 17 minutes of one, 210-270 s in the hours
//! without), and the battery's reading fell a point for every ten minutes
//! or so of it, twice that day: from 98% to 94% over an effort of 36
//! minutes, and from 87% to 80% over one of 68, against a point an hour
//! between the two. That second one was the strength session, still
//! going 40 minutes after it when the log was fetched: moving about at
//! home kept the wrist at 1000-1800, never quiet for five minutes in a
//! row, which was all that ended an effort then. So the start errs
//! towards starting, and the end mustn't err towards going on. Nor need
//! the sensor stay on through an effort that reads nothing (see
//! [`EFFORT_DRY`]), between the readings of one that reads well (see
//! [`EFFORT_REST`]), or for every second of a long wait for one (see
//! [`EFFORT_WAIT`]).
//!
//! TODO: that point per ten minutes is about three times what
//! `heart`'s "Through a workout" and docs/power-plan.md reckon from an
//! estimated ~2.8 mA; measure a continuous session's draw on the dev kit.
//!
//! The heart rate itself isn't part of the rule: a reading is exactly what
//! a moving wrist rarely gives, so a rule that waited for an elevated one
//! would start late or never.
//!
//! What detection can't do is make a moving wrist readable. Walking, the
//! light level swings by 30-700 counts at the arm's rhythm against a
//! pulse of ~5, and the PPG's spectrum peaks at half the step rate, the
//! step rate and three halves of it; the Garmin's heart rate on those
//! walks (111-125) sat within 2-10 BPM of the step rate (121-127), so
//! rejecting the accelerometer's harmonics would reject the pulse too.
//! Readings come in the pauses instead: a calm stretch of ~14 s is enough
//! for one, and a sensor that's already on catches them all, where a
//! session that first waits for calm needs ~18 s. The same logs held 18 such
//! stretches inside walks and 90 inside efforts, where sessions read 4 and
//! 18 times.
//!
//! # Walks aren't measured through
//!
//! An effort has those pauses (the rests between sets: 118 readings in
//! the strength session's 46 minutes). A walk that keeps its pace has
//! none, and up to 0.12.0-rc.2 the sensor stayed on through walks all the
//! same. On the sealed watch, 2026-11-23, two walks of some twenty
//! minutes at 110-150 steps a minute were found three minutes in, and
//! their sessions (1382 s and 1501 s of LED) took no reading while the
//! wearer walked: of ~1180 windows, the ones that weren't aperiodic or
//! unsteady had locked onto the arm's swing at half the cadence (55-65
//! BPM), which [`swing`] rightly leaves out. Some forty minutes of LED,
//! at a point of battery for every ten, for the eight readings of the
//! first walk's recovery.
//!
//! So a walk starts no session of its own (user, 2026-11-23): the heart
//! rate's schedule carries on through it as through any other minutes,
//! with its own wait for calm, which takes a pause at a crossing or the
//! walk's end when a reading is due or overdue (see `heart_schedule`'s
//! "Seeking calm"). What that gives up is the readings of pauses the
//! schedule isn't looking in: the 18 calm stretches above were in 12 days
//! of walks.
//!
//! TODO: heart rate through a walk needs a motion-aware estimator, not
//! more LED time: one that takes the cadence from the accelerometer (the
//! step rate, and the swing at half of it) and looks past those peaks in
//! the PPG's spectrum for the pulse's, or cancels them. The field result
//! above is what says so: 40 minutes of continuous windows, none usable.
//! It would need walks recorded against a reference to be built on (see
//! `heart`'s `WORKOUT_TRACE_CHECKS`), and a way to tell the pulse from
//! the step rate when the two are within 10 BPM, as they were on the
//! walks with the Garmin.
//!
//! A walk is still a workout in every other way: its minutes reach
//! Gadgetbridge as exercise (as an effort's do; see
//! `activity::Sample::gadgetbridge_kind`), a reading during one never
//! counts as a resting one, and [`swing`] guards the schedule's sessions
//! through it.
//!
//! TODO: no manual start or stop (user, 2026-11-21: not for now). It
//! would be the sure way to cover what the effort rule can't tell from
//! housework; `activity` notes where it would go.
//!
//! Like [`crate::sleep`], this knows nothing of hardware or the clock, so
//! it runs in host tests (`host-tests/workout`), whose binary replays a
//! field log's minutes through it.

/// What kind of workout is under way; for the log, for `heart` (which
/// measures through an effort only), and for [`swing`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(target_os = "none", derive(defmt::Format))]
#[repr(u8)]
pub enum Kind {
    /// The step counter keeps a walking pace or faster (running too: the
    /// rule has no upper limit, and the logs no run to set one by).
    Walk = 1,
    /// The wrist is working hard without many steps.
    Effort = 2,
}

impl Kind {
    /// From [`Kind`] as a byte; anything else is no workout.
    pub fn from_bits(bits: u8) -> Option<Self> {
        match bits {
            1 => Some(Self::Walk),
            2 => Some(Self::Effort),
            _ => None,
        }
    }

    /// As a byte, 0 for no workout: what `activity` keeps.
    pub fn bits(kind: Option<Self>) -> u8 {
        kind.map_or(0, |kind| kind as u8)
    }
}

/// One finished minute, as `activity`'s history has it.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Minute {
    pub steps: u16,
    /// The minute's mean movement (see `activity::Sample::movement`).
    pub movement: u16,
}

/// How many finished minutes [`detect`] looks at, the latest last.
pub const WINDOW: usize = 10;

/// Steps in a minute that make it one of walking. A purposeful walk
/// counted 100-117 a minute on the sealed watch (the counter misses some:
/// the wearer's cadence is ~120), pottering about a room 10-40. 80 leaves
/// room for a minute cut short by a crossing.
pub const WALK_STEPS: u16 = 80;

/// Minutes of walking in a row that start a workout.
///
/// Three: in 12 days, 26 starts (2.2 a day, 26 minutes a day), among them
/// all 16 walks of eight minutes or more, each three minutes in; 8 were
/// over within five minutes (a walk to a shop's door). With the Garmin
/// alongside, its median through these was 120 BPM, 75% of its points at
/// 100 or more. Asking for four of five minutes instead makes 18 starts
/// and the same walks, a minute or two later each; a start is cheap, and
/// the first minutes of a walk are when the heart rate climbs.
pub const WALK_MINUTES: usize = 3;

/// Steps in a minute below which the walk has paused.
pub const WALK_END_STEPS: u16 = 40;

/// Minutes of pause in a row that end a walk: long enough for a red
/// light or a shop's queue not to.
///
/// (While walks were measured through, this also kept the sensor on for
/// the first minutes of recovery. Now the schedule's wait for calm takes
/// those, if a reading is due.)
pub const WALK_END_MINUTES: usize = 3;

/// A minute's mean movement that counts as the wrist working hard. At a
/// desk a minute averages 150-800, and handling things 800-2000; of the
/// minutes at 2000 or more without walking, the Garmin's median was 82-86
/// BPM against 53-69 below 800.
pub const EFFORT_MOVEMENT: u16 = 2000;

/// How many of the last [`WINDOW`] minutes must reach [`EFFORT_MOVEMENT`]
/// to start a workout without steps.
///
/// Eight of ten: 21 starts in 12 days (1.8 a day, 42 minutes a day), the
/// Garmin's median through them 93 BPM where an awake wrist's is ~68, a
/// third of its points at 100 or more. That's "up and doing something",
/// not proof of exercise: the longest (117 minutes, an evening at 5 steps
/// a minute) can't have been a workout, and it's the rule that costs the
/// most LED for what it's sure of. Five of six starts twice as often for
/// a median of 90.
///
/// TODO: a strength session that starts from a calm wrist wouldn't be
/// found: the one seen (2026-11-22, see the module's docs) had 9 hard
/// minutes in 27, in bursts between rests, and it was the busy stretch
/// before it that made eight of ten, only just (with the minutes cut 15
/// or 20 s later than the watch cut them, no effort starts until the
/// wearer has packed up and left). A rule for bursts would need more
/// sessions to set it by, and would start on more housework; a manual
/// start is the sure way.
pub const EFFORT_MINUTES: usize = 8;

/// A minute's mean movement below which the wrist has gone quiet.
pub const EFFORT_END_MOVEMENT: u16 = 1000;

/// Quiet minutes (below [`EFFORT_END_MOVEMENT`]) in a row that end an
/// effort: the wearer has sat down. Longer than a rest between sets,
/// which had one or two such minutes at a time on 2026-11-22.
pub const EFFORT_END_MINUTES: usize = 5;

/// Minutes in a row without one at [`EFFORT_MOVEMENT`] that end an effort,
/// however much the wrist still moves: the hard minutes have stopped
/// coming.
///
/// Why not quiet alone: after a workout the wearer is up and about, at
/// 1000-1800 a minute, and that is what the rests between sets look like
/// too (on 2026-11-22: 600-1900 in the session, 540-1640 in the 19
/// minutes after the wearer had left it). Only the hard minutes differ:
/// as the watch cut the minutes, one came at least every fifth minute
/// through the session, and one in the 34 minutes after the leaving.
///
/// Ten, the whole [`WINDOW`], because where the minutes are cut matters:
/// as the watch cut them, the session's longest stretch without a hard
/// minute was 4, but cut 4 s earlier a minute at 2028 becomes one at
/// 1914, and the stretch 9. Replayed at 30 cuts 2 s apart, with an effort
/// under way as the session began, it lasted the session at 10 of them
/// with five minutes, 23 with seven or eight, 26 with nine, and all 30
/// with ten. An effort that ends in a session doesn't start again (see
/// [`EFFORT_MINUTES`]), so the session's readings are lost, which costs
/// more than the minutes of LED: with ten the effort ends ten minutes
/// after its last hard minute (the 8 minutes of packing up and leaving,
/// at 2700-6300, are as hard as any and count as part of it), 19 after
/// the training app's end, where it had run on for 40 and more.
///
/// On the earlier logs (2026-11-13 to 22, 8.8 days, 18 efforts) no effort
/// starts that didn't, and none splits in two; four end sooner (152
/// minutes to 47; 70 and more to 46; 66 to 21; 57 to 55), and the
/// efforts' minutes go from 668 to 492. Seven minutes would make that
/// 381, and lose the session at 7 cuts of the 30. Counting a minute as
/// hard from 1800 lasted it at all 30 cuts with seven, for 414 minutes,
/// but that is a second threshold, set by one session and with a minute
/// to spare (as ten has here).
///
/// The heart rate is no help here either, though a workout has plenty of
/// readings: it was mostly 76-109 through the session and still 75-98
/// for the 19 minutes of moving about that followed, under 80 only once
/// the wearer sat down, which the quiet minutes say too.
pub const EFFORT_LAPSE_MINUTES: usize = 10;

/// How long (seconds) an effort's sensor waits for a reading, from the
/// effort's start or its last reading (the rest after that one,
/// [`EFFORT_REST`], included), before it's left to the heart rate's
/// schedule again (see
/// [`measured_through`]). The effort itself goes on: its minutes are
/// exercise as before, and its end is [`detect`]'s.
///
/// Why: an effort that isn't one costs its whole length in LED, and the
/// rules can't tell which those are (see [`EFFORT_MINUTES`]). On the
/// sealed watch, 2026-11-24, forty minutes of shopping (about 1000 steps,
/// stop and go, the arm busy with a basket and the shelves) made eight
/// hard minutes of ten, and the sensor was on for all forty: its first
/// reading came after 30.8 minutes, of 69 BPM, some four points of
/// battery later. What an effort is measured through for is its pauses;
/// one that has had none for this long is being paid for and not read.
///
/// Why twenty minutes: the efforts measured through so far are few (the
/// logs of 2026-11-22 to 25 have three, and no earlier build kept the
/// sensor on), and the two that read well set the floor:
///
/// | effort | length | first reading | readings | longest without one |
/// |---|---:|---:|---:|---:|
/// | 2026-11-22 13:14 | 36 min | 2.5 min | 60, in 10 minutes | 8.9 min |
/// | 2026-11-22 20:27, the strength session | 77 min | 2.0 min | 314, in 39 minutes | 16.0 min |
/// | 2026-11-24 18:50, the errand | 40 min | 30.8 min | 12, in 3 minutes | 30.8 min |
///
/// The strength session's sixteen minutes were its last sets and the
/// packing up (20:47 to 21:03), and what followed them is what the
/// session was measured for: the recovery, 96-98 BPM as the wearer left.
/// Ten minutes would have had the sensor off for the last six of those,
/// with the first pause after them left to a session that must start
/// from calm and needs longer of it (~18 s against ~14; see `heart`'s
/// "Through a workout"): that pause lasted 14 s. Twenty loses neither
/// effort a second of sensor, and is where the schedule starts taking
/// every calm moment by itself (`heart_schedule::SEEK_AFTER`, which
/// `heart` asserts this isn't under), so that the hand-over has no gap:
/// as the effort's session ends, twenty minutes after the last reading
/// at the least, the wrist's next calm starts a session, and a reading
/// from it (or from any session, or a look at the clock face) makes the
/// sensor the effort's again for as long as it lasts and reads.
///
/// What it saves is modest, then: the errand's sensor would have gone
/// off after 20 of its 40 minutes. Its three later pauses (12 s of calm
/// each, at 19:20, 19:24 and 19:25) are the schedule's to catch, and one
/// caught turns the sensor on again for what's left, so between 12 and
/// 18 of the 40. For the 14 efforts the rules find in the logs of
/// 2026-11-13 to 22, which no build measured through, only the wrist's
/// calm says when a reading could have come (seven polls in a row at
/// `heart::CALM` or under, 14 s), and that undercounts: it gives the
/// three above 20.6, 18.5 and 40 minutes without, where they went 8.9,
/// 16.0 and 30.8. By it, four of the 14 would have had the sensor off
/// for some of their length (1, 15, 27 and 35 minutes), and at most 98
/// of the 17 efforts' 431 minutes are saved, most likely fewer.
///
/// The price: a pause that only a sensor already on can read (the
/// errand's first, 12 s) is lost once an effort has been dry for twenty
/// minutes, until a longer one is caught. The user would rather spend
/// battery than lose readings (see `heart`'s "Through a workout"), which
/// is why this isn't ten, though ten would have saved 30 of the errand's
/// minutes.
///
/// Counted by the clock, not by the sensor's seconds, though the sensor
/// is no longer on for all of a wait (see [`EFFORT_WAIT`]): of an unread
/// effort's twenty minutes it is on for 15, and of the twenty after a
/// reading for 13.5. Counting only the seconds it's on would put the
/// hand-over at 27 minutes, for the LED time it took before there were
/// breaks, and an effort that reads nothing is what this bounds. The
/// hand-over has no gap either way: the schedule starts seeking calm
/// twenty minutes after a reading, whatever the sensor did meanwhile.
/// And the strength session's sixteen minutes are as far short of twenty
/// as they were.
///
/// TODO: three sessions. With more efforts measured through, look at the
/// longest stretch each went without a reading before one that mattered
/// (`heart: workout session` to the readings after it in a field log),
/// and at whether the schedule caught the pauses after a hand-over
/// (`heart: effort unread for` and the `heart: due (Calm)` lines that
/// follow it).
pub const EFFORT_DRY: u32 = 20 * 60;

/// How long (seconds) the sensor is off after a reading, from whatever
/// session, while an effort is under way: then it comes on again to wait
/// for the next reading (see [`EFFORT_WAIT`] for how, and
/// [`measured_through`]).
///
/// Why rest at all: up to 0.12.2 the sensor stayed on through an effort
/// for as long as it read, and a wrist that reads easily was read every
/// two seconds for as long as its hands were busy. On the sealed watch,
/// 2026-12-03 and 04 (0.12.2, a trip), the rules found six efforts, none
/// of them exercise, with the heart rate near rest through the four that
/// lasted:
///
/// | effort (UTC) | length | sensor on | readings | median BPM (resting) |
/// |---|---:|---:|---:|---:|
/// | 12-03 13:35 | 36 min | 2159 s | 35 | 64 (62) |
/// | 12-03 17:00 | 80 min | 2343 s | 8, at 83-87 | (71) |
/// | 12-03 20:01 | 74 min | 4439 s | 152 | 68 (69) |
/// | 12-04 08:03 | 21 min | 1260 s | 52 | 68 |
///
/// (The second is the one [`EFFORT_DRY`] ended, 1976 s in, as it's meant
/// to; the rest of its seconds are the schedule's sessions after that.)
/// The battery's reading fell from 78% to 74% in the hour of the
/// first, and from 69% to 62% over the two hours around the third; the
/// day used 30 points, about 12 of them in these. The heart rate can't
/// tell them from exercise, to measure only that: the strength session
/// of 2026-11-22 read 64/69/81 at its quartiles, on a resting 57. So the
/// sensor does less for every effort instead: the six efforts' 281
/// readings came in 38 pauses, seven to a pause.
///
/// Why off after one reading, and not on for so long in every few
/// minutes: what an effort's session is for is the pause that only a
/// sensor already on can read, and it can't be known when that comes. So
/// the sensor still waits for each pause (for as long as it took, up to
/// 0.12.3-rc.1; see [`EFFORT_WAIT`] for what a long wait is now). The
/// rest only gives up the pauses that follow a reading closely, which are
/// the ones that say least: the heart rate was just read.
///
/// Why a minute and a half: the strength session, the one effort known
/// to be exercise (19:27 UTC, 77 minutes, 4621 s of sensor, 314 readings
/// in 27 pauses and 39 of its minutes, the highest 109), had a median
/// 90 s from one pause's last reading to the next pause's first: a rest
/// between sets, then a set. Replayed (`scripts/effort_rest.py`, which
/// has the model's details: a reading the log has is had if
/// the sensor had been on for 12 s by then, and the rest follows it;
/// with 18 s, the 30 s row reads 35, the next three a reading or two
/// fewer, and from 90 s on they're the same):
///
/// | rest | sensor on | readings | pauses read | highest | highest pauses missed |
/// |---:|---:|---:|---:|---:|---|
/// | none (as logged) | 4621 s | 314 | 27 | 109 | |
/// | 30 s | 3391 s | 41 | 27 | 109 | |
/// | 60 s | 2955 s | 28 | 23 | 107 | 86, 82, 77 |
/// | 80 s | 2621 s | 25 | 22 | 108 | 87, 86, 82 |
/// | 90 s | 2495 s | 24 | 21 | 107 | 87, 86, 82 |
/// | 100 s | 2284 s | 24 | 21 | 107 | 87, 82, 82 |
/// | 110 s | 2184 s | 23 | 20 | 106 | 97, 87, 82 |
/// | 120 s | 2341 s | 19 | 17 | 107 | 107, 97, 90 |
/// | 180 s | 1855 s | 16 | 15 | 96 | 107, 97, 90 |
///
/// From 80 to 100 s the session keeps every pause that peaked at 90 BPM
/// or more, a reading in 24 of its minutes, and its recovery (the sensor
/// is on, waiting, through the sixteen minutes before it, as it was).
/// Two minutes is where that stops: the rest then outlasts the set, and
/// the reading right after it, which is the session's peak, falls in it
/// (10 of 27 pauses missed, three of them among the highest). Ninety is
/// the middle of what holds, since one session can't say where the edge
/// is for the next.
///
/// What it saves: of that session's sensor time, 46%; of the trip's six
/// efforts' 10622 s, 2832 s (27%), for 32 readings in 31 of their 38
/// pauses, the highest still 87. Less than the readings' share, because
/// most of an effort's sensor time was never spent reading, but waiting
/// for a pause on a busy wrist: the first effort of the table waited 19.5
/// minutes for one, and goes from 2159 s to 1799 s. Two minutes would
/// save 33% of the trip's, three 39%: the user would rather spend battery
/// than lose readings, and the strength session's peaks are the readings.
///
/// The price: a pause that begins and ends within 90 s of a reading is
/// not read (6 of the strength session's 27, the highest at 87 BPM), and
/// one that is read gives one reading where it gave a dozen, so its peak
/// is the first agreement of two windows and not the best of a run (a
/// mean 1.0 BPM under the run's highest, replayed).
///
/// The waiting is the larger cost, and this leaves it alone: see
/// [`EFFORT_WAIT`].
///
/// TODO: one strength session. With more efforts known to be exercise,
/// replay them as above (`heart: effort read` to the next `heart: workout
/// session` in a field log is one rest), and look at how soon after a
/// rest the next reading came: if it's mostly at once, the rest is
/// cutting into pauses.
pub const EFFORT_REST: u32 = 90;

/// How long (seconds) an effort's sensor is on for a reading that doesn't
/// come, before it's off for [`EFFORT_BREAK`] and then tries again: the
/// wait for an effort's next reading, from its start or the end of a
/// rest ([`EFFORT_REST`]), is this long on and that long off, over and
/// over, until a reading comes or the effort is given up as unread
/// ([`EFFORT_DRY`]; see [`measured_through`]).
///
/// Why not on until it reads, as it was up to 0.12.3-rc.1: most of an
/// effort's sensor time is the waiting, and most of the waiting is a few
/// long waits. On the sealed watch, 2026-12-06 to 09 (0.12.3-rc.1), the
/// rules found five efforts, 139 minutes with the sensor on for 5333 s of
/// them (64%), for ten readings: the rests saved 900 s at the most. The
/// waits that read took 703, 1022, 577, 306 and 128 s, and two more ran
/// out their 1110 s unread ([`EFFORT_DRY`], less the rest). One of the
/// five is known to be exercise, a strength session by the training app's
/// record (12-07, 11:14 to 11:36 UTC; the effort was found at 11:15 and
/// lasted until 11:52): it read once, after 703 s, and then went dry.
/// Most of its windows were unsteady or aperiodic: that wrist had no
/// pause to read for minutes on end, and the sensor was on through them
/// all.
///
/// Why this long on: so that an effort which reads as it should never
/// meets the break. Replayed with the rest alone
/// (`scripts/effort_rest.py`), the strength session of 2026-11-22 (see
/// [`EFFORT_REST`]) waited 14-140 s for 22 of its 24 readings (a rest
/// between sets, then a set: the next pause comes within two and a half
/// minutes of the rest's end) and 331 and 870 s for the other two. Of
/// the 32 readings that replay keeps in the logs of 2026-11-22 to 24, 21
/// came within 120 s of the sensor coming on, 26 within 150 s, and no
/// more until past 300 s; that's where this is. The efforts of the trip
/// (2026-12-03 and 04), which weren't exercise, have no such edge: 19 of
/// 32 within 150 s, 21 within 180 s, 24 within 240 s.
///
/// So what the break can save is in the long waits alone: 57% of the
/// sensor's time in those November logs lay beyond a wait's first 150 s,
/// 55% in the trip's, and 80% in 0.12.3-rc.1's (the script's `--waits`
/// prints all of these). See [`EFFORT_BREAK`] for what it does save, and
/// at what price.
pub const EFFORT_WAIT: u32 = 150;

/// How long (seconds) an effort's sensor is off after it has waited
/// [`EFFORT_WAIT`] for a reading that didn't come.
///
/// What it saves is its share of a long wait, a minute in every three and
/// a half; what it costs is the pause that falls in it. A pause is read
/// only by a sensor that has been on for ~12 s of it, so one that lasts
/// a quarter of a minute is read if it comes while the sensor is on and
/// missed otherwise, and one that outlasts the break by those 12 s is
/// read whenever it comes. In the logs that have every reading
/// (2026-11-22 to 12-04), 16 pauses ended a long wait (four minutes or
/// more from the last reading, or from the effort's start): the readings
/// of 7 of them spanned 4 s or less, and of the other 9, 14-73 s. So no
/// length of break is free, and the trade is close to even throughout:
/// each second off in a long wait is a second saved and a little less
/// chance of its pause.
///
/// Replayed (`scripts/effort_rest.py --rest 90 --cap ON --off OFF
/// --trials 400`: the mean of 400 goes at each effort, as where a pause
/// falls in the cycle is chance; each wait's first on-period is as the
/// firmware has it), for the strength session of 2026-11-22 (27 pauses),
/// the trip's six efforts (38), and 0.12.3-rc.1's five (which have 9
/// readings to keep, being rested already):
///
/// | on, off | strength: sensor | pauses read | trip: sensor | pauses read | rc.1: sensor | readings |
/// |---|---:|---:|---:|---:|---:|---:|
/// | until it reads | 2495 s | 21 | 7790 s | 31 | 5335 s | 9 |
/// | 150 s, 30 s | 2365 s | 20.7 | 7146 s | 29.5 | 4533 s | 8.9 |
/// | 150 s, 60 s | 2265 s | 20.5 | 6647 s | 28.2 | 4043 s | 8.4 |
/// | 150 s, 120 s | 2117 s | 20.2 | 5966 s | 25.5 | 3522 s | 7.6 |
/// | 150 s, 300 s | 1862 s | 19.0 | 4524 s | 19.7 | 2798 s | 6.5 |
/// | 240 s, 60 s | 2370 s | 20.6 | 7255 s | 29.7 | 4465 s | 8.8 |
/// | 120 s, 60 s | 2222 s | 19.1 | 6275 s | 27.5 | 3839 s | 7.7 |
/// | 60 s, 60 s | 1852 s | 16.3 | 5032 s | 22.4 | 3129 s | 6.0 |
///
/// (One go with the cycle as the firmware starts it, at 150 and 60: the
/// strength session takes 2195 s, and keeps the same 24 readings in the
/// same 21 pauses as the rest alone, those of the 331 s and 870 s waits
/// among them; the trip's efforts take 6001 s and keep 25 pauses, three
/// under the mean, as a pause missed moves every on-period after it.)
///
/// The strength session hardly notices a break of any length behind
/// 150 s of sensor, which is what that was chosen for. A minute is where
/// the trip's efforts stop paying well: up to there each pause given up
/// saves about 400 s of sensor (1143 s for 2.8), and from there on about
/// 250. So a minute: 9% of the strength session's sensor time for half a
/// pause, 15% of the trip's for three pauses of 31, and 24% of
/// 0.12.3-rc.1's. That last is the one to go by for what a day saves,
/// since its efforts are what the rest leaves: nearly all waiting.
///
/// A minute on and a minute off (the replay this replaces, see the
/// script's `--cap 60 --off 60`) saves more, 26% of the strength
/// session's and 35% of the trip's, by giving up waits that would have
/// read: 5 of the session's 21 pauses, and 9 of the trip's 31. The user
/// would rather spend battery than lose readings, and the readings of a
/// strength session are the ones between its sets.
///
/// What the replays can't say: a reading the log never had. The logs up
/// to 0.12.2 have every reading that a sensor which is always on can
/// take, so what a break would have left of them can be counted. The
/// 0.12.3-rc.1 log is rested: each pause has one reading and then a
/// minute and a half of nothing, so a reading that the cycle misses
/// there counts as lost, though the pause may have gone on into the next
/// on-period, and what the sensor would have read later, having missed
/// it, isn't there to count. Its readings kept are a floor, then, and
/// its seconds a guess. And all of it rests on one strength session with
/// pauses to read, and one with next to none.
///
/// The price: a short pause at the end of a long wait is read about two
/// times in three (it can be in 138 s of the 210), where it was always
/// read. That goes for the one reading of the 12-07 session, if its
/// pause was a short one, and for the reading that ended the 2026-11-22
/// session's 870 s wait (98 BPM, from a pause whose readings spanned
/// 4 s). An effort that misses one waits on for the next, and its twenty
/// minutes ([`EFFORT_DRY`]) run on from the reading before.
///
/// TODO: a cheaper sign of a pause than the LED would keep both the
/// seconds and the pauses: the break could end as the wrist goes calm
/// (`heart` is woken at the poll that makes it so, for the schedule's
/// sake). But the calm that a session start waits for undercounts the
/// pauses that read (see [`EFFORT_DRY`]), and a wrist that holds a bar is
/// calm too. It needs efforts logged with the wrist's movement by the
/// poll, beside a sensor that's on, to set it by.
///
/// TODO: breaks that lengthen as a wait goes on would save more of an
/// effort that never reads (the sensor is on for 15 of its first 20
/// minutes). The logs have too few long waits ending in a reading that
/// mattered to say what that would cost: two, in the one strength
/// session.
pub const EFFORT_BREAK: u32 = 60;

const _: () = assert!(WALK_MINUTES <= WINDOW && WALK_END_MINUTES <= WINDOW);
const _: () = assert!(EFFORT_MINUTES <= WINDOW && EFFORT_END_MINUTES <= WINDOW);
const _: () = assert!(EFFORT_LAPSE_MINUTES <= WINDOW);
// What ends a workout can't also start it, or it would never end.
const _: () = assert!(WALK_END_STEPS < WALK_STEPS && EFFORT_END_MOVEMENT < EFFORT_MOVEMENT);
// Nor may an effort lapse in the minute it starts: the minutes that lapse
// it leave too few others in the window to start one.
const _: () = assert!(WINDOW - EFFORT_LAPSE_MINUTES < EFFORT_MINUTES);
// A rest is over long before an effort is given up as unread: a reading
// that fresh keeps the effort from being dry, so resting never hands an
// effort to the schedule (see `measured_through`).
const _: () = assert!(0 < EFFORT_REST && EFFORT_REST < EFFORT_DRY);
// Each wait has an on-period, and a break that ends; and the first
// on-period after a rest is whole, so an effort that reads within it is
// never handed to the schedule for want of time.
const _: () = assert!(0 < EFFORT_WAIT && 0 < EFFORT_BREAK);
const _: () = assert!(EFFORT_REST + EFFORT_WAIT < EFFORT_DRY);

/// What [`detect`]'s `since_walk` starts as: no walking that it knows of,
/// so every minute of the [`WINDOW`] counts towards an effort.
pub const NO_WALK: u8 = WINDOW as u8;

/// Whether a workout is under way, given whether one was (`current`) and
/// the last [`WINDOW`] finished minutes, oldest first (a minute the watch
/// didn't record is [`Minute::default`]). Called once a minute, for every
/// minute: `since_walk` is its memory of the walking from one call to the
/// next, how many of the latest minutes have passed since the wearer last
/// walked (see [`hard_since_walking`]), as far as it matters ([`NO_WALK`]
/// at the most, which is what the caller starts it as).
///
/// Asleep, never: turning over isn't effort, and the night's schedule is
/// its own (walking wakes the sleep classifier at once).
///
/// A walk takes over from an effort, as the better description. When it
/// ends, an effort only follows if the minutes since the walking would
/// start one by themselves (see [`hard_since_walking`]): the walk's own
/// minutes move as hard as any effort's, and aren't one. Those are its
/// minutes at pace and, while it's under way, the slower ones that keep
/// it so.
pub fn detect(
    current: Option<Kind>,
    since_walk: &mut u8,
    recent: &[Minute; WINDOW],
    asleep: bool,
) -> Option<Kind> {
    let last = |minutes: usize| &recent[WINDOW - minutes..];
    let walking = last(WALK_MINUTES).iter().all(|m| m.steps >= WALK_STEPS);
    // A walk under way goes on for as long as its steps do: the minute
    // that keeps it from pausing is as much the walk's as its first three.
    let still_walking = current == Some(Kind::Walk) && recent[WINDOW - 1].steps >= WALK_END_STEPS;
    // Before anything else, asleep or not: a minute has passed, and which
    // minutes were walked doesn't hang on what's made of them.
    *since_walk = if walking || still_walking {
        0
    } else {
        since_walk.saturating_add(1).min(NO_WALK)
    };
    if asleep {
        return None;
    }
    let working = hard_since_walking(recent, *since_walk) >= EFFORT_MINUTES;
    let current = match current {
        Some(Kind::Walk)
            if last(WALK_END_MINUTES)
                .iter()
                .all(|m| m.steps < WALK_END_STEPS) =>
        {
            None
        }
        // Quiet, or no longer working hard (see `EFFORT_LAPSE_MINUTES` for
        // why quiet alone doesn't do).
        Some(Kind::Effort)
            if last(EFFORT_END_MINUTES)
                .iter()
                .all(|m| m.movement < EFFORT_END_MOVEMENT)
                || last(EFFORT_LAPSE_MINUTES)
                    .iter()
                    .all(|m| m.movement < EFFORT_MOVEMENT) =>
        {
            None
        }
        current => current,
    };
    if walking {
        Some(Kind::Walk)
    } else if current.is_none() && working {
        Some(Kind::Effort)
    } else {
        current
    }
}

/// How many of `recent`'s minutes count towards starting an effort: those
/// at [`EFFORT_MOVEMENT`] or more among the latest `since_walk`, which are
/// the minutes since the wearer last walked. Walking is [`WALK_MINUTES`]
/// in a row at [`WALK_STEPS`] or more (what [`detect`] calls walking, and
/// [`detect`] is what keeps `since_walk`), and from there on every minute
/// at [`WALK_END_STEPS`] or more for as long as that walk is under way:
/// the minutes that keep it from ending. With [`NO_WALK`], all ten count.
///
/// Why: a walk's minutes are at 3000-6000, well over [`EFFORT_MOVEMENT`],
/// so counting them let a walk end as an effort: as its steps stopped,
/// the last ten minutes still held seven of walking, and one hard minute
/// of slowing down made eight. On 2026-11-23 both of the day's walks did
/// (`workout: now Effort (steps 20, 20, 20; 9/10 min moving)`), and ran
/// on for 4 and 5 minutes with the sensor on, until five quiet ones ended
/// them; on the earlier logs such tails lasted 17 and 30 minutes, kept
/// going by the odd hard minute.
///
/// Why the walking is remembered, and not looked for in `recent`: up to
/// 0.12.2-rc.1 it was looked for, as the last such run among the ten, so
/// a walk stopped being one once fewer than [`WALK_MINUTES`] of its
/// minutes were left in the window, and its last one or two counted as
/// hard again. On the sealed watch, 2026-11-26, five minutes at 106-116
/// steps were followed by eight of slowing down (18-52 steps, seven of
/// them hard). As the walk ended, its last two minutes were the window's
/// first two, and made nine: `workout: now Effort (steps 18, 30, 22; 9/10
/// min moving)`, and ten minutes of sensor on a wearer sitting at home at
/// 65-73 BPM. On the logs of 2026-11-07 to 20 the same happened at other
/// cuts of the minutes than the watch's (an effort of five minutes at
/// movement 285, three minutes after a walk). Remembered, a walk's minute
/// counts in none of the windows it's in, and the count can only rise by
/// the minute that has just ended.
///
/// (A reset forgets it, as it forgets the workout under way; the ten
/// minutes after one then count as they are. And a minute [`detect`]
/// isn't asked about, as when the clock is set ahead, isn't counted, so
/// that fewer minutes count for a while: towards not starting.)
///
/// Why a walk's slower minutes are the walk's too: that walk's minutes
/// of slowing down were an effort without its help, nearly wherever the
/// minutes are cut but where the watch cut them. With the same polls cut
/// 4 to 36 s later, all eight or nine of them are hard (2060 or more),
/// and the walk ended as an effort at 9 of 15 cuts 4 s apart, however
/// well the minutes at pace were remembered. They had 4-72 steps each,
/// most of them 20-60: a walk that has slowed, which is what [`detect`]
/// says of them too, since it keeps a walk going until three minutes in
/// a row are under [`WALK_END_STEPS`]. So what keeps the walk going is
/// what's left out, and that walk is a walk at all 15 cuts. Its pauses
/// still count (the minutes under [`WALK_END_STEPS`] that end it, or
/// would have): hard work after a walk has few steps, and those are its
/// first minutes.
///
/// Why this rule and not a simpler one:
///
/// - Leaving out every minute at [`WALK_STEPS`] or more, in a run or not,
///   ends those walks the same, but changes efforts that no walk was
///   near: hard work has the odd minute of crossing a room at pace.
///   Replayed over the logs of 2026-11-13 to 23, two efforts no longer
///   start (of 21 and 27 minutes), and both of 2026-11-22 start a minute
///   later, the strength session among them, whose start had no minute to
///   spare (see [`EFFORT_MINUTES`]).
/// - Counting only since the last single minute at walking pace loses
///   that strength session altogether: one minute of 128 steps sits in
///   the middle of the nine hard ones that started it.
///
/// This one changes nothing unless a walk was under way among the last
/// ten minutes. On those logs, and those of 2026-11-07 to 28, no effort
/// that wasn't a walk's tail starts or ends differently. Of the six walks
/// that ended as efforts, five now simply end, and one is followed 21
/// minutes later by an effort of its own (its hard minutes came after the
/// walk). One of the five handed over until 0.12.2-rc.1, as an effort "by
/// any reading of the rule": on 2026-11-17 a walk's last nine minutes
/// were stop-and-go (22-114 steps, never three at pace), and five hard
/// ones with hardly a step followed. With the stop-and-go the walk's,
/// five aren't eight; the effort they made lasted twelve minutes, ten of
/// them after its last hard one.
///
/// The price: hard work straight after a walk (walking to the gym, then
/// lifting) takes its own eight minutes of ten to be found, where the
/// walk's minutes used to vouch for it at once; and an effort that a walk
/// interrupts doesn't resume as the walk ends, but is found afresh. Up to
/// eight minutes of an effort's readings, against a tail on every walk.
/// And hard work on the move after a walk, at [`WALK_END_STEPS`] a minute
/// or more with never three minutes' pause, isn't found until the walk
/// has ended and eight minutes more; the logs have none that is known to
/// be exercise.
pub fn hard_since_walking(recent: &[Minute; WINDOW], since_walk: u8) -> usize {
    recent[WINDOW - usize::from(since_walk.min(NO_WALK))..]
        .iter()
        .filter(|m| m.movement >= EFFORT_MOVEMENT)
        .count()
}

/// What an effort under way asks of the heart rate sensor (see
/// [`measured_through`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Through {
    /// Nothing: there's no effort (a walk isn't measured through: see the
    /// module's docs), or it has read nothing for [`EFFORT_DRY`]. The
    /// heart rate's schedule decides.
    No,
    /// Off, for this many seconds more (never 0): the heart rate has just
    /// been read (see [`EFFORT_REST`]).
    Resting(u32),
    /// Off, for this many seconds more (never 0): the sensor has waited
    /// [`EFFORT_WAIT`] for a reading that didn't come, and tries again
    /// after this (see [`EFFORT_BREAK`]).
    Break(u32),
    /// On, until it reads or has been on for [`EFFORT_WAIT`]. With how
    /// many seconds it has been on for this reading so far, the earlier
    /// on-periods of the same wait included.
    On(u32),
}

/// What the heart rate sensor is to do now for an effort (not a walk:
/// see the module's docs) that began `since_start` seconds ago.
/// `since_reading` is how long ago the latest reading came, from whatever
/// session, if there has been one.
///
/// An effort is measured through for as long as it has read within
/// [`EFFORT_DRY`], or is that young. The lesser of the two is what counts:
/// a reading from before the effort began is older than its start, and
/// vouches for nothing, so an effort that never reads is given up on
/// [`EFFORT_DRY`] after it began; and one that has read, that long after
/// it last did.
///
/// Measured through, the sensor rests for [`EFFORT_REST`] after a
/// reading, and then waits for the next. For the rest any reading
/// counts, one from just before the effort began too: what it goes by is
/// that the heart rate is known, not that the effort is readable. (So an
/// effort can start resting, and one that a look at the clock face reads
/// rests after the look.)
///
/// The wait is from the end of that rest, or from the effort's start if
/// that's later, and the sensor isn't on for all of it: on for
/// [`EFFORT_WAIT`], off for [`EFFORT_BREAK`], and so on, until a reading
/// comes, from whatever session, or the effort is given up.
///
/// It's all worked out from the two clocks, and nothing is kept of what
/// the sensor has done: where a wait is in its cycle depends only on how
/// long it has lasted. So a session that someone's look at the clock
/// face kept on through a break, or one that found no skin and ended at
/// once, moves nothing; and the seconds [`Through::On`] counts are the
/// cycle's, which the sensor's own may differ from by as much.
pub fn measured_through(
    kind: Option<Kind>,
    since_start: u32,
    since_reading: Option<u32>,
) -> Through {
    let dry = since_reading.map_or(since_start, |reading| reading.min(since_start));
    if kind != Some(Kind::Effort) || dry >= EFFORT_DRY {
        return Through::No;
    }
    // How long the sensor has waited for the next reading.
    let waited = match since_reading {
        Some(reading) if reading < EFFORT_REST => {
            return Through::Resting(EFFORT_REST - reading);
        }
        Some(reading) => (reading - EFFORT_REST).min(since_start),
        None => since_start,
    };
    let cycle = EFFORT_WAIT + EFFORT_BREAK;
    let (cycles, into) = (waited / cycle, waited % cycle);
    if into < EFFORT_WAIT {
        Through::On(cycles * EFFORT_WAIT + into)
    } else {
        Through::Break(cycle - into)
    }
}

/// What `recent`'s minutes average: their movement, and their steps. For
/// the log, as an effort starts: how far over [`EFFORT_MOVEMENT`] its ten
/// minutes were as a whole, which the count of hard ones doesn't say.
///
/// Why log it: on the logs of 2026-11-13 to 25 the errand of 2026-11-24
/// never had ten minutes that averaged over 3025, and the strength
/// session of 2026-11-22 started on ten at 3016-3448 (3300 or more a
/// minute later), so a mean of 3200 asked of a start besides the count
/// turned the one away and kept the other. It also turned away 11 of the
/// 17 efforts those logs hold, none of them known to be exercise or not,
/// so it isn't a rule (user, 2026-11-25); with the means in the log and
/// efforts the wearer can vouch for, it can be looked at again.
pub fn window_means(recent: &[Minute; WINDOW]) -> (u16, u16) {
    // Ten `u16`s fit a `u32` many times over, and their mean a `u16`.
    let mean = |of: fn(&Minute) -> u16| {
        (recent.iter().map(|m| u32::from(of(m))).sum::<u32>() / WINDOW as u32) as u16
    };
    (mean(|m| m.movement), mean(|m| m.steps))
}

/// A heart rate below which a window measured while walking isn't
/// trusted (see [`swing`]).
pub const SWING_BPM: f32 = 70.0;

/// Whether a window's rate is more likely the arm's swing than the pulse:
/// under [`SWING_BPM`], in a [`Kind::Walk`], on a wrist that counted steps
/// within the last `stepless_limit` polls (`stepless_polls` being how many
/// in a row, up to now, counted none).
///
/// A walking arm swings at half the step rate, 40-65 times a minute at 80
/// to 130 steps, which is as periodic as a pulse and passes for one: on
/// one walk, sessions read 58-60 BPM against a Garmin's 97, and two of the
/// four windows accepted in 80 walked sessions were at 51 and 57. A few
/// minutes into a walk the heart rate is nowhere near that (the Garmin's
/// lowest median over a walk was 87), so nothing true is lost. The two
/// walks measured through on 2026-11-23 bear it out: the windows that
/// were periodic at all were at 55-65, half the cadence, and three of
/// them agreeing would have put a resting rate in the middle of a walk.
/// Walks aren't measured through since (see the module's docs), but the
/// schedule's sessions and looks at the clock face still fall in them.
///
/// Once the steps stop, anything goes again: a pause is when a walk's
/// heart rate can be read at all.
///
/// TODO: a run's arms swing at 75-90, which this doesn't cover; the logs
/// have no run to judge by. With the accelerometer's samples (the logging
/// build's `accel:` lines) the swing's own rate could be measured and
/// rejected instead of a fixed band.
pub fn swing(bpm: f32, kind: Option<Kind>, stepless_polls: u8, stepless_limit: u8) -> bool {
    kind == Some(Kind::Walk) && stepless_polls < stepless_limit && bpm < SWING_BPM
}
