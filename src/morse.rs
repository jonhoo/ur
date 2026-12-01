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
//! For those who'd rather not, [`Setting`] turns all of it off: every
//! notification then has the plain short buzz it had before, and no cue.
//!
//! The timings below are a novice's pace, from what's been measured of
//! reading Morse code by touch; how they feel on this motor is still to
//! be tuned on the wrist.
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
// per minute (wpm) 1200 over the dot's milliseconds. These keep the
// proportions of the marks, at 12 wpm (a 100 ms dot), and stretch the
// pause between the two symbols.
//
// The first timings (dot 40, dash 120, gap 60, between symbols 260)
// were for a code that's short, delicate and rapid. On the wrist of a
// wearer new to Morse (2026-12-01), they were too fast to tell the
// pattern at all, and the code was under way before it had their
// attention. A 40 ms dot is 30 wpm, and what's been measured says
// that's far past a novice's reach by touch:
//
// - Tan, Durlach, Rabinowitz, Reed & Santos, "Reception of Morse Code
//   Through Motional, Vibrotactile, and Auditory Stimulation"
//   (Perception & Psychophysics, 1997; 200 Hz vibration on a
//   fingertip): subjects new to Morse didn't reach 95 % correct on
//   single letters above 16 wpm (a 75 ms dot), and on random sequences
//   of three letters reached 90 % only at 12 wpm (100 ms). Experienced
//   operators managed three letters at 90 % only at 12 and 16 wpm by
//   touch too. The rate for half of words right was 31 wpm by touch
//   against 51 by ear for the operators, and 16 against 25 for the
//   novices: touch needs a much slower pace than hearing does.
// - Plaisier, Vermeer & Kappers, "Learning the Vibrotactile Morse Code
//   Alphabet" (ACM Transactions on Applied Perception 17(3), 2020):
//   novices learnt at least 15 letters in 30 minutes from coin
//   vibration motors near the wrist, with a 103 ms dot, a 307 ms dash,
//   and 730 ms (about 7 dots) between letters: Morse's ratios for the
//   marks, at a slower pace, with more room between letters.
// - Koch (1936) found 12 wpm the best speed of a character to learn
//   at. Farnsworth timing keeps the characters at their own speed and
//   stretches the gaps between them, which suits a reader who needs
//   time to place one letter before the next starts.
//
// The motor here is harder to read than Tan's minishaker: an eccentric
// mass, which takes tens of milliseconds to spin up and to coast down
// (see `motor`), so a pause feels shorter than it is, and a short one
// blurs. That argues for no faster than these, and perhaps for longer
// pauses.
//
// TODO: tune on the wrist (a dev kit); none of these has been felt yet.
// The cost of the pace is time: `S A` took 0.72 s, and now takes 1.7 s
// after a cue of 0.53 s (see `LONGEST_MS`).

/// How long the motor is on for a dot, in ms: 12 wpm, the pace at which
/// Tan et al.'s novices read three letters by touch, Plaisier et al.'s
/// learnt them (103 ms), and Koch's learnt fastest. Well clear of
/// [`TICK_MS`] too: a dot has to be counted, not just noticed.
pub const DOT_MS: u16 = 100;

/// How long the motor is on for a dash, in ms: Morse's three dots, as
/// in both studies. By the end of a dot the motor is at full speed, so
/// a dash is no stronger than a dot, only longer: the ratio is all that
/// tells them apart, and it stays Morse's.
pub const DASH_MS: u16 = 300;

/// The pause between the marks of one symbol, in ms: Morse's one dot.
///
/// The motor coasts for tens of milliseconds after it's switched off
/// (see [`crate::motor`]), and takes as long to spin up again, so the
/// pause that's felt is shorter than this.
/// TODO: feel it on a dev kit; if the marks of a symbol run together,
/// lengthen this (150, say) before anything else.
pub const GAP_MS: u16 = 100;

/// The pause between the two symbols, in ms: seven dots, about what
/// Plaisier et al. gave their novices between letters (730 ms), where
/// Morse's own is three (300). Farnsworth's idea: the marks keep their
/// pace, and the wearer has time to place the first letter before the
/// second starts. It's also what keeps `. .-` (`E A`) from `..-` (`U`):
/// seven times [`GAP_MS`], where the first timings had a little over
/// four.
pub const SYMBOL_GAP_MS: u16 = 700;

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
/// that's fixed is one the wearer learns. Shorter than
/// [`SYMBOL_GAP_MS`], but the tick can't be taken for a symbol of the
/// code: it's far fainter than a dot.
pub const CUE_GAP_MS: u16 = 500;

