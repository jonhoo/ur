//! A trial of how the heart rate sensor's LED is timed: which of a few
//! timings each session measures with, drawn at random.
//!
//! The LED is about half of what the watch draws (docs/power-plan.md,
//! "The LED's on-time"), and it's lit only while the sensor converts. So
//! what it costs is the conversion's share of the sample period, and the
//! HRS3300 has just two ways to change that: a longer wait between
//! conversions, which slows the sample rate, and a shorter conversion,
//! which gathers less light for each sample. Each [`Arm`] is one
//! combination. What a slower rate or less light does to how often a
//! wrist reads, recorded sessions can only partly say (they were all
//! made at arm A; host-tests/ppg replays them thinned out), and what
//! each arm really draws, only a battery can.
//!
//! So a logging build draws an arm for every session, and its field log
//! is the experiment. What the firmware owes whoever analyses it:
//!
//! - **Every session takes part**: the schedule's own, awake and
//!   asleep, a look at the clock face, and each on-period of an effort.
//!   A kind of session left on arm A would be one the trial could never
//!   say anything about.
//! - **A draw depends on nothing** but the boot's seed and how many
//!   sessions came before it ([`drawn`]): not on how the last session
//!   went, the time of day, or which try of a round this is. That is
//!   what lets arms be compared session by session.
//! - **An effort's on-periods are dealt, not drawn** ([`dealt`]): an
//!   effort has only a handful, so each run of five holds every arm in
//!   its share, in an order as random as the draws.
//! - **A reading is sometimes read again** at arm A's timing
//!   ([`Session::reread`]), which is the only reference a watch has for
//!   whether an arm read the right pulse.
//! - **A boot starts afresh**, with a new seed and its count at zero.
//! - **An arm can be dropped from the watch** ([`Live`]), since whoever
//!   reads the log may be nowhere near a build of the firmware.
//!
//! The plain build measures with arm A alone: it logs nothing to compare
//! arms by, so a trial in it would only cost its wearer readings.
//!
//! Like `heart_schedule`, the draws are pure: `heart` supplies the seed
//! and the counts, and the host tests (host-tests/heart_schedule) drive
//! them. What the settings screen and `heart` tell each other of the
//! trial is at the end.

use core::sync::atomic::{AtomicU8, AtomicU32, Ordering};

/// One way to time the sensor: how long a conversion takes, which is how
/// long the LED is lit for a sample, and the wait before the next. All
/// at the lowest drive, 12.5 mA.
///
/// To add one: a variant here with its timing, its place in [`ARMS`]
/// and its share in [`Live::shares`], its `heart::Timing` (with a
/// `ppg::Rate`, which must pass the bench in host-tests/ppg), and its
/// place on the `power:` line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(target_os = "none", derive(defmt::Format))]
pub enum Arm {
    /// The control, and what every build ran up to 0.12.3-rc.3: 14 bits
    /// (25 ms) every 37.5 ms. Lit 2/3 of the time.
    A,
    /// 14 bits every 75 ms: every other sample of A's. Lit 1/3 of the
    /// time, half of A's.
    B,
    /// 13 bits (12.5 ms) every 62.5 ms: half the light in each sample,
    /// so half the counts. Lit 1/5 of the time, 3/10 of A's.
    E,
}

impl Arm {
    /// A conversion's length and the wait after it, in microseconds:
    /// nominal, as the datasheet has them (a dev kit's oscillator ran
    /// 1.4% fast).
    pub const fn timing_us(self) -> (u32, u32) {
        match self {
            Self::A => (25_000, 12_500),
            Self::B => (25_000, 50_000),
            Self::E => (12_500, 50_000),
        }
    }

    /// The time from one sample to the next, in microseconds.
    pub const fn period_us(self) -> u32 {
        let (conversion, wait) = self.timing_us();
        conversion + wait
    }

    /// How long the LED was lit for `conversions` samples, in
    /// milliseconds: a conversion's length each, and none of the wait,
    /// through which it's dark. (A dev kit's battery sags in proportion
    /// to exactly this.) Saturating, though a session of 2^32 ms is 49
    /// days long.
    pub const fn lit_ms(self, conversions: u32) -> u32 {
        let (conversion, _) = self.timing_us();
        let lit = conversions as u64 * conversion as u64 / 1000;
        if lit > u32::MAX as u64 {
            u32::MAX
        } else {
            lit as u32
        }
    }

    /// The arm's name in the log.
    pub const fn letter(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::E => "E",
        }
    }
}

/// Which arms sessions are still drawn from: all three, or without one
/// or both of the two on trial. The settings' ARMS, for dropping an arm
/// that the log shows reading wrongly or too rarely without a new build.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[cfg_attr(target_os = "none", derive(defmt::Format))]
pub enum Live {
    #[default]
    All,
    /// B dropped.
    NoB,
    /// E dropped.
    NoE,
    /// Both dropped: the trial is over, and every session is the
    /// control's.
    OnlyA,
}

