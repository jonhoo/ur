//! What a notification feels like: the Morse code of who it's from.
//!
//! A notification buzzes the Morse code of up to two symbols: the first
//! letter or digit of the app's name, then that of who it's from (see
//! [`Initials::of`]). So `Signal` from `Alice` is `S A`: `... .-`. With
//! the code learnt, the wrist says roughly what came in without a look
//! at the screen.
//!
//! Before the code comes a cue: a faint tick, then a pause
//! ([`CUE_GAP_MS`]), so the wearer is attending by the time the first
//! mark plays, rather than working out from its middle that something
//! started.
//!
//! One that repeats (the same app and sender again within
//! [`REPEAT_WINDOW_S`] of its code, see [`Recent`]) is only that faint
//! tick, with nothing after it: a conversation's every message needn't
//! spell itself out.
//!
//! All of it is off unless the wearer turns it on: [`Setting`] is off
//! (the plain short buzz for every notification, and no cue), or one of
//! two paces for the code (see [`Pace`]): one to learn it at, from
//! what's been measured of reading Morse code by touch, and a brisk one
//! for a wearer who knows their letters by feel.
//!
//! Privacy: a symbol of the sender's is a letter of a contact's name.
//! Nothing here is logged or kept in flash, and callers must not log
//! which symbols played (how many is fine). [`Recent`] keeps a hash of
//! the app and sender in RAM, and nothing else of them.
//!
//! Hardware-free, for the host tests in `host-tests/morse`.

// ==============================================================================
// Timings
// ==============================================================================
//
// Morse's own proportions are dot 1, dash 3, the gap inside a symbol 1,
// and the gap between symbols 3; its pace is the dot's length, in words
// per minute (wpm) 1200 over the dot's milliseconds.
//
// There are two paces, as nobody reads the code at one speed for life.
// The first timings (dot 40, dash 120, gap 60, between symbols 260:
// 30 wpm) were tuned to be short, delicate and rapid, and felt pleasant
// in a session on a dev kit (2026-11-30). In wear, on the wrist of
// someone new to Morse (2026-12-01), they were too fast to tell the
// pattern at all, and the code was under way before it had their
// attention. So there's a pace to learn at (`Pace::LEARN`), a brisker
// one that what's been measured still supports (`Pace::TRAINED`), and
// a cue before the code at either (`CUE_GAP_MS`).
//
// Both add 20 ms to the pause between marks for the motor: an eccentric
// mass, which coasts for tens of milliseconds after it's switched off
// and takes as long to spin up again (see `motor`), so a pause feels
// shorter than it is. The studies' actuators had no such lag: the
// extra is so that Morse's one-dot pause is what's felt, not what's
// timed.

/// How fast a code plays: the lengths of its marks and of the pauses
/// between them, in ms. The cue before it is the same at any pace (see
/// [`CUE_GAP_MS`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pace {
    /// How long the motor is on for a dot. More than [`TICK_MS`]: a dot
    /// has to be counted, not just noticed.
    pub dot_ms: u16,
    /// How long the motor is on for a dash.
    pub dash_ms: u16,
    /// The pause between the marks of one symbol.
    pub gap_ms: u16,
    /// The pause between the two symbols: what keeps `. .-` (`E A`)
    /// from `..-` (`U`).
    pub symbol_gap_ms: u16,
}