/// How long after a notification's code the same one again is only a
/// tick, in seconds: about a conversation's pace. Long enough that a
/// burst of messages spells itself out once; short enough that one
/// from the same person later in the day says who it is again.
pub const REPEAT_WINDOW_S: u32 = 5 * 60;

/// How long the cue before every code takes, in ms: 0.53 s.
pub const CUE_MS: u32 = TICK_MS as u32 + CUE_GAP_MS as u32;

/// The longest a notification's buzz plays, in ms: the cue, then two
/// symbols of five dashes (`0 0`), 5.03 s in all.
///
/// That's rare (an app and a sender that both start with a digit).
/// Two letters take 2.83 s at the median with the cue (from 1.43 s for
/// `E E` to 3.83 s for the likes of `J Q`); `S A` takes 2.23 s and
/// `E A` 1.83 s. One letter alone takes 0.63 s (`E`) to 1.83 s (`J`).
/// (`host-tests/morse` holds these figures to the timings.)
pub const LONGEST_MS: u32 = {
    let symbol = 5 * DASH_MS as u32 + 4 * GAP_MS as u32;
    CUE_MS + 2 * symbol + SYMBOL_GAP_MS as u32
};

// What telling the marks apart rests on, checked as the timings are
// edited.
const _: () = {
    // A mark or a pause of no length would be skipped by `motor_task`,
    // running its neighbours together.
    assert!(TICK_MS > 0 && DOT_MS > 0 && DASH_MS > 0);
    assert!(GAP_MS > 0 && SYMBOL_GAP_MS > 0 && CUE_GAP_MS > 0);
    // A tick is fainter than a dot: it's the cue, not a mark.
    assert!(TICK_MS < DOT_MS);
    // A dash is at least 2.5 dots (Morse's is 3): closer than that, and
    // a novice can't tell the two apart by length, which is all there
    // is to tell them by.
    assert!(2 * DASH_MS >= 5 * DOT_MS);
    // The symbols are at least as far apart as Morse has them, three of
    // the pauses between marks.
    assert!(SYMBOL_GAP_MS >= 3 * GAP_MS);
    // Nor is the cue's pause one from inside a symbol: the tick stands
    // apart from the code.
    assert!(CUE_GAP_MS >= 3 * GAP_MS);
    // A check on the sums, not a budget: the pace is set by what a
    // novice can read, not by how short the buzz is. But one that goes
    // on for much longer than `0 0` does at these timings (5.03 s) is
    // more likely a slip in one of them than a choice.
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

    /// The motor's on and off times for it: the cue (a tick, and
    /// [`CUE_GAP_MS`]'s pause), then the code.
    pub fn steps(&self) -> Steps {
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
                    (_, 0) => steps.push(SYMBOL_GAP_MS),
                    _ => steps.push(GAP_MS),
                }
                steps.push(if dash { DASH_MS } else { DOT_MS });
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
/// 36 × 37 of them.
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

/// Whether notifications buzz in Morse code at all (the settings' MORSE,
/// under NOTIFICATIONS). Off, each has the one short buzz that every
/// notification had before the code, every time: no cue and no code,
/// and no tick for a repeat either, as a tick alone means "the same as
/// the code you just felt", and there was none.
///
/// On unless turned off: the code is what a watch that never stored this
/// (0.12.2-rc.3 and before) plays.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Setting {
    #[default]
    On,
    Off,
}

impl Setting {
    /// As stored (`storage::key::MORSE`). Nothing stored reads as zero,
    /// which is why on is zero: a watch updated from before the setting
    /// keeps its code. Unknown values (none yet) read as the default too.
    pub fn from_byte(byte: u8) -> Self {
        match byte {
            1 => Self::Off,
            _ => Self::On,
        }
    }

    pub fn to_byte(self) -> u8 {
        self as u8
    }

    /// The other one (a tap on MORSE).
    pub fn next(self) -> Self {
        match self {
            Self::On => Self::Off,
            Self::Off => Self::On,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::On => "ON",
            Self::Off => "OFF",
        }
    }
}