/// What the shares are parts of.
pub const PARTS: u32 = 20;

impl Live {
    /// Each arm's share of the sessions, in [`PARTS`], in the order A, B,
    /// E. With every arm in, 40%, 20% and 40%: B's samples are every
    /// other one of A's, so A's own sessions already say most of what
    /// B's would, and E, with half the light a sample, is the one only a
    /// wrist can judge. A dropped arm's share goes half to the control
    /// and half to the arm that's left.
    pub const fn shares(self) -> [u32; 3] {
        match self {
            Self::All => [8, 4, 8],
            Self::NoB => [10, 0, 10],
            Self::NoE => [12, 8, 0],
            Self::OnlyA => [PARTS, 0, 0],
        }
    }

    /// The arms an effort's on-periods are dealt from, a run at a time
    /// (see [`dealt`]): the shares, in the fewest on-periods that hold
    /// them.
    pub const fn hand(self) -> &'static [Arm] {
        match self {
            Self::All => &[Arm::A, Arm::A, Arm::B, Arm::E, Arm::E],
            Self::NoB => &[Arm::A, Arm::E],
            Self::NoE => &[Arm::A, Arm::A, Arm::A, Arm::B, Arm::B],
            Self::OnlyA => &[Arm::A],
        }
    }

    /// Whether `arm` is still drawn.
    pub const fn has(self, arm: Arm) -> bool {
        self.shares()[arm as usize] > 0
    }

    /// As the settings and the log show it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::All => "A B E",
            Self::NoB => "A E",
            Self::NoE => "A B",
            Self::OnlyA => "A",
        }
    }

    /// What a tap on ARMS makes it: each arm dropped in turn, then both,
    /// then all back, so that a tap too many can be undone.
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::NoB,
            Self::NoB => Self::NoE,
            Self::NoE => Self::OnlyA,
            Self::OnlyA => Self::All,
        }
    }

    pub const fn to_byte(self) -> u8 {
        self as u8
    }

    /// As stored; anything else, as nothing stored: every arm.
    pub const fn from_byte(byte: u8) -> Self {
        match byte {
            1 => Self::NoB,
            2 => Self::NoE,
            3 => Self::OnlyA,
            _ => Self::All,
        }
    }
}

const _: () = {
    // Every setting's shares are whole, the control always has one, and
    // an effort's hand holds each arm in exactly its share.
    let mut live = Live::All;
    loop {
        let shares = live.shares();
        assert!(shares[0] > 0 && shares[0] + shares[1] + shares[2] == PARTS);
        let hand = live.hand();
        let (mut held, mut i) = ([0u32; 3], 0);
        while i < hand.len() {
            held[hand[i] as usize] += 1;
            i += 1;
        }
        let mut arm = 0;
        while arm < 3 {
            assert!(held[arm] * PARTS == shares[arm] * hand.len() as u32);
            arm += 1;
        }
        live = live.next();
        if matches!(live, Live::All) {
            break;
        }
    }
};

/// The arms, in the order of their shares and of everything else that's
/// per arm.
pub const ARMS: [Arm; 3] = [Arm::A, Arm::B, Arm::E];

/// One in this many readings is read again (see [`Session::reread`]).
pub const REREAD_ONE_IN: u32 = 3;

/// What was drawn for one session.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Session {
    pub arm: Arm,
    /// Whether to read the pulse again, at arm A's timing, straight
    /// after the session's reading (if it has one): a third of every
    /// arm's are, drawn apart from the arm. A slower arm's likeliest
    /// mistake is half or twice the pulse, which looks like any other
    /// reading, and nothing else on the wrist can say which it was. The
    /// control's own second readings say how far apart two honest ones
    /// are. And since the control only keeps sampling for its second
    /// reading, its samples through it are also what arm B would have
    /// had (every other one), past where the control read.
    pub reread: bool,
}