impl Pace {
    /// A novice's pace: Morse's proportions for the marks at 12 wpm (a
    /// 100 ms dot), with the pause between the two symbols stretched.
    ///
    /// What's been measured says that anything much faster is past a
    /// novice's reach by touch:
    ///
    /// - Tan, Durlach, Rabinowitz, Reed & Santos, "Reception of Morse
    ///   Code Through Motional, Vibrotactile, and Auditory Stimulation"
    ///   (Perception & Psychophysics, 1997; 200 Hz vibration on a
    ///   fingertip): subjects new to Morse didn't reach 95 % correct on
    ///   single letters above 16 wpm (a 75 ms dot), and on random
    ///   sequences of three letters reached 90 % only at 12 wpm
    ///   (100 ms). Experienced operators managed three letters at 90 %
    ///   only at 12 and 16 wpm by touch too. The rate for half of words
    ///   right was 31 wpm by touch against 51 by ear for the operators,
    ///   and 16 against 25 for the novices: touch needs a much slower
    ///   pace than hearing does.
    /// - Plaisier, Vermeer & Kappers, "Learning the Vibrotactile Morse
    ///   Code Alphabet" (ACM Transactions on Applied Perception 17(3),
    ///   2020): novices learnt at least 15 letters in 30 minutes from
    ///   coin vibration motors near the wrist, with a 103 ms dot, a
    ///   307 ms dash, and 730 ms (about 7 dots) between letters: Morse's
    ///   ratios for the marks, at a slower pace, with more room between
    ///   letters.
    /// - Koch (1936) found 12 wpm the best speed of a character to learn
    ///   at. Farnsworth timing keeps the characters at their own speed
    ///   and stretches the gaps between them, which suits a reader who
    ///   needs time to place one letter before the next starts.
    ///
    /// So: the dot is 12 wpm's. The dash is Morse's three dots, as in
    /// both studies; by the end of a dot the motor is at full speed, so
    /// a dash is no stronger than a dot, only longer, and the ratio is
    /// all that tells them apart. The pause between marks is Morse's
    /// one dot, and 20 ms for the motor's coast (see the note above).
    /// The pause between the symbols is seven dots, about Plaisier et
    /// al.'s, where Morse's own is three: Farnsworth's idea, time to
    /// place the first letter before the second starts.
    ///
    /// Felt on a dev kit (2026-12-01, `S A`, `E B`, `T H` and a repeat,
    /// asked after the cue, the dots of `H` and the pause between the
    /// letters): all felt right. If wear shows the marks of a symbol
    /// running together after all, lengthen `gap_ms` (150, say) before
    /// anything else.
    pub const LEARN: Self = Self {
        dot_ms: 100,
        dash_ms: 300,
        gap_ms: 120,
        symbol_gap_ms: 700,
    };

    /// A brisk pace for a wearer who reads the code fluently: Morse's
    /// proportions for the marks at 20 wpm (a 60 ms dot), with the
    /// pause between the two symbols stretched as [`Pace::LEARN`]'s is.
    ///
    /// 20 wpm is where the evidence for touch runs out, not a round
    /// number (the studies are cited in full at [`Pace::LEARN`]):
    ///
    /// - Koch's learners started at 12 wpm and worked up towards 20.
    /// - Tan et al.'s experienced operators were checked at 95 %
    ///   correct or better on single letters by touch only up to
    ///   24 wpm (a 50 ms dot), the fastest tested; their word scores
    ///   fell to half at about 31 wpm, and the best rate at which they
    ///   took in text by touch was 19 wpm.
    ///
    /// So the first timings' 30 wpm (a 40 ms dot) was beyond what's
    /// been shown even for experts, and so it proved in wear, pleasant
    /// as it felt on the dev kit (see the note above). A 40 ms pulse
    /// also barely gets this motor up to speed (it's not much more than
    /// [`TICK_MS`]'s tick), where 60 ms is the buzz that
    /// `Pattern::NOTIFY` has always had.
    ///
    /// The dash is Morse's three dots. The pause between marks is one
    /// dot, and 20 ms for the motor's coast, as [`Pace::LEARN`]'s. The
    /// pause between the symbols is seven dots, the same stretch as
    /// [`Pace::LEARN`]'s: even a fluent reader has two letters to
    /// place, with nothing after the second to wait for.
    ///
    /// Even so, this isn't a pace to read unfamiliar text at: it's for
    /// the handful of letters a wearer already knows by feel, their
    /// apps' and contacts' initials.
    ///
    /// Felt on a dev kit (2026-12-01, the same letters as LEARN's, and a
    /// repeat): all felt right, the dots of `H` included.
    pub const TRAINED: Self = Self {
        dot_ms: 60,
        dash_ms: 180,
        gap_ms: 80,
        symbol_gap_ms: 420,
    };

