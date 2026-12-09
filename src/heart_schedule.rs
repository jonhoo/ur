//! When to measure the heart rate in the background: an interval that
//! adapts to what the wearer is doing, within an hourly LED budget.
//!
//! [`crate::heart`] measures in sessions of ~11–30 s of LED, each costing
//! ~2.7 mA while it runs. At rest, the reading barely changes from one
//! session to the next (a night's field log matched a Garmin to a median
//! 1 BPM at a reading every 10 minutes), so measuring often buys nothing.
//! What's worth catching is *change*: activity starting, or the heart rate
//! still up after it. Hence:
//!
//! - **At rest the interval backs off**, doubling after each ordinary
//!   reading from [`MIN_INTERVAL`] up to [`MAX_INTERVAL`].
//! - **Movement resets it** to [`MIN_INTERVAL`]: steps, or vigorous
//!   movement, in at least [`MOVED_POLLS`] of the accelerometer's 2-second
//!   polls since the last session, may mean activity is starting. (The
//!   session itself waits a while for the wrist to be still, which `heart`
//!   checks: a moving wrist rarely gives a reading. So in practice this
//!   means "at the first calm moment after the movement, but no sooner
//!   than [`MIN_INTERVAL`] after the last session, and no later than
//!   [`CALM_WAIT`] after that".) Asleep, movement is turning over, not
//!   activity, and doesn't count.
//! - **Asleep, it stays at [`ASLEEP_INTERVAL`]** (5 minutes): sleep
//!   staging reads REM from the heart rate rising a few beats over the
//!   night's baseline, and deep from it staying flat, which a reading every
//!   20 minutes can't see. (Simulated on 60 of a Garmin's nights,
//!   agreement with its stages fell from ~64% at a reading every 5 minutes
//!   to ~59% at 20.)
//!   Those sessions are also timed to the phone's 5-minute buckets, each
//!   to finish in its bucket's last minute (see [`in_phase`]).
//! - **An elevated reading keeps it short** ([`ELEVATED_INTERVAL`]): at
//!   least [`ELEVATED_BY`] over the wearer's resting heart rate, learnt
//!   from earlier readings (separately asleep and awake; see
//!   [`Schedule::resting`]).
//! - **A session without a reading backs off on its own**
//!   ([`FAILED_INTERVAL`] doubling to [`MAX_FAILED_INTERVAL`]), which
//!   movement doesn't undo: the usual causes (a fidgety wrist, the watch
//!   on a desk) would otherwise retry every few minutes all day. Only a
//!   watch that was *off* the wrist and then moved retries sooner: it was
//!   likely picked up to be put on. A session that failed on a *calm*
//!   wrist backs off only to [`CALM_RETRY_INTERVAL`]: stillness is when a
//!   reading is possible at all, and the signal of a still wrist comes and
//!   goes.
//! - **An LED budget** ([`LED_BUDGET`] seconds an hour, as a token bucket)
//!   caps what all of the above can spend, however the day goes.
//! - **An overdue reading spends more** ([`OVERDUE`]): half an hour
//!   without one, and the budget doubles and failures retry every
//!   [`OVERDUE_RETRY`], until the next reading. A gap in the data is worth
//!   more than the battery it takes to avoid. (Each of those tries still
//!   waits for a calm wrist as any other does: see "Overdue tries wait for
//!   calm too" below.)
//!
//! - **A calm moment is taken when a reading is late** ([`SEEK_AFTER`]):
//!   twenty minutes without one, awake, and a session starts the next
//!   time the wrist goes calm, whatever the waits above say (see "Seeking
//!   calm" below).
//! - **A still moment is taken after a run** ([`RUN_STEPS`]): a minute at
//!   running pace, and a session starts the next time the wrist stops
//!   stepping and swinging, to read the heart rate near its peak (see
//!   "After a run" below).
//!
//! Sessions while the clock face shows aren't scheduled (someone is
//! looking, so `heart` measures right away), but their readings count as
//! measurements, and their LED time comes out of the budget.
//!
//! Nor are the sessions of a workout of hard work (an effort; see
//! [`crate::workout`], and `heart`'s "Through a workout"): the sensor
//! is on through it until it reads, as for the clock face, and again a
//! minute and a half after each reading (with a minute's break after
//! every two and a half that read nothing), because what this schedule
//! waits for (a calm wrist) and does about failure (back off) both lose
//! its pauses. (A walk is this schedule's like any other minutes: a wrist
//! that swings at pace has no pauses to catch, and a sensor left on
//! through two walks of twenty minutes read nothing. And an effort
//! that has read nothing for twenty minutes is this schedule's again,
//! until a session of its reads: see `heart`'s "An effort that reads
//! nothing".) The schedule
//! hears of them as watched sessions that cost one session's LED between
//! them ([`SESSION_RESERVE`]), each ending out of time before a break,
//! which is nothing to it, or with a reading that is never
//! a resting one (or one that counts from when it came, should a look at
//! the clock face have kept the session going for long after it: see
//! [`Schedule::read_earlier`]); and it carries on from the last, most
//! often at [`ELEVATED_INTERVAL`], which follows the recovery.
//!
//! **Never on the charger** (see [`Schedule::charger`]): no session starts
//! while its power is present, scheduled or watched, and one under way
//! stops, counting for nothing but its LED time. Taken off, the watch
//! measures again [`CHARGER_SETTLE`] later, and the schedule starts over,
//! a session due [`MIN_INTERVAL`] after.
//!
//! A few rules about the sessions themselves live here too, being as
//! hardware-free: a due background session waits up to two minutes for the
//! wrist to be calm for a few seconds ([`START_CALM_POLLS`],
//! [`CALM_WAIT`]; see [`Schedule::start`]). Once started, it runs
//! its full length however the wrist moves (see below), unless it reads
//! first, finds no skin, or is plainly getting nowhere on a busy wrist
//! ([`hopeless`]).
//!
//! # Trying through movement
//!
//! Until 0.10.0-rc.3, a background session stopped early for a busy
//! wrist: in its first 12 s if the wrist got restless (movement above 300)
//! before any window had passed the signal checks, to try again at the
//! next still moment (every third stop in a row counting as a failure),
//! and at 12 s if the wrist had been busy (above `heart::CALM`) at most of
//! its checks. The evidence for stopping was sound as far as it went:
//!
//! - Replaying three days of field logs against a Garmin with every
//!   signal check off, windows at 301-700 landed within 5 BPM of it 15% of
//!   the time, against 12% when paired with a Garmin reading from hours
//!   away: no pulse to be had. At 151-300 it was 38% (23% by chance), and
//!   calm, 46% (21%). 12 s stretches of a desk session read 31% of the time
//!   when calm throughout, 16% at worst 151-300, and 1% at worst 301-700.
//! - Replayed on the field logs' sessions (two nights and three desk days),
//!   stopping for a restless wrist would have lost one desk reading of 14,
//!   and two of 136 at night, and saved 12-27% of the desk sessions' LED.
//!   Giving up at 12 s cut 45 failing sessions of 129 short, saving ~860 s
//!   of LED, and lost three background readings (at a desk, from windows
//!   that only passed after 15 s of a busy wrist).
//! - Simulated on three desk days' movement, trying again at the next
//!   still moment made 0.43, 1.8 and 0.93 background readings an hour where
//!   giving up made 0.25, 1.7 and 0.76, for 10-19 s more LED an hour.
//!   Retrying failed sessions sooner instead (from 2 minutes rather than
//!   5) took 26-48 s more for 0.37, 1.6 and 0.99.
//!
//! But a desk morning on the sealed watch (2026-11-10) showed what it
//! cost: every session on a busy wrist ended after 3-19 s, and nine went
//! by in 51 minutes without a reading. The user chose readings over
//! battery ("we should be trying through movement"), and the field log
//! gains what it never had: full-length PPG under movement (its samples
//! and the wrist's movement, a second at a time, at `trace`), the data a
//! motion-tolerant estimator would be developed against. So a session now
//! runs its full `heart::SESSION_LIMIT` through movement. Accuracy doesn't
//! rest on stopping: every window still has to pass the signal checks,
//! sustained movement still vetoes it, a slow one on a busy wrist is still
//! rejected, and a reading still takes three accepted windows that agree,
//! or two in a row on a calm wrist (or, since 0.11.3-rc.3, two strongly
//! periodic ones in a row on a wrist that isn't stepping; see
//! `ppg::Consensus`), so a moving wrist mostly just spends the LED. Asleep, a session gave up at 12 s too
//! (4 of 82 that night, on turning over), and runs on as well now: once
//! the wrist settles, the pulse is as before.
//!
//! What running on gains can only partly be replayed, as a recording ends
//! where the firmware that made it stopped. Replaying the awake sessions
//! of the field logs of 2026-11-07 to 11-10 with and without the old
//! stops: the sealed watch's 91 background sessions, recorded under them,
//! read 29 times rather than 27; the 195 older ones (whose logs don't say
//! which were background, so glances are among them), as if all had been,
//! 57 rather than 38, and of the 61 recorded to 28 s or more, 12 rather
//! than 7; the nights' 195 sessions read 183 times either way. Over all
//! the replayed sessions that's ~20% more LED. Each failure now costs a
//! whole session (30 s of LED, 72 budget seconds at 30 mA) where a stop
//! cost 3-19 s, which is why [`LED_BUDGET`] grew.
//!
//! Starting is the other half. Up to 0.10.0-rc.4 a due session waited for
//! a calm wrist however long it took, and the same afternoon on the sealed
//! watch, one waited 18 minutes through busy desk work. So a due session
//! now waits for calm for at most [`CALM_WAIT`] (two minutes; and, from
//! rc.5 to 0.11.3-rc.2, not at all once a reading was overdue, see the
//! next section). At a desk, calm comes within the two minutes 71% of the
//! time, so most sessions still start calm; walking, 31%.
//! ([`bright_start`] is as before.)
//!
//! What it costs: the schedule makes the same tries, just without the
//! wait. At its worst, a day on a wrist never calm long enough (walking,
//! or busy hands) and never reading, which until now started no session
//! at all, makes the overdue desk's six 30 s tries an hour: 180 s of LED at
//! 12.5 mA, or 432 budget seconds if its round is on the bright arm,
//! ~0.14-0.34 mAh an hour, ~2.2-5.4 mAh over 16 waking hours. Against how
//! long calm took in the field logs, a day at a desk or walking once overdue
//! makes ~1 or ~2.3 more tries an hour than it did, ~0.35-0.8 and
//! ~0.9-2.1 mAh more over 16 hours (dim to bright). (See docs/power-plan.md.)
//! Those were the figures at six overdue tries an hour; for what they are
//! now, see [`OVERDUE_RETRY`].
//!
//! # Overdue tries wait for calm too
//!
//! From 0.10.0-rc.5 to 0.11.3-rc.2 an overdue session started the moment
//! it was due, whatever the wrist: the gap was what mattered, and the
//! tries were ten minutes apart. The sealed watch's logs (2026-11-07 to
//! 16) say what that bought. Of 128 overdue sessions, 101 started on a
//! busy wrist and read 16% of the time; the 27 that happened to start
//! calm read 44%. Across every reason to be due, a session that started
//! calm read 45-86% of the time and one that started busy 9-35%. And the
//! long gaps were made of exactly these: the longest, 146 minutes, held 14
//! failed tries.
//!
//! So an overdue try now waits for [`START_CALM_POLLS`] like any other,
//! and for no longer than any other: [`CALM_WAIT`] bounds it, so a wrist
//! that never calms (a walk) still gets its tries, two minutes later than
//! it did. Calm is worth those two minutes because it's short, not rare:
//! awake, the wrist was calm at 37% of polls, and calm runs of 16 s or
//! more (the 6 s to start and the ~10 s a reading takes) came 15 times an
//! hour, while a try started at an arbitrary moment mostly missed them.
//! If the calm-start advantage is the cause it looks like (the logs can't
//! prove that: a wrist that offers calm may simply be an easier wrist),
//! overdue tries should read about 36% of the time rather than 22%.
//!
//! The delay it costs is made up by retrying sooner: every five minutes
//! rather than ten (see [`OVERDUE_RETRY`], and there for what that costs
//! the battery).
//!
//! # Seeking calm
//!
//! Everything above decides *when* to try and then waits up to two minutes
//! for calm. Between tries, calm moments go by unused: after a failure the
//! next try is 5, 10 or 20 minutes off (5 once a reading is overdue), and
//! a wrist that was busy at each of those times may well have rested in
//! between. The user asked (2026-11-21) to "more actively look for calm
//! and try to get a heart rate reading quickly when calm is detected if
//! we haven't managed to take a measurement in a while".
//!
//! So once no reading has come for [`SEEK_AFTER`], awake, a session
//! starts at the wrist's next calm moment ([`START_CALM_POLLS`] calm polls
//! in a row, as for any start), provided the last session ended at least
//! [`SEEK_GAP`] ago and the budget holds a session's worth (see
//! [`Schedule::seek`]). Finding the moment costs nothing: `activity`
//! already polls the accelerometer every 2 s, and wakes `heart` at the
//! poll that makes the wrist calm.
//!
//! What the sealed watch's logs say it's worth (2026-11-16 to 20, 70
//! waking hours on the wrist under 0.11.3-rc.3's schedule, which is this
//! one; `tmp/rc5/workout/calmseek2.py`, sessions' outcomes drawn from how
//! the logs' own sessions fared by how long the wrist stayed calm after
//! they started, the mean of 10 runs):
//!
//! | | sessions | readings | LED | over 30 min from a reading | gaps over 40 min |
//! |---|---:|---:|---:|---:|---:|
//! | as logged | 669 | 207 | 13,691 s | 20.7 h | 33 |
//! | seeking after 30 min | +97 | +36 | +1,820 s | 12.1 h | 27 |
//! | **after 20 min** | +158 | +64 | +2,883 s | 7.6 h | 16 |
//! | after 10 min | +277 | +110 | +5,198 s | 6.2 h | 13 |
//!
//! A sought reading costs ~45 s of LED where the logged ones cost 66 (and
//! a busy wrist's 145): a session started calm reads 84% of the time if
//! the calm lasts 18 s more, 71% at 12-17 s, 47% at 6-11 s and 33% under
//! that, against 17% started busy. Twenty minutes is where the schedule
//! itself has run out of patience ([`MAX_INTERVAL`] is the longest it
//! means to go at rest), so seeking never runs ahead of a schedule that's
//! doing fine, which ten minutes would: it adds ~690 s of LED a day,
//! ~0.5 mAh. Over all 12 days of logs (earlier schedules among them) the
//! same rule adds 170 readings to 571 for 18% more LED.
//!
//! What keeps it honest:
//!
//! - **The budget** applies as to any background session, so seeking can
//!   spend no more than the caps already allow.
//! - **Not after a calm failure, or off the wrist.** A watch on a desk is
//!   calm all day and never reads; a session that failed on a calm wrist
//!   (or found no skin) wasn't short of calm, so seeking stops until a
//!   session ends otherwise (a reading, or a failure on a busy wrist),
//!   and the back-off above takes over.
//! - **Not asleep.** The night's sessions are timed to the phone's
//!   buckets, read 97% of the time, and are left exactly as they were.
//! - A sought session that fails counts as any failure does, so the
//!   schedule's own tries back off as before; while a reading stays late,
//!   it's the calm moments that set the pace, [`SEEK_GAP`] apart at most.
//!
//! # After a run
//!
//! What's worth catching is change, and nothing changes the heart rate
//! like running; but the rules above only know that the wrist moved, and
//! wait their turn. On 2026-11-28 the wearer ran for 76 s at about 164
//! steps a minute (13:59:37 to 14:00:53; the sealed watch's log). Too
//! short for a workout, so nothing measured through it; and the last two
//! tries had failed on a busy wrist, so the next was ten minutes after
//! the last, and then waited its two minutes for a calm that didn't come:
//! it started at 14:04:13 and read 118 BPM, 3.6 minutes after the run,
//! with the resting estimate at 54. The peak was gone.
//!
//! So `activity` keeps the steps of the last minute ([`Pace`]), and once
//! they reach [`RUN_STEPS`], `heart` starts a session the next time the
//! wrist has *settled*: [`START_CALM_POLLS`] polls in a row without steps
//! and with no more movement than a window may have (`heart::MOTION_LIMIT`,
//! above which most of a window's seconds get it rejected; see
//! [`Schedule::after_run`]). Not calm, as every other start waits for: a
//! wrist that has just run is on a body that's breathing hard, and in the
//! three minutes after that run it was never calm for one poll (277 at
//! its stillest, the calm limit being 150), though from a minute after it
//! the wrist moved no more than ~1,700 for 40 s, which is what the
//! session that did read at 14:04 read through (235-2,549, in 14 s: the
//! pulse after a run is a strong one). Replayed, the wrist had settled at
//! 14:02:02, 68 s after the run and 132 s before that session started.
//!
//! What bounds it:
//!
//! - **Three minutes** ([`RUN_CATCH`]) from when the pace last held. A
//!   wrist that isn't still by then (the run turned into a walk home) gets
//!   nothing from this, and costs nothing: no session starts on a wrist
//!   whose windows would be rejected anyway, and the schedule's own tries
//!   come when they would have.
//! - **A reading ends it**, whichever session it came from (a look at the
//!   clock face while catching one's breath, say); so does a try that
//!   found no skin, or failed though the wrist was calm.
//! - **A try that fails on a busy wrist is followed by another** at the
//!   next still moment at least [`RUN_GAP`] later, while the three
//!   minutes last: three tries a run at most in practice (one on a busy
//!   wrist takes 20-30 s, so 60-90 s of LED), and four whatever their
//!   lengths.
//! - **The budget** applies as to any background session.
//! - **Not asleep, on the charger, or off the wrist**, as for seeking calm.
//! - **Not in an effort**, which `heart` sees to (it tells the schedule
//!   of no run while one is under way): its sensor is on anyway, and if
//!   it has stopped reading, twenty minutes of the wrist being what it is
//!   are why.
//!
//! In a walk, it's as anywhere. A run of three minutes or more is a walk
//! by `workout`'s rules (which have no kind for it), and stays one for
//! three minutes after it stops; a walk isn't measured through, so the
//! settled moment at such a run's end is as much worth taking as a short
//! one's, and more. The pace is "last held" for as long as the run goes
//! on, so the three minutes count from its end, and a run with pauses in
//! it (a crossing, intervals) gets a try at each: once one has read,
//! there's none until the pace has held again, which takes most of a
//! minute's running. What a walk costs this way is the budget's to
//! bound, like any hour of tries: its worst is a try a minute that all
//! fail, which [`LED_BUDGET`] holds to ten of 30 s an hour (twenty once
//! a reading is overdue), ~0.23 mAh (~0.46).
//!
//! TODO: the logs have no run of three minutes to judge this by, and no
//! try in a walk. `workout::swing` only turns away windows under 70 BPM
//! there, which a heart that has just run isn't at; if tries at a run's
//! pauses turn out to read the arm instead, that's where to look.
//!
//! How often: over the sealed watch's logs of 2026-11-20 to 28 (173 h of
//! accelerometer polls; `tmp/run-peak/pace.py`) the pace held twice: in
//! that run, and for two minutes of an 18-minute hurried walk, after
//! which the wrist didn't settle for twelve minutes (it walked on): no
//! try, in a walk or not. No other 60 s of those days had more
//! than 140 steps. So one try in eight days, which the wrist's movement
//! says would likely have read; had it taken the three tries of 30 s a
//! run can at worst, ~0.07 mAh at the ~2.8 mA a session draws. A wearer
//! who ran for a bus ten times a day would spend ~0.7 mAh a day on it at
//! that worst, 0.4% of the battery.
//!
//! # Giving up on a hopeless session
//!
//! Trying through movement has a price the sealed watch's logs put a
//! number on (2026-11-07 to 16, 1,766 sessions against a Garmin): awake
//! sessions on a busy wrist took 46% of all the background LED time for 90
//! readings, 145 s of LED each, where a calm wrist's cost 17 s. Most of
//! that light fell on sessions that never had a chance: no window of
//! theirs got as far as a rate. So an awake background session now ends
//! at [`HOPELESS_CHECKS`] seconds if, by then, it has had no window that
//! was accepted or faint and the wrist was busy at half its checks or more
//! (see [`hopeless`]), as a failure like any other (it backs off the
//! same). One with either sign of a pulse, or a wrist that was mostly
//! calm, runs its full length as before.
//!
//! This isn't the stop 0.10.0-rc.3 took out. That one went by movement
//! alone, from the first seconds, and ended every busy session; this one
//! waits for six windows (the first comes at ~8.5 s, then one every 2 s),
//! and goes by what they said. Replayed over those logs, stopping at 19 s
//! cut the LED time by 14% (34,563 s to 29,567) and lost 29 readings of
//! 1,028, 8 of them among the 39 that were more than 8 BPM off the Garmin:
//! what such a session reads late, it reads less well. At 13 s it lost 46
//! readings for 21% of the LED, at 17 s 38 for 16%, at 21 s 22 for 13%.
//!
//! A reading lost is still a reading lost, so the LED time this frees is
//! spent on more tries rather than saved: it's what lets a reading that's
//! overdue be retried twice as often (see [`OVERDUE_RETRY`]) inside the
//! same budget, at moments more likely to read (see [`Schedule::start`]).
//! Asleep, a session never gives up early: a night's sessions read 97% of
//! the time, and the wrist that's busy there is turning over, and settles.
//!
//! Time is whole seconds since boot, as `u32` (136 years). Like
//! [`crate::sleep`], this knows nothing of hardware or the clock, so it
//! runs in host tests (`host-tests/heart_schedule`).