/// SplitMix64's (Steele, Lea and Flood, 2014) `n`th output after `seed`,
/// read at its place rather than stepped: the seed advanced by the
/// golden ratio's odd constant for each, then mixed. Its outputs pass
/// for independent and uniform, which is all a trial needs.
const fn mix(seed: u64, n: u64) -> u64 {
    let mut z = seed.wrapping_add((n.wrapping_add(1)).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The draw for session number `session` (from 0, since boot), given the
/// boot's `seed` and the arms still `live`.
///
/// The top half of one of SplitMix64's outputs picks the arm, by its
/// share, and the bottom half whether to read again, so the two are
/// independent as well.
///
/// Not the hardware generator itself for each session: the Bluetooth
/// controller owns it from boot on. It's asked once before that, for
/// the seed.
pub fn drawn(seed: u64, session: u32, live: Live) -> Session {
    let z = mix(seed, u64::from(session));
    // A part in `0..PARTS`, as evenly as 32 bits divide by it (to one in
    // 2^32 / 20), and the arm whose share it falls in.
    let mut part = (((z >> 32) * u64::from(PARTS)) >> 32) as u32;
    let mut arm = Arm::A;
    for (candidate, share) in ARMS.into_iter().zip(live.shares()) {
        if part < share {
            arm = candidate;
            break;
        }
        part -= share;
    }
    Session {
        arm,
        reread: (z as u32).is_multiple_of(REREAD_ONE_IN),
    }
}

/// The arm of an effort's `period`th on-period (from 0), and its place
/// in its run: `(arm, place, of)`.
///
/// An effort has four to nine on-periods, too few for independent draws
/// to give every arm its share, so each run of them is `live`'s hand
/// ([`Live::hand`]), shuffled: by Fisher and Yates' shuffle, from a
/// generator seeded by the boot's seed, which effort this is (`effort`,
/// the uptime it began at), and which run of it. What an on-period is
/// dealt still depends on nothing that happened in the effort.
pub fn dealt(seed: u64, effort: u32, period: u32, live: Live) -> (Arm, u8, u8) {
    let hand = live.hand();
    let of = hand.len() as u32;
    let (run, place) = (period / of, period % of);
    // A generator of this run's own. The effort's start and the run's
    // number are mixed into the seed first, so that a run isn't another
    // session's draw read at another place.
    let seed = mix(
        seed ^ 0x6566_666F_7274,
        (u64::from(effort) << 32) | u64::from(run),
    );
    let mut order = [0u8; 5];
    for (i, slot) in order.iter_mut().enumerate() {
        *slot = i as u8;
    }
    for i in (1..hand.len()).rev() {
        let j = ((mix(seed, i as u64) >> 32) * (i as u64 + 1)) >> 32;
        order.swap(i, j as usize);
    }
    (
        hand[usize::from(order[place as usize])],
        place as u8 + 1,
        of as u8,
    )
}

const _: () = assert!(Live::All.hand().len() <= 5 && Live::NoE.hand().len() <= 5);

/// A name for the boot, for telling one boot's sessions from another's
/// where two fetches of the log overlap: 16 bits of its seed, mixed, so
/// that it says nothing of the draws.
pub const fn boot_tag(seed: u64) -> u16 {
    mix(seed ^ 0x626F_6F74, 0) as u16
}

// ==============================================================================
// Between the settings screen and `heart`
// ==============================================================================

/// The settings' ARMS, as a [`Live`]'s byte: set by the UI loop, from
/// storage at boot and at each tap, and read by `heart` as each session
/// starts.
static LIVE: AtomicU8 = AtomicU8::new(0);

/// The arms sessions are drawn from, as the settings have them.
pub fn live() -> Live {
    Live::from_byte(LIVE.load(Ordering::Relaxed))
}

/// Tells `heart` the settings' ARMS.
pub fn set_live(live: Live) {
    LIVE.store(live.to_byte(), Ordering::Relaxed);
}

/// How long a bout's recording lasts, in seconds (see [`start_bout`]).
pub const BOUT_SECS: u32 = 180;

/// The uptime (seconds) at which the bout under way ends, or 0, and how
/// many bouts this boot has started.
static BOUT_UNTIL: AtomicU32 = AtomicU32::new(0);
static BOUTS: AtomicU32 = AtomicU32::new(0);

/// Starts a bout, at uptime `now` (seconds): the settings' BOUT, tapped
/// straight after exertion, when the pulse is as fast as the wearer's
/// gets. For [`BOUT_SECS`] the sensor stays on, at one arm, and logs its
/// samples, with nothing drawn and no second reading: a fast pulse is
/// where a slower arm would misread, and an ordinary day has almost
/// none. The caller wakes `heart`.
pub fn start_bout(now: u32) {
    BOUTS.fetch_add(1, Ordering::Relaxed);
    BOUT_UNTIL.store(now.saturating_add(BOUT_SECS).max(1), Ordering::Relaxed);
}

/// Ends the bout under way, if there is one.
pub fn stop_bout() {
    BOUT_UNTIL.store(0, Ordering::Relaxed);
}

/// The bout under way at uptime `now`, if there is one: which of the
/// boot's it is (from 1), its arm, and the seconds left of it.
///
/// Bouts take turns at the arms: the control first, whose recording is
/// also arm B's (every other sample), then E, which no other arm's
/// samples can stand in for; the control alone once E is dropped.
pub fn bout(now: u32) -> Option<(u32, Arm, u32)> {
    let until = BOUT_UNTIL.load(Ordering::Relaxed);
    let left = until.checked_sub(now).filter(|&left| left > 0)?;
    let number = BOUTS.load(Ordering::Relaxed);
    let arm = if number.is_multiple_of(2) && live().has(Arm::E) {
        Arm::E
    } else {
        Arm::A
    };
    Some((number, arm, left))
}