    /// The longest a notification's buzz plays at this pace, in ms: the
    /// cue, then two symbols of five dashes (`0 0`).
    pub const fn longest_ms(&self) -> u32 {
        let symbol = 5 * self.dash_ms as u32 + 4 * self.gap_ms as u32;
        CUE_MS + 2 * symbol + self.symbol_gap_ms as u32
    }

    /// What telling the marks apart rests on at any pace, checked as
    /// the timings are edited (see the assertions below).
    const fn tells_its_marks_apart(&self) -> bool {
        // A mark or a pause of no length would be skipped by
        // `motor_task`, running its neighbours together.
        self.dot_ms > 0
            && self.dash_ms > 0
            && self.gap_ms > 0
            && self.symbol_gap_ms > 0
            // A tick is fainter than a dot: it's the cue, not a mark.
            && TICK_MS < self.dot_ms
            // A dash is at least twice a dot: closer than that, and the
            // two feel the same.
            && self.dash_ms >= 2 * self.dot_ms
            // The symbols are further apart than their marks.
            && self.symbol_gap_ms >= 2 * self.gap_ms
            // And the tick stands apart from the code as a symbol does
            // from the next.
            && CUE_GAP_MS >= 2 * self.gap_ms
    }
}

/// How long the motor is on for a tick, in ms: too short for the motor
/// to get up to speed, so it's fainter than anything else a
/// notification plays (the alarm's ramp found 30 ms a faint tick: see
/// [`crate::motor`]).
///
/// A tick is what every code starts with, and all that a repeat has.
/// The same one for both, deliberately: a tick always means "a
/// notification", and a code follows it only when there's something
/// new to say. So a repeat is the cue with nothing after it, and
/// there's one faint thing to learn rather than two that would have to
/// be told apart.
pub const TICK_MS: u16 = 30;

/// The pause between the cue's tick and the code's first mark, in ms.
///
/// A warning before something to be perceived helps most when it comes
/// about half a second ahead (the foreperiod: Posner & Boies,
/// "Components of Attention", Psychological Review, 1971, where
/// alertness built up over the first 500 ms after a warning), and
/// tasks of touch show the same effect. Always the same length, so
/// that attention can peak at the moment the code starts: a foreperiod
/// that's fixed is one the wearer learns. The same at either pace:
/// how long attention takes to gather doesn't depend on how well the
/// wearer reads what follows. Shorter than [`Pace::LEARN`]'s pause
/// between symbols, but the tick can't be taken for a symbol of the
/// code: it's far fainter than a dot.
pub const CUE_GAP_MS: u16 = 500;

/// How long after a notification's code the same one again is only a
/// tick, in seconds: about a conversation's pace. Long enough that a
/// burst of messages spells itself out once; short enough that one
/// from the same person later in the day says who it is again.
pub const REPEAT_WINDOW_S: u32 = 5 * 60;

/// How long the cue before every code takes, in ms: 0.53 s.
pub const CUE_MS: u32 = TICK_MS as u32 + CUE_GAP_MS as u32;

/// The longest a notification's buzz plays at any pace, in ms:
/// [`Pace::LEARN`]'s `0 0`, 5.19 s with its cue. ([`Pace::TRAINED`]'s
/// is 3.39 s.)
///
/// That's rare (an app and a sender that both start with a digit). With
/// the cue, at [`Pace::LEARN`] and at [`Pace::TRAINED`]:
///
/// - `S A` takes 2.29 s, and 1.61 s; `E A` 1.85 s, and 1.33 s.
/// - Two letters take 2.93 s at the median (from 1.43 s for `E E` to
///   3.95 s for the likes of `J Q`), and 2.01 s (1.07 s to 2.63 s).
/// - One letter alone takes 0.63 s (`E`) to 1.89 s (`J`), and 0.59 s
///   to 1.37 s.
///
/// (`host-tests/morse` holds these figures to the timings.)
pub const LONGEST_MS: u32 = {
    let (learn, trained) = (Pace::LEARN.longest_ms(), Pace::TRAINED.longest_ms());
    if learn > trained { learn } else { trained }
};

