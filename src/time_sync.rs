//! Whether to believe a time the phone sends: [`crate::clock`]'s rule for
//! a message that may have arrived late.
//!
//! # A time is as old as its connection
//!
//! Gadgetbridge reads the phone's clock when it *queues* a time message,
//! not when the message goes out (`transmitTime` in
//! `BangleJSDeviceSupport.java` calls `System.currentTimeMillis()` as it
//! builds the transaction). On connecting it queues one as soon as it has
//! found our services (`initializeDevice`), and the message then waits
//! for the link to be encrypted, the notifications to be subscribed to
//! and the MTU to be exchanged, and is itself several writes. On a good
//! link that's 2 s; on a poor one, where every step is retried, it was up
//! to 20 s in the field. The message carries no send time, and nothing
//! tells the watch how long it waited.
//!
//! So a clock set to every message as it came was set back by however
//! long that one took, and forward again by the next quick one. The
//! sealed watch's log of 2026-12-06 to 12-09 (0.12.3-rc.1) has 77 syncs.
//! Over the 74 that came first on their connection, the message's time
//! less the uptime *at the connect* stayed within 3 s of where the
//! crystal's drift (2 s over the three days) put it, while the time less
//! the uptime it arrived at varied by 18 s:
//!
//! ```text
//! uptime      connected for   clock: was off by
//! 61165.336        4.5 s          0 s
//! 61263.175       18.3 s         13 s   (set back)
//! 61377.397        8.8 s        -10 s
//! 61492.738        3.4 s         -6 s
//! 61645.519       16.1 s         12 s   (set back)
//! 61727.919        1.7 s        -15 s
//! ```
//!
//! 13 of the 77 set the clock back by 2 s or more, by up to 16 s, and the
//! logs since 2026-11-25 have the same: 20.3 s is the longest any first
//! message took. A step back across a minute's end also had `snapshot`
//! retire a checkpoint "from after now".
//!
//! # The rule
//!
//! What a message says for certain is that the phone's clock read its
//! time at some point since the link came up: the true time is between
//! the message's and that plus the connection's age. So ([`judge`]):
//!
//! - A clock *behind* the message is wrong, and takes its time. Lateness
//!   can't fake this: a late message only ever reads early.
//! - A clock ahead of it by no more than the connection's age (and
//!   [`MAX_LATE_S`]) may well be right, and is kept. Its offset from UTC
//!   is the phone's all the same: lateness doesn't change a time zone.
//! - A clock ahead by more than that is wrong (the phone's clock was set
//!   back, or ours ran fast), and takes the message's time.
//! - Without a time yet, any message is taken: the first after a boot.
//!
//! The clock thus settles on the promptest message it has had, and moves
//! forward as its crystal loses time. Replayed over the log above, the
//! rule takes 2 of the 77 messages (the first after the update's reset,
//! which left the clock 34 s behind, and one a second ahead of the clock)
//! and keeps the clock for the other 75.
//!
//! Y-Statement: for a clock set by messages of unknown age, facing a
//! link that delays them by up to 20 s, we decided to bound each
//! message's age by its connection's and keep a clock that agrees within
//! that, and against refusing every small step back, to stop the clock
//! moving back and forth while a clock that runs fast is still put right
//! within seconds, accepting that the watch can stay ahead of the phone
//! by as long as its quickest sync took (2 s or so), and that a phone
//! clock set back by under [`MAX_LATE_S`] mid-connection only reaches the
//! watch when it next connects.
//!
//! Why not just ignore a step back smaller than, say, 30 s? Because
//! nothing then tells a late message from a crystal that runs fast: such
//! a watch would gain its 2 s a day for a fortnight, each sync's small
//! step back refused, and then lose the 30 s at once. The connection's
//! age is what the late message can't exceed, and on a good link it's
//! 2 s, so a fast clock is put right as soon as it's that far out.
//!
//! Why not add the connection's age to the message's time? It's the most
//! the message can be late, not how late it is: Gadgetbridge takes a
//! second or two (it varies) to find our services before it reads its
//! clock, so that would set the clock ahead, and differently every time.
//!
//! TODO: a message that isn't the first on its connection (Gadgetbridge
//! sends one when the phone's clock or zone is set) was read off the
//! phone's clock just before it came, and could be held to a few seconds
//! rather than [`MAX_LATE_S`]. Left out, since the phone's clock is
//! rarely set back by seconds, and the next connect puts it right.

/// The longest a time message is taken to have been on its way, however
/// old its connection: half as long again as the worst a poor link
/// managed before the first message (20.3 s, in the field logs of
/// 2026-11-25 to 12-09: some 300 syncs), and well under any change of
/// the phone's clock worth a step back at once (a wearer setting it, by
/// minutes or hours).
///
/// It decides for connections older than itself: a message that isn't the
/// first on its connection (see the module docs' TODO), or a first one
/// slower than any seen. Too low, and such a late first message sets the
/// clock back as every late one used to; too high, and a phone's clock
/// set back by less mid-connection waits for the next connect.
pub const MAX_LATE_S: u64 = 30;

/// How far apart two clocks that agree can read in whole seconds: the
/// message's time is cut to a second by the phone, and ours by us (and
/// the connection's age is counted from just after the link came up).
const ROUNDING_S: u64 = 1;

/// What to do with a time from the phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Set the clock to the message's time.
    Take,
    /// Keep the clock's time, which is this many seconds ahead of the
    /// message's (and take the message's UTC offset).
    Keep { ahead_s: u64 },
}

/// Whether a clock reading `clock` (UTC seconds; `None` if it has no time
/// yet) should take the time `phone` of a message that arrived
/// `connected_s` seconds after its connection began. See the module docs
/// for the rule.
pub fn judge(clock: Option<i64>, phone: i64, connected_s: u64) -> Verdict {
    let Some(clock) = clock else {
        return Verdict::Take;
    };
    // Behind the phone (or so far from it that the difference doesn't fit,
    // which no two times `gb::parse_set_time` believes are): wrong.
    let Some(ahead_s) = clock
        .checked_sub(phone)
        .and_then(|ahead| u64::try_from(ahead).ok())
    else {
        return Verdict::Take;
    };
    if ahead_s <= connected_s.min(MAX_LATE_S) + ROUNDING_S {
        Verdict::Keep { ahead_s }
    } else {
        Verdict::Take
    }
}
