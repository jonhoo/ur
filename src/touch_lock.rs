//! Telling bedding (or a sleeve) from a finger by how long it rests on
//! the lit screen, and locking touch against it until the button says a
//! person is there.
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

/// How long nothing must have touched the screen for a lockout to end
/// by itself: 2 minutes.
///
/// A lockout is for while the bedding (or the sleeve) is at it: in the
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

    // Unused on the watch, which only asks what to make of each input:
    // for the tests and proofs.
    #[allow(dead_code)]
    pub fn locked(self) -> bool {
        self.locked
    }

    /// Locks touch at `now_ms`, with the hold that locked it still down;
    /// returns whether that's news (for the log, which says so once).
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