// Checked as the timings are edited.
const _: () = {
    assert!(TICK_MS > 0 && CUE_GAP_MS > 0);
    assert!(Pace::LEARN.tells_its_marks_apart());
    assert!(Pace::TRAINED.tells_its_marks_apart());

    // A novice has more to ask of the pace they learn at, with only a
    // mark's length to go by (the motor is at full speed for either
    // mark there): a dash at least 2.5 dots (Morse's is 3), and the
    // symbols at least as far apart as Morse has them, three of the
    // pauses between marks.
    let learn = Pace::LEARN;
    assert!(2 * learn.dash_ms >= 5 * learn.dot_ms);
    assert!(learn.symbol_gap_ms >= 3 * learn.gap_ms);
    // And the paces are the right way round.
    assert!(learn.dot_ms > Pace::TRAINED.dot_ms);

    // A check on the sums, not a budget: the pace to learn at is set
    // by what a novice can read, not by how short the buzz is. But one
    // that goes on for much longer than `0 0` does at these timings
    // (5.19 s) is more likely a slip in one of them than a choice.
    assert!(LONGEST_MS <= 5_500);
};

// ==============================================================================
// The code
// ==============================================================================

/// The most marks a symbol has (the digits').
const MAX_MARKS: usize = 5;

/// A letter's or digit's code: up to [`MAX_MARKS`] dots and dashes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Symbol {
    /// The marks, first in bit 0: a set bit is a dash.
    dashes: u8,
    /// How many marks: 1 to [`MAX_MARKS`].
    marks: u8,
}

impl Symbol {
    /// A symbol from its code as written (`".-"`), checked: the tables
    /// below are constants made by this, so a typo that isn't a code
    /// fails the build.
    const fn new(code: &str) -> Self {
        let code = code.as_bytes();
        assert!(!code.is_empty() && code.len() <= MAX_MARKS);
        let mut dashes = 0;
        let mut i = 0;
        while i < code.len() {
            match code[i] {
                b'.' => {}
                b'-' => dashes |= 1 << i,
                _ => panic!("a code is dots and dashes"),
            }
            i += 1;
        }
        Self {
            dashes,
            marks: code.len() as u8,
        }
    }

    /// The code of `c`, if it's an ASCII letter (of either case: Morse
    /// has none) or digit, or a Latin letter with an accent or stroke
    /// that [`plain`] has a plain one for (`Å` plays as `A`).
    ///
    /// The plain letter rather than skipping to the next: `Åse` is an
    /// `A`, whoever learns the code would expect it, where the next
    /// ASCII letter (`S`) is no initial at all.
    ///
    /// TODO: Morse has codes of its own for some of these (`Å` is
    /// `.--.-`, `Ä`/`Æ` `.-.-`, `Ö`/`Ø` `---.`), in local use rather than
    /// the ITU's table; worth it if someone learns them.
    pub fn of(c: char) -> Option<Self> {
        match plain(c) {
            c @ 'a'..='z' => Some(LETTERS[c as usize - 'a' as usize]),
            c @ 'A'..='Z' => Some(LETTERS[c as usize - 'A' as usize]),
            c @ '0'..='9' => Some(DIGITS[c as usize - '0' as usize]),
            _ => None,
        }
    }

    /// The code of the first letter or digit in `text` that has one (see
    /// [`Symbol::of`]), if any does.
    pub fn first_in(text: impl IntoIterator<Item = char>) -> Option<Self> {
        text.into_iter().find_map(Self::of)
    }

    /// Whether each mark in turn is a dash.
    pub fn marks(self) -> impl Iterator<Item = bool> {
        (0..self.marks).map(move |i| self.dashes & (1 << i) != 0)
    }
}

