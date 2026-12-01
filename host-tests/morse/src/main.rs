//! Host tests for the firmware's `morse` module: a notification's buzz
//! as the Morse code of who it's from. `cargo test` runs them.

#[path = "../../../src/morse.rs"]
#[allow(dead_code)]
mod morse;

fn main() {
    println!("run `cargo test`");
}

/// Morse code written down a second time, another way, for holding the
/// module's table to: reading a buzz back into the characters it spells.
#[cfg(test)]
mod reference {
    use super::morse::{CUE_GAP_MS, Pace, TICK_MS};

    /// International Morse code (ITU-R M.1677-1) as the tree operators
    /// learn it by: from the root (index 1), a dot goes to index `2 * i`
    /// and a dash to `2 * i + 1`. `?` is a code that's no letter or
    /// digit (punctuation, or nothing).
    const TREE: &[u8] = concat!(
        "??",               // (unused), the root
        "ET",               // . -
        "IANM",             // .. .- -. --
        "SURWDKGO",         // ... ..- .-. .-- -.. -.- --. ---
        "HVF?L?PJBXCYZQ??", // .... to ----
        "54?3???2",         // ..... ....- ...-. ...-- (and so on)
        "???????1",
        "6???????",
        "7???8?90",
    )
    .as_bytes();

    // Six levels of it, whole: no index a five-mark code reaches is
    // past its end.
    const _: () = assert!(TREE.len() == 64);

    /// The characters a buzz spells at the pace to learn at (see
    /// [`read_at`]).
    pub fn read(steps: &[u16]) -> String {
        read_at(&Pace::LEARN, steps)
    }

    /// The characters a buzz spells, read as a wearer who knows `pace`
    /// would: after the cue (a tick, and its pause), a pulse is a dot
    /// or a dash by its length, and a pause ends the symbol if it's the
    /// long one. Panics on what's no notification's code at all: one
    /// with no cue before it, steps of other lengths (another pace's,
    /// say), a buzz that ends on a pause, a symbol of more than five
    /// marks.
    pub fn read_at(pace: &Pace, steps: &[u16]) -> String {
        assert!(steps.len() % 2 == 1, "starts and ends on a pulse");
        let Some(([TICK_MS, CUE_GAP_MS], steps)) = steps.split_first_chunk() else {
            panic!("no cue: {steps:?}");
        };
        let mut text = String::new();
        let mut at = 1;
        for (i, &ms) in steps.iter().enumerate() {
            if i % 2 == 0 {
                at = match ms {
                    ms if ms == pace.dot_ms => 2 * at,
                    ms if ms == pace.dash_ms => 2 * at + 1,
                    _ => panic!("a pulse of {ms} ms"),
                };
            } else {
                match ms {
                    ms if ms == pace.gap_ms => {}
                    ms if ms == pace.symbol_gap_ms => {
                        text.push(char::from(TREE[at]));
                        at = 1;
                    }
                    _ => panic!("a pause of {ms} ms"),
                }
            }
        }
        text.push(char::from(TREE[at]));
        text
    }

    /// The plain letter `c` plays as, worked out independently of
    /// `morse::plain`'s table: Unicode's canonical decomposition, whose
    /// first part is the base letter of an accented one, and by hand
    /// the Latin-1 letters that don't decompose (strokes, ligatures,
    /// letters of their own).
    pub fn plain(c: char) -> char {
        use unicode_normalization::UnicodeNormalization;
        match c {
            'Æ' | 'æ' => 'A',
            'Ð' | 'ð' => 'D',
            'Ø' | 'ø' => 'O',
            'Þ' | 'þ' => 'T',
            'ß' => 'S',
            _ => {
                let base = c
                    .to_string()
                    .nfd()
                    .next()
                    .expect("a character decomposes to one at least");
                if base.is_ascii_alphabetic() && !c.is_ascii() && (c as u32) < 0x100 {
                    base
                } else {
                    c
                }
            }
        }
    }

