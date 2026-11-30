//! What a notification feels like: the Morse code of who it's from.
//!
//! A notification buzzes the Morse code of up to two symbols: the first
//! letter or digit of the app's name, then that of who it's from (see
//! [`Initials::of`]). So `Signal` from `Alice` is `S A`: `... .-`. With
//! the code learnt, the wrist says roughly what came in without a look
//! at the screen.
//!
//! One that repeats (the same app and sender again within
//! [`REPEAT_WINDOW_S`] of its code, see [`Recent`]) is only a faint tick:
//! a conversation's every message needn't spell itself out.
//!
//! For those who'd rather not, [`Setting`] turns all of it off: every
//! notification then has the plain short buzz it had before.
//!
//! The timings below are the feel of it, and are meant to be tuned on
//! the wrist.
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
// and the gap between symbols 3. These keep the order but not the ratios:
// the whole of it should be short, delicate and rapid, since a long name
// in dashes is otherwise seconds of buzzing, yet each mark has to be
// felt, and told from the other kind.
//
// Tuned on the wrist (a dev kit, 2026-11-30): the marks as first guessed
// from the alarm ramp's (see `motor`), which found 30 ms a faint tick,
// felt right; only the pause between the symbols grew.

/// How long the motor is on for a dot, in ms. The motor takes tens of
/// milliseconds to spin up (see [`crate::motor`]), so this is about as
/// short as a pulse can be and still be felt as more than
/// [`TICK_MS`]'s tick: a dot has to be counted, not just noticed.
pub const DOT_MS: u16 = 40;

/// How long the motor is on for a dash, in ms: Morse's three dots. By
/// then the motor is at full speed, so a dash is stronger as well as
/// longer, which helps to tell the two apart. (2.5 dots would save a
/// quarter of a second on the worst case; try it if this feels slow.)
pub const DASH_MS: u16 = 120;

/// The pause between the marks of one symbol, in ms. Longer than Morse's
/// one dot: the motor also takes a while to spin down, and marks 40 ms
/// apart would run together into one long buzz.
pub const GAP_MS: u16 = 60;

/// The pause between the two symbols, in ms: over four times
/// [`GAP_MS`] (Morse's ratio is 3), so where one symbol ends and the next
/// starts is plain, which is what keeps `. .-` (`E A`) from `..-` (`U`).
/// 200 at first; on the wrist, the two letters wanted a little more air
/// between them.
pub const SYMBOL_GAP_MS: u16 = 260;

/// How long the motor is on for a repeat's tick, in ms: shorter than a
/// dot, so the motor never gets up to speed, and it's fainter than
/// anything else a notification plays.
pub const TICK_MS: u16 = 30;

/// How long after a notification's code the same one again is only a
/// tick, in seconds: about a conversation's pace. Long enough that a
/// burst of messages spells itself out once; short enough that one
/// from the same person later in the day says who it is again.
pub const REPEAT_WINDOW_S: u32 = 5 * 60;

/// The longest a notification's code plays, in ms: two symbols of five
/// dashes (`0 0`), 1.94 s. Two letters take about half of this (1 s at
/// the median, 1.42 s at most), and one alone at most 0.58 s.
pub const LONGEST_MS: u32 = {
    let symbol = 5 * DASH_MS as u32 + 4 * GAP_MS as u32;
    2 * symbol + SYMBOL_GAP_MS as u32
};

// What telling the marks apart (and the wearer's patience) rests on,
// checked as the timings are edited.
const _: () = {
    // A mark or a pause of no length would be skipped by `motor_task`,
    // running its neighbours together.
    assert!(TICK_MS > 0 && DOT_MS > 0 && GAP_MS > 0);
    // A tick is fainter than a dot, and a dash at least twice a dot:
    // closer than that, and the two feel the same.
    assert!(TICK_MS < DOT_MS && DASH_MS >= 2 * DOT_MS);
    // The symbols are further apart than their marks.
    assert!(SYMBOL_GAP_MS >= 2 * GAP_MS);
    // "Rapid": even the longest is over within two seconds.
    assert!(LONGEST_MS <= 2_000);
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

    /// The motor's on and off times for it.
    pub fn steps(&self) -> Steps {
        let mut steps = Steps {
            ms: [0; MAX_STEPS],
            len: 0,
        };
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

/// The most steps a notification's code takes: two symbols of
/// [`MAX_MARKS`] marks each, and the pauses between the marks.
pub const MAX_STEPS: usize = 2 * (2 * MAX_MARKS - 1) + 1;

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
    /// code the wearer may have missed. So a tick always means "the
    /// same as a code from the last few minutes".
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
/// notification had before the code, every time: no code, and no tick
/// for a repeat either, as a tick means "the same as the code you just
/// felt", and there was none.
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