/// The plain ASCII letter for a Latin-1 letter with an accent, a
/// stroke, or a ligature (`Å` → `A`, `Ø` → `O`, `Æ` → `A`, `ß` → `S`),
/// and anything else unchanged: what a name starting with one is spelt
/// with, for want of a code (see [`Symbol::of`]).
///
/// Latin-1 only (U+00C0 to U+00FF), as that's all a notification's text
/// can hold (`Text::chars`: Gadgetbridge sends ISO-8859-1, and spells
/// what that lacks some other way before it's sent). A table of a byte
/// each (64 bytes) rather than Unicode decomposition, whose tables are
/// kilobytes and which would leave the letters that don't decompose
/// (`Ø`, `Æ`, `Ð`, `ß`, `Þ`) out anyway. A ligature or a letter of two
/// plays as its first (`Æ` as `A`, `Þ` as the `T` of its `Th`). Case
/// doesn't matter, so the table has capitals only. `×` and `÷` aren't
/// letters: `-` in the table, unchanged.
///
/// Decomposed text (a plain letter, then a combining accent) needs
/// nothing here: the accent has no code, and is passed over.
pub fn plain(c: char) -> char {
    const FIRST: u32 = 0xC0;
    const PLAIN: &[u8] = concat!(
        // U+00C0: À Á Â Ã Ä Å Æ Ç È É Ê Ë Ì Í Î Ï
        "AAAAAAACEEEEIIII",
        // U+00D0: Ð Ñ Ò Ó Ô Õ Ö × Ø Ù Ú Û Ü Ý Þ ß
        "DNOOOOO-OUUUUYTS",
        // U+00E0: à á â ã ä å æ ç è é ê ë ì í î ï
        "AAAAAAACEEEEIIII",
        // U+00F0: ð ñ ò ó ô õ ö ÷ ø ù ú û ü ý þ ÿ
        "DNOOOOO-OUUUUYTY",
    )
    .as_bytes();
    const _: () = assert!(PLAIN.len() == 0x100 - FIRST as usize);
    match PLAIN.get((c as u32).wrapping_sub(FIRST) as usize) {
        Some(&b) if b != b'-' => char::from(b),
        _ => c,
    }
}

/// International Morse code (ITU-R M.1677-1), A to Z.
const LETTERS: [Symbol; 26] = [
    Symbol::new(".-"),   // A
    Symbol::new("-..."), // B
    Symbol::new("-.-."), // C
    Symbol::new("-.."),  // D
    Symbol::new("."),    // E
    Symbol::new("..-."), // F
    Symbol::new("--."),  // G
    Symbol::new("...."), // H
    Symbol::new(".."),   // I
    Symbol::new(".---"), // J
    Symbol::new("-.-"),  // K
    Symbol::new(".-.."), // L
    Symbol::new("--"),   // M
    Symbol::new("-."),   // N
    Symbol::new("---"),  // O
    Symbol::new(".--."), // P
    Symbol::new("--.-"), // Q
    Symbol::new(".-."),  // R
    Symbol::new("..."),  // S
    Symbol::new("-"),    // T
    Symbol::new("..-"),  // U
    Symbol::new("...-"), // V
    Symbol::new(".--"),  // W
    Symbol::new("-..-"), // X
    Symbol::new("-.--"), // Y
    Symbol::new("--.."), // Z
];

/// And 0 to 9.
const DIGITS: [Symbol; 10] = [
    Symbol::new("-----"), // 0
    Symbol::new(".----"), // 1
    Symbol::new("..---"), // 2
    Symbol::new("...--"), // 3
    Symbol::new("....-"), // 4
    Symbol::new("....."), // 5
    Symbol::new("-...."), // 6
    Symbol::new("--..."), // 7
    Symbol::new("---.."), // 8
    Symbol::new("----."), // 9
];

// ==============================================================================
// A notification's symbols, and their buzz
// ==============================================================================

/// What a notification plays: one symbol, or two.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Initials {
    first: Symbol,
    second: Option<Symbol>,
}

impl Initials {
    /// The symbols for a notification from `app` and `who` (the texts
    /// its banner shows): the first letter or digit of each that has a
    /// code (see [`Symbol::of`]), the app's first.
    ///
    /// With none in `who` (no sender, or a name in another script), the
    /// app's plays alone. With none in `app` but one in `who`, the
    /// sender's plays alone: it can then be taken for an app's, but it's
    /// the better half of what there is to say, and silence about it
    /// would say less. `None` with neither, for the caller to buzz as it
    /// did before there was any of this.
    pub fn of(
        app: impl IntoIterator<Item = char>,
        who: impl IntoIterator<Item = char>,
    ) -> Option<Self> {
        let (first, second) = match (Symbol::first_in(app), Symbol::first_in(who)) {
            (Some(app), who) => (app, who),
            (None, Some(who)) => (who, None),
            (None, None) => return None,
        };
        Some(Self { first, second })
    }