// ==============================================================================
// Constants
// ==============================================================================

/// The shortest wait between sessions: after movement, and the start of
/// the back-off. Long enough that one bout of fidgeting can't make
/// back-to-back sessions; short enough to catch a heart rate ramping up
/// within a couple of minutes of activity starting.
pub const MIN_INTERVAL: u32 = 2 * 60;

/// The longest wait at rest. "Every 15–20 minutes at rest is probably
/// fine": three sessions an hour, half of the fixed 10 minutes this
/// replaced (whose ~13 s sessions cost ~77 s of LED an hour in a night's
/// field log).
pub const MAX_INTERVAL: u32 = 20 * 60;

/// The interval while asleep, for sleep staging (see the module docs).
/// Twelve ~12 s sessions an hour: ~144 s of LED, inside [`LED_BUDGET`],
/// and ~0.65 mAh more a night than backing off to [`MAX_INTERVAL`].
/// Shorter doesn't pay: simulated on two nights with a Garmin alongside and
/// 60 of its own, readings every 2 or 3 minutes staged sleep no better than
/// every 5, even with `crate::stages`' thresholds refitted to them.
pub const ASLEEP_INTERVAL: u32 = 5 * 60;

/// The length of the buckets the heart rate reaches the phone in, in
/// seconds: `gb_buckets::MINUTES`, which `heart` checks.
pub const BUCKET: u32 = 5 * 60;

/// How far into a bucket an asleep session starts (see [`in_phase`]):
/// [`MINUTE_CLEAR`] after its last minute begins.
pub const BUCKET_SLOT: u32 = 4 * 60 + MINUTE_CLEAR;

/// How long after a minute begins an asleep session waits to start, in
/// seconds: until `activity` has revised the night's sleep, which it does
/// at its first poll of each minute (they're 2 s apart), with every other
/// task waiting. Late in a night that took up to 93 ms (0.11.3-rc.3), and
/// a session's I2C transfers time out after 50: started on the minute, as
/// rc.3's were, 9 sessions in four nights were lost to that, against 2
/// when sessions fell anywhere. The revision is quicker now, but still
/// not one to sample a pulse across; and a session started in its slot
/// ends before the next minute begins (see the assertion below).
pub const MINUTE_CLEAR: u32 = 5;

/// How long after [`BUCKET_SLOT`] an asleep session may still start
/// without waiting for the next bucket's (see [`in_phase`]).
pub const BUCKET_SLOT_FOR: u32 = 20;

const _: () = assert!(BUCKET_SLOT + BUCKET_SLOT_FOR + SESSION_RESERVE < BUCKET);
// One session a bucket is the asleep interval, so staying in phase costs
// no sessions and skips no bucket.
const _: () = assert!(ASLEEP_INTERVAL == BUCKET);

/// The wait after an elevated reading (see [`ELEVATED_BY`]), to follow a
/// heart rate that is up (or coming down after exercise; recovery takes
/// ~5–20 minutes) a few points at a time. Not [`MIN_INTERVAL`]: if the
/// resting estimate is off, or the wearer is simply up and about, this
/// repeats for as long as the readings stay high, and four minutes keeps
/// that within [`LED_BUDGET`] (15 sessions of ~13 s an hour).
pub const ELEVATED_INTERVAL: u32 = 4 * 60;