    /// What a notification should spell: each text's first letter or
    /// digit that ASCII has, or has a plain one for, as a capital, the
    /// app's first.
    pub fn initials(app: &str, who: &str) -> String {
        let first = |text: &str| {
            text.chars()
                .map(plain)
                .find(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_uppercase())
        };
        first(app).into_iter().chain(first(who)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::morse::*;
    use super::reference;

    const SYMBOLS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

    /// Both paces, by the names their settings show.
    const PACES: [(&str, Pace); 2] = [("LEARN", Pace::LEARN), ("TRAINED", Pace::TRAINED)];

    /// A notification's steps at the pace to learn at: what the tests
    /// that aren't about the pace go by.
    fn steps(app: &str, who: &str) -> Option<Vec<u16>> {
        steps_at(&Pace::LEARN, app, who)
    }

    fn steps_at(pace: &Pace, app: &str, who: &str) -> Option<Vec<u16>> {
        Initials::of(app.chars(), who.chars())
            .map(|initials| initials.steps(pace).as_slice().to_vec())
    }

    fn ms(steps: &[u16]) -> u32 {
        steps.iter().map(|&ms| u32::from(ms)).sum()
    }

    /// Every letter and digit, of either case, reads back as itself by
    /// the reference tree: the table has no typo.
    #[test]
    fn the_table_is_morse_code() {
        for c in SYMBOLS.chars() {
            for c in [c, c.to_ascii_lowercase()] {
                let steps = steps(&c.to_string(), "").expect("a letter or digit");
                assert_eq!(
                    reference::read(&steps),
                    c.to_ascii_uppercase().to_string(),
                    "{c}"
                );
            }
        }
    }

    /// A few written out in full, should the tree and the table ever be
    /// wrong the same way.
    #[test]
    fn known_codes() {
        let marks = |c: char| -> String {
            Symbol::of(c)
                .expect("a letter or digit")
                .marks()
                .map(|dash| if dash { '-' } else { '.' })
                .collect()
        };
        assert_eq!(marks('s'), "...");
        assert_eq!(marks('O'), "---");
        assert_eq!(marks('a'), ".-");
        assert_eq!(marks('N'), "-.");
        assert_eq!(marks('q'), "--.-");
        assert_eq!(marks('0'), "-----");
        assert_eq!(marks('1'), ".----");
        assert_eq!(marks('5'), ".....");
        assert_eq!(marks('6'), "-....");
        assert_eq!(marks('9'), "----.");
    }

    /// The digits by their rule: `n` dots then dashes up to 5, and from
    /// 6 the other way round.
    #[test]
    fn digits_follow_their_rule() {
        for n in 0..10usize {
            let code: Vec<bool> = Symbol::of(char::from(b'0' + n as u8))
                .expect("a digit")
                .marks()
                .collect();
            let expected: Vec<bool> = (0..5)
                .map(|i| if n <= 5 { i >= n } else { i < n - 5 })
                .collect();
            assert_eq!(code, expected, "{n}");
        }
    }

    #[test]
    fn no_two_symbols_share_a_code() {
        let codes: std::collections::HashSet<Vec<bool>> = SYMBOLS
            .chars()
            .map(|c| Symbol::of(c).expect("a letter or digit").marks().collect())
            .collect();
        assert_eq!(codes.len(), 36);
    }

    /// Only ASCII's letters and digits have a code, and Latin-1's
    /// accented letters, which play as their plain one (by the
    /// reference's decomposition): not punctuation, not space, not the
    /// ellipsis or `×`, not other scripts' letters or digits, nor Latin
    /// letters beyond Latin-1, which a notification can't hold.
    #[test]
    fn nothing_else_has_a_code() {
        for c in (0..=0x2FFFu32).filter_map(char::from_u32) {
            let plain = reference::plain(c);
            assert_eq!(
                Symbol::of(c).is_some(),
                plain.is_ascii_alphanumeric(),
                "{c:?}"
            );
            assert_eq!(Symbol::of(c), Symbol::of(plain), "{c:?}");
        }
        for c in ['\u{2026}', '×', '÷', 'Ж', '٣', '１', 'Ａ', 'Č'] {
            assert_eq!(Symbol::of(c), None, "{c}");
        }
        for (accented, plain) in [
            ('Å', 'A'),
            ('é', 'E'),
            ('Ø', 'O'),
            ('æ', 'A'),
            ('ß', 'S'),
            ('Þ', 'T'),
            ('ÿ', 'Y'),
        ] {
            assert_eq!(Symbol::of(accented), Symbol::of(plain), "{accented}");
        }
    }

    /// `Signal` from `Alice` is the cue, then `... .-`, in each pace's
    /// terms.
    #[test]
    fn app_then_sender() {
        let initials = Initials::of("Signal".chars(), "Alice".chars()).expect("has letters");
        assert_eq!(initials.symbols(), 2);
        for (name, pace) in PACES {
            let (dot, dash) = (pace.dot_ms, pace.dash_ms);
            let (gap, symbol_gap) = (pace.gap_ms, pace.symbol_gap_ms);
            assert_eq!(
                initials.steps(&pace).as_slice(),
                [
                    TICK_MS, CUE_GAP_MS, dot, gap, dot, gap, dot, symbol_gap, dot, gap, dash
                ],
                "{name}"
            );
        }
        // As the README and the changelog say: 2.3 s to learn at, of
        // which the code is under 1.8 s, and 1.6 s for the trained.
        assert_eq!(initials.steps(&Pace::LEARN).total_ms(), 2_290);
        assert_eq!(initials.steps(&Pace::LEARN).total_ms() - CUE_MS, 1_760);
        assert_eq!(initials.steps(&Pace::TRAINED).total_ms(), 1_610);
    }

    /// Every code, of one symbol or two, at either pace, starts with
    /// the same cue: the tick a repeat has (the motor's `Pattern::TICK`
    /// is [`TICK_MS`] and nothing else), then half a second's pause,
    /// and only then its first mark. In numbers too, so that a change
    /// to either is one to this test: the pause is the foreperiod the
    /// wearer learns.
    #[test]
    fn every_code_starts_with_the_cue() {
        assert_eq!((TICK_MS, CUE_GAP_MS), (30, 500));
        assert_eq!(CUE_MS, 530);
        for (name, pace) in PACES {
            for a in SYMBOLS.chars() {
                for b in SYMBOLS.chars().map(Some).chain([None]) {
                    let who = b.map(String::from).unwrap_or_default();
                    let steps = steps_at(&pace, &a.to_string(), &who).expect("a letter or digit");
                    assert_eq!(
                        steps[..CUE_STEPS],
                        [TICK_MS, CUE_GAP_MS],
                        "{name}: {a} {who}"
                    );
                    // And a mark follows: the cue is never all there is.
                    let first = steps.get(CUE_STEPS).copied();
                    assert!(
                        first == Some(pace.dot_ms) || first == Some(pace.dash_ms),
                        "{name}: {a} {who}"
                    );
                }
            }
        }
    }

    /// How much longer than Morse's one dot each pace's pause between
    /// marks is, in ms: what the motor's coast takes of it.
    const COAST_MS: u16 = 20;

    /// The pace to learn at is Morse's proportions at 12 words a minute
    /// (a 100 ms dot), with the motor's coast added to the pause
    /// between marks, and the pause between the symbols stretched to
    /// seven dots: what `morse`'s notes on the research come to.
    #[test]
    fn the_pace_to_learn_at_is_a_novices() {
        let pace = Pace::LEARN;
        assert_eq!(1200 / u32::from(pace.dot_ms), 12);
        assert_eq!(pace.dash_ms, 3 * pace.dot_ms);
        assert_eq!(pace.gap_ms, pace.dot_ms + COAST_MS);
        assert_eq!(pace.symbol_gap_ms, 7 * pace.dot_ms);
    }

    /// The trained pace is the same proportions at 20 words a minute (a
    /// 60 ms dot), the fastest that reading by touch has evidence for.
    #[test]
    fn the_trained_pace_is_twenty_words_a_minute() {
        let pace = Pace::TRAINED;
        assert_eq!(1200 / u32::from(pace.dot_ms), 20);
        assert_eq!(pace.dash_ms, 3 * pace.dot_ms);
        assert_eq!(pace.gap_ms, pace.dot_ms + COAST_MS);
        assert_eq!(pace.symbol_gap_ms, 7 * pace.dot_ms);
    }

    /// Every pair of symbols, and every symbol alone, reads back as
    /// what it was made from, at either pace; and one pace's code is
    /// no code at the other's, so neither can be played for the other
    /// unnoticed.
    #[test]
    fn every_pair_reads_back() {
        for (_, pace) in PACES {
            for a in SYMBOLS.chars() {
                let alone = steps_at(&pace, &a.to_string(), "").expect("a letter or digit");
                assert_eq!(reference::read_at(&pace, &alone), a.to_string());
                for b in SYMBOLS.chars() {
                    let pair =
                        steps_at(&pace, &a.to_string(), &b.to_string()).expect("letters or digits");
                    assert_eq!(reference::read_at(&pace, &pair), format!("{a}{b}"));
                }
            }
        }
        let trained = steps_at(&Pace::TRAINED, "Signal", "Alice").expect("has letters");
        let misread = std::panic::catch_unwind(|| reference::read(&trained));
        assert!(misread.is_err());
    }

    /// The first letter or digit of each, wherever it is in the text
    /// and whatever its case.
    #[test]
    fn the_first_letter_or_digit_counts() {
        let spelt = |app: &str, who: &str| steps(app, who).map(|steps| reference::read(&steps));
        assert_eq!(spelt("signal", "alice").as_deref(), Some("SA"));
        assert_eq!(spelt("WhatsApp", "Familien: Nils").as_deref(), Some("WF"));
        assert_eq!(spelt("Messages", "+47 912 34 567").as_deref(), Some("M4"));
        assert_eq!(spelt("  (K-9 Mail)", "\"Bob\"").as_deref(), Some("KB"));
        assert_eq!(spelt("1Password", "2FA").as_deref(), Some("12"));
        // An accented letter plays as its plain one, and one with no
        // plain letter (another script's) is passed over.
        assert_eq!(spelt("Ærfugl", "Åse").as_deref(), Some("AA"));
        assert_eq!(spelt("Épicerie", "Øyvind").as_deref(), Some("EO"));
        assert_eq!(spelt("Жанна's app", "ßtraße").as_deref(), Some("SS"));
    }

    /// With no sender, or none that ASCII can spell, the app's symbol
    /// plays alone.
    #[test]
    fn no_sender_plays_the_app_alone() {
        for who in ["", "   ", "...", "Жанна", "\u{2026}", "×÷"] {
            let initials = Initials::of("Signal".chars(), who.chars()).expect("the app's");
            assert_eq!(initials.symbols(), 1, "{who:?}");
            let steps = initials.steps(&Pace::LEARN);
            assert_eq!(reference::read(steps.as_slice()), "S", "{who:?}");
        }
    }

    /// With nothing to spell in the app's name, the sender's plays
    /// alone.
    #[test]
    fn no_app_plays_the_sender_alone() {
        for app in ["", "  ", "Почта", "!?"] {
            let initials = Initials::of(app.chars(), "Alice".chars()).expect("the sender's");
            assert_eq!(initials.symbols(), 1, "{app:?}");
            let steps = initials.steps(&Pace::LEARN);
            assert_eq!(reference::read(steps.as_slice()), "A", "{app:?}");
        }
    }

    /// With neither, there's no code: the caller's plain buzz.
    #[test]
    fn nothing_to_spell_is_no_code() {
        assert_eq!(Initials::of("".chars(), "".chars()), None);
        assert_eq!(Initials::of("Почта".chars(), "Жанна".chars()), None);
        assert_eq!(Initials::of("...".chars(), " - ".chars()), None);
    }

    /// How long the codes take, cue included, as [`LONGEST_MS`]'s notes
    /// have it for each pace: the longest of them all (`0 0`), the
    /// range and the median of two letters, the range of one alone, and
    /// some everyday ones.
    #[test]
    fn durations_are_as_documented() {
        struct Documented {
            longest: u32,
            letters: (u32, u32, u32),
            alone: (u32, u32),
            /// `S A`, `E A`, `W M`, `G J`, and `C` alone.
            everyday: [u32; 5],
        }
        let documented = [
            Documented {
                longest: 5_190,
                letters: (1_430, 2_930, 3_950),
                alone: (630, 1_890),
                everyday: [2_290, 1_850, 2_890, 3_530, 1_690],
            },
            Documented {
                longest: 3_390,
                letters: (1_070, 2_010, 2_630),
                alone: (590, 1_370),
                everyday: [1_610, 1_330, 1_970, 2_370, 1_250],
            },
        ];
        for ((name, pace), documented) in PACES.into_iter().zip(documented) {
            let ms =
                |app: &str, who: &str| ms(&steps_at(&pace, app, who).expect("letters or digits"));
            let mut longest = (0, String::new());
            let mut letters = Vec::new();
            for a in SYMBOLS.chars() {
                for b in SYMBOLS.chars() {
                    let ms = ms(&a.to_string(), &b.to_string());
                    if ms > longest.0 {
                        longest = (ms, format!("{a}{b}"));
                    }
                    if a.is_ascii_alphabetic() && b.is_ascii_alphabetic() {
                        letters.push(ms);
                    }
                }
            }
            assert_eq!(longest, (pace.longest_ms(), "00".to_owned()), "{name}");
            assert_eq!(longest.0, documented.longest, "{name}");
            letters.sort_unstable();
            let count = letters.len();
            assert_eq!(count, 26 * 26);
            // (An even number of them: the two in the middle are the same.)
            assert_eq!(letters[count / 2 - 1], letters[count / 2], "{name}");
            assert_eq!(
                (letters[0], letters[count / 2], letters[count - 1]),
                documented.letters,
                "{name}"
            );
            let alone = ('A'..='Z').map(|c| ms(&c.to_string(), ""));
            assert_eq!(
                (alone.clone().min(), alone.max()),
                (Some(documented.alone.0), Some(documented.alone.1)),
                "{name}"
            );
            let everyday = [
                ("Signal", "Alice"),
                ("Email", "Alice"),
                ("WhatsApp", "Mum"),
                ("Gmail", "Jon"),
                ("Calendar", ""),
            ];
            for ((app, who), takes) in everyday.into_iter().zip(documented.everyday) {
                assert_eq!(ms(app, who), takes, "{name}: {app} {who}");
            }
        }
        // The slower pace's is the longest there is.
        assert_eq!(LONGEST_MS, Pace::LEARN.longest_ms());
    }

    /// What `motor_task` and the wearer need of any code, at either
    /// pace: it starts and ends with the motor on, no step is skipped
    /// for having no length, and it fits the steps there's room for.
    #[test]
    fn steps_are_playable() {
        for (name, pace) in PACES {
            for a in SYMBOLS.chars() {
                for b in SYMBOLS.chars().map(Some).chain([None]) {
                    let who = b.map(String::from).unwrap_or_default();
                    let steps = steps_at(&pace, &a.to_string(), &who).expect("a letter or digit");
                    assert!(steps.len() % 2 == 1 && steps.len() <= MAX_STEPS, "{name}");
                    assert!(steps.iter().all(|&ms| ms > 0), "{name}");
                }
            }
            let longest = steps_at(&pace, "0", "0").expect("digits");
            assert_eq!(longest.len(), MAX_STEPS, "{name}");
        }
    }

    /// The shortest code there is: the cue, then a lone dot (`E`).
    /// (That the dot is longer than the tick is the module's own
    /// assertion.)
    #[test]
    fn the_shortest_code_is_a_dot_after_the_cue() {
        for (name, pace) in PACES {
            let e = steps_at(&pace, "Email", "").expect("has letters");
            assert_eq!(e, [TICK_MS, CUE_GAP_MS, pace.dot_ms], "{name}");
        }
    }

    // ==========================================================================
    // Repeats
    // ==========================================================================

    fn key(app: &str, who: &str) -> Key {
        Key::of(app.chars(), who.chars())
    }

    /// The key is of both whole texts: another sender with the same
    /// initial, another app, another case, or the same letters split
    /// elsewhere between app and sender are all something else.
    #[test]
    fn keys_tell_notifications_apart() {
        let signal_alice = key("Signal", "Alice");
        assert_eq!(signal_alice, key("Signal", "Alice"));
        for (app, who) in [
            ("Signal", "Anna"),
            ("Slack", "Alice"),
            ("Signal", "alice"),
            ("Signal", ""),
            ("", "Alice"),
            ("SignalA", "lice"),
            ("Signa", "lAlice"),
            ("Alice", "Signal"),
        ] {
            assert_ne!(signal_alice, key(app, who), "{app}: {who}");
        }
        assert_eq!(key("", ""), key("", ""));
        assert_ne!(key("Åse", ""), key("Ase", ""));
    }

    /// The same again within the window is a repeat; at the window's
    /// end, its code plays again.
    #[test]
    fn the_same_again_soon_repeats() {
        let mut recent = Recent::new();
        let alice = key("Signal", "Alice");
        assert!(!recent.repeats(alice, 1_000));
        assert!(recent.repeats(alice, 1_000));
        assert!(recent.repeats(alice, 1_001));
        assert!(recent.repeats(alice, 1_000 + REPEAT_WINDOW_S - 1));
        assert!(!recent.repeats(alice, 1_000 + REPEAT_WINDOW_S));
        // Which starts a window of its own.
        assert!(recent.repeats(alice, 1_000 + 2 * REPEAT_WINDOW_S - 1));
        assert!(!recent.repeats(alice, 1_000 + 2 * REPEAT_WINDOW_S));
    }

    /// The window runs from the code, not from the last tick: a
    /// conversation that never pauses for five minutes still spells
    /// itself out every five.
    #[test]
    fn ticks_do_not_extend_the_window() {
        let mut recent = Recent::new();
        let alice = key("Signal", "Alice");
        let mut codes = 0;
        // A message a minute, for an hour.
        for minute in 0..60 {
            if !recent.repeats(alice, minute * 60) {
                codes += 1;
            }
        }
        assert_eq!(codes, 60 * 60 / REPEAT_WINDOW_S);
    }

    /// Someone else, or the same person in another app, is no repeat,
    /// even with the same initials.
    #[test]
    fn another_sender_is_no_repeat() {
        let mut recent = Recent::new();
        assert!(!recent.repeats(key("Signal", "Alice"), 10));
        assert!(!recent.repeats(key("Signal", "Anna"), 11));
        assert!(!recent.repeats(key("Slack", "Alice"), 12));
        assert!(recent.repeats(key("Signal", "Alice"), 13));
        assert!(recent.repeats(key("Signal", "Anna"), 14));
        assert!(recent.repeats(key("Slack", "Alice"), 15));
    }

    /// As many conversations as [`RECENT`] can go on at once, each
    /// ticking after its own code; one more takes the place of the one
    /// whose code is oldest, and only that one's.
    #[test]
    fn a_few_conversations_at_once() {
        let mut recent = Recent::new();
        let keys: Vec<Key> = (0..=RECENT)
            .map(|i| key("Signal", &format!("Contact {i}")))
            .collect();
        // Not in order of age: the oldest is the second.
        let played = [30, 10, 40, 20];
        assert_eq!(played.len(), RECENT);
        for (&k, at) in keys.iter().zip(played) {
            assert!(!recent.repeats(k, at));
        }
        for &k in &keys[..RECENT] {
            assert!(recent.repeats(k, 50));
        }
        assert!(!recent.repeats(keys[RECENT], 60));
        assert!(recent.repeats(keys[RECENT], 61));
        assert!(recent.repeats(keys[0], 62));
        assert!(recent.repeats(keys[2], 62));
        assert!(recent.repeats(keys[3], 62));
        // The one forgotten spells itself out again (in the place of
        // the next oldest, the fourth).
        assert!(!recent.repeats(keys[1], 63));
        assert!(!recent.repeats(keys[3], 64));
    }

    /// The clock is seconds in a `u32`, which wraps: the window holds
    /// across the wrap, from either side of it.
    #[test]
    fn the_window_holds_across_the_clocks_wrap() {
        let alice = key("Signal", "Alice");
        let before = u32::MAX - 9;

        let mut recent = Recent::new();
        assert!(!recent.repeats(alice, before));
        assert!(recent.repeats(alice, u32::MAX));
        assert!(recent.repeats(alice, 0));
        assert!(recent.repeats(alice, before.wrapping_add(REPEAT_WINDOW_S - 1)));
        assert!(!recent.repeats(alice, before.wrapping_add(REPEAT_WINDOW_S)));

        // And when the table is full, the oldest is told by age, not by
        // the smaller number: the ones from before the wrap are older.
        let mut recent = Recent::new();
        let keys: Vec<Key> = (0..=RECENT)
            .map(|i| key("Signal", &format!("Contact {i}")))
            .collect();
        assert!(!recent.repeats(keys[0], u32::MAX - 5));
        for (i, &k) in keys.iter().enumerate().take(RECENT).skip(1) {
            assert!(!recent.repeats(k, i as u32));
        }
        assert!(!recent.repeats(keys[RECENT], 20));
        for &k in &keys[1..] {
            assert!(recent.repeats(k, 21));
        }
        assert!(!recent.repeats(keys[0], 22));
    }

    // ==========================================================================
    // The setting
    // ==========================================================================

    /// Nothing stored reads as zero (see `ui_loop::Stored::load`), and
    /// the code is off until the wearer turns it on: only the two
    /// levels' own bytes turn it on, of all 256.
    #[test]
    fn only_a_stored_level_is_on() {
        assert_eq!(Setting::default(), Setting::Off);
        assert_eq!(Setting::Off.to_byte(), 0);
        for byte in 0..=u8::MAX {
            let expected = match byte {
                1 => Setting::Learn,
                2 => Setting::Trained,
                _ => Setting::Off,
            };
            assert_eq!(Setting::from_byte(byte), expected, "{byte}");
        }
    }

    #[test]
    fn the_setting_is_stored_as_it_reads() {
        let all = [Setting::Off, Setting::Learn, Setting::Trained];
        for (i, setting) in all.into_iter().enumerate() {
            assert_eq!(usize::from(setting.to_byte()), i);
            assert_eq!(Setting::from_byte(setting.to_byte()), setting);
            // A tap goes to the next, and three come back round.
            assert_eq!(setting.next(), all[(i + 1) % all.len()]);
            assert_eq!(setting.next().next().next(), setting);
            assert_ne!(setting.name(), setting.next().name());
        }
        assert_eq!(all.map(Setting::name), ["OFF", "LEARN", "TRAINED"]);
    }

    /// Off plays no code, and each level plays its own pace.
    #[test]
    fn each_level_has_its_pace() {
        assert_eq!(Setting::Off.pace(), None);
        assert_eq!(Setting::Learn.pace(), Some(&Pace::LEARN));
        assert_eq!(Setting::Trained.pace(), Some(&Pace::TRAINED));
    }
}

#[cfg(test)]
mod fuzz;

#[cfg(kani)]
mod proofs {
    use super::morse::*;

    /// Any notification's key: any `u32`.
    ///
    /// `Key::of` hashes text, a multiplication a byte, which is slow
    /// work for CBMC and beside the point here: what `Recent` does with
    /// a key doesn't depend on how it was come by.
    fn any_key() -> Key {
        const _: () = assert!(size_of::<Key>() == size_of::<u32>());
        // SAFETY: A struct of one `u32` (checked above to be all there
        // is to it), every value of which is a hash.
        unsafe { core::mem::transmute::<u32, Key>(kani::any()) }
    }

    /// Whatever the app's and the sender's first characters are, there's
    /// a code exactly when one of them is an ASCII letter or digit, and
    /// it's one `motor_task` can play: within the room for its steps,
    /// starting with the cue and ending with the motor on, no step of
    /// no length, and over within [`LONGEST_MS`], itself within five and
    /// a half seconds. Nothing panics (no index past the tables or the
    /// steps).
    #[kani::proof]
    #[kani::unwind(7)]
    fn any_code_is_short_and_playable() {
        let (app, who): (char, char) = kani::any();
        let initials = Initials::of([app], [who]);
        // A letter or digit has a code, or an accented letter whose
        // plain one does (see `plain`).
        let coded = |c: char| plain(c).is_ascii_alphanumeric();
        assert_eq!(initials.is_some(), coded(app) || coded(who));
        let Some(initials) = initials else { return };
        let both = coded(app) && coded(who);
        assert_eq!(initials.symbols(), if both { 2 } else { 1 });

        // At either pace: whichever level the setting has, if it's on.
        let setting = Setting::from_byte(kani::any());
        let Some(pace) = setting.pace() else { return };
        let steps = initials.steps(pace);
        let steps = steps.as_slice();
        assert!(steps.len() % 2 == 1 && steps.len() <= MAX_STEPS);
        // Any one of its steps, rather than each in turn, and the total
        // written out, rather than added up in a loop: a loop over the
        // steps has CBMC unwind every loop here 20 times, not the 6 that
        // a symbol's marks need, which took it four minutes for what
        // this does in seconds.
        let any: usize = kani::any();
        kani::assume(any < steps.len());
        assert!(steps[any] > 0);
        // The cue, and a mark after it.
        assert!(steps.len() > CUE_STEPS);
        assert!(steps[0] == TICK_MS && steps[1] == CUE_GAP_MS);
        let ms = |i: usize| steps.get(i).map_or(0, |&ms| u32::from(ms));
        const _: () = assert!(MAX_STEPS == 21);
        let total = ms(0)
            + ms(1)
            + ms(2)
            + ms(3)
            + ms(4)
            + ms(5)
            + ms(6)
            + ms(7)
            + ms(8)
            + ms(9)
            + ms(10)
            + ms(11)
            + ms(12)
            + ms(13)
            + ms(14)
            + ms(15)
            + ms(16)
            + ms(17)
            + ms(18)
            + ms(19)
            + ms(20);
        assert!(total <= pace.longest_ms());
        assert!(total <= LONGEST_MS && total <= 5_500);
        kani::cover!(steps.len() == MAX_STEPS, "the longest: two digits");
        kani::cover!(total == LONGEST_MS, "0 0, to learn at");
        kani::cover!(
            setting == Setting::Trained && total == pace.longest_ms(),
            "0 0, trained"
        );
        kani::cover!(steps.len() == CUE_STEPS + 1, "a lone dot or dash");
        kani::cover!(!both, "one symbol alone");
        kani::cover!(!app.is_ascii() && both, "an accented letter");
    }

    /// After any six notifications at any times (more than `Recent`
    /// keeps, so some were let go), one more, and then the same again
    /// at any later time, the clock's wrap included:
    ///
    /// - if the first of the two played its code, the second is a
    ///   repeat exactly when it comes within the window of it;
    /// - a repeat changes nothing: it doesn't extend the window, nor
    ///   cost any other notification its place.
    #[kani::proof]
    #[kani::unwind(7)]
    fn a_repeat_is_the_same_within_the_window() {
        let mut recent = Recent::new();
        let mut i = 0;
        while i < RECENT + 2 {
            recent.repeats(any_key(), kani::any());
            i += 1;
        }

        let key = any_key();
        let (now, later): (u32, u32) = kani::any();
        let first = recent.repeats(key, now);
        let before = recent;
        let second = recent.repeats(key, later);

        let since = later.wrapping_sub(now);
        if !first {
            assert_eq!(second, since < REPEAT_WINDOW_S);
        }
        if second {
            assert!(recent == before);
        }
        kani::cover!(first, "a repeat of one of the six");
        kani::cover!(!first && second, "a repeat of the code just played");
        kani::cover!(!first && !second, "too late to be a repeat");
        kani::cover!(!first && second && later < now, "a repeat across the wrap");
    }
}