    /// How many symbols it plays: 1 or 2. (All of it that's fit for a
    /// log: see the module's note on privacy.)
    pub fn symbols(&self) -> u8 {
        1 + u8::from(self.second.is_some())
    }

    /// The motor's on and off times for it at `pace`: the cue (a tick,
    /// and [`CUE_GAP_MS`]'s pause), then the code.
    pub fn steps(&self, pace: &Pace) -> Steps {
        let mut steps = Steps {
            ms: [0; MAX_STEPS],
            len: 0,
        };
        steps.push(TICK_MS);
        steps.push(CUE_GAP_MS);
        for (i, symbol) in [Some(self.first), self.second]
            .into_iter()
            .flatten()
            .enumerate()
        {
            for (j, dash) in symbol.marks().enumerate() {
                // Every mark but the very first follows a pause: the
                // longer one if it starts a symbol.
                match (i, j) {
                    (0, 0) => {}
                    (_, 0) => steps.push(pace.symbol_gap_ms),
                    _ => steps.push(pace.gap_ms),
                }
                steps.push(if dash { pace.dash_ms } else { pace.dot_ms });
            }
        }
        steps
    }
}

/// How many steps the cue takes: its tick, and the pause after it.
pub const CUE_STEPS: usize = 2;

/// The most steps a notification's code takes: the cue, two symbols of
/// [`MAX_MARKS`] marks each, and the pauses between the marks.
pub const MAX_STEPS: usize = CUE_STEPS + 2 * (2 * MAX_MARKS - 1) + 1;

/// Alternating on/off durations in milliseconds, starting and ending
/// with "on": what [`crate::motor`] plays. Held here rather than behind
/// a `&'static`, as the motor's other patterns are, since there are
/// 36 × 37 of them at each pace.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Steps {
    ms: [u16; MAX_STEPS],
    len: u8,
}

impl Steps {
    fn push(&mut self, ms: u16) {
        self.ms[usize::from(self.len)] = ms;
        self.len += 1;
    }

    pub fn as_slice(&self) -> &[u16] {
        &self.ms[..usize::from(self.len)]
    }

    /// How long it all takes to play, in ms.
    pub fn total_ms(&self) -> u32 {
        self.as_slice().iter().map(|&ms| u32::from(ms)).sum()
    }
}

// ==============================================================================
// Repeats
// ==============================================================================

/// What stands for a notification's app and sender in [`Recent`]: a hash
/// of the two texts.
///
/// Of the whole texts rather than their symbols: `Signal` from `Alice`
/// and from `Anna` play the same code, but they're different
/// conversations, and a tick should mean "more of what you just felt",
/// not "something else with the same initials". And a hash rather than
/// the texts, so that telling repeats apart keeps nothing of a contact's
/// name that the history doesn't already. Two different notifications
/// with the same hash (one pair in four billion) would cost a code its
/// spelling out, once.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Key(u32);

impl Key {
    /// 32-bit FNV-1a over both texts as UTF-8, with a byte between them
    /// that UTF-8 never has, so `ab` from `c` isn't `a` from `bc`.
    pub fn of(app: impl IntoIterator<Item = char>, who: impl IntoIterator<Item = char>) -> Self {
        const PRIME: u32 = 0x0100_0193;
        let mut hash: u32 = 0x811C_9DC5;
        let mut mix = |byte: u8| hash = (hash ^ u32::from(byte)).wrapping_mul(PRIME);
        let mut utf8 = [0; 4];
        for c in app {
            c.encode_utf8(&mut utf8).bytes().for_each(&mut mix);
        }
        mix(0xFF);
        for c in who {
            c.encode_utf8(&mut utf8).bytes().for_each(&mut mix);
        }
        Self(hash)
    }
}

/// How many notifications [`Recent`] tells repeats of: a few
/// conversations going at once still tick, each after its own code.
pub const RECENT: usize = 4;

