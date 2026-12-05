//! Telling bedding (or a sleeve, or water) from a finger, by how long it
//! rests on the lit screen or by how it scatters touches as it wakes it,
//! and locking touch against it until the button says a person is there.
//!
//! A finger rarely rests still on the screen for seconds; fabric does.
//! And what fabric does next is as good as random: on the sealed watch
//! (0.12.2's field log, 11-29 and 11-30, both just past midnight, in
//! bed), a tap woke the screen, and what followed got to the alarms and
//! switched one on, twice:
//!
//! - a hold of 5767 ms on the alarm list's title, then one of 1389 ms on
//!   an alarm's row: its quick switch. It rang at 15:25.
//! - in that alarm's editor (opened by a tap), a hold of 4678 ms, then a
//!   tap on DONE, which switches the alarm on. It rang at 15:30.
//!
//! Each was a still hold of seconds, and then the touch that did the
//! harm. So once a long press on the lit screen has been held on for
//! [`STILL_HOLD_MS`] in all, the watch takes it for something lying on
//! the screen ([`Hold::rests`], [`due`]): the screen goes off, and no
//! touch does anything, not even waking it ([`Lockout`]), until the
//! button is pressed, or until nothing has touched the screen for
//! [`QUIET_MS`]. The press that ends it is a press like any other: from
//! a dark screen, it wakes it. So is the touch that comes after the
//! quiet.
//!
//! What it isn't:
//!
//! - A touch that moved before it could be a long press (a swipe on its
//!   way, a finger dragging the alarm editor's time, which may rest
//!   under the wheel for a while): that never becomes a long press (see
//!   `gesture`), so never one held on. A long press that drifts after
//!   it's been reported still counts: that touch is spent, and a
//!   duvet's contact drifts too.
//! - A hold something is using for as long as it lasts ([`Hold::in_use`]):
//!   a button grid's hold, which dims a light until the finger lifts.
//! - A hold with the screen off, or on a glance: those do nothing
//!   anyway (see `wake`), and a folded arm rests on a dark watch many
//!   times a day; locking there would have the wearer press the button
//!   after each.
//!
//! Not everything rests, though. Water running over the watch (washing
//! it, or one's hands), and fabric dragged across it, make a burst of
//! taps all over the screen within half a second or so, one of which
//! wakes it; the lock above then only comes if a drop happens to sit
//! still for 3 s with the screen lit. On the sealed watch (0.12.2's
//! field log), while it was washed on 12-04: 5 taps in 486 ms, 176 px
//! apart, the last waking the screen; a minute later 4 in 507 ms, 193 px
//! apart, waking it again, and the hold's lock 5 s after that. On 12-01,
//! 6 taps across the screen within a second woke it, the hold's lock
//! came 4 s later, and taps, long presses and a 5 s "swipe" went on for
//! two minutes. A finger tapping fast stays where it is. So a burst of
//! touches far apart that has the screen's wake among them locks touch
//! too ([`Burst`]), just as a hold does.
//!
//! And while a call or a ringing alarm has the screen, touches are let
//! through a lockout ([`Input::Touch`]'s `asked`), as the watch is
//! asking for one: a lockout begun at midnight mustn't leave the
//! morning's alarm with no snooze but the button, which stops it.
//!
//! Hardware-free, so it runs in host tests (`host-tests/touch_lock`).

/// How long a touch may be held still on the lit screen, from when it
/// started, before it's taken for something resting there: 3 s.
///
/// Above every hold the UI asks for: a long press is taken at 0.6 s
/// (`gesture::LONG_PRESS`: the alarm list's quick switch, Info's storage
/// mode, the hidden puzzle's restart, the clock face's tap-and-hold), and
/// buzzes then, so that the wearer knows to let go; only the button
/// grid's hold lasts (1.5 s to its long press, and on to its release),
/// and that one is exempt ([`Hold::in_use`]). In the field log above, the
/// longest still hold that looks meant (in the afternoon, in the alarm
/// editor, between two drags) was 1963 ms; its daytime holds of 2099 and
/// 2276 ms were at the screen's top edge, a cuff's.
///
/// Below the holds that came before the harm, 4678 and 5767 ms, by more
/// than a second: the UI loop's timer says when a hold is due, but
/// should that come late, its once-a-second tick asks too.
pub const STILL_HOLD_MS: u32 = 3_000;

