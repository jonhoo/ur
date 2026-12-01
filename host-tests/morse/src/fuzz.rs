//! Fuzzing, with Bolero: the tests above try every pair of symbols, as
//! one-character texts; these try any texts, and any run of
//! notifications over time, against a second telling of each.
//!
//! `cargo test` runs each harness over a few hundred random inputs (and
//! any saved in a corpus), so they're regression tests too. To fuzz one
//! properly (nightly, for the sanitizer):
//!
//! ```text
//! cargo +nightly bolero test fuzz::any_texts_spell_their_initials --engine libfuzzer -T 10min
//! ```

use super::morse::{Initials, Key, LONGEST_MS, MAX_STEPS, Pace, RECENT, REPEAT_WINDOW_S, Recent};
use super::reference;

/// Text from fuzzed bytes, as `Text::chars` gives the firmware a
/// notification's: Latin-1, so about a quarter of it letters and digits
/// Morse has, among punctuation, controls, and letters it hasn't.
fn text_of(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// Any app and sender: the code spells the first letter or digit of
/// each that has a code (an accented one as its plain letter: see
/// `reference::plain`), read back by the reference tree, or there's none if
/// neither has one; it fits the motor's steps and [`LONGEST_MS`]; and
/// the key is the same for the same texts.
#[test]
fn any_texts_spell_their_initials() {
    bolero::check!()
        .with_type::<(Vec<u8>, Vec<u8>)>()
        .for_each(|(app, who)| {
            let (app, who) = (text_of(app), text_of(who));
            let expected = reference::initials(&app, &who);
            let initials = Initials::of(app.chars(), who.chars());
            assert_eq!(initials.is_some(), !expected.is_empty(), "{app:?} {who:?}");
            if let Some(initials) = initials {
                let steps = initials.steps(&Pace::LEARN);
                let steps = steps.as_slice();
                assert_eq!(reference::read(steps), expected, "{app:?} {who:?}");
                assert_eq!(usize::from(initials.symbols()), expected.len());
                assert!(steps.len() <= MAX_STEPS);
                let ms: u32 = steps.iter().map(|&ms| u32::from(ms)).sum();
                assert!(ms <= LONGEST_MS, "{ms}");
            }
            assert_eq!(
                Key::of(app.chars(), who.chars()),
                Key::of(app.chars(), who.chars())
            );
            // The app and sender aren't one text run together. (Two
            // different texts with one hash are possible, but not by a
            // fuzzer's chance.)
            if !who.is_empty() {
                let run_together = format!("{app}{who}");
                assert_ne!(
                    Key::of(app.chars(), who.chars()),
                    Key::of(run_together.chars(), "".chars()),
                    "{app:?} {who:?}"
                );
            }
        });
}

/// Any run of notifications from as many conversations as [`Recent`]
/// keeps (so none is let go), each some seconds after the last, from any
/// start (near the `u32` clock's wrap too): each is a repeat exactly
/// when its code last played within the window, by a record of them all
/// on a clock that doesn't wrap.
#[test]
fn any_conversations_repeat_within_the_window() {
    bolero::check!()
        .with_type::<(u32, bool, Vec<(u8, u16)>)>()
        .for_each(|(start, near_wrap, notifications)| {
            let keys: Vec<Key> = (0..RECENT)
                .map(|i| Key::of("Signal".chars(), format!("Contact {i}").chars()))
                .collect();
            let mut now = if *near_wrap {
                u64::from(u32::MAX) - u64::from(*start % 2_000)
            } else {
                u64::from(*start)
            };
            let mut recent = Recent::new();
            let mut played: [Option<u64>; RECENT] = [None; RECENT];
            for &(who, after) in notifications {
                // Mostly soon after the last, as a conversation goes;
                // now and then hours later.
                now += u64::from(if after % 4 == 0 { after } else { after % 400 });
                let who = usize::from(who) % RECENT;
                let expected = played[who].is_some_and(|at| now - at < u64::from(REPEAT_WINDOW_S));
                if !expected {
                    played[who] = Some(now);
                }
                // The firmware's clock: the seconds, cut to a `u32`.
                assert_eq!(
                    recent.repeats(keys[who], now as u32),
                    expected,
                    "contact {who} at {now}"
                );
            }
        });
}