/// BPM above the resting estimate that counts as elevated. Resting
/// readings scatter a few BPM (the PPG's median error against a Garmin
/// was 1 BPM, sitting up versus lying down a few more), so this is well
/// clear of noise while still catching a stroll's 20–30 BPM.
///
/// TODO: tune from field logs with readings after activity.
pub const ELEVATED_BY: u8 = 15;

/// The wait after a session without a reading; it doubles with each
/// further failure in a row, up to [`MAX_FAILED_INTERVAL`]. A failure at
/// rest is worth a retry soonish (calm is necessary for a reading, not
/// sufficient), but not a tight loop: each failure costs a whole
/// `SESSION_LIMIT` (30 s) of LED, or climbs to 40 mA off the wrist.
///
/// Not from 2 minutes: simulated on three desk days' movement (with
/// sessions that then gave up at 12 s), retrying from 2 minutes made 0.37,
/// 1.6 and 0.99 background readings an hour against 0.25, 1.7 and 0.76,
/// for 26-48 s more LED an hour; with a failure now a whole 30 s session,
/// that's ~2.5 times the LED for at best a reading every few hours, and it
/// would spend the budget that [`OVERDUE`]'s retries need. A desk that
/// keeps failing reaches those (every 5 minutes) half an hour after its
/// last reading anyway, after waits of 5 and 10 minutes.
pub const FAILED_INTERVAL: u32 = 5 * 60;

/// The longest wait after a session that failed on a calm wrist (see
/// [`Outcome::CalmNoReading`]).
///
/// Lying still awake for an hour (a field log, 2026-11-09, with a Garmin
/// alongside reading 51-73), the back-off above allowed three sessions, at
/// 10 and then 20 minutes apart, and none read: the pulse was a few counts,
/// beside slower swings that came and went. A desk's busy wrist is what
/// the back-off is for, and calm failures are rarer (3 of 17 sessions in
/// that log, 5 of 104 in a night's, none of a desk day's 39), so this
/// costs little: an hour of calm failures takes 7 sessions instead of 4,
/// ~95 s more of LED.
///
/// This used to stop after six in a row (an hour), in case the watch lay on
/// something that reflects the LED like skin (and keeps as still as a
/// wrist), which fails calm too. Half an hour of failures makes a reading
/// overdue, though, which retries twice as often (see [`OVERDUE_RETRY`]),
/// and the doubled budget is what bounds such a surface now.
pub const CALM_RETRY_INTERVAL: u32 = 10 * 60;

/// The longest wait after failures: the watch is likely off the wrist (on
/// a nightstand, in a drawer). Showing the clock face still measures at
/// once, which is how putting the watch back on usually starts.
pub const MAX_FAILED_INTERVAL: u32 = 60 * 60;

/// Accelerometer polls (2 s each) with steps or vigorous movement, since
/// the last session, that count as "the wrist has moved". Six is ~12 s:
/// a few steps across a room, not a single flick of the wrist (turning it
/// to look at the watch, or a gesture at a desk) whose bursts reach the
/// same movement levels for a poll or two.
///
/// TODO: tune from a field log with walking and desk work in it; a long
/// interval at a desk can collect six stray polls too.
pub const MOVED_POLLS: u8 = 6;

/// Accelerometer polls in a row (2 s each) calm enough to measure through
/// (`heart::CALM`) before a background session may start.
///
/// One calm poll used to be enough, and at a desk it rarely lasted: in a
/// field log of an afternoon there (2026-11-08), 10 of 13 failed
/// background sessions had started within two calm polls of movement, as
/// had the one that misread 42 BPM (see `ppg::MAX_SLOW_DRIFT`), and the
/// wrist averaged 245-1906 through them (the calm limit is 150). Three
/// polls, ~6 s, would have held those eleven back, and cost a still wrist
/// nothing: asleep, or at rest, nearly every poll is calm.
///
/// Preferred, not required: a due session waits for it for at most
/// [`CALM_WAIT`] (see [`Schedule::start`]).
pub const START_CALM_POLLS: u8 = 3;

/// How long a due background session waits for [`START_CALM_POLLS`] before
/// it starts anyway, on a busy wrist (see [`Schedule::start`]).
///
/// Until 0.10.0-rc.4 it waited however long it took, and on the sealed
/// watch (2026-11-10) a session due at 15:25 didn't start until 15:43:
/// from 15:27, 2% of polls were calm, at desk work and a few steps. A calm
/// start is worth waiting for a little (above; and in the rc.3 log, desk
/// sessions calm throughout read 21 times in 24, busy ones never, if cut
/// short then), but only a little. Taking every awake poll of the sealed
/// watch's logs of 2026-11-09 and 10 (42,514, ~24 h) as a moment a session
/// might fall due, the wait for three calm polls in a row was:
///
/// | | median | within 30 s | 1 min | 2 min | 5 min | 10 min |
/// |---|---:|---:|---:|---:|---:|---:|
/// | at a desk (under 20 steps in 5 minutes) | 40 s | 46% | 58% | 71% | 87% | 95% |
/// | pottering (20-149) | 103 s | 27% | 38% | 55% | 83% | 96% |
/// | walking (150 or more) | 333 s | 11% | 18% | 31% | 48% | 69% |
///
/// Calm comes soon or not for a while: at a desk, a quarter of polls
/// already end three calm ones, and after the first minute the chance of
/// three in the next two minutes stays at 35-50% however long the wait has
/// been (walking, ~20%). Two minutes takes most of the quick ones (71% of
/// desk starts calm, against 100% waiting for ever, and 31% walking), and
/// halves the desk's mean delay (from 123 s to 55 s). It's also
/// [`MIN_INTERVAL`] again, so a session after movement still comes within
/// a few minutes of it. Asleep, 94% of polls already end a calm run and
/// 99.8% have one within two minutes, so the night is as before.
pub const CALM_WAIT: u32 = 2 * 60;

/// Polls (2 s each) without steps after which a reading counts as resting
/// (see [`Schedule::ended`]): three minutes, by when the heart rate has
/// mostly come down after a walk.
///
/// Steps, not movement: at a desk, polls too vigorous to measure through
/// come every minute or two (gestures, typing), while steps stop for many
/// minutes (in a field log, stretches of 2-250 s without vigorous polls,
/// against 400-1600 s without steps). Counting either kept the resting
/// estimate empty all afternoon, as every reading followed some movement.
///
/// Exercise without steps (cycling, weights) would count as rest this
/// way, so `heart` passes no stepless polls for a session during a
/// workout (see [`crate::workout`]).
///
/// TODO: effort that the workout rules don't catch still counts as rest;
/// its readings only nudge the estimate up a beat each (see
/// `track_resting`), but a long spell of them could.
pub const RESTING_STEPLESS_POLLS: u8 = 90;

/// How far apart (BPM) the first two resting readings may be for the
/// estimate to start from them.
const SEED_AGREEMENT: u8 = 6;

/// LED seconds per hour that sessions may spend, background and watched
/// alike: room for a busy hour of elevated readings, or of tries at a desk,
/// but a bad day (a fidgety wrist failing session after session) can't
/// drain more than ~0.23 mA on average.
///
/// Seconds at the lowest drive, 12.5 mA, which is all sessions use but
/// for the bright arm (see [`Arm`]):
/// a second at 30 mA costs 2.4 (see [`budget_seconds`]).
///
/// It was 180 s (what the fixed schedule this replaced spent at worst, six
/// failing 30 s sessions an hour) while a session at a desk stopped within
/// 3-19 s on a busy wrist. Now that it runs its 30 s (see "Trying through
/// movement" in the module docs), a desk hour of glances (~13 s each) and
/// rounds of tries that read at the third goes past 180: simulated over 8
/// hours with a glance every 7.5 minutes, 180 held back 29 of 54 sessions
/// until the budget had earned them (31 of 51 all on the bright arm), and
/// 300 none of 78 (17 of 78). (An overdue desk's tries on the bright arm
/// don't all fit the doubled budget at 30 mA since they came every five
/// minutes: see [`OVERDUE_RETRY`].) The user would rather spend battery than lose readings: the cap
/// goes from ~3.3 to ~5.6 mAh a day, and what an hour at a desk actually
/// spends is in docs/power-plan.md.
pub const LED_BUDGET: u32 = 300;

/// Budget a background session needs before it may start: its longest
/// run, `SESSION_LIMIT`, so one session can't overdraw the bucket by
/// much. (Watched sessions ignore this; someone is looking.)
pub const SESSION_RESERVE: u32 = 30;

/// Seconds for the bucket to earn one second of LED back.
const REFILL_EVERY: u32 = 3600 / LED_BUDGET;
const _: () = assert!(3600 % LED_BUDGET == 0, "the refill rate must be whole");
const _: () = assert!(
    REFILL_EVERY.is_multiple_of(2),
    "the overdue refill rate must be whole"
);
const _: () = assert!(SESSION_RESERVE <= LED_BUDGET);

/// How long without a reading (any, watched or not; or since boot) before
/// one is overdue, asleep or awake. Overdue, the [`LED_BUDGET`] doubles
/// ([`OVERDUE_BUDGET`]) and a failure is retried within [`OVERDUE_RETRY`],
/// so that more sessions, and more of them brighter (see
/// [`bright_start`]), have a go, until a reading comes and it all returns
/// to normal.
///
/// Half an hour. Awake, readings come every 2-20 minutes when they come at
/// all, and failures back off 5, 10, 20 minutes, so half an hour is two or
/// three tries in a row that failed. It was an hour until 0.10.0-rc.3, and
/// a desk morning on the sealed watch (2026-11-10) went 51 minutes and
/// nine failed sessions without a reading, short of it, so the faster
/// retries never came; the user chose to retry more often. At a desk
/// that won't read, that's a try every 5 minutes from half an hour in
/// (see [`OVERDUE_RETRY`]).
///
/// The same by night, for one rule: asleep, sessions come every 5
/// minutes, so half an hour is six missed in a row, which a night that
/// reads (95% of sessions on 2026-11-10) rarely sees, and the night costs
/// nothing more until it does. A night without readings is more often a
/// watch on the nightstand, which this leaves alone (see
/// [`Outcome::OffWrist`]), than a faint pulse.
///
/// At its worst (a whole day overdue, every session failing), it doubles
/// the LED's hourly cap: from ~0.23 mA to ~0.46 mA on average, ~5.6 mAh a
/// day more (see docs/power-plan.md). Overdue half an hour sooner moves
/// each failing spell's doubling earlier, not that cap: at most 150 budget
/// seconds more a spell, ~0.12 mAh.
pub const OVERDUE: u32 = 30 * 60;

/// The LED budget, and its refill rate, while a reading is overdue (see
/// [`OVERDUE`]).
pub const OVERDUE_BUDGET: u32 = 2 * LED_BUDGET;

/// The longest wait after a failure while a reading is overdue (see
/// [`OVERDUE`]), unless the watch was off the wrist, with no limit on how
/// many: the doubled budget bounds them. At a desk, failures (a busy wrist)
/// otherwise back off to 20 minutes, or an hour with no movement in
/// between.
///
/// Five minutes: [`FAILED_INTERVAL`] again, so once a reading is overdue
/// the back-off simply stops growing. It was ten up to 0.11.3-rc.2, and
/// the sealed watch's logs (2026-11-07 to 16) showed what ten cost: awake,
/// 20 gaps of over 40 minutes and 9 of over an hour, made of 6-9 tries an
/// hour that each read about one time in five. More tries is the only
/// lever those logs found for a busy wrist: every loosening of the
/// estimator bought its extra readings at 15-20% more than 10 BPM off.
///
/// What pays for them is LED time that used to buy nothing. With sessions
/// that give up on a hopeless wrist at 19 s (see [`hopeless`]) and none
/// running past 30 s or going on brighter, the same logs replay with 18%
/// less LED (28,330 s rather than 34,563) for 2% fewer readings (1,003 of
/// 1,028); and with each try waiting for calm first (see
/// [`Schedule::start`]), a try is worth more than it was.
///
/// An overdue hour awake on a wrist that won't read, at worst, at 12.5 mA
/// (`an_overdue_hour_is_bounded_whatever_the_wrist` pins the tries and
/// the LED; mAh at the ~2.8 mA a session draws, see docs/power-plan.md):
///
/// | the wrist | tries | LED | |
/// |---|---:|---:|---:|
/// | up to 0.11.3-rc.2: any, at once, 30 s each | 6 | 180 s | 0.14 mAh |
/// | never calm (each try waits 2 minutes), no window with a rate (20 s) | 9 | 180 s | 0.14 mAh |
/// | never calm, a window with a rate but no reading (30 s) | 8 | 240 s | 0.19 mAh |
/// | calm when due, then busy without a window with a rate (20 s) | 12 | 240 s | 0.19 mAh |
/// | calm when due, 30 s without a reading | 11 | 330 s | 0.26 mAh |
///
/// (The last two rows were the worst up to 0.11.3-rc.4. Since a late
/// reading also takes the calm moments between these tries, see "Seeking
/// calm" in the module docs, a wrist that's calm whenever it's looked at
/// and busy as soon as a session starts makes 26 tries and 520 s of LED
/// an hour giving up at 19 s, and what [`OVERDUE_BUDGET`] allows, 600 s,
/// running out its 30 s: ~0.46 mAh an hour, the cap's own worst case.
/// The logs' wrists read 44% of sought tries, which ends the seeking.)
///
/// So a walk, mostly the second row, gets half as many tries again for the
/// LED it had, and the worst hour costs 0.12 mAh more than before:
/// ~1.9 mAh over 16 waking hours, were every one of them overdue and
/// failing, of the battery's ~170. On the bright arm (see [`Arm`]) a 30 s
/// try costs 72 budget seconds, and 11 of those an hour would be 790, more
/// than [`OVERDUE_BUDGET`]'s 600: there the budget binds, as it's meant
/// to, and [`bright_start`] starts some tries at 20 mA or 12.5 mA rather
/// than hold any back, so the bright arm's worst hour is the budget's,
/// ~0.46 mAh, as it already was.
///
/// Not sooner than five minutes: at two or three, a busy wrist's tries
/// would pass the doubled budget at 12.5 mA too, and then it's the budget,
/// not the wrist's calm moments, that times them.
pub const OVERDUE_RETRY: u32 = FAILED_INTERVAL;
const _: () = assert!(MIN_INTERVAL <= OVERDUE_RETRY && OVERDUE_RETRY <= CALM_RETRY_INTERVAL);