/// `gesture::LONG_PRESS`, in milliseconds: when the UI first hears of a
/// touch held still, which is where it counts on from (see [`due`]).
/// (Not the constant itself: this module has no dependencies, so that
/// its tests and proofs build with none. `ui` checks the two agree.)
pub const LONG_PRESS_MS: u32 = 600;

/// How long after its long press was reported a hold is due (see
/// [`due`]): the rest of [`STILL_HOLD_MS`].
pub const AFTER_LONG_PRESS_MS: u32 = STILL_HOLD_MS - LONG_PRESS_MS;

/// A long press, as the UI has it while it may still be held on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hold {
    /// It began on the lit screen (not on a dark one, nor on a glance),
    /// and the screen is still lit.
    pub lit: bool,
    /// The finger, or whatever it is, is still down.
    pub finger_down: bool,
    /// Something lasts for as long as the hold does (a button grid's
    /// hold), or has the screen and wants a touch (a call, a ringing
    /// alarm, "find my watch", pairing, an update): a person is likely
    /// there, and putting the screen out would hide what they're at.
    pub in_use: bool,
}

impl Hold {
    /// Whether this is the kind of hold that may be something resting on
    /// the screen, should it last (see [`due`]).
    pub fn rests(self) -> bool {
        self.lit && self.finger_down && !self.in_use
    }
}

/// Whether a hold that [`Hold::rests`] has lasted long enough to lock
/// touch, `since_long_press_ms` after its long press was reported:
/// [`STILL_HOLD_MS`] from its start.
pub fn due(since_long_press_ms: u32) -> bool {
    since_long_press_ms >= AFTER_LONG_PRESS_MS
}

// ==============================================================================
// A scattered burst
// ==============================================================================

/// How many touches make a burst: 4.
///
/// What a wearer does in a hurry as the screen wakes is three touches at
/// most (the tap that wakes it, a swipe to a screen, a tap there), two
/// of them far apart. Every scattered burst the field logs have (see
/// [`BURST_SPREAD`]) had 4 touches or more.
pub const BURST_TOUCHES: usize = 4;

/// How many touches' starts are kept: 6, two more than make a burst.
///
/// A burst is as wide as all of its touches, and its wake may be its
/// last: of the 5 taps on 12-04 (see the module docs), the last 4 were
/// only 114 px apart, and the first made it 176. The longest scattered
/// burst in the field logs had 5 touches within [`BURST_MS`].
const BURST_KEPT: usize = BURST_TOUCHES + 2;

/// Within how long a burst's touches all start, first to last: 0.7 s.
///
/// The bursts that woke the sealed watch's screen (see [`BURST_SPREAD`])
/// had 4 touches start within 389 to 662 ms. Much longer, and a wearer
/// might make them: in those logs (11-27, 22:05 UTC), a tap that
/// woke the screen, a swipe up to the button grid, and a tap and a hold
/// there started within 749 ms, 222 px apart, and the hold pressed a
/// button. Whoever, or whatever, did that, it's left alone.
pub const BURST_MS: u32 = 700;

/// How far apart two of a burst's touches must start for it to be
/// scattered, in canvas pixels (a third of the panel's): 40, half the
/// screen's width, 120 px on the panel.
///
/// In the sealed watch's field logs (0.12.0 to 0.12.2, 11-23 to 12-04),
/// every [`BURST_TOUCHES`] touches in a row within [`BURST_MS`] are one
/// of two kinds, with nothing between them:
///
/// - On one spot: the wearer tapping fast, as many as 7 taps in 650 ms.
///   None wider than 28 px (one that ended in a swipe; the rest, within
///   22 px).
/// - All over the screen: water and fabric, 106 px wide or more. Those
///   that had the screen's wake among them were 149 to 262 px wide (the
///   two while the watch was washed, 176 and 193 px).
pub const BURST_SPREAD: i32 = 40;

/// The panel's pixels to a canvas pixel, for the log, which gives a
/// burst's width as the touch task's own lines give places.
const PANEL_PER_CANVAS: u32 = 3;