/// The notifications whose codes played lately, to tell a repeat.
///
/// Time is in seconds since boot as a `u32`, which wraps after 136
/// years: ages are taken with wrapping arithmetic, so the window holds
/// across the wrap (should a watch ever see it).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Recent {
    /// Each key, and when its code last played; in no order.
    played: [Option<(Key, u32)>; RECENT],
}

impl Recent {
    pub const fn new() -> Self {
        Self {
            played: [None; RECENT],
        }
    }

    /// Whether a notification that buzzes at `now_s` is a repeat, for a
    /// tick rather than its code: its code played less than
    /// [`REPEAT_WINDOW_S`] ago. If not, its code is taken to play now.
    ///
    /// The window runs from the code, not from the last tick: a
    /// conversation that keeps going says who it is again every
    /// [`REPEAT_WINDOW_S`], rather than ticking for an hour after one
    /// code the wearer may have missed. So a tick with nothing after
    /// it always means "the same as a code from the last few minutes".
    ///
    /// Only for a notification that does buzz: one that came silently
    /// (in the quiet night, over a call) played no code, and the next
    /// one like it shouldn't be a tick for it.
    pub fn repeats(&mut self, key: Key, now_s: u32) -> bool {
        let age = |at: u32| now_s.wrapping_sub(at);
        let known = self
            .played
            .iter()
            .position(|played| played.is_some_and(|(k, _)| k == key));
        if let Some(i) = known
            && let Some((_, at)) = self.played[i]
            && age(at) < REPEAT_WINDOW_S
        {
            return true;
        }
        // Its code plays now. That's kept where it was last, or in a
        // free place, or else instead of whichever played longest ago.
        let age_of = |i: usize| self.played[i].map_or(0, |(_, at)| age(at));
        let i = known
            .or_else(|| self.played.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                (1..RECENT).fold(0, |oldest, i| {
                    if age_of(i) > age_of(oldest) {
                        i
                    } else {
                        oldest
                    }
                })
            });
        self.played[i] = Some((key, now_s));
        false
    }
}

// ==============================================================================
// The setting
// ==============================================================================

/// Whether notifications buzz in Morse code, and how fast (the
/// settings' MORSE, under NOTIFICATIONS).
///
/// Off, each has the one short buzz that every notification had before
/// the code, every time: no cue and no code, and no tick for a repeat
/// either, as a tick alone means "the same as the code you just felt",
/// and there was none.
///
/// Off unless turned on: a wrist that spells is something to choose,
/// and a pace is the wearer's to pick with it. 0.12.2-rc.3, the one
/// build released with the code, had no setting, and always played it
/// (faster than either pace here, with no cue): a watch updated from it
/// goes back to the plain buzz until its wearer picks a level here.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Setting {
    #[default]
    Off,
    /// The code at [`Pace::LEARN`].
    Learn,
    /// The code at [`Pace::TRAINED`].
    Trained,
}

impl Setting {
    /// As stored (`storage::key::MORSE`). Nothing stored reads as zero,
    /// which is why off is zero. Unknown values (none yet) read as the
    /// default too, off: a later build's level that this one doesn't
    /// know is better quiet than at a pace the wearer didn't pick.
    ///
    /// (No release has stored this key, which came after 0.12.2-rc.3's
    /// tag, so no watch holds a byte that meant something else.)
    pub fn from_byte(byte: u8) -> Self {
        match byte {
            1 => Self::Learn,
            2 => Self::Trained,
            _ => Self::Off,
        }
    }

    pub fn to_byte(self) -> u8 {
        self as u8
    }

    /// The next one (a tap on MORSE): off, the pace to learn at, the
    /// brisk one, and off again. The slower pace comes first, as
    /// whoever turns the code on for the first time needs that one.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Learn,
            Self::Learn => Self::Trained,
            Self::Trained => Self::Off,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Learn => "LEARN",
            Self::Trained => "TRAINED",
        }
    }

    /// The pace notifications' codes play at, if they play at all.
    pub fn pace(self) -> Option<&'static Pace> {
        match self {
            Self::Off => None,
            Self::Learn => Some(&Pace::LEARN),
            Self::Trained => Some(&Pace::TRAINED),
        }
    }
}