/// How long without a reading, awake, before a calm moment starts a
/// session by itself (see "Seeking calm" in the module docs):
/// [`MAX_INTERVAL`], the longest the schedule means to go without one at
/// rest. Sooner, and a wrist at rest, whose readings are 10 and 20
/// minutes apart by design, would be measured at every pause.
pub const SEEK_AFTER: u32 = MAX_INTERVAL;

/// The least time between the end of one session and a sought one:
/// [`MIN_INTERVAL`], as between any two. A wrist that's calm for a moment
/// every half minute would otherwise be measured back to back; in the
/// logs, one minute rather than two made 12% more sessions for 10% more
/// readings.
pub const SEEK_GAP: u32 = MIN_INTERVAL;

/// Steps in a minute (the last six of [`Pace`]'s ten-second buckets) that
/// count as running, after which the next still moment gets a session (see
/// "After a run" in the module docs).
///
/// Between how the wearer walks and how they run, in the sealed watch's
/// logs of 2026-11-20 to 28 (173 h of polls; `tmp/run-peak/pace.py`):
///
/// | | steps in a clock minute | in its busiest 60 s |
/// |---|---:|---:|
/// | four walks, their 32 minutes at a walk's pace | 116 typical, 126 at most | 128 |
/// | a few quick steps (11-21 19:18, 11-22 20:24, 11-28 13:02) | 128-132 | 132-140 |
/// | a hurried walk (11-23 16:14, 18 minutes) | 130 typical, 156 at most | 162 |
/// | the run (11-28 13:59:37, 76 s) | 80, 160, 36 | 168 |
///
/// 150 is ten steps clear of everything but the hurried walk, and the
/// run was over it for 42 s (it takes 55 s at the run's 164 a minute to
/// get there, so "a minute at running pace" is about right). The hurried
/// walk was over it too, for two minutes of its eighteen: steps alone
/// don't tell that from a run (the wrist's movement would: ~6,300
/// through it, ~16,000 through the run), and needn't, as a walk at 150 a
/// minute raises the heart rate as well.
///
/// The last 60 s, not a clock minute's count as `workout` and the
/// history have: the clock cut that run into minutes of 80, 160 and 36
/// steps, and one of 100 s cut down the middle would be 135 and 135, a
/// run by no minute's count. The accelerometer's polls give the steps
/// every 2 s whatever the clock says (and whether it's known at all), so
/// the minute that counts is the one that ends now.
///
/// TODO: go by the wrist's movement too, should hurried walks turn out to
/// spend tries that read nothing a walk's own wouldn't.
pub const RUN_STEPS: u16 = 150;

/// Polls (2 s each) in each of [`Pace`]'s buckets: ten seconds.
pub const PACE_BUCKET_POLLS: u8 = 5;

/// [`Pace`]'s buckets: a minute of them.
pub const PACE_BUCKETS: usize = 6;

/// The most steps of one poll that count towards the pace: the fastest a
/// wrist steps in its 2 s (`step_counter::MAX_PER_SECOND`, 5), and two
/// more for a poll that came late. The step counter adds a walk's first
/// steps all at once, and believes up to 47 in a poll; taken whole, one
/// such poll would make a run of a brisk walk.
pub const PACE_POLL_MOST: u8 = 12;

/// How long after the pace last held ([`RUN_STEPS`]) a settled wrist
/// still gets a session for it (see [`Schedule::after_run`]).
///
/// Three minutes. The one run in the logs (2026-11-28) was read 3.6
/// minutes after it, at 118 BPM, and that was the peak missed; its first
/// still moment came 68 s after it stopped, 55 s after the pace last
/// held. So three minutes takes a wrist that needs a while to stop
/// swinging, and leaves room for a second try, while what's read is
/// still the run's. Later, it's the recovery, which the schedule follows
/// by itself once a reading is elevated ([`ELEVATED_INTERVAL`]).
pub const RUN_CATCH: u32 = 3 * 60;

/// The least time between the end of a session and a try after a run
/// that the session followed (see [`Schedule::after_run`]).
///
/// A minute, not [`SEEK_GAP`]'s two: two would leave room for a second
/// try only where the first began within 40 s of the pace, and the heart
/// rate a minute on is still worth having (the wearer would rather spend
/// the LED than lose the reading). With [`RUN_CATCH`] it bounds the tries
/// a run can cause: see `a_run_gets_only_so_many_tries`.
pub const RUN_GAP: u32 = 60;

/// Consecutive failures counted (beyond this the wait is capped anyway).
const MAX_FAILURES: u8 = 5;

/// Seconds without the charger's power before the heart rate is measured
/// again (see [`Schedule::charger`]). A wobbly cradle makes and breaks
/// contact for a second or two at a time (see `battery::PlugIn`, which
/// waits 5 s for it), and the clock face it lights would start a session
/// at each break; and lifting the watch off and strapping it on takes
/// longer than this, so a session sooner would mostly find a hand, or the
/// air, and back off for being off the wrist.
pub const CHARGER_SETTLE: u32 = 10;

// Intervals are stored as `u16` to keep the heart task's state small.
const _: () = assert!(MAX_FAILED_INTERVAL <= u16::MAX as u32);
const _: () = assert!(OVERDUE_BUDGET <= u16::MAX as u32);

// ==============================================================================
// The schedule
// ==============================================================================

/// Why the next background session is due when it is; for the log.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(target_os = "none", derive(defmt::Format))]
pub enum Why {
    /// No session yet since boot: measure right away, so the clock face
    /// has a number.
    First,
    /// The back-off interval at rest.
    Rest,
    /// The wrist moved since the last session.
    Moved,
    /// Asleep: the steady interval for sleep staging.
    Asleep,
    /// The last reading was elevated.
    Elevated,
    /// The last session(s) had no reading.
    Retry,
    /// The last session(s) had no reading, and neither has any for half an
    /// hour (see [`OVERDUE`]): sooner than [`Why::Retry`] would be.
    Overdue,
    /// Due already by one of the above, but the LED budget is spent until
    /// then.
    Budget,
    /// Not due by any of the above, but a reading is late and the wrist
    /// just went calm (see [`Schedule::seek`]). Never from
    /// [`Schedule::due`]: `heart` says so of a session it started that
    /// way.
    Calm,
    /// Not due by any of the above, but the wearer has just run and the
    /// wrist went still (see [`Schedule::after_run`]). Never from
    /// [`Schedule::due`] either.
    Ran,
}

/// Whether a due background session starts (see [`Schedule::start`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Start {
    /// Not yet: waiting for a calm wrist.
    Wait,
    /// On a wrist that has been calm for [`START_CALM_POLLS`].
    Calm,
    /// On a busy wrist: it has waited [`CALM_WAIT`] for calm.
    Busy,
}

/// How a session ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// A reading, in BPM (the last, if the session gave several).
    Reading(u8),
    /// No reading: a busy wrist, a poor signal, or a desk (which reflects
    /// the LED much like skin, without a pulse).
    NoReading,
    /// No reading, though the wrist was calm through the session (see
    /// [`calm_throughout`]): a weak pulse, or something that reflects like
    /// skin without one. Retried sooner than [`Outcome::NoReading`] (see
    /// [`CALM_RETRY_INTERVAL`]).
    CalmNoReading,
    /// No skin, or ambient light flooding the sensor: not on a wrist.
    OffWrist,
}

/// What the wrist had been doing when a session started, from `activity`;
/// for [`Schedule::ended`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Before {
    /// Polls with steps or vigorous movement since the last session (as
    /// for [`Schedule::due`]).
    pub active_polls: u8,
    /// Polls in a row without steps, up to the session (saturating).
    pub stepless_polls: u8,
    /// Whether the sleep classifier thought the wearer asleep.
    pub asleep: bool,
}

/// What the charger means for measuring now (see [`Schedule::charger`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Charger {
    /// Not on it, nor just off it: measure as usual.
    Away,
    /// Just set on it (its power present, where it wasn't): measure
    /// nothing.
    Arrived,
    /// On it: measure nothing.
    On,
    /// Set back on it within [`CHARGER_SETTLE`] of being taken off (a
    /// wobbly cradle's contact): the same charge, not a new arrival, so
    /// nothing about the schedule changes; measure nothing. Its own
    /// variant only so that a field log says the power came back, as it
    /// says each time it went.
    Back,
    /// Just taken off it: measure nothing for this many seconds more
    /// ([`CHARGER_SETTLE`]).
    Left(u32),
    /// Taken off it a moment ago: measure nothing for this many seconds
    /// more.
    Settling(u32),
}

/// Where the watch was, as to the charger, when last told (see
/// [`Schedule::charger`]). A byte, in what was `Schedule`'s padding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Power {
    Away,
    On,
    /// Taken off at `Schedule::last`, and not yet [`CHARGER_SETTLE`] ago
    /// when last told.
    Left,
}

/// A resting heart rate estimate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Resting {
    /// In BPM; 0 before it has started.
    bpm: u8,
    /// Before it has: the last resting reading, waiting for another to
    /// agree with it (0: none yet).
    candidate: u8,
}

/// The scheduling state, 32 bytes: the heart task holds it across every
/// await, so it lives in that task's static future, where RAM is tight.
#[derive(Clone, Debug)]
pub struct Schedule {
    /// When the last counted session ended, or the watch was taken off the
    /// charger, whichever was later (see [`Schedule::charger`]).
    last: u32,
    /// When the last reading came (0: none since boot), for [`OVERDUE`].
    last_reading: u32,
    /// The wait after `last` at rest, in seconds; 0 before the first
    /// session (which makes it due at once).
    interval: u16,
    /// Consecutive sessions without a reading.
    failures: u8,
    /// Whether the last failure found no skin (see [`Outcome::OffWrist`]).
    off_wrist: bool,
    /// Consecutive calm failures (see [`Outcome::CalmNoReading`]), up to
    /// the latest; saturating.
    calm_failures: u8,
    /// Whether the last reading was elevated (so `interval` is
    /// [`ELEVATED_INTERVAL`] for that reason; for [`Why`]).
    elevated: bool,
    /// Resting estimates, awake and asleep.
    resting_awake: Resting,
    resting_asleep: Resting,
    /// LED seconds left in the budget as of `refilled_at`.
    tokens: u16,
    /// When `tokens` was last brought up to date.
    refilled_at: u32,
    /// The LED experiment's rounds (see [`Arm`]): the latest round's
    /// number (0: none yet), whether it's still going (no reading since
    /// it started), whether it has chosen its awake arm yet, and whether
    /// the arm last chosen was bright.
    round: u16,
    in_round: bool,
    armed: bool,
    bright: bool,
    /// The charger, as last told (see [`Schedule::charger`]).
    power: Power,
}

impl Default for Schedule {
    fn default() -> Self {
        Self::new()
    }
}