/// Where and when a touch started.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Start {
    /// In the touch task's milliseconds, which wrap (`gesture::Touch`'s
    /// `start_ms`): only differences count.
    at_ms: u32,
    /// In canvas pixels. A byte each, which the panel's 80 fit: static
    /// RAM has no room to spare.
    x: u8,
    y: u8,
    /// It woke the screen, from off or a glance.
    woke: bool,
}

/// What a scattered burst was, for the log.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Scattered {
    pub touches: u8,
    /// Between the two that started furthest apart, in the panel's
    /// pixels.
    pub spread_px: u16,
    /// From the first's start to the last's.
    pub span_ms: u16,
}

/// The last few touches' starts, and which of them woke the screen:
/// whether the latest of them are a burst no finger makes.
///
/// Only a burst with the screen's wake in it counts. In the dark,
/// scattered touches do nothing anyway (see `wake`), and a lockout there
/// would only have the wearer find touch dead. On a screen lit for a
/// while, a person is likely there.
// TODO: a scattered burst on a screen already lit locks nothing. The
// field logs have one such pair: 11-26 15:28 UTC, 261 and 278 px wide,
// each more than 3 s after a tap had woken the screen, the second's
// swipe going to the alarms. Whether a wearer ever makes such a burst
// on purpose (on the button grid, say) is what the logs would have to
// say before that locks too.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Burst {
    /// Oldest first; the last `len` of them are set.
    starts: [Start; BURST_KEPT],
    len: u8,
}

impl Burst {
    pub const fn new() -> Self {
        Self {
            starts: [Start {
                at_ms: 0,
                x: 0,
                y: 0,
                woke: false,
            }; BURST_KEPT],
            len: 0,
        }
    }

    /// A touch (a tap, a swipe, or a long press as it's reported; not a
    /// long press's release, nor a drag, which are the rest of a touch
    /// already counted) started at `start_ms`, at (`x`, `y`) in canvas
    /// pixels.
    pub fn touch(&mut self, start_ms: u32, x: i32, y: i32) {
        self.starts.rotate_left(1);
        self.starts[BURST_KEPT - 1] = Start {
            at_ms: start_ms,
            // Off the panel is as good as at its edge.
            x: x.clamp(0, i32::from(u8::MAX)) as u8,
            y: y.clamp(0, i32::from(u8::MAX)) as u8,
            woke: false,
        };
        self.len = self.len.saturating_add(1).min(BURST_KEPT as u8);
    }

    /// The last touch woke the screen, from off or a glance.
    pub fn woke(&mut self) {
        if self.len > 0 {
            self.starts[BURST_KEPT - 1].woke = true;
        }
    }

    /// Forgets every touch: the button was pressed (a person is there),
    /// or touch has locked.
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Whether the last touch is the latest of a scattered burst that
    /// woke the screen: [`BURST_TOUCHES`] or more in a row (of those
    /// kept) that started within [`BURST_MS`] before it did, one of them
    /// having woken the screen, and two of them [`BURST_SPREAD`] or more
    /// apart. Asked after each touch, so a burst is caught at its fourth
    /// touch, or at the first after that to wake the screen or to land
    /// far enough from another.
    pub fn scattered(&self) -> Option<Scattered> {
        let set = &self.starts[BURST_KEPT - usize::from(self.len)..];
        let last = set.last()?;
        // The burst: back from the last, for as long as they started
        // within its time. (Should two ever come out of order, their
        // wrapped difference is huge, and the burst starts after it.)
        let since = |start: &Start| last.at_ms.wrapping_sub(start.at_ms);
        let outside = set.iter().rposition(|start| since(start) > BURST_MS);
        let burst = &set[outside.map_or(0, |i| i + 1)..];
        if burst.len() < BURST_TOUCHES || !burst.iter().any(|start| start.woke) {
            return None;
        }
        // The widest pair, by its distance squared (at most 2 × 255²,
        // so nine times it, for the log, fits too).
        let mut widest = 0;
        for (i, a) in burst.iter().enumerate() {
            for b in &burst[i + 1..] {
                let dx = u32::from(a.x.abs_diff(b.x));
                let dy = u32::from(a.y.abs_diff(b.y));
                widest = widest.max(dx * dx + dy * dy);
            }
        }
        if widest < (BURST_SPREAD * BURST_SPREAD) as u32 {
            return None;
        }
        Some(Scattered {
            touches: burst.len() as u8,
            spread_px: (PANEL_PER_CANVAS * PANEL_PER_CANVAS * widest).isqrt() as u16,
            span_ms: since(&burst[0]) as u16,
        })
    }
}

