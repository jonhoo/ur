//! The watch's flash in the simulator: settings saved by the firmware's
//! own UI loop and storage, kept in a file between runs (`--flash`), loaded
//! at boot, and after switching off and back on, as on the watch.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Runs `script` (written to a file of its own) with `args`; returns
/// whether it succeeded, and what it printed.
fn run(dir: &Path, name: &str, script: &str, args: &[&str]) -> (bool, String) {
    let path = dir.join(name);
    std::fs::write(&path, script).expect("the target dir is writable");
    let output = Command::new(env!("CARGO_BIN_EXE_ur-sim"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .arg(&path)
        .output()
        .expect("the simulator runs");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// A fresh directory for a test's files.
fn dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    dir
}

/// What `settings` printed last (from its first line, the day theme, to
/// the last bond), less the times.
fn settings(log: &str) -> Vec<&str> {
    let lines: Vec<_> = log
        .lines()
        .filter_map(|line| line.split_once("] ").map(|(_, rest)| rest))
        .collect();
    let first = lines
        .iter()
        .rposition(|line| line.starts_with("day theme: "))
        .expect("`settings` ran");
    let last = first
        + lines[first..]
            .iter()
            .position(|line| line.starts_with("bond 2: "))
            .expect("`settings` ran to the end");
    lines[first..=last].to_vec()
}

#[test]
fn settings_survive_between_runs() {
    let dir = dir("flash-between-runs");
    let flash = dir.join("flash.bin");
    let flash = flash.to_str().expect("UTF-8");
    // On the settings screen (right of the clock, past the alarms), a tap
    // on the theme and one on the brightness, saved by the UI loop as on
    // the watch; and an alarm, as the script sets it.
    let (ok, log) = run(
        &dir,
        "first.txt",
        "alarm 1 06:45 on\nleft\nleft\nwait 1s\ntap 40,20\nwait 1s\ntap 40,60\nwait 1s\nsettings\n",
        &["--flash", flash],
    );
    assert!(ok, "{log}");
    let saved = settings(&log);
    assert!(
        saved.iter().any(|s| s.starts_with("alarms: 06:45 on")),
        "{log}"
    );
    for what in ["day theme", "night theme", "brightness"] {
        let stored = saved
            .iter()
            .any(|s| s.starts_with(what) && !s.ends_with("not stored"));
        // Only the group in use has its theme switched.
        assert!(stored || what.contains("theme"), "{what}: {log}");
    }
    assert!(
        saved
            .iter()
            .any(|s| s.contains("theme: ") && !s.ends_with("not stored")),
        "{log}"
    );

    let (ok, log) = run(&dir, "second.txt", "settings\n", &["--flash", flash]);
    assert!(ok, "{log}");
    assert_eq!(settings(&log), saved);

    // Without `--flash`, every run starts erased.
    let (ok, log) = run(&dir, "third.txt", "settings\n", &[]);
    assert!(ok, "{log}");
    assert!(log.contains("alarms: not stored"), "{log}");
}

/// Where a run's THEME tap led: the scheme its `theme: NAME` line names.
fn tapped_to(log: &str) -> &str {
    let (_, rest) = log.rsplit_once("] theme: ").expect("THEME was tapped");
    rest.lines().next().expect("a line")
}

/// Taps THEME on Settings (right of the clock, past the alarms), then
/// lists the settings.
const TAP_THEME: &str = "left\nleft\nwait 1s\ntap 40,20\nwait 1s\nexpect screen-on\nsettings\n";

/// The same, by day in Oslo.
const DAY: &str = "time 2026-06-21 12:00 +02:00\nlocation 59.91 10.75\nwait 2s\n";

/// A watch upgraded from 0.10, which saved each side's theme as an index
/// into retro's schemes (under keys 17 and 18), boots with the same
/// schemes: TERMINAL at night and PARCHMENT by day, the second of each.
/// Once the wearer picks another (whichever comes next, with whatever
/// themes are built in), it's saved by its ID, which boot then goes by.
#[test]
fn themes_saved_as_indices_carry_over() {
    let dir = dir("flash-theme-migration");
    let flash = dir.join("flash.bin");
    let flash = flash.to_str().expect("UTF-8");
    let (ok, log) = run(
        &dir,
        "old.txt",
        "store 17 01\nstore 18 01\n",
        &["--flash", flash],
    );
    assert!(ok, "{log}");

    // At night (the sun's unknown), TERMINAL, as 0.10 had it.
    let night = format!("expect theme terminal\n{TAP_THEME}");
    let (ok, log) = run(&dir, "night.txt", &night, &["--flash", flash]);
    assert!(ok, "{log}");
    let picked = tapped_to(&log);
    assert_ne!(picked, "TERMINAL", "{log}");
    let saved = settings(&log);
    assert!(
        saved
            .iter()
            .any(|s| s.starts_with(&format!("night theme: {picked} ("))),
        "{log}"
    );
    // By day in Oslo, PARCHMENT.
    let day = format!("{DAY}expect theme parchment\n{TAP_THEME}");
    let (ok, log) = run(&dir, "day.txt", &day, &["--flash", flash]);
    assert!(ok, "{log}");
    let picked_by_day = tapped_to(&log).to_owned();
    assert_ne!(picked_by_day, "PARCHMENT", "{log}");

    // Both now saved by ID, which boot goes by, over the old index.
    let (ok, log) = run(&dir, "after.txt", "settings\n", &["--flash", flash]);
    assert!(ok, "{log}");
    let saved = settings(&log);
    assert!(
        saved
            .iter()
            .any(|s| s.starts_with(&format!("night theme: {picked} ("))),
        "{log}"
    );
    let by_day = format!("day theme: {picked_by_day} (");
    assert!(saved.iter().any(|s| s.starts_with(&by_day)), "{log}");
}

/// `palette::id`: a scheme's name's 32-bit FNV-1a hash.
fn id(name: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in name.bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    hash
}

/// A scheme's ID as it's stored (little-endian), as `store` takes it.
fn id_hex(name: &str) -> String {
    id(name)
        .to_le_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A watch that saved a scheme this build hasn't, as when a build with a
/// theme is followed by one without it. Its IDs are written straight into
/// storage, as that build would have saved them, of names no scheme has
/// (no such scheme is in the repository, as only retro is): boot can't
/// tell them from any other scheme's not built in. Each side shows its
/// first scheme then (retro's, first in `themes!`); the IDs stay in flash,
/// for that theme to find again if it comes back, until the wearer picks
/// one for the side, which then saves its own; and nothing gets stuck on
/// the way.
#[test]
fn a_saved_scheme_not_built_in_shows_the_first_until_another_is_picked() {
    let dir = dir("flash-unknown-scheme");
    let flash = dir.join("flash.bin");
    let flash = flash.to_str().expect("UTF-8");
    let (night, day) = (id_hex("NO SUCH SCHEME"), id_hex("NOR THIS ONE"));
    let (ok, log) = run(
        &dir,
        "other.txt",
        &format!("store 43 {night}\nstore 42 {day}\n"),
        &["--flash", flash],
    );
    assert!(ok, "{log}");

    // Boots, falls back on both sides, and saves nothing over the IDs.
    let (ok, log) = run(
        &dir,
        "boot.txt",
        "expect theme arcade\nwait 1m\nsettings\n",
        &["--flash", flash],
    );
    assert!(ok, "{log}");
    let saved = settings(&log);
    let unknown = |side: &str, first: &str| {
        let line = format!("{side} theme: {first} (");
        saved
            .iter()
            .any(|s| s.starts_with(&line) && s.ends_with(", not built in)"))
    };
    assert!(unknown("night", "ARCADE"), "{log}");
    assert!(unknown("day", "HANDHELD"), "{log}");

    // At night, THEME steps on from ARCADE, the first; and that, and only
    // that side, is saved by its own ID.
    let (ok, log) = run(&dir, "night.txt", TAP_THEME, &["--flash", flash]);
    assert!(ok, "{log}");
    let picked = tapped_to(&log).to_owned();
    let saved = settings(&log);
    // As `settings` shows an ID: so this file's hash is the firmware's.
    let line = format!("night theme: {picked} ({:#010x})", id(&picked));
    assert!(saved.contains(&line.as_str()), "{log}");
    let still = |s: &&str| s.starts_with("day theme: HANDHELD") && s.ends_with(", not built in)");
    assert!(saved.iter().any(still), "{log}");

    // By day in Oslo, the same, from HANDHELD.
    let day_tap = format!("{DAY}expect theme handheld\n{TAP_THEME}");
    let (ok, log) = run(&dir, "day.txt", &day_tap, &["--flash", flash]);
    assert!(ok, "{log}");
    let picked_by_day = tapped_to(&log).to_owned();
    let saved = settings(&log);
    let line = format!("day theme: {picked_by_day} ({:#010x})", id(&picked_by_day));
    assert!(saved.contains(&line.as_str()), "{log}");
    assert!(
        saved
            .iter()
            .any(|s| s.starts_with(&format!("night theme: {picked} ("))),
        "{log}"
    );

    // And the storage still reads whole, at the next boot.
    let (ok, log) = run(&dir, "after.txt", "settings\n", &["--flash", flash]);
    assert!(ok, "{log}");
    assert_eq!(settings(&log), saved);
}

/// Settings' FORCE pins which side's schemes show, and is kept across a
/// reboot (the battery running flat, then the charger): at night, FORCE
/// DAY shows the day's first scheme, and THEME then steps through the
/// day's, saving the day's choice. Back to NONE, the night's again.
#[test]
fn force_pins_the_side_across_a_reboot() {
    let dir = dir("flash-force");
    let flash = dir.join("flash.bin");
    let flash = flash.to_str().expect("UTF-8");
    // FORCE is the row under THEME on the look's settings (see retro's):
    // DAY, at a tap.
    let script = "expect theme arcade\nleft\nleft\nwait 1s\ntap 40,40\nwait 1s\n\
                  expect theme handheld\ntap 40,20\nwait 1s\nsettings\n\
                  battery 3300\nwait 90s\nexpect off\nbattery 3500 charging\nwait 5s\n\
                  expect not off\nsettings\n";
    let (ok, log) = run(&dir, "force.txt", script, &["--flash", flash]);
    assert!(ok, "{log}");
    assert!(log.contains("booted"), "{log}");
    assert!(log.contains("force: DAY"), "{log}");
    let picked = tapped_to(&log).to_owned();
    let saved = settings(&log);
    assert!(saved.contains(&"force: DAY"), "{log}");
    assert!(
        saved
            .iter()
            .any(|s| s.starts_with(&format!("day theme: {picked} ("))),
        "{log}"
    );
    assert!(
        saved.iter().any(|s| s == &"night theme: not stored"),
        "{log}"
    );

    // The next run boots forced to day, with the day's pick; then NONE
    // (two more taps, NIGHT then NONE) shows the night's first again.
    let script = format!(
        "expect theme {picked}\nleft\nleft\nwait 1s\ntap 40,40\nwait 1s\nexpect theme arcade\n\
         tap 40,40\nwait 1s\nexpect theme arcade\nsettings\n"
    );
    let (ok, log) = run(&dir, "back.txt", &script, &["--flash", flash]);
    assert!(ok, "{log}");
    assert!(settings(&log).contains(&"force: NONE"), "{log}");
}

/// Every buzz the log has, in order, by its pattern's name.
fn buzzes(log: &str) -> Vec<&str> {
    log.lines()
        .filter_map(|line| line.split_once("buzz: ").map(|(_, buzz)| buzz))
        .collect()
}

/// Taps MORSE, the one row of the settings' NOTIFICATIONS (right of the
/// clock, past the alarms, LOOK and BUTTON GRID), from the screen off
/// (the button wakes it), then goes back to the clock.
const TAP_MORSE: &str =
    "button\nwait 1s\nleft\nleft\nleft\nleft\nwait 1s\ntap 40,20\nwait 1s\nbutton\nwait 1s\n";

/// One from Alice on Signal, then another 20 s on: with MORSE at a
/// level, its code, then a repeat's tick; with it off, the plain buzz
/// twice.
const TWO_FROM_ALICE: &str = "notify Signal Alice\nwait 20s\nnotify Signal Alice\nwait 20s\n";

/// What two from Alice buzz at each level: `S A` after its cue at the
/// level's pace (2.29 s to learn at, 1.61 s trained), then a tick.
const LEARN: [&str; 2] = ["morse, 2 symbols, 2290 ms", "tick"];
const TRAINED: [&str; 2] = ["morse, 2 symbols, 1610 ms", "tick"];
const OFF: [&str; 2] = ["notify", "notify"];

/// The log in parts, split at each of the script's `echo`es of `marks`
/// in turn: what came before the first, between each two, and after
/// the last.
fn parts<'a>(mut log: &'a str, marks: &[&str]) -> Vec<&'a str> {
    let mut parts = Vec::new();
    for mark in marks {
        let (before, after) = log
            .split_once(&format!("] {mark}\n"))
            .expect("the script's echo");
        parts.push(before);
        log = after;
    }
    parts.push(log);
    parts
}

/// MORSE is off on a watch that never stored it: a notification has the
/// plain buzz, and so has the same one again just after, with no code
/// and no repeat's tick. A tap on the row is LEARN, the code at the
/// pace to learn it at (the one just before, which played no code, is
/// no code's repeat, so the next spells itself out); another is
/// TRAINED, the brisk pace; and a third is off again. The level is kept
/// across a reboot (the battery running flat, then the charger) and
/// between runs.
#[test]
fn morse_levels_cycle_and_survive_a_reboot() {
    let dir = dir("flash-morse");
    let flash = dir.join("flash.bin");
    let flash = flash.to_str().expect("UTF-8");
    // Off, as a watch with nothing stored is; then each level. (Five
    // minutes between the levels, or the second's would be a repeat of
    // the first's code: a tick.)
    let script = format!(
        "connect\n{TWO_FROM_ALICE}settings\necho learn\n{TAP_MORSE}{TWO_FROM_ALICE}settings\n\
         echo trained\nwait 5m\n{TAP_MORSE}{TWO_FROM_ALICE}settings\n\
         echo flat\nbattery 3300\nwait 90s\nexpect off\nbattery 3500 charging\nwait 5s\n\
         expect not off\necho rebooted\nconnect\n{TWO_FROM_ALICE}settings\n"
    );
    let (ok, log) = run(&dir, "levels.txt", &script, &["--flash", flash]);
    assert!(ok, "{log}");
    let parts_of = parts(&log, &["learn", "trained", "flat", "rebooted"]);
    let [off, learn, trained, flat, rebooted] = parts_of[..] else {
        panic!("five parts: {log}");
    };
    assert!(settings(off).contains(&"morse: not stored"), "{log}");
    assert_eq!(buzzes(off), OFF, "{log}");
    assert!(settings(learn).contains(&"morse: LEARN"), "{log}");
    assert_eq!(buzzes(learn), LEARN, "{log}");
    assert!(settings(trained).contains(&"morse: TRAINED"), "{log}");
    assert_eq!(buzzes(trained), TRAINED, "{log}");
    // (What buzzes over a flat battery or the charger isn't this
    // test's: only that the watch booted anew.)
    assert!(flat.contains("booted"), "{log}");
    assert!(settings(rebooted).contains(&"morse: TRAINED"), "{log}");
    assert_eq!(buzzes(rebooted), TRAINED, "{log}");

    // The next run boots with the level it had; a tap from the last
    // one turns the code off, and one more starts over at LEARN. (Five
    // minutes on from the trained code, so that nothing at LEARN is a
    // repeat of that.)
    let script = format!(
        "connect\n{TWO_FROM_ALICE}echo off\nwait 5m\n{TAP_MORSE}{TWO_FROM_ALICE}settings\n\
         echo learn\n{TAP_MORSE}{TWO_FROM_ALICE}settings\n"
    );
    let (ok, log) = run(&dir, "round.txt", &script, &["--flash", flash]);
    assert!(ok, "{log}");
    let parts_of = parts(&log, &["off", "learn"]);
    let [trained, off, learn] = parts_of[..] else {
        panic!("three parts: {log}");
    };
    assert_eq!(buzzes(trained), TRAINED, "{log}");
    assert!(settings(off).contains(&"morse: OFF"), "{log}");
    assert_eq!(buzzes(off), OFF, "{log}");
    // Though the same came within the window while it was off: what
    // played no code is no code's repeat.
    assert!(settings(learn).contains(&"morse: LEARN"), "{log}");
    assert_eq!(buzzes(learn), LEARN, "{log}");
}

/// The byte MORSE is stored as: 1 is LEARN and 2 is TRAINED, and
/// anything else is off, as nothing stored is, so only a wearer who
/// picked a level has the code.
#[test]
fn morse_is_off_unless_stored_as_a_level() {
    for (stored, shown, buzz) in [
        ("", "not stored", OFF[0]),
        ("store 46 00\n", "OFF", OFF[0]),
        ("store 46 01\n", "LEARN", LEARN[0]),
        ("store 46 02\n", "TRAINED", TRAINED[0]),
        ("store 46 03\n", "OFF", OFF[0]),
        ("store 46 ff\n", "OFF", OFF[0]),
    ] {
        let dir = dir("flash-morse-stored");
        let flash = dir.join("flash.bin");
        let flash = flash.to_str().expect("UTF-8");
        let (ok, log) = run(&dir, "store.txt", stored, &["--flash", flash]);
        assert!(ok, "{log}");
        let script = "settings\nconnect\nnotify Signal Alice\nwait 20s\n";
        let (ok, log) = run(&dir, "boot.txt", script, &["--flash", flash]);
        assert!(ok, "{log}");
        assert!(
            settings(&log).contains(&format!("morse: {shown}").as_str()),
            "{stored}: {log}"
        );
        assert_eq!(buzzes(&log), [buzz], "{stored}: {log}");
    }
}

#[test]
fn switching_off_and_on_boots_from_flash() {
    let dir = dir("flash-reboot");
    // A critically low battery switches the watch off, and the charger
    // wakes it: a new boot, which loads the alarm from flash, and knows the
    // time again only because the phone's connected, and sets it.
    let script = "\
time 2026-11-09 07:29:50 +01:00
connect
alarm 1 07:45 on
battery 3300
wait 90s
expect off
battery 3500 charging
wait 5s
expect not off
until 07:45
expect buzzing
";
    let (ok, log) = run(&dir, "reboot.txt", script, &[]);
    assert!(ok, "{log}");
    assert!(log.contains("booted"), "{log}");
    assert!(
        log.contains("the phone reconnected, and set the time"),
        "{log}"
    );
}

#[test]
fn a_flash_file_of_the_wrong_size_is_refused() {
    let dir = dir("flash-wrong-size");
    let flash = dir.join("flash.bin");
    std::fs::write(&flash, [0xFF; 100]).expect("the target dir is writable");
    let (ok, log) = run(
        &dir,
        "script.txt",
        "settings\n",
        &["--flash", flash.to_str().expect("UTF-8")],
    );
    assert!(!ok);
    assert!(log.contains("the storage region is 12288"), "{log}");
}

/// A one-off alarm from the phone ringing at the same minute as one of the
/// watch's own (the host fuzzer's persistence check found this): both turn
/// themselves off as they ring together, but only the watch's was saved,
/// as the phone's were saved only when one of theirs was the alarm that
/// rang (the watch's, listed first, is). Booted again before the phone
/// next syncs, the watch had the phone's alarm on again, and it rang
/// again the next morning.
#[test]
fn a_phone_alarm_rung_with_the_watchs_is_saved() {
    let dir = dir("flash-phone-alarm-rang");
    let script = "\
time 2026-11-09 06:59:30 +01:00
connect
gb GB({\"t\":\"alarm\",\"d\":[{\"h\":7,\"m\":0,\"rep\":0,\"on\":true}]})
alarm 1 07:00 on
until 07:00
expect buzzing
wait 1s
settings
# Switched off (a flat battery) and on again (the charger): it boots from
# flash, and the phone sets the time, but sends no alarms.
battery 3300
wait 5m
expect off
battery 3500 charging
wait 5s
expect not off
until 07:00
expect not buzzing
";
    let (ok, log) = run(&dir, "rang.txt", script, &[]);
    assert!(ok, "{log}");
    let saved = settings(&log);
    assert!(
        saved.iter().any(|s| s.starts_with("alarms: 07:00 off")),
        "{log}"
    );
    assert!(
        saved.contains(&"phone alarms: 07:00 Rang (days 0000000)"),
        "{log}"
    );
    assert!(log.contains("booted"), "{log}");
}