impl Schedule {
    pub const fn new() -> Self {
        Self {
            last: 0,
            last_reading: 0,
            interval: 0,
            failures: 0,
            off_wrist: false,
            calm_failures: 0,
            elevated: false,
            resting_awake: Resting {
                bpm: 0,
                candidate: 0,
            },
            resting_asleep: Resting {
                bpm: 0,
                candidate: 0,
            },
            tokens: LED_BUDGET as u16,
            refilled_at: 0,
            round: 0,
            in_round: false,
            armed: false,
            // So that the first round to choose is dim, as before.
            bright: true,
            power: Power::Away,
        }
    }

    /// When the next background session is due (seconds since boot), and
    /// why. `active_polls` is how many accelerometer polls since the last
    /// session had steps or vigorous movement; `asleep`, whether the sleep
    /// classifier thinks the wearer is asleep.
    ///
    /// Due isn't "start now": `heart` also waits for a still wrist.
    ///
    /// On a watch that doesn't know the time: `heart` asks
    /// [`Self::due_in_phase`], which is this plus the phone's buckets, so
    /// only the host tests call this one by name.
    #[cfg(not(target_os = "none"))]
    pub fn due(&self, active_polls: u8, asleep: bool) -> (u32, Why) {
        self.due_in_phase(active_polls, asleep, None)
    }

    /// [`Self::due`], with an asleep session timed to the phone's buckets
    /// (see [`in_phase`]) if `bucket` says where they fall: the uptime, in
    /// seconds, at which any one of them started or will (only its
    /// remainder by [`BUCKET`] matters), or `None` while the watch doesn't
    /// know the time.
    ///
    /// Awake, and for the first session after boot, it's [`Self::due`].
    /// Asleep, the session is due at the first moment in a bucket's slot
    /// that's no more than three minutes before [`Self::due`] would have
    /// it, and at least [`MIN_INTERVAL`] after the last session: so up to
    /// three minutes sooner, or up to 1 minute 40 later (2 minutes 40
    /// after an elevated reading, whose interval is 4 minutes), and in
    /// step from then on, as a bucket is [`ASLEEP_INTERVAL`] long. Sooner
    /// rather than later, so that a session that ran late (a wait for calm
    /// after turning over) is followed by one in the very next slot, and
    /// none is due more than 6 minutes 40 after the last: sleep staging
    /// only compares readings up to 7 minutes apart (`stages::SWING_GAP`).
    /// The budget holds a session back as before, in phase or not: a night
    /// spends half of it.
    pub fn due_in_phase(&self, active_polls: u8, asleep: bool, bucket: Option<u32>) -> (u32, Why) {
        let (at, why) = self.due_unbudgeted(active_polls, asleep);
        let at = match bucket {
            Some(bucket) if asleep && why != Why::First => {
                let earliest = at
                    .saturating_sub(BUCKET - MIN_INTERVAL)
                    .max(self.last.saturating_add(MIN_INTERVAL));
                in_phase(earliest, bucket)
            }
            _ => at,
        };

        // The budget: when will the bucket hold a whole session's worth?
        // That holds the first session after boot back too: the clock
        // face looked at before it, without a reading, spends the budget
        // all the same.
        let affordable = self.holds(SESSION_RESERVE);
        if affordable > at {
            return (affordable, Why::Budget);
        }
        (at, why)
    }

    /// Whether a background session that has been due since `since` starts
    /// at `now`, the wrist having been calm for `calm_polls` polls in a row
    /// (see `activity::calm_polls`).
    ///
    /// It waits for [`START_CALM_POLLS`] for up to [`CALM_WAIT`], and then
    /// starts anyway: a busy wrist reads far less often than a calm one, but
    /// a session never started never reads (on the sealed watch, 2026-11-10,
    /// one on a wrist busy at 983 on average read 75 BPM), and "we should
    /// be trying through movement" (the user).
    ///
    /// The same whether or not a reading is overdue (see "Overdue tries
    /// wait for calm too" in the module docs): the wait is what makes a
    /// try likely to read, and [`CALM_WAIT`] is what keeps a wrist that
    /// never calms from holding one back.
    ///
    /// `since` is when the heart task first found the session due, not
    /// [`Self::due`]'s time: movement can bring that forward while a session
    /// waits, to long before (the end of the last session and
    /// [`MIN_INTERVAL`]), and the session it makes due deserves its chance
    /// at a calm start too.
    pub fn start(&self, now: u32, since: u32, calm_polls: u8) -> Start {
        // `since` is a time the heart task read off the same clock, earlier
        // in its wait. Were it later than `now` (a stale `since` kept across
        // a session, say), the wait would be measured as no time at all,
        // and a busy wrist would hold a session back for good.
        debug_assert!(since <= now, "found due at {since}, after now ({now})");
        if calm_polls >= START_CALM_POLLS {
            Start::Calm
        } else if now.saturating_sub(since) >= CALM_WAIT {
            Start::Busy
        } else {
            Start::Wait
        }
    }

    /// From when a calm wrist starts a session by itself, though none is
    /// due (see "Seeking calm" in the module docs), or `None` while it
    /// doesn't: asleep, before the first session, on or just off the
    /// charger, and after a session that found no skin or failed on a
    /// calm wrist. The latest of [`SEEK_AFTER`] after the last reading
    /// (or boot), [`SEEK_GAP`] after the last session, and the budget
    /// holding a session's worth.
    ///
    /// From then on, `heart` starts a session as soon as the wrist has
    /// been calm for [`START_CALM_POLLS`]; there's no waiting it out, as
    /// [`Self::start`] does for a session that's due: the schedule's own
    /// tries still come when they would have.
    pub fn seek(&self, asleep: bool) -> Option<u32> {
        let seeking = !asleep
            && self.interval != 0
            && self.power == Power::Away
            && !self.off_wrist
            && self.calm_failures == 0;
        seeking.then(|| {
            self.last_reading
                .saturating_add(SEEK_AFTER)
                .max(self.last.saturating_add(SEEK_GAP))
                .max(self.holds(SESSION_RESERVE))
        })
    }

    /// From when a settled wrist starts a session by itself, though none is
    /// due, because the wearer ran (see "After a run" in the module docs):
    /// `ran` is when the last minute's steps last made [`RUN_STEPS`] (see
    /// [`Pace`]), and `now` the time. `None` while it doesn't: more than
    /// [`RUN_CATCH`] after `ran`, once a reading has come since, asleep,
    /// on or just off the charger, after a session that found no skin,
    /// and after one since `ran` that failed on a calm wrist.
    ///
    /// Otherwise it's `ran`, or [`RUN_GAP`] after the last session if
    /// that ended since, or when the budget holds a session's worth,
    /// whichever is latest; and `None` if that's past [`RUN_CATCH`] too.
    /// A session that ended before `ran` (a try of the schedule's own
    /// that failed mid-run) holds nothing back: the gap is there to bound
    /// the tries one run gets, and the moment after a run doesn't wait.
    ///
    /// From then on, `heart` starts a session as soon as the wrist is
    /// settled (`activity::settled_polls`), on a calm wrist or a busy one.
    /// As with [`Self::seek`], the schedule's own tries come when they
    /// would have.
    pub fn after_run(&self, ran: u32, now: u32, asleep: bool) -> Option<u32> {
        let until = ran.saturating_add(RUN_CATCH);
        // A session since the run, and how it ended: a reading is what
        // this was after, and a calm failure wasn't short of stillness.
        let since = self.last >= ran && self.interval != 0;
        let catching = !asleep
            && now <= until
            && self.power == Power::Away
            && !self.off_wrist
            && self.last_reading < ran
            && !(since && self.calm_failures > 0);
        if !catching {
            return None;
        }
        let from = if since {
            self.last.saturating_add(RUN_GAP)
        } else {
            ran
        };
        let from = from.max(self.holds(SESSION_RESERVE));
        (from <= until).then_some(from)
    }

    /// [`Self::due`], as if the budget were unlimited.
    fn due_unbudgeted(&self, active_polls: u8, asleep: bool) -> (u32, Why) {
        if self.interval == 0 {
            return (0, Why::First);
        }
        let moved = moved(active_polls, asleep);
        let (wait, why) = if self.failures > 0 {
            let retry = (FAILED_INTERVAL << (self.failures - 1)).min(MAX_FAILED_INTERVAL);
            let retry = if self.calm_failures > 0 {
                retry.min(CALM_RETRY_INTERVAL)
            } else {
                retry
            };
            // Movement after a failure only shortens the wait if the watch
            // was off the wrist (it was probably picked up to be worn), and
            // otherwise only caps it at the resting interval: something
            // changed, but the last attempt at that wrist failed.
            let wait = match (moved, self.off_wrist) {
                (false, _) => retry,
                (true, true) => retry.min(FAILED_INTERVAL),
                (true, false) => retry.min(MAX_INTERVAL),
            };
            (wait, Why::Retry)
        } else if moved {
            (MIN_INTERVAL, Why::Moved)
        } else if self.elevated {
            (u32::from(self.interval), Why::Elevated)
        } else if asleep {
            // Falling asleep mid back-off shouldn't wait out a long
            // interval.
            (u32::from(self.interval).min(ASLEEP_INTERVAL), Why::Asleep)
        } else {
            (u32::from(self.interval), Why::Rest)
        };
        let mut at = self.last.saturating_add(wait);
        let mut why = why;
        // A reading overdue: a failure is retried sooner, but not off the
        // wrist (a nightstand), where there's no reading to be had.
        if self.failures > 0 && !self.off_wrist {
            let soonest = (self.last + OVERDUE_RETRY).max(self.overdue_from());
            if soonest < at {
                (at, why) = (soonest, Why::Overdue);
            }
        }
        (at, why)
    }

    /// Records a session that ended at `now`, having had the LED on for
    /// `led_seconds`, at 12.5 mA or its equivalent (see
    /// [`budget_seconds`]). `background` says whether the schedule started it
    /// (rather than someone looking at the clock face); `before`, what the
    /// wrist had been doing when it started.
    pub fn ended(
        &mut self,
        now: u32,
        led_seconds: u32,
        outcome: Outcome,
        background: bool,
        before: Before,
    ) {
        let Before {
            active_polls,
            stepless_polls,
            asleep,
        } = before;
        // The uptime only moves on. Going back, `due` would count its waits
        // from a session that ended before an earlier one, and the budget
        // would earn the same seconds twice.
        debug_assert!(self.as_of() <= now, "ended at {now}: {self:?}");
        self.refill(now);
        self.tokens = self
            .tokens
            .saturating_sub(led_seconds.min(u32::from(u16::MAX)) as u16);

        // Someone looked at the clock face and no reading came of it: it
        // says nothing about the wrist the schedule cares about (the
        // watch may well be in a hand, or on a desk), so it neither
        // counts as a measurement nor as a failure. The LED time still
        // came out of the budget above.
        if !background && !matches!(outcome, Outcome::Reading(_)) {
            self.check();
            return;
        }
        let moved = moved(active_polls, asleep);
        self.last = now;
        match outcome {
            Outcome::Reading(bpm) => {
                // No longer overdue: back to the usual budget (see
                // `OVERDUE`), keeping no more than it holds.
                self.last_reading = now;
                // The round of tries is over, watched or not (see `Arm`).
                self.in_round = false;
                self.tokens = self.tokens.min(LED_BUDGET as u16);
                self.failures = 0;
                self.off_wrist = false;
                self.calm_failures = 0;
                // Compared against the estimate for the wearer's state.
                // Asleep before a sleeping estimate exists, the awake one
                // stands in: sleep only lowers the heart rate, so it can't
                // make a reading look elevated that isn't.
                let resting = match (asleep, self.resting_asleep.bpm) {
                    (true, r) if r != 0 => r,
                    _ => self.resting_awake.bpm,
                };
                self.elevated = resting != 0 && bpm >= resting.saturating_add(ELEVATED_BY);
                // Resting readings: asleep, background ones (a watched one
                // means the wearer is awake after all); awake, any reading
                // once the wearer has taken no steps for a few minutes
                // (see `RESTING_STEPLESS_POLLS`), watched ones included:
                // turning the wrist to look doesn't raise the heart rate.
                let at_rest = if asleep {
                    background
                } else {
                    stepless_polls >= RESTING_STEPLESS_POLLS
                };
                if at_rest {
                    let estimate = if asleep {
                        &mut self.resting_asleep
                    } else {
                        &mut self.resting_awake
                    };
                    track_resting(estimate, bpm);
                }
                // The back-off: after movement (or at boot) it starts over
                // from the minimum; an elevated reading holds it short.
                let base = if moved || self.interval == 0 {
                    MIN_INTERVAL
                } else {
                    u32::from(self.interval)
                };
                let next = if self.elevated {
                    ELEVATED_INTERVAL
                } else if asleep {
                    ASLEEP_INTERVAL
                } else {
                    (base * 2).min(MAX_INTERVAL)
                };
                self.interval = next as u16;
            }
            Outcome::NoReading | Outcome::CalmNoReading | Outcome::OffWrist => {
                self.failures = (self.failures + 1).min(MAX_FAILURES);
                self.off_wrist = outcome == Outcome::OffWrist;
                self.calm_failures = if outcome == Outcome::CalmNoReading {
                    self.calm_failures.saturating_add(1)
                } else {
                    0
                };
                self.elevated = false;
                // The resting back-off carries on from where it was once a
                // reading comes; only the first session sets it.
                if self.interval == 0 {
                    self.interval = MIN_INTERVAL as u16;
                }
            }
        }
        self.check();
    }