// ==============================================================================
// The lockout
// ==============================================================================

/// How long nothing must have touched the screen for a lockout to end
/// by itself: 2 minutes.
///
/// A lockout is for while the bedding (or the sleeve, or the water) is
/// at it: in the
/// field log, a night's burst of contact came seconds apart (11-30: the
/// lockout's last touch lifted 21 s after it began, and nothing touched
/// the screen again that night). Once that's over, a lockout that lasts
/// only has the wearer, back at the watch minutes later, find touch dead
/// and need the button, not knowing why. Two minutes is well past the
/// gaps within a burst, and well before anyone comes back to the watch
/// on purpose. Fabric that stays on the screen keeps it locked: each of
/// its touches starts the quiet over (see [`Lockout::input`]).
pub const QUIET_MS: u64 = 2 * 60 * 1_000;

/// What the wearer did. Times are milliseconds on any one clock that
/// doesn't go back (the watch's uptime).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Input {
    Button,
    /// Any event of a touch: it started at `start_ms` (for a tap or a
    /// swipe, reported as it lifts, its press; for a long press's
    /// release, the press too), and it's `now_ms`. `asked`: a call or a
    /// ringing alarm has the screen, which a touch answers (see the
    /// module docs).
    Touch {
        asked: bool,
        start_ms: u64,
        now_ms: u64,
    },
}

/// What a lockout makes of an input.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// It does what it always does.
    Pass,
    /// The button, ending a lockout: it then does what it always does.
    Unlocked,
    /// A touch that began [`QUIET_MS`] or more after the last one ended,
    /// ending a lockout: it then does what it always does.
    Lapsed,
    /// A touch during a lockout: it does nothing at all.
    Ignored,
}

/// Whether touch is locked, and since when nothing has touched the
/// screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Lockout {
    locked: bool,
    /// When the last touch the lockout heard of was still down (or the
    /// lockout began): where [`QUIET_MS`] counts from.
    touched_ms: u64,
}

impl Lockout {
    pub const fn new() -> Self {
        Self {
            locked: false,
            touched_ms: 0,
        }
    }

    pub fn locked(self) -> bool {
        self.locked
    }

    /// Locks touch at `now_ms`, with the hold that locked it still down
    /// (or the last of a scattered burst just reported); returns whether
    /// that's news (for the log, which says so once).
    pub fn lock(&mut self, now_ms: u64) -> bool {
        // A new lockout's quiet counts from now; one already on keeps
        // the latest it has heard of.
        self.touched_ms = if self.locked {
            self.touched_ms.max(now_ms)
        } else {
            now_ms
        };
        !core::mem::replace(&mut self.locked, true)
    }

    /// What to make of `input`. The button ends a lockout, and so does a
    /// touch that began [`QUIET_MS`] after the last ended. Any other
    /// touch is ignored, and starts the quiet over from when it ends (or
    /// from now, if it's still down: a long press's release will say
    /// when it ended). A release, of a hold that began during the
    /// lockout, never ends it however long the hold was: its touch began
    /// before the quiet could.
    pub fn input(&mut self, input: Input) -> Verdict {
        match input {
            Input::Button if core::mem::take(&mut self.locked) => Verdict::Unlocked,
            Input::Touch {
                asked,
                start_ms,
                now_ms,
            } if self.locked => {
                let quiet = start_ms.saturating_sub(self.touched_ms) >= QUIET_MS;
                self.touched_ms = self.touched_ms.max(now_ms);
                if quiet {
                    self.locked = false;
                    Verdict::Lapsed
                } else if asked {
                    Verdict::Pass
                } else {
                    Verdict::Ignored
                }
            }
            Input::Button | Input::Touch { .. } => Verdict::Pass,
        }
    }
}