    /// Records a reading of `bpm` that came at `at`, in a session that
    /// went on after it and then ended as something else (which
    /// [`Self::ended`] is told next, with all of its LED time): a workout's
    /// or a long look's that read nothing more for so long that the
    /// reading no longer says what the heart rate is as it ends, or one
    /// that lost the skin after reading. `background` and `before` are the
    /// session's, as for [`Self::ended`].
    ///
    /// It counts as a session that ended at `at` with that reading would,
    /// which is what it was until it went on: without this, the schedule
    /// took an effort that read for five minutes and ended four minutes
    /// later for an hour without a reading, and spent an overdue try's
    /// doubled budget right after it (the sealed watch, 2026-11-24).
    ///
    /// Y-Statement: told that a reading came earlier, facing a choice of
    /// what it should change, we count it as any reading (the back-off,
    /// the failures and round it ends, whether it's elevated) rather than
    /// only move [`OVERDUE`]'s clock, to keep the schedule among the
    /// states that sessions told of as they end can leave it in, which
    /// are the ones the proofs and the fuzzers know; accepting that an
    /// elevated reading of a while ago keeps the next interval short.
    pub fn read_earlier(&mut self, at: u32, bpm: u8, background: bool, before: Before) {
        self.ended(at, 0, Outcome::Reading(bpm), background, before);
    }

    /// Whether the fields agree with each other, as every method leaves
    /// them (and relies on finding them): what [`Self::check`] asserts, and
    /// what the proofs in `host-tests/heart_schedule` start from, to show
    /// that it holds after any number of sessions, not just a few.
    pub fn consistent(&self) -> bool {
        let interval = u32::from(self.interval);
        // Before the first counted session there's nothing to count from;
        // after it, the interval is one `ended` chose.
        let counted = if self.interval == 0 {
            self.last == 0 && self.last_reading == 0 && self.failures == 0
        } else {
            (MIN_INTERVAL..=MAX_INTERVAL).contains(&interval)
        };
        // A reading is a counted session, so none is later than the last.
        let read = self.last_reading <= self.last;
        // What describes the last failure is only set while there is one:
        // `due` reads `failures - 1` as a shift.
        let failed = self.failures <= MAX_FAILURES
            && (self.failures > 0 || (!self.off_wrist && self.calm_failures == 0))
            && !(self.off_wrist && self.calm_failures > 0);
        // An elevated reading is a reading, and sets its own interval.
        let elevated = !self.elevated || (self.failures == 0 && interval == ELEVATED_INTERVAL);
        // The bucket holds more than `LED_BUDGET` only by having earned it
        // while a reading was overdue, and a reading takes it back.
        let tokens = u32::from(self.tokens);
        let budget = tokens <= LED_BUDGET
            || (tokens <= OVERDUE_BUDGET && self.refilled_at > self.overdue_from());
        // Taken off the charger, the schedule started over from then.
        let charger = self.power != Power::Left || self.interval != 0;
        counted && read && failed && elevated && budget && charger
    }

    /// The latest time the schedule has been told of: every later call's
    /// `now` is at least this, as the uptime only moves on.
    pub fn as_of(&self) -> u32 {
        self.last.max(self.refilled_at)
    }

    /// A schedule in whatever state `any`'s numbers make, [consistent] or
    /// not: for the host tests' proofs and fuzzing, which can't otherwise
    /// start from anywhere but a boot (the fields are private), and so
    /// could only say what holds after a few sessions. Not in the firmware.
    ///
    /// [consistent]: Self::consistent
    #[cfg(not(target_os = "none"))]
    pub fn any(mut any: impl FnMut() -> u32) -> Self {
        let mut resting = || Resting {
            bpm: any() as u8,
            candidate: any() as u8,
        };
        let (resting_awake, resting_asleep) = (resting(), resting());
        let mut flag = || any() & 1 != 0;
        let (off_wrist, elevated, in_round, armed, bright) =
            (flag(), flag(), flag(), flag(), flag());
        let power = [Power::Away, Power::On, Power::Left][(any() % 3) as usize];
        Self {
            last: any(),
            last_reading: any(),
            interval: any() as u16,
            failures: any() as u8,
            off_wrist,
            calm_failures: any() as u8,
            elevated,
            resting_awake,
            resting_asleep,
            tokens: any() as u16,
            refilled_at: any(),
            round: any() as u16,
            in_round,
            armed,
            bright,
            power,
        }
    }

    /// Asserts [`Self::consistent`], in builds with debug assertions (the
    /// host tests and Kani; the firmware's release build has none, so this
    /// costs it nothing).
    fn check(&self) {
        debug_assert!(self.consistent(), "inconsistent: {self:?}");
    }

    /// The resting heart rate estimates, awake and asleep (0: none yet).
    pub fn resting(&self) -> (u8, u8) {
        (self.resting_awake.bpm, self.resting_asleep.bpm)
    }

    /// Takes up the resting estimates learnt before a reset, awake and
    /// asleep (0: none; `heart` has them from the record that carries
    /// the activity across one, see [`crate::snapshot`]): each where the
    /// schedule has none of its own yet, so it's safe to call again and
    /// again, and after readings.
    ///
    /// Otherwise every boot learns them afresh from its first two
    /// resting readings that agree, whatever they are. (A sealed watch
    /// at 54 was updated half an hour after a gym session, started over
    /// at 74, and was still there hours later, by when readings of 61-71
    /// were its rest: awake, few readings count as resting ones, and
    /// those only move the estimate a step each. Meanwhile nothing
    /// under 89 counted as elevated.)
    ///
    /// A reading that was waiting for another to agree with it (see
    /// `track_resting`) is dropped: with an estimate, it's just a
    /// reading from before.
    pub fn restore_resting(&mut self, awake: u8, asleep: u8) {
        for (estimate, bpm) in [
            (&mut self.resting_awake, awake),
            (&mut self.resting_asleep, asleep),
        ] {
            if estimate.bpm == 0 && bpm != 0 {
                *estimate = Resting { bpm, candidate: 0 };
            }
        }
        self.check();
    }

    /// LED seconds left in the budget at `now`.
    pub fn budget(&self, now: u32) -> u32 {
        self.refilled(now).0
    }

    /// When a reading becomes overdue (see [`OVERDUE`]), unless one comes.
    fn overdue_from(&self) -> u32 {
        self.last_reading.saturating_add(OVERDUE)
    }

    /// Seconds at `now` since the last reading, or since boot before any:
    /// [`OVERDUE`] or more, and one is overdue. For the log, which should
    /// say of each session whether it was an overdue one.
    pub fn since_reading(&self, now: u32) -> u32 {
        now.saturating_sub(self.last_reading)
    }

    /// The budget at `now`, and when its last whole second was earned (to
    /// keep the part-earned one, so frequent refills don't lose time to
    /// rounding): at [`LED_BUDGET`]'s rate, into a bucket that size, until
    /// a reading is overdue, and twice that after.
    fn refilled(&self, now: u32) -> (u32, u32) {
        let from = self.overdue_from();
        let earn = |(tokens, at): (u32, u32), until: u32, every: u32, cap: u32| {
            if until <= at {
                return (tokens, at);
            }
            let earned = (until - at) / every;
            if tokens + earned >= cap {
                (cap.max(tokens), until)
            } else {
                (tokens + earned, at + earned * every)
            }
        };
        let usual = earn(
            (u32::from(self.tokens), self.refilled_at),
            now.min(from),
            REFILL_EVERY,
            LED_BUDGET,
        );
        if now <= from {
            return usual;
        }
        // Overdue: what was part-earned at the usual rate is lost, at most
        // one second's worth, once.
        let (tokens, at) = usual;
        earn(
            (tokens, at.max(from)),
            now,
            REFILL_EVERY / 2,
            OVERDUE_BUDGET,
        )
    }

    /// When the bucket will hold `want` seconds, if no session spends any
    /// before then.
    fn holds(&self, want: u32) -> u32 {
        let tokens = u32::from(self.tokens);
        if tokens >= want {
            return 0;
        }
        let from = self.overdue_from();
        let usual = self.refilled_at + (want - tokens) * REFILL_EVERY;
        if usual <= from {
            return usual;
        }
        // Earned at the usual rate until overdue, twice as fast after.
        let by_then = from.saturating_sub(self.refilled_at) / REFILL_EVERY;
        self.refilled_at.max(from) + (want - tokens - by_then) * (REFILL_EVERY / 2)
    }

    /// Brings `tokens` up to date.
    fn refill(&mut self, now: u32) {
        let (tokens, at) = self.refilled(now);
        self.tokens = tokens as u16;
        self.refilled_at = at;
    }
}

// ==============================================================================
// The charger
// ==============================================================================
//
// The heart rate LED is never on while the watch is on its charger (the
// user's rule, for 0.11.1): there's no wrist there, and a cradle under a
// lit LED reads as skin without a pulse at best. "On the charger" is its
// power being present (`Board::charger`), charging or full: the watch on
// the cradle either way. `heart` tells the schedule what it is before
// every session, and stops a session under way within a second of the
// power arriving.

impl Schedule {
    /// Tells the schedule, at `now`, whether the charger's power is
    /// `present`; returns what that means for measuring (see [`Charger`]).
    ///
    /// On the charger, nothing is measured, and nothing about the
    /// schedule changes: the back-off, the budget, and the LED experiment's
    /// round stay as they were, as no session says anything about a wrist
    /// there. Except that its arrival ends a round of tries under way, as a
    /// reading would (see [`Arm`]): tries before and after a charge are on
    /// different wrists, as far as the experiment goes, and a round made of
    /// both would compare nothing.
    ///
    /// Taken off it, nothing is measured for [`CHARGER_SETTLE`], and then
    /// the schedule starts over, as if a reading had come as the power
    /// went: a background session due [`MIN_INTERVAL`] after that, unless
    /// movement or the budget say otherwise, and the back-off from there.
    /// What it was backing off from before the charge (failures off the
    /// wrist on the way to the cradle, typically, an hour apart by then)
    /// no longer describes the wrist: the watch has most likely just gone
    /// back on it, so a reading soon is worth having, but not at once, as
    /// it may still be in a hand. Whether a reading is overdue stays as it
    /// was, from the last real one: after a long charge it usually is, and
    /// then the doubled budget stands until a reading comes.
    pub fn charger(&mut self, now: u32, present: bool) -> Charger {
        debug_assert!(self.as_of() <= now, "told at {now}: {self:?}");
        let settling = self.power == Power::Left && now < self.last.saturating_add(CHARGER_SETTLE);
        let charger = match (self.power, present) {
            (Power::On, true) => Charger::On,
            // A wobbly cradle's contact back within the settling time is
            // the same charge: no new arrival.
            (_, true) if settling => {
                self.power = Power::On;
                Charger::Back
            }
            (_, true) => {
                self.power = Power::On;
                self.in_round = false;
                Charger::Arrived
            }
            (Power::On, false) => {
                self.power = Power::Left;
                self.last = now;
                self.interval = MIN_INTERVAL as u16;
                self.failures = 0;
                self.off_wrist = false;
                self.calm_failures = 0;
                self.elevated = false;
                Charger::Left(CHARGER_SETTLE)
            }
            (_, false) if settling => Charger::Settling(self.last + CHARGER_SETTLE - now),
            (_, false) => {
                self.power = Power::Away;
                Charger::Away
            }
        };
        self.check();
        charger
    }

    /// Records a session that the charger cut short at `now`, having had
    /// the LED on for `led_seconds` (as for [`Schedule::ended`]), without a
    /// reading: they come out of the budget, and that's all. It wasn't a
    /// failure, nor off the wrist, as far as the back-off goes (the wrist
    /// it was on, if any, is the one taken off to charge), and its round
    /// ends with the charge (see [`Schedule::charger`], which this tells of
    /// the power).
    pub fn cut_short(&mut self, now: u32, led_seconds: u32) {
        debug_assert!(self.as_of() <= now, "cut short at {now}: {self:?}");
        self.refill(now);
        self.tokens = self
            .tokens
            .saturating_sub(led_seconds.min(u32::from(u16::MAX)) as u16);
        let _ = self.charger(now, true);
    }
}

// ==============================================================================
// Running pace
// ==============================================================================

/// The steps of the last minute, for telling a run (see [`RUN_STEPS`]):
/// six buckets of ten seconds, the oldest first, and the one being
/// filled. `activity` holds it, and tells it every poll's steps.
///
/// Buckets rather than the 30 polls themselves, for the RAM (8 bytes
/// where those would be 30, in a task's static future): the minute
/// judged then ends at the last ten seconds' boundary rather than now,
/// which a pace that has to hold for most of a minute doesn't notice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pace {
    /// Steps in each of the last six whole buckets.
    buckets: [u8; PACE_BUCKETS],
    /// Steps so far in the bucket being filled, and its polls.
    filling: u8,
    polls: u8,
}

// A bucket's steps fit its byte.
const _: () = assert!(PACE_BUCKET_POLLS as u32 * PACE_POLL_MOST as u32 <= u8::MAX as u32);
// A minute at the fastest pace counted is a run, or none ever would be.
const _: () = assert!(
    PACE_BUCKETS as u32 * PACE_BUCKET_POLLS as u32 * PACE_POLL_MOST as u32 >= RUN_STEPS as u32
);

impl Pace {
    pub const fn new() -> Self {
        Self {
            buckets: [0; PACE_BUCKETS],
            filling: 0,
            polls: 0,
        }
    }

    /// Counts a poll's `steps`. If that poll ends a bucket and the minute
    /// up to it was at running pace, returns that minute's steps
    /// ([`RUN_STEPS`] or more): once every ten seconds for as long as the
    /// pace holds.
    pub fn poll(&mut self, steps: u32) -> Option<u16> {
        self.filling += steps.min(u32::from(PACE_POLL_MOST)) as u8;
        self.polls += 1;
        if self.polls < PACE_BUCKET_POLLS {
            return None;
        }
        self.buckets.rotate_left(1);
        self.buckets[PACE_BUCKETS - 1] = self.filling;
        (self.filling, self.polls) = (0, 0);
        let minute = self.buckets.iter().map(|&steps| u16::from(steps)).sum();
        (minute >= RUN_STEPS).then_some(minute)
    }
}

// ==============================================================================
// In step with the phone's buckets
// ==============================================================================

/// The first time from `earliest` on (seconds since boot) that falls in a
/// bucket's slot, the [`BUCKET_SLOT_FOR`] seconds from [`BUCKET_SLOT`] into
/// it, given that a bucket starts at `bucket` (any one of them: only its
/// remainder by [`BUCKET`] matters): when an asleep session should start.
///
/// Why: the heart rate reaches Gadgetbridge, and Health Connect through
/// it, as one sample per UTC-aligned 5-minute bucket, the bucket's latest
/// reading stamped at the bucket's last second (see `gb_buckets`, which
/// says why it must be so). A session every 5 minutes *after the last one
/// ended* drifts through the buckets ~11 s a time, so its readings were
/// stamped anything up to 5 minutes late: on the sealed watch (346
/// points, 2026-11-13 to 16), a median 130 s after the reading, over two
/// minutes for 53% of them. Against a Garmin that alone took the mean
/// error from 2.5 BPM at the reading's own time to 3.3 at its stamp, and
/// doubled the points more than 8 BPM off (15 to 30). And every 27th
/// bucket or so got no reading at all, as the drift stepped over it.
///
/// Started as a bucket's last minute begins (and [`MINUTE_CLEAR`], to
/// keep clear of the minute's sleep revision), a session that reads in its
/// usual ~11 s is stamped ~45 s after the reading, one that takes its
/// full 30 s still lands in its bucket, and so does one that had to wait
/// up to [`BUCKET_SLOT_FOR`] for a calm wrist first (asleep, 94% of polls
/// already end a calm run). Each bucket gets one session, where it got
/// 0.96: no reading is lost to this, and ~3% more LED is spent asleep.
///
/// A slot rather than an instant, so that a session free to start a few
/// seconds into one (the last ran late, and [`MIN_INTERVAL`] has only now
/// passed) starts then, rather than wait out a whole bucket more.
///
/// Asleep only. Awake, a due session waits up to two minutes for a calm
/// wrist (a median 40 s at a desk), which is more than the minute aimed
/// for, and holding a session back for a slot would make the gaps longer
/// that the overdue retries exist to shorten (see [`OVERDUE_RETRY`]). The
/// stamp matters most where the heart rate moves, which is awake, so:
///
/// TODO: awake too, where it's cheap: a session at rest, 10 or 20 minutes
/// after the last, could come a minute or two sooner to land in a slot.
pub fn in_phase(earliest: u32, bucket: u32) -> u32 {
    // How far into its bucket `earliest` is.
    let into = (earliest % BUCKET + BUCKET - bucket % BUCKET) % BUCKET;
    if (BUCKET_SLOT..BUCKET_SLOT + BUCKET_SLOT_FOR).contains(&into) {
        earliest
    } else {
        earliest.saturating_add((BUCKET_SLOT + BUCKET - into) % BUCKET)
    }
}

/// Whether the accelerometer's polls since the last session say the wrist
/// moved in a way that may be activity starting.
fn moved(active_polls: u8, asleep: bool) -> bool {
    // Asleep, movement is turning over. Waking up is recognised by the
    // sleep classifier within minutes (at once on walking), after which
    // movement counts again.
    !asleep && active_polls >= MOVED_POLLS
}

/// Whether a session that ran out of time without a reading found the
/// wrist calm (see [`Outcome::CalmNoReading`]): busy (above `heart::CALM`)
/// at no more than a quarter of its level checks. A few busy seconds are
/// a twitch, or turning over; more, and it's a wrist that won't keep still,
/// which the usual back-off is for.
///
/// (Up to 0.11.3-rc.2 it also decided whether a session that ran out of
/// time might go on with a brighter LED: see [`bright_start`].)
pub fn calm_throughout(busy: u8, checks: u8) -> bool {
    u16::from(busy) * 4 <= u16::from(checks)
}

/// Level checks (one a second) after which an awake background session
/// with no sign of a pulse on a busy wrist ends (see [`hopeless`], and
/// "Giving up on a hopeless session" in the module docs): 19 s, by when
/// six windows have been judged.
pub const HOPELESS_CHECKS: u8 = 19;

/// Whether a session that has had no accepted or faint window by
/// [`HOPELESS_CHECKS`] should end there: if the wrist was busy (above
/// `heart::CALM`) at half its level checks or more. Such a session rarely
/// reads in the seconds it has left, and what it reads then is more often
/// wrong (see the module docs); a mostly calm wrist without a window yet
/// is a faint pulse instead, which more time (and the retry sooner that a
/// calm failure gets, see [`calm_throughout`]) may still find.
pub fn hopeless(busy: u8, checks: u8) -> bool {
    u16::from(busy) * 2 >= u16::from(checks)
}

// ==============================================================================
// A brighter LED (an experiment)
// ==============================================================================

/// The LED's current at each drive setting (`heart`'s PDRIVE 0..=3), in
/// tenths of a milliamp, from the HRS3300 datasheet: 12.5, 20, 30, 40 mA.
/// The light that comes back, and so the counts, scale with it (as far as
/// the datasheet goes).
pub const DRIVE_CURRENT: [u32; 4] = [125, 200, 300, 400];

/// The highest a bright start's peak may be expected to reach, in counts:
/// half the 14-bit ADC's range. The prediction scales the last second's
/// peak with the current, and the LED's light may not be quite linear in
/// it, while the level check steps back down at 90% of full scale; half
/// leaves the pulse and a shift of the sensor room before that.
pub const BRIGHT_PEAK_LIMIT: u32 = 1 << 13;

/// What `millis` of LED at `drive` cost the [`LED_BUDGET`], which counts
/// seconds at the lowest drive (12.5 mA), rounded up.
pub fn budget_seconds(drive: u8, millis: u32) -> u32 {
    // A PDRIVE setting, as `heart` always passes. The mask below keeps a
    // release build in the table, but would bill another drive's current.
    debug_assert!(drive <= 3, "drive {drive} isn't a setting");
    let weighted = u64::from(millis) * u64::from(DRIVE_CURRENT[usize::from(drive & 3)]);
    weighted.div_ceil(1000 * u64::from(DRIVE_CURRENT[0])) as u32
}

/// The drive an awake background session in the experiment's bright arm
/// should start at, rather than its level's `drive` (see [`Arm`]):
/// two settings up (30 mA from 12.5), or one if the `peak` expected at
/// `drive` (the last session's last second, scaled to this level) would
/// pass [`BRIGHT_PEAK_LIMIT`] at 30 mA, or none; and only if the
/// `budget` covers a whole session (`SESSION_RESERVE` seconds) at it.
///
/// The question: does more light lift a faint pulse out of the noise? A
/// still wrist at a desk, or lying awake, had a pulse of 2.9-5 counts on a
/// light level of 1,600-4,000 at 12.5 mA (2026-11-09), and the level
/// control never moves off its lowest drive there, as that only steps up
/// for a level under ~1,000. If the noise is the sensor's own (shot noise,
/// or the ADC's), 30 mA would raise the pulse 2.4× against noise that
/// grows only ~1.5×; if it's the light itself flickering, or the tendons
/// and fingers moving the sensor, it gains nothing.
///
/// From the start, not late: up to 0.11.3-rc.2 a session that ran out its
/// 30 s on a calm wrist, its last window faint or aperiodic, also went on
/// for up to two 15 s phases at a brighter drive (`brighter`). On the
/// sealed watch (2026-11-07 to 16) no reading followed such a phase, and
/// replayed, 1 of the 12 recorded read; the pulse over the light level
/// rose from 4.7‰ to 5.7‰ and the windows' quality not at all (0.21 to
/// 0.22). So the late phases are gone, and their LED time goes to
/// another try instead. The arms' own verdict so far is no better (bright
/// rounds read a busy wrist 22% of the time against 21%, and no more
/// accurately), but they stay for now:
///
/// TODO: decide the arms too. If bright starts are dropped, sessions are
/// 12.5 mA throughout, and [`budget_seconds`] is just seconds.
///
/// TODO: once the arms have answered that, start bright only when a
/// reading looks hard on a calm wrist (the last session failed, or read a
/// faint pulse, i.e. a small peak-to-mean against its DC), rather than
/// every other awake round: where a dim session reads easily, the light
/// only costs charge and risks saturating. Every other round for now, for
/// a quicker comparison (user, 2026-11-09).
pub fn bright_start(drive: u8, peak: u32, budget: u32) -> Option<u8> {
    step_up(drive, peak, |next| {
        budget >= budget_seconds(next, SESSION_RESERVE * 1000)
    })
}

/// Which LED a background session starts with: the experiment comparing a
/// brighter LED with the usual one where readings are hardest, at a desk.
///
/// Awake, *rounds* take turns: one starts at its level's drive (`Dim`,
/// 12.5 mA on a wrist), the next two drive settings up (`Bright`, 30 mA;
/// see [`bright_start`] for when it's 20 mA or the usual drive after all),
/// keeping the gain. Taking turns rather than all bright gives a field log
/// both, at the same desk on the same day, under the same rules, so it can
/// say whether more light reads more (and for what LED) instead of
/// comparing days whose wrists differ. If it does, half the desk rounds
/// have it meanwhile; if it doesn't, half pay for it.
///
/// A round is a reading's worth of tries: the background session the
/// schedule had due for its own reasons, and every one after it (retried,
/// overdue) until a reading, background or watched, ends it (see
/// [`Schedule::begin`]). Its first awake session chooses the
/// arm, and the rest keep it. Taking turns by session instead (0.10.0-rc.3)
/// handed each try's retry to the other arm, so whenever a round's first
/// try failed and its retry read, the next round's first try was on the
/// same arm as this one's: in a field log (2026-11-10), one arm got nearly
/// all the first tries, which come at the scheduled time and were often cut
/// short by movement, and the other the retries, which wait for a still
/// moment. By round, both arms get first tries and retries alike, and a
/// round's outcome (read or not, after how many tries and how much LED) is
/// what to compare.
///
/// Strict turns rather than a pseudo-random choice per round: nothing the
/// wrist does decides a round's parity (a round ends at a reading, not at
/// a time), so turns carry no bias, and they keep a short log's arms
/// even.
///
/// Asleep (`Asleep`), sessions stay at their level's drive, as night
/// readings come 88% of the time without it, and an asleep session doesn't
/// choose its round's arm (an awake one later in the round does). Watched
/// sessions stay there too, as they're not in the comparison.
///
/// The logging build makes something else of the arms, while it's
/// settling this: there a round's arm only says which drive a session
/// that started on a calm wrist has *first*, as it runs both (see
/// [`Pair`]), and every other session stays at its level's drive.
///
/// TODO: once field logs have judged it, make the winner the rule.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(target_os = "none", derive(defmt::Format))]
pub enum Arm {
    Asleep,
    Dim,
    Bright,
}

impl Schedule {
    /// Starts a background session (`asleep`, if the sleep classifier
    /// thinks so): its round, numbered from 1 since boot (wrapping), and
    /// its [`Arm`]. A round starts with the first session after a reading
    /// (or boot), and an awake round alternates its arm with the last
    /// awake one's, dim first.
    pub fn begin(&mut self, asleep: bool) -> (u16, Arm) {
        if !self.in_round {
            self.round = self.round.wrapping_add(1);
            self.in_round = true;
            self.armed = false;
        }
        if asleep {
            return (self.round, Arm::Asleep);
        }
        if !self.armed {
            self.bright = !self.bright;
            self.armed = true;
        }
        let arm = if self.bright { Arm::Bright } else { Arm::Dim };
        (self.round, arm)
    }
}

// ==============================================================================
// Both drives in one session (the experiment, paired; the logging build's)
// ==============================================================================
//
// Rounds taking turns couldn't settle the experiment: over 494 of them
// (2026-11-07 to 21) a bright round's first try read 55% of the time
// against a dim one's 49% (+6 points, 95% interval -3 to +15), and by the
// end of a round there was no difference at all. The arms compare
// different moments, and whether a wrist reads varies far more from one
// moment to the next (a still wrist's signal comes and goes over minutes)
// than any LED could change it, so a difference of that size would need
// ~1,100 rounds an arm, six weeks, while the bright arm costs ~5 mAh a
// day, a quarter of the LED's charge.
//
// The same moment at both drives needs far fewer. So, in the logging
// build, a session that starts awake on a calm wrist runs a *phase* at
// each drive, one after the other ([`PAIR_PHASE_CHECKS`] seconds each),
// and logs what each made of it by itself: the windows it judged, and
// whether they'd have made a reading under the usual rules had the
// session been that phase alone. Whatever the wrist was doing in those
// 26 s, both drives saw nearly the same of it, so the comparison is
// within the session (did one phase read where the other didn't?), and
// what the sessions differ in drops out. Which drive goes first takes
// turns by round, as the arms did and for the same reason (see [`Arm`]):
// the second phase has a wrist that has been still 13 s longer, and
// windows of its own, so order matters, and turns even it out.
//
// Only the logging build: the sealed watch runs it, and a build without
// a field log has nowhere to say what the phases found, so it would pay
// for the second phase (see below) and learn nothing. Other builds keep
// the rounds' arms as they were until this is decided.
//
// The reading mustn't pay for it:
//
// - Every rule that makes a reading applies as it always did, to the
//   session as a whole: a reading is published the moment the windows
//   agree, in either phase, or across both (the three accepted windows
//   that agree needn't be one phase's, as they needn't be one level's
//   when the level control steps mid-session).
// - A session that has read still runs both phases, which is what the
//   test costs (below); if both read, both are published as they come,
//   and the session's reading, for the schedule and the minute's history,
//   is the later one. That's what a session that goes on after a reading
//   has always done (someone looking at the clock face gets every one),
//   and neither drive has a better claim: against a Garmin, the arms'
//   readings were equally far off.
// - A session with no reading by the end of the second phase carries on
//   at that drive to its usual 30 s, as it would have.
//
// What a session loses is the windows that would have spanned the switch:
// samples at two drives aren't comparable, so the estimator starts over
// (its filters primed afresh, the LED's first conversion dropped, half a
// second of settling: see `ppg::WARMUP` and `SETTLE`), exactly as it does
// when the level control changes the gain, and the second phase's first
// window comes 8.5 s after the switch. Of the logs' sessions that started
// calm (435, 2026-11-16 to 21), 31% read within 13 s and 14% later, at
// 14-28 s; the second phase reads some of those, having 13-17 s of its
// own, but not the ones whose only clean stretch straddles the switch.
// The field log says how many: compare the paired sessions' readings with
// those 44% (`scripts/led-paired.py` does).
//
// What's kept of the experiment's safeguards: the bright drive is still
// [`bright_start`]'s, so 20 mA rather than 30 where 30 would be expected
// to pass [`BRIGHT_PEAK_LIMIT`] or the budget doesn't cover a whole
// session at it, and where even 20 mA wouldn't do, the session isn't
// paired at all, and runs at its level's drive. (A paired session costs
// at most 54 budget seconds, 13 s at 12.5 mA and 17 at 30, less than the
// 72 its budget must hold.) A phase that saturates, or whose level the
// level control changes, ends the pair there (`heart` says so in the
// log), and the session goes on as any other.
//
// What it replaces, in the logging build: the arms' own comparison. A
// session that isn't paired (a busy start) stays at its level's drive
// whichever arm its round is on, so nothing is brighter than 12.5 mA but
// a pair's bright phase.
//
// What it costs: the same sessions as the logs' (2026-11-16 to 21: 143
// awake background sessions a day, 91 of them from a calm start), run this
// way, spend ~5,530 budget seconds of LED a day where the arms spent
// ~4,260, 30% more, or ~1 mAh a day at the ~2.8 mA a session draws (every
// session at 12.5 mA would be ~2,820). A failing session costs what the
// arms' did between them (30 s, 13 of them at one drive and 17 at the
// other, where the arms alternated 30 s at each). The difference is the
// sessions that read within their first phase, 31% of the calm starts,
// which run ~26 s rather than ~11; busy starts no longer at 30 mA give a
// third of it back. It's a week or two's cost, not a standing one (see
// `scripts/led-paired.py` for how many sessions settle it).
//
// TODO: take this out again once the field log has answered it, with the
// arms, or with whichever of them lost.

/// Level checks (seconds) a paired session spends at each drive.
///
/// Three windows' worth: half a second of warming up and settling, the
/// first window 8 s later, and two more at 2 s each, 12.5 s in all. So
/// every way the windows have of agreeing can happen within a phase (two
/// in a row on a calm wrist, at 10.5 s; a strong pair; three that agree),
/// which is what makes "would this phase alone have read?" a fair
/// question, and 31% of the logs' calm sessions read within it (88% of
/// all readings come by 14 s). Longer phases don't fit: two of 15 s, a
/// fourth window each, would overrun a session's 30 s. (10 s each, as
/// first proposed, holds one window, which can never make a reading.)
#[cfg(any(feature = "field-log", not(target_os = "none")))]
pub const PAIR_PHASE_CHECKS: u8 = 13;

/// The two drives of a paired session, in the order it runs them: its
/// level's (12.5 mA on a wrist) and [`bright_start`]'s.
#[cfg(any(feature = "field-log", not(target_os = "none")))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pair {
    pub first: u8,
    pub second: u8,
}

/// What a paired session does at one of its level checks.
#[cfg(any(feature = "field-log", not(target_os = "none")))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PairStep {
    /// Carry on, within the first phase (1) or the second (2).
    Within(u8),
    /// The first phase is over: switch to the second's drive.
    Switch(u8),
    /// The second phase is over, and with it the pair.
    Over,
}

#[cfg(any(feature = "field-log", not(target_os = "none")))]
impl Pair {
    /// The pair for a background session on `arm` that started as
    /// `start`, at a level whose drive is `drive`, with `peak` and
    /// `budget` as for [`bright_start`]; or none, if the session isn't
    /// one to pair: asleep, started on a busy wrist (where little reads at
    /// any drive, and what moves the wrist changes within seconds, so the
    /// phases wouldn't have seen the same), or with no brighter drive to
    /// be had.
    ///
    /// The round's arm goes first: dim on a `Dim` round, bright on a
    /// `Bright` one.
    pub fn plan(arm: Arm, start: Start, drive: u8, peak: u32, budget: u32) -> Option<Self> {
        if start != Start::Calm {
            return None;
        }
        let bright = bright_start(drive, peak, budget)?;
        match arm {
            Arm::Asleep => None,
            Arm::Dim => Some(Self {
                first: drive,
                second: bright,
            }),
            Arm::Bright => Some(Self {
                first: bright,
                second: drive,
            }),
        }
    }

    /// What to do at the session's level check number `checks` (from 1),
    /// the phases being [`PAIR_PHASE_CHECKS`] each from the session's
    /// start.
    pub fn step(self, checks: u8) -> PairStep {
        if checks < PAIR_PHASE_CHECKS {
            PairStep::Within(1)
        } else if checks == PAIR_PHASE_CHECKS {
            PairStep::Switch(self.second)
        } else if checks < 2 * PAIR_PHASE_CHECKS {
            PairStep::Within(2)
        } else {
            PairStep::Over
        }
    }

    /// The most a paired session can cost the budget (see
    /// [`budget_seconds`]): a phase at the first drive, and the rest of
    /// `session` seconds at the second. (For the host tests, which check
    /// it against what [`bright_start`] asks of the budget.)
    #[cfg(not(target_os = "none"))]
    pub fn most(self, session: u32) -> u32 {
        let phase = u32::from(PAIR_PHASE_CHECKS);
        budget_seconds(self.first, phase * 1000)
            + budget_seconds(self.second, session.saturating_sub(phase) * 1000)
    }
}

// Both phases fit a session, with time to spare for the level checks
// running a little over a second each.
#[cfg(any(feature = "field-log", not(target_os = "none")))]
const _: () = assert!(2 * PAIR_PHASE_CHECKS as u32 + 2 <= SESSION_RESERVE);

/// The brightest drive up to two settings above `drive` at which `peak`,
/// scaled by the current, stays within [`BRIGHT_PEAK_LIMIT`], and that
/// `affordable` allows.
fn step_up(drive: u8, peak: u32, affordable: impl Fn(u8) -> bool) -> Option<u8> {
    // As in `budget_seconds`; and from 254 on, the range below overflows.
    debug_assert!(drive <= 3, "drive {drive} isn't a setting");
    let now = DRIVE_CURRENT[usize::from(drive & 3)];
    (drive + 1..=(drive + 2).min(3)).rev().find(|&next| {
        let current = DRIVE_CURRENT[usize::from(next)];
        let predicted = u64::from(peak) * u64::from(current) / u64::from(now);
        predicted <= u64::from(BRIGHT_PEAK_LIMIT) && affordable(next)
    })
}

/// Moves a resting estimate towards a resting reading: the running median
/// estimator (one step towards each reading), which needs one byte where a
/// window of readings would need dozens, and which a few readings taken
/// while still recovering from exercise barely move.
///
/// Asymmetric, though: up by 1 BPM a reading, but down by a quarter of the
/// gap. Readings well above rest are the common outlier (recovery after
/// activity, or the first reading after boot being taken mid-afternoon),
/// readings well below it are rare, and an estimate stuck too high would
/// hide exactly the elevated readings this is for. Too low, it only costs
/// some extra sessions, which [`LED_BUDGET`] bounds.
///
/// Elevated readings teach it too, a beat at a time. Leaving them out would
/// track recovery after exercise a little longer, but an estimate that
/// started out low (readings lying in bed before the sleep classifier
/// notices sleep, say) could then never climb back, and every ordinary
/// reading after would count as elevated. This way a reading
/// [`ELEVATED_BY`] + n over the estimate stops counting after about n
/// readings.
///
/// It starts from the mean of the first two resting readings that agree
/// (within [`SEED_AGREEMENT`]), not the first alone: starting from one
/// misreading low (a field log's desk afternoon had a 42 against a
/// Garmin's 67), it would take ~20 readings to climb back, all of them
/// counting as elevated meanwhile.
fn track_resting(estimate: &mut Resting, bpm: u8) {
    let Resting {
        bpm: current,
        candidate,
    } = estimate;
    if *current == 0 {
        if *candidate != 0 && candidate.abs_diff(bpm) <= SEED_AGREEMENT {
            *current = (u16::from(*candidate) + u16::from(bpm)).div_ceil(2) as u8;
        } else {
            *candidate = bpm;
        }
    } else if bpm > *current {
        *current += 1;
    } else if bpm < *current {
        *current -= (*current - bpm).div_ceil(4);
    }
}
