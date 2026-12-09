//! The simulator's scripts, run as a user would: each in a process of its
//! own, since the firmware's modules keep their state in statics (the
//! clock, the location, the motor's request), and the mock clock is one
//! per process.
//!
//! `tour.txt` checks itself with `expect`; this checks that it, the
//! README's screenshots, Gadgetbridge's lines, and each built-in theme's
//! README screenshots (`src/themes/<name>/shots.txt`) run to the end, and
//! that every screenshot they take is the approved one, pixel for pixel;
//! and that each theme's every screen (`screens.txt`) draws.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn run(script: &str, args: &[&str]) -> (bool, String) {
    let output = sim(&[args, &[script]].concat());
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn sim(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ur-sim"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .output()
        .expect("the simulator runs")
}

/// A fresh directory for a test's screenshots.
fn out(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

// ==============================================================================
// Screenshots, against the approved ones
// ==============================================================================
//
// The simulator draws deterministically: a script's screenshots are the
// same on every run, on every computer. So each script's are committed,
// as approved, and every run must draw exactly those, or something
// changed what the watch shows. A change that's meant to is approved by
// running the tests with `UPDATE_SHOTS=1`, which makes the approved
// images what the scripts drew (adding new ones, and deleting those no
// longer taken), for the commit to include: its diff then shows the new
// screens. (CI renders the same scripts for a PR and its base, and posts
// the differences on the PR: see .github/workflows/screenshots.yml.)

/// A script whose screenshots are checked.
struct Shots<'a> {
    /// What to call its run, under the target directory's `shots/`.
    name: &'a str,
    script: &'a str,
    /// Where its approved screenshots are, from sim/.
    approved: &'a str,
    /// Approved images that aren't the script's to check, or to update.
    unchecked: &'a [&'a str],
}

/// Whether to approve what the scripts draw, rather than check it.
fn updating() -> bool {
    std::env::var_os("UPDATE_SHOTS").is_some_and(|v| !v.is_empty() && v != "0")
}

/// Every PNG directly in `dir`, by name; none if it doesn't exist (a new
/// script's, before its first approval).
fn pngs(dir: &Path) -> BTreeSet<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return BTreeSet::new();
    };
    entries
        .map(|entry| entry.expect("the directory lists").file_name())
        .map(|name| name.into_string().expect("screenshots have UTF-8 names"))
        .filter(|name| name.ends_with(".png"))
        .collect()
}

/// Runs `shots.script`, and checks its screenshots against the approved
/// ones (or, with `UPDATE_SHOTS`, approves them). Returns its log.
fn check_shots(shots: Shots) -> String {
    let dir = out(&format!("shots/{}", shots.name));
    let rendered = dir.join("rendered");
    let (ok, log) = run(shots.script, &["--out", rendered.to_str().expect("UTF-8")]);
    assert!(ok, "{log}");
    for unchecked in shots.unchecked {
        let _ = std::fs::remove_file(rendered.join(unchecked));
    }
    let approved = Path::new(env!("CARGO_MANIFEST_DIR")).join(shots.approved);
    let checked = |names: BTreeSet<String>| -> BTreeSet<String> {
        names
            .into_iter()
            .filter(|name| !shots.unchecked.contains(&name.as_str()))
            .collect()
    };
    let (old, new) = (checked(pngs(&approved)), checked(pngs(&rendered)));

    if updating() {
        std::fs::create_dir_all(&approved).expect("the approved directory can be created");
        let mut changes = Vec::new();
        for gone in old.difference(&new) {
            std::fs::remove_file(approved.join(gone)).expect("approved images can be deleted");
            changes.push(format!("removed {gone}"));
        }
        for shot in &new {
            let (from, to) = (rendered.join(shot), approved.join(shot));
            // Only what changed, so the rest keep their timestamps.
            if std::fs::read(&from).ok() != std::fs::read(&to).ok() {
                std::fs::copy(&from, &to).expect("approved images can be written");
                let kind = if old.contains(shot) {
                    "changed"
                } else {
                    "added"
                };
                changes.push(format!("{kind} {shot}"));
            }
        }
        // A test that approves passes, and cargo test shows nothing of a
        // passing test's output, so an approval would look exactly like a
        // clean check. It says so, then, on stderr itself: libtest
        // captures only `print!`/`eprint!`, not writes to the handle.
        // (It still passes, so that approving can be scripted.)
        use std::io::Write as _;
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(
            stderr,
            "\nUPDATE_SHOTS: approving {}'s screenshots in sim/{}, not checking them: {}",
            shots.script,
            shots.approved,
            if changes.is_empty() {
                "none changed".to_string()
            } else {
                changes.join(", ")
            }
        );
        return log;
    }

    // `--diff` compares whole directories: the approved images this checks
    // (not the unchecked) go in one of their own.
    let expected = dir.join("approved");
    std::fs::create_dir_all(&expected).expect("the target dir is writable");
    for shot in &old {
        std::fs::copy(approved.join(shot), expected.join(shot))
            .expect("the target dir is writable");
    }
    let differences = dir.join("differences");
    let diff = sim(&[
        "--diff",
        expected.to_str().expect("UTF-8"),
        rendered.to_str().expect("UTF-8"),
        "--out",
        differences.to_str().expect("UTF-8"),
    ]);
    if diff.status.success() {
        return log;
    }

    // Each difference, by what it means here: a changed screen (and where
    // to see how), a new one, or one no longer taken.
    let report = std::fs::read_to_string(differences.join("report.tsv")).unwrap_or_default();
    let mut message = format!(
        "{}'s screenshots aren't the approved ones (in sim/{}). Each that \
         differs has an image of it before, after, and where (magenta), side by side:\n",
        shots.script, shots.approved
    );
    for line in report.lines() {
        let mut fields = line.split('\t');
        let (Some(kind), Some(shot), differ) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        let at = |dir: &Path| dir.join(shot).display().to_string();
        message += &match kind {
            "changed" => format!(
                "- {shot} differs, in {} pixels: {}\n",
                differ.unwrap_or("?"),
                at(&differences.join("changed"))
            ),
            "added" => format!("- {shot} is new, not approved yet: {}\n", at(&rendered)),
            "removed" => format!("- {shot} is missing: approved, but no longer taken\n"),
            _ => format!("- {line}\n"),
        };
    }
    // Not a difference, then, but the comparison failing.
    if report.is_empty() {
        message += &String::from_utf8_lossy(&diff.stderr);
    }
    panic!(
        "{message}\nIf that's intended, approve them (from sim/), and commit what changes:\n\n    \
         UPDATE_SHOTS=1 cargo test\n"
    );
}

#[test]
fn the_tour() {
    check_shots(Shots {
        name: "tour",
        script: "tour.txt",
        approved: "shots/tour",
        unchecked: &[],
    });
}

/// The hidden puzzle, 2^ (see src/game.rs): finding it, playing it, the
/// best score, leaving it and finding it again after a reboot, and a
/// game over, from a board in flash. Drawn the same in every theme, so
/// once, in the default one.
#[test]
fn the_game() {
    check_shots(Shots {
        name: "game",
        script: "game.txt",
        approved: "shots/game",
        unchecked: &[],
    });
}

/// The README's own screenshots, so it can't go stale: approving these
/// updates it. Only its PNGs: the GIFs beside them are readme-gifs.txt's
/// (see tests/record.rs), which this neither checks nor touches.
#[test]
fn the_readme_screenshots() {
    check_shots(Shots {
        name: "readme-screenshots",
        script: "readme-screenshots.txt",
        approved: "../docs/screenshots",
        // The README's Info screen shows a release's version and commit
        // (see readme-screenshots.txt), which the tests' build never has.
        // The tour checks the screen itself.
        unchecked: &["info.png"],
    });
}

// ==============================================================================
// Each theme's screens
// ==============================================================================
//
// A theme has two scripts. `shots.txt` takes its README's few
// screenshots (each scheme's clock face, Last night and LOOK a side,
// the dim look's glance and notification), the only ones approved and
// committed: every approval of a PNG is another Git LFS object. And
// `screens.txt` goes round every screen, a side each, which is only run:
// to see that no screen of any theme panics, fails a debug assertion
// (Retro's text that must fit, say) or breaks its script. It compares no
// pixels: the tour checks most of Retro's screens', and a PR's
// screenshot comment shows any README shot that changed.

/// The built-in themes' directories' names, under `src/themes/`: just the
/// default with `--no-default-features`, every one with `--features
/// themes-all` (as CI runs them too).
fn built_themes() -> Vec<&'static str> {
    // `theme-<name>`, in `src/themes/<name>/` (see the build script).
    let built: Vec<_> = env!("UR_THEME_FEATURES")
        .split(',')
        .filter(|f| !f.is_empty())
        .map(|f| f.trim_start_matches("theme-"))
        .collect();
    assert!(!built.is_empty(), "no theme built in");
    built
}

fn themes_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/themes")
}

/// Each theme's README screenshots (`src/themes/<name>/`: `shots.txt`
/// takes them, into `shots/`), against the approved ones, and that its
/// README shows each, and no other. Each theme is listed in
/// `src/themes/README.md`, too.
#[test]
fn every_themes_screenshots() {
    let themes = themes_dir();
    let index = std::fs::read_to_string(themes.join("README.md")).expect("src/themes/README.md");
    for name in built_themes() {
        for file in ["shots.txt", "README.md"] {
            assert!(
                themes.join(name).join(file).is_file(),
                "src/themes/{name}/ has no {file}, for its screenshots"
            );
        }
        assert!(
            index.contains(&format!("({name}/)")),
            "src/themes/README.md doesn't list {name}: add a line with a link to ({name}/)"
        );
        check_shots(Shots {
            name: &format!("theme-{name}"),
            script: &format!("../src/themes/{name}/shots.txt"),
            approved: &format!("../src/themes/{name}/shots"),
            unchecked: &[],
        });

        // What's approved is what the README shows: a shot it doesn't is
        // an LFS object for nothing, and one it shows that isn't there,
        // a broken image. (Checked or approved above, `shots/` is what
        // the script drew.)
        let readme = std::fs::read_to_string(themes.join(name).join("README.md"))
            .expect("the theme's README reads");
        let shown: BTreeSet<String> = readme
            .split("shots/")
            .skip(1)
            .filter_map(|after| {
                let end = after.find(".png")?;
                let file = &after[..end];
                file.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
                    .then(|| format!("{file}.png"))
            })
            .collect();
        let approved = pngs(&themes.join(name).join("shots"));
        let unshown: Vec<_> = approved.difference(&shown).collect();
        let missing: Vec<_> = shown.difference(&approved).collect();
        assert!(
            unshown.is_empty() && missing.is_empty(),
            "src/themes/{name}/README.md must show exactly shots.txt's screenshots: \
             not shown: {unshown:?}; shown, but not taken: {missing:?}"
        );
    }
}

/// Each theme's README, and its row in `src/themes/README.md`, link to
/// the published simulator showing it (`?theme=<name>`; see
/// `web/ur.js`). That the page then picks a scheme of that theme from
/// each link is `web/smoke.mjs`'s to check (`web/check.sh`), as it
/// runs the page's own code.
#[test]
fn every_theme_links_live() {
    let themes = themes_dir();
    let index = std::fs::read_to_string(themes.join("README.md")).expect("src/themes/README.md");
    for name in built_themes() {
        let link = format!("(https://jonhoo.github.io/ur/sim/?theme={name})");
        let readme = std::fs::read_to_string(themes.join(name).join("README.md"))
            .expect("the theme's README reads");
        assert!(
            readme.contains(&format!("[Try it live]{link}")),
            "src/themes/{name}/README.md has no \"Try it live\" link under its title: \
             add `[Try it live]{link}`"
        );
        let row = index
            .lines()
            .find(|line| line.contains(&format!("({name}/)")))
            .unwrap_or_else(|| panic!("src/themes/README.md has no row for {name}"));
        assert!(
            row.contains(&link),
            "src/themes/README.md's row for {name} doesn't link {link}"
        );
    }
}

/// Each theme's every screen (`src/themes/<name>/screens.txt`), run to the
/// end, without writing a screenshot (`--no-shots`): a smoke test.
#[test]
fn every_themes_screens() {
    let themes = themes_dir();
    for name in built_themes() {
        let script = format!("../src/themes/{name}/screens.txt");
        assert!(
            themes.join(name).join("screens.txt").is_file(),
            "src/themes/{name}/ has no screens.txt, to go round every screen"
        );
        let (ok, log) = run(&script, &["--no-shots"]);
        assert!(ok, "{script}:\n{log}");
    }
}

#[test]
fn a_failed_expectation_fails_the_run() {
    let dir = out("failing");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(&script, "button\nexpect screen-on\n").expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(!ok);
    assert!(log.contains(":2: expected screen-on"), "{log}");
}

#[test]
fn the_quiet_night_leaves_idle_mode_while_the_screen_is_used() {
    let dir = out("quiet-idle");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    // The button for the time, in the quiet night: dim, the panel in idle
    // mode (~8 Hz). A swipe is the wearer using the screen: still dim,
    // but out of idle mode (where the sweep between screens stuttered),
    // and so until the screen goes off. The next look is in idle mode
    // again, and the press that puts the screen out isn't use of it.
    // (Each press comes 3 s after the one before: within 2 s, two are the
    // double press that ends the quiet night.)
    std::fs::write(
        &script,
        "time 2026-11-10 23:40\nasleep on\nwait 2m\nexpect quiet-night\n\
         button\nwait 1s\nexpect dim\nexpect idle\n\
         left\nwait 1s\nexpect dim\nexpect not idle\n\
         right\nwait 1s\nexpect clock\nexpect not idle\n\
         wait 11s\nexpect not screen-on\n\
         button\nwait 3s\nexpect idle\n\
         button\nwait 3s\nexpect not screen-on\n\
         button\nwait 1s\nexpect quiet-night\nexpect idle\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

#[test]
fn a_held_finger_is_a_long_press_while_still_down() {
    let dir = out("press");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    // On the alarms screen, a long press switches an alarm on, and buzzes,
    // once the finger has been still for 0.6 s: before it lifts.
    std::fs::write(
        &script,
        "left\nwait 1s\npress 20,40\nwait 590ms\nexpect not buzzing\n\
         wait 20ms\nexpect buzzing\nlift\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    assert!(log.contains("long press at (20,40)"), "{log}");
}

// ==============================================================================
// The alarm editor
// ==============================================================================

/// Runs `script` from the alarms screen with ALARM 1's editor open
/// (07:00, off, as a fresh watch has it), and returns the log, with the
/// screenshots it took in `name`'s directory.
fn in_the_editor(name: &str, script: &str) -> (PathBuf, String) {
    let dir = out(name);
    let path = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &path,
        format!("left\nwait 1s\ntap 20,40\nwait 1s\n{script}"),
    )
    .expect("the target dir is writable");
    let (ok, log) = run(
        path.to_str().expect("UTF-8"),
        &["--out", dir.to_str().expect("UTF-8")],
    );
    assert!(ok, "{log}");
    (dir, log)
}

/// What each `settings` in a script's log said the flash has for the
/// alarms (up to the smart wake), in order.
fn stored_alarms(log: &str) -> Vec<&str> {
    log.lines()
        .filter_map(|line| line.split_once("] alarms: "))
        .map(|(_, alarms)| alarms.split(';').next().expect("split yields one"))
        .collect()
}

/// What the firmware's log said of the alarms (`alarm: ...`) and of
/// locking touch (`touch: ...`), in order.
fn alarm_log(log: &str) -> Vec<&str> {
    log.lines()
        .filter_map(|line| line.split_once("] "))
        .map(|(_, said)| said)
        .filter(|said| said.starts_with("alarm: ") || said.starts_with("touch: "))
        .collect()
}

/// The editor's time follows the finger while it's down: a minute for
/// every 3 canvas pixels past the first 20 panel pixels, drawn as it
/// goes, but only set (and saved) once the finger lifts, at the very
/// minute it showed then: not the nearest five, as a swipe's steps are.
#[test]
fn the_editors_minutes_follow_a_dragged_finger() {
    let (dir, log) = in_the_editor(
        "editor-drag-minutes",
        "shot before.png\n\
         # Down on the minutes, and up 33 panel pixels: 4 canvas pixels\n\
         # past the slack, a minute (and not yet two).\n\
         press 60,50\npress 60,39\nshot one.png\nsettings\n\
         # 75 pixels: 18 canvas pixels, 6 minutes, where it stays.\n\
         press 60,25\nshot six.png\nsettings\n\
         lift\nshot lifted.png\nsettings\n\
         # And back down again, into the hour before: 30 canvas pixels,\n\
         # 10 minutes.\n\
         press 60,20\npress 60,57\nlift\nsettings\n",
    );
    assert!(log.contains("drag by -4 at (60,50)"), "{log}");
    assert!(log.contains("drag by -18 at (60,50)"), "{log}");
    assert!(log.contains("drag by 30 at (60,20)"), "{log}");
    // Nothing's saved until the lift (a fresh watch has nothing stored).
    assert_eq!(
        stored_alarms(&log),
        [
            "not stored",
            "not stored",
            "07:06 off, 07:30 off",
            "06:56 off, 07:30 off"
        ],
        "{log}"
    );
    // Each step of the way was drawn, and the lift changed nothing on
    // screen: three different screens, the last of them twice.
    let shot =
        |name: &str| std::fs::read(dir.join(format!("{name}.png"))).expect("the shot was taken");
    let shots: BTreeSet<Vec<u8>> = ["before", "one", "six"].map(shot).into();
    assert_eq!(shots.len(), 3, "{log}");
    assert!(shot("six") == shot("lifted"), "{log}");
}

/// The hours go a step every 6 canvas pixels, a timer's minutes every 3,
/// as an alarm's do (within what a timer can be), and a drag
/// that comes back to where it started changes nothing: not even as the
/// tap its touch then is, on the button it started on.
#[test]
fn the_editors_drags_go_by_what_they_change() {
    let (_, log) = in_the_editor(
        "editor-drag-fields",
        "# The hours: 60 panel pixels up, 40 past the slack, 13 canvas\n\
         # pixels, 2 hours.\n\
         press 20,50\npress 20,30\nlift\nsettings\n\
         # From DONE, up and back: no drag, and no DONE.\n\
         press 60,70\npress 60,50\npress 60,70\nlift\nsettings\n\
         button\nwait 1s\n\
         # TIMER 2 (3 minutes): 10 canvas pixels up are 3 minutes more;\n\
         # down as far as the screen goes, it stops at 1.\n\
         tap 60,56\nwait 1s\n\
         press 60,50\npress 60,33\nlift\nsettings\n\
         press 60,10\npress 60,79\nlift\nsettings\n",
    );
    let stored: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once("] alarms: "))
        .map(|(_, alarms)| alarms)
        .collect();
    let rest = "07:30 off; smart wake off (weekdays 07:00, weekends 09:00); timers 10 min,";
    assert_eq!(
        stored,
        [
            format!("09:00 off, {rest} 3 min"),
            format!("09:00 off, {rest} 3 min"),
            format!("09:00 off, {rest} 6 min"),
            format!("09:00 off, {rest} 1 min"),
        ],
        "{log}"
    );
}

/// A finger dragging the hours down over the alarm's switch (a timer's
/// START), which the touch controller cuts on the way: it reports a
/// lift, and the finger 33 panel pixels further on 10 ms later, as the
/// sealed watch's did to a slide. Still the one drag, which goes on to
/// where the finger ends up, and not a tap on the switch it was over
/// when it came back (which is what switched the wearer's timer on).
#[test]
fn a_drag_the_touch_controller_cut_goes_on_and_taps_nothing() {
    let (_, log) = in_the_editor(
        "editor-drag-cut",
        "# Down 75 panel pixels: 18 canvas pixels past the slack, 3 hours.
         press 20,30
press 20,55
         # Cut, and back over the switch: 29 canvas pixels, 4 hours.
         blip 10 20,66
         # 6 panel pixels on: under a tap's drift, from there.
         press 20,68
lift
settings
",
    );
    assert!(log.contains("drag by 18 at (20,30)"), "{log}");
    assert!(log.contains("drag by 29 at (20,30)"), "{log}");
    assert!(log.contains("drag by 31 at (20,30)"), "{log}");
    // The one tap is the one that opened the editor.
    assert_eq!(log.matches("input: tap at").count(), 1, "{log}");
    // 31 canvas pixels down: five hours back, and still off.
    assert_eq!(stored_alarms(&log), ["02:00 off, 07:30 off"], "{log}");
}

/// A finger that skips off the glass for longer than the touch task
/// waits (50 ms, as in the sealed watch's log), at the bottom of a drag
/// over the alarm's switch: what's left of the slide is a tap there, to
/// the touch task, and nothing to the editor, so soon after the drag.
/// A tap on the switch once the finger could have meant it still
/// switches.
#[test]
fn a_tap_straight_after_a_drag_in_the_editor_is_ignored() {
    let (_, log) = in_the_editor(
        "editor-drag-skip",
        "# Down 96 panel pixels over the switch, 4 hours; then off the
         # glass, and back 50 ms on, 6 panel pixels back up.
         press 20,30
press 20,62
blip 50 20,60
lift
settings
         # The same again, but back 0.2 s on: a tap that was meant.
         press 20,30
press 20,62
blip 200 20,60
lift
settings
",
    );
    assert_eq!(log.matches("input: tap at (20,60)").count(), 2, "{log}");
    assert_eq!(
        stored_alarms(&log),
        ["03:00 off, 07:30 off", "23:00 on, 07:30 off"],
        "{log}"
    );
}

/// A swipe is still worth a step, as it was before the time followed the
/// finger: one too short for its drag to move the time (a flick), and one
/// that comes as a gesture, with no finger to follow (the dev kit's
/// injected swipes, the simulator's arrow keys).
#[test]
fn a_swipe_in_the_editor_still_steps_the_time() {
    let (_, log) = in_the_editor(
        "editor-swipe",
        "# 27 panel pixels up: 2 canvas pixels' drag, just short of a\n\
         # minute.\n\
         press 60,50\npress 60,41\nlift\nsettings\n\
         up 60,40\nsettings\ndown 20,40\nsettings\n",
    );
    assert_eq!(
        stored_alarms(&log),
        [
            "07:05 off, 07:30 off",
            "07:10 off, 07:30 off",
            "06:10 off, 07:30 off"
        ],
        "{log}"
    );
}

/// A drag in progress when the editor closes under it (the button, here)
/// settles as if the finger had lifted: what showed is what's set. The
/// rest of that touch is then the alarms screen's, where a swipe up goes
/// nowhere.
#[test]
fn closing_the_editor_settles_a_drag() {
    let (_, log) = in_the_editor(
        "editor-drag-closed",
        "press 60,50\npress 60,31\nbutton\nsettings\npress 60,20\nlift\nsettings\n",
    );
    assert_eq!(
        stored_alarms(&log),
        ["07:04 off, 07:30 off", "07:04 off, 07:30 off"],
        "{log}"
    );
}

/// DONE switches an alarm on, whether or not its time was changed: the
/// plain alarms and the smart wake (whose DONE is on its second page).
#[test]
fn done_switches_an_alarm_on() {
    let (_, log) = in_the_editor(
        "editor-done",
        "tap 60,70\nwait 1s\nsettings\n\
         # The smart wake: NEXT, then DONE.\n\
         tap 20,20\nwait 1s\ntap 60,70\nwait 1s\ntap 60,70\nwait 1s\nsettings\n",
    );
    let stored: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once("] alarms: "))
        .map(|(_, alarms)| alarms)
        .collect();
    assert_eq!(
        stored,
        [
            "07:00 on, 07:30 off; smart wake off (weekdays 07:00, weekends 09:00); \
             timers 10 min, 3 min",
            "07:00 on, 07:30 off; smart wake on (weekdays 07:00, weekends 09:00); \
             timers 10 min, 3 min",
        ],
        "{log}"
    );
}

/// But not one the wearer switched in the editor: DONE leaves that as
/// they left it, or there'd be no switching an alarm off there. Nor does
/// the button, which only closes the editor; nor is a timer's DONE a
/// START.
#[test]
fn done_leaves_a_switch_the_wearer_set() {
    let (_, log) = in_the_editor(
        "editor-done-switched",
        "# On, off, DONE: off.\n\
         tap 20,70\ntap 20,70\ntap 60,70\nwait 1s\nsettings\n\
         # Open again, a step up, and the button: still off.\n\
         tap 20,40\nwait 1s\nup 60,40\nbutton\nwait 1s\nsettings\n\
         # Open again: this time DONE switches it on.\n\
         tap 20,40\nwait 1s\ntap 60,70\nwait 1s\nsettings\n\
         # On, then switched off and DONE: off.\n\
         tap 20,40\nwait 1s\ntap 20,70\ntap 60,70\nwait 1s\nsettings\n\
         # TIMER 2 (3 minutes): DONE doesn't start it.\n\
         tap 60,56\nwait 1s\ntap 60,70\nwait 4m\nexpect not buzzed\n",
    );
    assert_eq!(
        stored_alarms(&log),
        [
            "07:00 off, 07:30 off",
            "07:05 off, 07:30 off",
            "07:05 on, 07:30 off",
            "07:05 off, 07:30 off"
        ],
        "{log}"
    );
    // And the log says every change to a switch, DONE's too, and what
    // each visit to the editor left: an alarm that rings unasked for is
    // then traced to the touch that set it.
    assert_eq!(
        alarm_log(&log),
        [
            "alarm: At(0) switched, on: true",
            "alarm: At(0) switched, on: false",
            "alarm: At(0) set to 7:00, on: false",
            "alarm: At(0) set to 7:05, on: false",
            "alarm: At(0) switched on by DONE",
            "alarm: At(0) set to 7:05, on: true",
            "alarm: At(0) switched, on: false",
            "alarm: At(0) set to 7:05, on: false",
            "alarm: Timer(1) set to 0:03, on: false",
        ],
        "{log}"
    );
}

// ==============================================================================
// Something resting on the screen
// ==============================================================================
//
// Bedding switched an alarm on, on the sealed watch, two nights running
// (0.12.2's field log): each time after something had lain still on the
// lit screen for seconds. These replay both, touch for touch, as the log
// has them (where each started, in canvas pixels, for how long, and how
// long after the one before), and the holds a wearer means, which must
// still work. See `touch_lock`.

/// Runs `script` on a watch with ALARM 2 set to 15:25, off, as the
/// sealed watch's was, and its screen gone dark; returns the log.
fn in_bed(name: &str, script: &str) -> String {
    let dir = out(name);
    let path = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &path,
        format!("alarm 2 15:25 off\nwait 11s\nexpect not screen-on\n{script}"),
    )
    .expect("the target dir is writable");
    let (ok, log) = run(
        path.to_str().expect("UTF-8"),
        &["--out", dir.to_str().expect("UTF-8")],
    );
    assert!(ok, "{log}");
    log
}

/// 11-29, 00:32:29–00:32:47. A tap woke the screen; two long presses on
/// the clock face; a slow swipe left, to the alarms; a hold of 5767 ms on
/// their title; then one of 1389 ms on ALARM 2's row, whose quick switch
/// armed it for 15:25.
///
/// Now the 5767 ms hold locks touch 3 s in, and the press after it does
/// nothing: the alarm stays off, and the screen dark, until the button.
#[test]
fn the_first_nights_touches_leave_the_alarm_off() {
    let log = in_bed(
        "bed-quick-switch",
        "tap 46,49 961\nexpect screen-on\n\
         wait 361ms\npress 44,44\nwait 1068ms\nlift\n\
         wait 489ms\npress 46,42\nwait 777ms\nlift\n\
         # The swipe, 1233 ms of it: a touch that moves is no hold.\n\
         wait 594ms\npress 57,30\nwait 100ms\npress 50,30\nwait 500ms\n\
         press 37,29\nwait 633ms\nlift\n\
         wait 4513ms\npress 45,4\nwait 5767ms\nlift\n\
         expect not screen-on\n\
         wait 1029ms\npress 43,32\nwait 1389ms\nlift\n\
         expect not screen-on\nexpect not buzzed\nsettings\n\
         # Nor does a tap wake it: only the button, to the clock face.\n\
         wait 2s\ntap 40,40\nexpect not screen-on\n\
         button\nexpect screen-on\nexpect clock\n\
         # And touch works again.\n\
         left\nwait 1s\npress 43,32\nwait 800ms\nlift\nsettings\n",
    );
    assert_eq!(
        alarm_log(&log),
        [
            "touch: locked: held still 3000 ms",
            "touch: unlocked by the button",
            "alarm: At(1) switched, on: true",
        ],
        "{log}"
    );
    assert_eq!(
        stored_alarms(&log),
        ["07:00 off, 15:25 off", "07:00 off, 15:25 on"],
        "{log}"
    );
    // It got as far as the alarms, and the lockout put the screen out
    // there: 3 s into the hold, not at its lift.
    let said: Vec<_> = log
        .lines()
        .filter_map(|line| line.find("ui: ").map(|at| &line[at..]))
        .collect();
    assert_eq!(
        said[..5],
        [
            "ui: Clock by State",
            "ui: Off by Tick after 10 s",
            "ui: Clock by Tap",
            "ui: Alarms by SwipeLeft",
            "ui: Off by Timer after 12 s",
        ],
        "{log}"
    );
}

/// 11-30, 00:23:57–00:24:28. A tap woke the screen; a swipe left, to the
/// alarms; a tap opened ALARM 2's editor; a short swipe up stepped its
/// time, 15:25 to 15:30; a hold of 4678 ms; then a tap on DONE, which
/// armed it; and a hold of 18.9 s.
///
/// Now the 4678 ms hold locks touch 3 s in, closing the editor as the
/// screen goes off, with the alarm as it was: off (its time did change,
/// before the hold). DONE's tap does nothing.
#[test]
fn the_second_nights_touches_leave_the_alarm_off() {
    let log = in_bed(
        "bed-done",
        "tap 39,48 145\nexpect screen-on\n\
         wait 137ms\ntap 30,23 183\n\
         wait 819ms\npress 79,65\nwait 100ms\npress 60,60\nwait 220ms\n\
         press 48,57\nlift\n\
         wait 69ms\npress 32,49\nwait 100ms\npress 24,58\nwait 229ms\n\
         press 17,66\nlift\n\
         wait 70ms\ntap 50,42 330\n\
         wait 2472ms\ntap 51,52 96\n\
         wait 60ms\npress 55,16\nwait 100ms\npress 55,8\nwait 263ms\nlift\n\
         wait 85ms\ntap 39,30 47\n\
         wait 935ms\ntap 43,24 96\n\
         settings\n\
         wait 274ms\npress 43,32\nwait 4678ms\nlift\n\
         expect not screen-on\n\
         wait 361ms\ntap 59,74 18\n\
         wait 45ms\ntap 38,2 62\n\
         wait 89ms\npress 13,9\nwait 18900ms\nlift\n\
         expect not screen-on\nsettings\n\
         button\nexpect screen-on\nexpect clock\n",
    );
    assert_eq!(
        alarm_log(&log),
        [
            "touch: locked: held still 3000 ms",
            "alarm: At(1) set to 15:30, on: false",
            "touch: unlocked by the button",
        ],
        "{log}"
    );
    assert_eq!(
        stored_alarms(&log),
        ["07:00 off, 15:30 off", "07:00 off, 15:30 off"],
        "{log}"
    );
    assert!(log.contains("ui: Editor by Tap"), "{log}");
}

/// The quick switch a wearer means: a press of 0.8 s on an alarm's row
/// switches it, at its long press, with its buzz, as ever; and one held
/// on for 2.9 s (nobody's, but short of the 3) does the same, and locks
/// nothing.
#[test]
fn a_deliberate_long_press_still_switches_an_alarm() {
    let log = in_bed(
        "bed-deliberate",
        "button\nleft\nwait 1s\n\
         press 43,32\nwait 700ms\nexpect buzzed\nsettings\nwait 100ms\nlift\n\
         wait 1s\npress 43,32\nwait 2900ms\nlift\nsettings\n\
         expect screen-on\nwait 1s\ntap 20,40\nwait 1s\n",
    );
    assert_eq!(
        alarm_log(&log),
        [
            "alarm: At(1) switched, on: true",
            "alarm: At(1) switched, on: false"
        ],
        "{log}"
    );
    assert_eq!(
        stored_alarms(&log),
        ["07:00 off, 15:25 on", "07:00 off, 15:25 off"],
        "{log}"
    );
    // Touch still works: the tap opened ALARM 1's editor.
    assert!(log.contains("ui: Editor by Tap"), "{log}");
}

/// Should the press that rests be the one on the alarm's row, it
/// switches the alarm at its long press, as any does, and puts it back
/// as touch locks: off, as it was.
#[test]
fn a_press_that_rests_on_an_alarm_puts_its_switch_back() {
    let log = in_bed(
        "bed-rests-on-a-row",
        "button\nleft\nwait 1s\n\
         press 43,32\nwait 1s\nsettings\nwait 4s\nsettings\nlift\n\
         expect not screen-on\n",
    );
    assert_eq!(
        alarm_log(&log),
        [
            "alarm: At(1) switched, on: true",
            "touch: locked: held still 3000 ms",
            "alarm: At(1) switched back, on: false",
        ],
        "{log}"
    );
    assert_eq!(
        stored_alarms(&log),
        ["07:00 off, 15:25 on", "07:00 off, 15:25 off"],
        "{log}"
    );
}

/// Nor does something resting on a running timer's row stop it: it rings
/// when it was going to, 10 minutes after it was started, not 10 minutes
/// after the lockout (as starting it again would have it).
#[test]
fn a_press_that_rests_on_a_running_timer_leaves_it_running() {
    let log = in_bed(
        "bed-rests-on-a-timer",
        "timer 1 10\nbutton\nleft\nwait 1s\n\
         press 20,70\nwait 800ms\nlift\n\
         wait 5m\nbutton\nleft\nwait 1s\n\
         press 20,70\nwait 5s\nlift\nexpect not screen-on\n\
         wait 290s\nexpect not buzzing\nwait 6s\nexpect buzzing\n",
    );
    assert_eq!(
        alarm_log(&log),
        [
            "alarm: Timer(0) switched, on: true",
            "alarm: Timer(0) switched, on: false",
            "touch: locked: held still 3000 ms",
            "alarm: Timer(0) switched back, on: true",
        ],
        "{log}"
    );
}

/// A finger dragging the editor's time isn't a hold, however long it
/// rests on the way: it moved before it could be a long press. Ten
/// seconds under the wheel lock nothing, and the time is where the
/// finger left it.
/// The first night's touches lock touch; then nothing touches the
/// screen. Fabric still at it keeps the lockout (a touch a minute later
/// is ignored, and starts the quiet over); but ten minutes on, the
/// wearer's tap wakes the watch as any tap would, with no button needed.
#[test]
fn a_lockout_ends_after_two_quiet_minutes() {
    let log = in_bed(
        "bed-quiet",
        "tap 46,49 961\nexpect screen-on\n\
         wait 361ms\nleft\n\
         wait 1s\npress 45,4\nwait 5767ms\nlift\n\
         expect not screen-on\n\
         wait 60s\ntap 40,40\nexpect not screen-on\n\
         wait 119s\ntap 40,40\nexpect not screen-on\n\
         wait 10m\ntap 40,40\nexpect screen-on\nexpect clock\n",
    );
    assert_eq!(
        alarm_log(&log),
        [
            "touch: locked: held still 3000 ms",
            "touch: unlocked after two quiet minutes",
        ],
        "{log}"
    );
}

#[test]
fn a_long_drag_in_the_editor_is_not_locked_out() {
    let (_, log) = in_the_editor(
        "editor-drag-rests",
        "press 60,50\nwait 100ms\npress 60,39\nwait 5s\npress 60,25\nwait 5s\n\
         lift\nexpect screen-on\nsettings\n\
         # And touch still works: DONE.\n\
         wait 1s\ntap 60,70\nwait 1s\nsettings\n",
    );
    assert_eq!(
        alarm_log(&log),
        [
            "alarm: At(0) switched on by DONE",
            "alarm: At(0) set to 7:06, on: true"
        ],
        "{log}"
    );
    assert_eq!(
        stored_alarms(&log),
        ["07:06 off, 07:30 off", "07:06 on, 07:30 off"],
        "{log}"
    );
}

/// A button grid's hold lasts as long as the wearer holds it (it dims a
/// light until they let go): six seconds of one lock nothing, and its
/// release goes at the lift.
#[test]
fn a_grid_hold_is_not_locked_out() {
    let log = in_bed(
        "bed-grid-hold",
        "buttons bthome\nbutton\nup\nwait 1s\n\
         press 40,20\nwait 6s\nexpect screen-on\nlift\nwait 1s\n",
    );
    assert_eq!(alarm_log(&log), [""; 0], "{log}");
    assert!(log.contains("release"), "{log}");
}

/// A lockout doesn't take a ringing alarm's touch: one that rings while
/// touch is locked is still snoozed by a tap, as the watch is asking for
/// one (the button would stop it for good). The lockout stays: once the
/// alarm is dealt with, taps wake nothing until the button (here, as
/// the alarm rings within two minutes of the lockout's last touch).
#[test]
fn a_ringing_alarm_is_snoozed_through_a_lockout() {
    let log = in_bed(
        "bed-snooze",
        "time 2026-11-30 06:50\nalarm 1 06:51 on\n\
         button\nleft\nwait 1s\npress 45,4\nwait 5s\nlift\n\
         expect not screen-on\n\
         # Within two minutes of the lockout's last touch: still locked.\n\
         until 06:51\nwait 2s\nexpect buzzing\n\
         tap 40,40\nexpect not buzzing\n\
         wait 20s\nexpect not screen-on\ntap 40,40\nexpect not screen-on\n\
         button\nexpect screen-on\n",
    );
    assert_eq!(
        alarm_log(&log),
        [
            "touch: locked: held still 3000 ms",
            "touch: unlocked by the button",
        ],
        "{log}"
    );
}

// ==============================================================================
// Water running over the screen
// ==============================================================================
//
// Washing the sealed watch (0.12.2's field log, 12-04) tapped all over
// its screen within half a second, twice, and woke it each time. These
// replay both bursts, tap for tap (where each started, in canvas pixels,
// for how long, and how long after the one before), and a wearer's fast
// taps on one spot, which must still work. See `touch_lock::Burst`.

/// 21:10:11 UTC: five taps in 486 ms, 176 px apart. In the dark the
/// first four did nothing; the fifth woke the screen.
///
/// Now that fifth tap locks touch as it wakes the screen, which is off
/// again before it shows anything, and stays off until the button.
#[test]
fn the_wash_locks_touch_as_it_wakes_the_screen() {
    let log = in_bed(
        "wash-wake",
        "connect\n\
         tap 18,73 9\nwait 48ms\ntap 31,41 9\nwait 62ms\ntap 44,71 21\n\
         wait 55ms\ntap 69,44 28\nexpect not screen-on\n\
         wait 321ms\ntap 45,70 9\nexpect not screen-on\n\
         # Nor does a firm tap wake it now: only the button.\n\
         wait 2s\ntap 40,40 80\nexpect not screen-on\n\
         button\nexpect screen-on\nexpect clock\n\
         # And touch works again.\n\
         left\nwait 1s\nexpect not clock\n",
    );
    assert_eq!(
        alarm_log(&log),
        [
            // (The simulator steps time a frame at a time: 487 for 486.)
            "touch: locked: 5 touches across 176 px in 487 ms",
            "touch: unlocked by the button",
        ],
        "{log}"
    );
}

/// 21:11:09 UTC: four taps in 507 ms, 193 px apart, the third (firm,
/// 139 ms) waking the screen. The fourth then landed on the lit clock
/// face, and more after it.
///
/// Now the third still wakes the screen, at once, and the fourth locks
/// touch and puts it out.
#[test]
fn the_wash_locks_touch_a_tap_after_the_wake() {
    let log = in_bed(
        "wash-after-wake",
        "connect\n\
         tap 34,11 32\nwait 74ms\ntap 63,65 28\nexpect not screen-on\n\
         wait 345ms\ntap 49,66 139\nexpect screen-on\n\
         wait 113ms\ntap 72,63 57\nexpect not screen-on\n\
         wait 1s\nleft\nexpect not screen-on\n\
         button\nexpect screen-on\nexpect clock\n",
    );
    assert_eq!(
        alarm_log(&log),
        [
            // (507 on the watch; see above.)
            "touch: locked: 4 touches across 193 px in 519 ms",
            "touch: unlocked by the button",
        ],
        "{log}"
    );
}

/// A wearer tapping fast stays on one spot: a tap that wakes the screen
/// and five more within half a second of it, a few pixels apart, lock
/// nothing. Nor do a wake, a swipe to the alarms, and a tap there, as
/// fast as a hand can: three touches, however far apart.
#[test]
fn fast_taps_on_one_spot_lock_nothing() {
    let log = in_bed(
        "wash-fast-taps",
        "tap 40,40 60\nexpect screen-on\n\
         wait 40ms\ntap 41,40 50\nwait 40ms\ntap 40,42 50\n\
         wait 40ms\ntap 43,41 50\nwait 40ms\ntap 40,39 50\n\
         wait 40ms\ntap 42,40 50\nexpect screen-on\n\
         button\nexpect not screen-on\nwait 1s\n\
         tap 10,70 60\nexpect screen-on\n\
         wait 100ms\nleft 70,10\nwait 200ms\ntap 20,40 60\n\
         expect screen-on\nwait 1s\n",
    );
    assert_eq!(alarm_log(&log), [""; 0], "{log}");
    // Touch still works: the tap opened ALARM 1's editor.
    assert!(log.contains("ui: Editor by Tap"), "{log}");
}

/// Scattered taps on a screen the button woke lock nothing: a person
/// is there. (Only a burst that has the screen's wake by touch in it
/// does.)
#[test]
fn scattered_taps_after_the_button_lock_nothing() {
    let log = in_bed(
        "wash-button",
        "button\nexpect screen-on\n\
         tap 18,73 9\nwait 48ms\ntap 31,41 9\nwait 62ms\ntap 44,71 21\n\
         wait 55ms\ntap 69,44 28\nwait 100ms\ntap 45,70 9\n\
         expect screen-on\n",
    );
    assert_eq!(alarm_log(&log), [""; 0], "{log}");
}

#[test]
fn a_deliberate_tap_wakes_the_screen_at_once() {
    let dir = out("tap-wake");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    // A light one (a brush) doesn't; a deliberate one does, at once, even
    // with a phone connected, where a second would be the next track. (Two
    // seconds apart: a second tap sooner would be a retry, which wakes the
    // screen however light.)
    std::fs::write(
        &script,
        "connect\nwait 11s\nexpect not screen-on\ntap 40,40 20\nwait 2s\n\
         expect not screen-on\ntap 40,40\nexpect screen-on\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// The log says what has the screen each time that changes, and by
/// what, for a field log to count which screens get used and how they're
/// reached (`ui_loop::UiLoop::log_view`): the simulator prints the
/// firmware's own lines. Never what a notification or a call says.
#[test]
fn the_log_says_what_has_the_screen() {
    let dir = out("screen-log");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "connect\nmusic \"An artist\" \"A track\"\nwait 11s\nglance\nwait 6s\n\
         button\nup\nwait 1s\ndown\nleft\n\
         wait 1s\ntap 40,20\nwait 1s\nbutton\nright\n\
         wait 1s\nbutton\nnotify \"Some app\" \"Someone\"\nwait 8s\nbutton\n\
         down\nwait 1s\nbutton\ncall \"Someone\"\nwait 2s\n\
         call over\nwait 12s\nbattery 3900 charging\nwait 3s\ntap 40,40\n\
         wait 12s\nbattery 4000 unplugged\ntime 2026-11-20 11:58\nalarm 1 12:00 on\nuntil 12:00\n\
         wait 2s\ntap 40,40\nwait 12s\nfind on\nwait 2s\n\
         button\nwait 12s\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let said: Vec<_> = log
        .lines()
        .filter_map(|line| line.find("ui: ").map(|at| &line[at..]))
        .collect();
    let expected = [
        "ui: Clock by State",
        "ui: Off by Tick after 10 s",
        "ui: Glance by Glance",
        "ui: Off by Tick after 6 s",
        "ui: Clock by Button",
        "ui: Music by SwipeUp",
        "ui: Clock by SwipeDown",
        "ui: Alarms by SwipeLeft",
        "ui: Editor by Tap",
        "ui: Alarms by Button",
        "ui: Clock by SwipeRight",
        "ui: Off by Button after 7 s",
        "ui: Banner by Notification",
        "ui: Off by Tick after 5 s",
        "ui: Clock by Button",
        "ui: Notification(0) by SwipeDown",
        "ui: Clock by Button",
        "ui: Call by Call",
        "ui: Clock by Call",
        "ui: Off by Tick after 14 s",
        "ui: Charge by State",
        "ui: Clock by Tap",
        "ui: Off by Tick after 14 s",
        "ui: Ringing by Tick",
        "ui: Clock by Tap",
        "ui: Off by Tick after 13 s",
        "ui: Find by Phone",
        "ui: Clock by Button",
        "ui: Off by Tick after 13 s",
    ];
    assert_eq!(said, expected, "{log}");
}

/// Home Assistant's key stays on screen, as a QR code and then as text,
/// for as long as it takes to scan or type it: until a tap takes it away.
/// Back on the settings, the screen goes off as usual.
#[test]
fn the_bthome_key_stays_until_tapped_away() {
    let dir = out("bthome-key");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "buttons bthome\nleft\nleft\nleft\nwait 1s\ntap 40,60\n\
         wait 10m\nexpect screen-on\ntap\n\
         wait 10m\nexpect screen-on\ntap\n\
         wait 11s\nexpect not screen-on\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// With both connection slots busy, a press can't go to Home Assistant:
/// it buzzes as one that went nowhere (the tour shows it red, with FAQ
/// B05), even with BUTTONS on BOTH, where the phone still has it. Once a
/// slot is free, presses go again.
#[test]
fn a_press_that_cant_go_to_home_assistant_says_so() {
    let dir = out("unsent");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "buttons both\nconnect\nup\nwait 1s\n\
         slots full\ntap 67,20\nwait 400ms\nexpect buzzing\n\
         slots free\nwait 5s\ntap 13,20\nwait 400ms\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let unsent = log
        .find("not to Home Assistant: every connection slot busy")
        .expect("the first press isn't sent");
    let (first, second) = log.split_at(unsent);
    assert!(!first.contains("to Home Assistant:"), "{log}");
    let (busy, free) = second
        .split_once("connection slots free")
        .expect("the slots free up");
    assert!(busy.contains("buzz: turn"), "{log}");
    assert!(busy.contains(r#""button":3"#), "{log}");
    assert!(free.contains("to Home Assistant: button_1 press"), "{log}");
    assert!(free.contains("buzz: notify"), "{log}");
}

/// A hold held on to `buttons::LONG_HOLD` (1.5 s) is a long press too,
/// sent while the finger is still down, to both Home Assistant and the
/// phone, then the release on the lift; one lifted sooner has none. And
/// a long press that can't go to Home Assistant shows so, as any press.
#[test]
fn a_hold_held_on_is_a_long_press() {
    let dir = out("long-press");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "buttons both\nconnect\nup\nwait 1s\n\
         press 40,60\nwait 1400ms\nexpect not buzzing\nwait 130ms\nexpect buzzing\n\
         wait 1s\nlift\nwait 2s\n\
         echo short\npress 13,20\nwait 1s\nlift\nwait 2s\n\
         echo busy\nslots full\npress 67,20\nwait 1530ms\nexpect buzzing\nlift\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let (long, rest) = log.split_once("short").expect("the script runs on");
    let (short, busy) = rest.split_once("busy").expect("the script runs on");
    for gesture in ["hold_press", "long_press", "hold_release"] {
        assert!(
            long.contains(&format!("button_5 {gesture}")),
            "{gesture} to Home Assistant: {log}"
        );
        assert!(
            long.contains(&format!(r#""button":5,"gesture":"{gesture}""#)),
            "{gesture} to the phone: {log}"
        );
    }
    assert!(long.find("long_press") < long.find("release at"), "{log}");
    assert!(short.contains("button_1 hold_release"), "{log}");
    assert!(!short.contains("long_press"), "{log}");
    // With the slots full, none of the three went to Home Assistant, and
    // each buzzed so; the phone had them all.
    assert_eq!(busy.matches("not to Home Assistant").count(), 3, "{log}");
    assert_eq!(busy.matches("buzz: turn").count(), 3, "{log}");
    assert!(
        busy.contains(r#""button":3,"gesture":"long_press""#),
        "{log}"
    );
}

/// With a phone connected, a double tap plays or pauses without waking
/// the screen (or ending a glance) only if its first tap is light: with
/// the screen off, under 40 ms, and on a glance, under 75 ms (a 60 ms
/// one, deliberate from off, leaves the glance be). A heavier first tap
/// wakes it at once, and the second plays or pauses on the clock face,
/// as it would have with the screen off. The awake clock face's own
/// double tap plays or pauses too.
///
/// (A script's `wait` starts once the input before it has been handled,
/// drawing and all, and its next tap is timed as lifting then: waking
/// the screen from a glance takes the panel ~0.23 s, so the heavy tap's
/// second comes 50 ms after that, still within `wake::DOUBLE_TAP_MS` of
/// the first's lift. A finger's timing runs from the tap instead, and
/// the touch task times each touch as it happens, however long the UI
/// takes to get to it: see `a_quick_second_tap_during_a_wake_s_drawing_still_pairs`.)
#[test]
fn a_double_tap_plays_or_pauses_without_waking_only_after_a_light_first_tap() {
    let dir = out("double-tap");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "connect\nwait 11s\n\
         tap 40,40 30\nwait 150ms\ntap 40,40 50\nexpect not screen-on\nexpect buzzing\n\
         wait 2s\ntap 40,40 60\nexpect screen-on\nwait 150ms\ntap 40,40 50\n\
         expect screen-on\nexpect not dim\nexpect buzzing\n\
         wait 11s\nglance\ntap 40,40 30\nwait 150ms\ntap 40,40 50\nexpect dim\n\
         expect buzzing\n\
         wait 6s\nglance\ntap 40,40 60\nexpect dim\nwait 150ms\ntap 40,40 50\n\
         expect dim\nexpect buzzing\n\
         wait 6s\nglance\ntap 40,40 90\nexpect not dim\nwait 50ms\ntap 40,40 50\n\
         expect not dim\nexpect buzzing\n\
         echo clock\nwait 2s\ntap 40,40 50\nwait 150ms\ntap 40,40 50\nexpect buzzing\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let (gestures, clock) = log.split_once("] clock\n").expect("the script runs on");
    assert_eq!(gestures.matches(r#""n":"playpause""#).count(), 5, "{log}");
    assert_eq!(gestures.matches(r#""n":"next""#).count(), 0, "{log}");
    assert_eq!(clock.matches(r#""n":"playpause""#).count(), 1, "{log}");
    assert_eq!(clock.matches(r#""n":"next""#).count(), 0, "{log}");
}

/// A media gesture's two touches must start well inside the screen
/// (`wake::PAIR_MARGIN`, a fifth of it from every edge) and close together
/// (`wake::PAIR_RADIUS`, 13 canvas pixels): with the screen off, on a
/// glance, and on the awake clock face alike. As a cuff's and a folded
/// arm's pairs in 0.11.3-rc.3's field log: at the top edge on the awake
/// clock face (51,2 then 50,2), far apart with the screen off (35,67
/// then 51,12), and mid-screen but apart (48,32 then 33,19). None plays
/// or pauses, nor does a hold too far from its tap skip; the wearer's own
/// (39,36 then 41,35; 53,46 then a hold at 55,46) still do, straight
/// after. A second tap that isn't its pair's may be the first of the
/// next.
#[test]
fn a_double_tap_s_taps_must_be_close_together_and_away_from_the_edge() {
    let dir = out("pair-placement");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "connect\nwait 11s\nexpect not screen-on\n\
         echo off-apart\ntap 35,67 9\nwait 40ms\ntap 51,12 18\nexpect not screen-on\n\
         expect not buzzing\nwait 2s\n\
         echo off-edge\ntap 15,71 18\nwait 117ms\ntap 15,70 32\nexpect not screen-on\n\
         expect not buzzing\nwait 2s\n\
         echo off-next\ntap 20,44 18\nwait 100ms\ntap 39,36 30\nwait 100ms\n\
         tap 41,35 30\nexpect not screen-on\nexpect buzzing\nwait 2s\n\
         echo off-hold\ntap 30,30 30\nwait 100ms\npress 50,40\nwait 700ms\n\
         expect not buzzing\nlift\nexpect not screen-on\nwait 2s\n\
         echo glance-apart\nglance\ntap 19,55 18\nwait 50ms\ntap 59,21 38\nexpect dim\n\
         expect not buzzing\nwait 6s\n\
         echo clock-edge\nbutton\nexpect clock\nwait 1s\ntap 51,2 47\nwait 187ms\n\
         tap 50,2 164\nexpect not buzzing\nwait 1s\n\
         echo clock-apart\ntap 48,32 86\nwait 89ms\ntap 33,19 57\nexpect not buzzing\n\
         wait 1s\n\
         echo clock-hold-apart\ntap 30,30 57\nwait 100ms\npress 50,40\nwait 700ms\n\
         expect not buzzing\nlift\nwait 1s\n\
         echo clock-meant\ntap 39,36 66\nwait 110ms\ntap 41,35 47\nexpect buzzing\n\
         wait 1s\n\
         echo clock-hold\ntap 53,46 57\nwait 109ms\npress 55,46\nwait 610ms\n\
         expect buzzing\nlift\nwait 1s\n\
         echo done\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    // In each section, how many times it played or paused, and skipped.
    let sections = [
        ("off-apart", 0, 0),
        ("off-edge", 0, 0),
        ("off-next", 1, 0),
        ("off-hold", 0, 0),
        ("glance-apart", 0, 0),
        ("clock-edge", 0, 0),
        ("clock-apart", 0, 0),
        ("clock-hold-apart", 0, 0),
        ("clock-meant", 1, 0),
        ("clock-hold", 0, 1),
        ("done", 0, 0),
    ];
    let at = |name: &str| {
        log.find(&format!("] {name}\n"))
            .unwrap_or_else(|| panic!("{name} echoes: {log}"))
    };
    for pair in sections.windows(2) {
        let [(name, playpause, next), (following, _, _)] = pair else {
            unreachable!("windows of two")
        };
        let section = &log[at(name)..at(following)];
        let counts = (
            section.matches(r#""n":"playpause""#).count(),
            section.matches(r#""n":"next""#).count(),
        );
        assert_eq!(counts, (*playpause, *next), "{name}: {log}");
    }
}

/// A ringing alarm's snooze takes a tap away from the screen's very edge
/// (`wake::inside`): a tap 3 canvas pixels from the top, as snoozed a
/// timer in 0.11.3-rc.3's field log just before the wearer's press of
/// the button, leaves it ringing, for the button to stop for good. A tap
/// further in snoozes it (9 minutes).
#[test]
fn a_tap_at_the_edge_does_not_snooze_a_ringing_alarm() {
    let dir = out("snooze-edge");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "time 2026-11-09 06:58 +01:00\nalarm 1 07:00 on\nuntil 07:00\nexpect buzzing\n\
         wait 4s\ntap 17,3 67\nexpect buzzing\nwait 700ms\nbutton\nexpect not buzzing\n\
         wait 10m\nexpect not buzzing\n\
         alarm 1 07:15 on\nuntil 07:15\nexpect buzzing\ntap 17,8 67\nexpect not buzzing\n\
         wait 8m\nexpect not buzzing\nwait 61s\nexpect buzzing\nbutton\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// In a quiet night, a second press of the button within 2 s of the
/// first (`ui::DOUBLE_PRESS`) ends it, the first having woken the screen
/// at once, as any press: the wearer's presses in 0.11.3-rc.3's field
/// log were 1.1 s apart, which half a second never caught. A second
/// press later than that is a press on its own, turning the screen off.
#[test]
fn a_slow_double_press_ends_the_quiet_night() {
    let dir = out("double-press-slow");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "time 2026-11-09 02:00 +01:00\nasleep on\nwait 2m\nexpect quiet-night\n\
         button\nexpect screen-on\nexpect dim\nwait 2100ms\nbutton\n\
         expect not screen-on\nexpect quiet-night\nwait 5s\n\
         button\nexpect screen-on\nexpect dim\nwait 1150ms\nbutton\n\
         expect not quiet-night\nexpect screen-on\nexpect not dim\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// With a phone connected, a second tap that starts too late after a
/// light first tap's lift for a double tap (`wake::DOUBLE_TAP_MS`, 0.3 s),
/// but within `wake::RETRY_TAP_MS` (1.5 s), is a retry: the wearer tapping
/// again, as the first did nothing they could see. It wakes the screen,
/// however light, from off or a glance, and doesn't play or pause; a
/// quick one still does, leaving the screen off. Later still, it's a
/// first tap again; at the edge, it does nothing; and without a phone, a
/// retry wakes the screen too. A hold that slow after a tap doesn't skip
/// (nor wake the screen); one in time does.
#[test]
fn a_slow_second_tap_wakes_the_screen_rather_than_playing_or_pausing() {
    let dir = out("retry");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "connect\nwait 11s\n\
         echo quick\ntap 40,40 30\nwait 150ms\ntap 40,40 30\nexpect not screen-on\n\
         expect buzzing\nwait 2s\n\
         echo slow\ntap 40,40 30\nwait 450ms\ntap 40,40 30\nexpect screen-on\n\
         expect not buzzing\nwait 11s\nexpect not screen-on\n\
         echo retry\ntap 40,40 20\nwait 1s\ntap 52,60 20\nexpect screen-on\nwait 11s\n\
         echo late\ntap 40,40 20\nwait 1600ms\ntap 40,40 20\nexpect not screen-on\n\
         wait 2s\n\
         echo edge\ntap 40,40 20\nwait 600ms\ntap 40,4 20\nexpect not screen-on\n\
         wait 2s\n\
         echo slow-hold\ntap 40,40 30\nwait 450ms\npress 40,40\nwait 700ms\n\
         expect not buzzing\nlift\nexpect not screen-on\nwait 2s\n\
         echo hold\ntap 40,40 30\nwait 200ms\npress 40,40\nwait 610ms\n\
         expect buzzing\nlift\nexpect not screen-on\nwait 2s\n\
         echo glance\nglance\ntap 40,40 30\nwait 600ms\nexpect dim\ntap 40,40 30\n\
         expect screen-on\nexpect not dim\nwait 11s\nexpect not screen-on\n\
         echo no-phone\ndisconnect\nwait 1s\ntap 40,40 20\nwait 600ms\n\
         expect not screen-on\ntap 40,40 20\nexpect screen-on\n\
         echo done\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    // Each section, from its echo to the next one's: how many times it
    // played or paused, and skipped.
    let sections = [
        ("quick", 1, 0),
        ("slow", 0, 0),
        ("retry", 0, 0),
        ("late", 0, 0),
        ("edge", 0, 0),
        ("slow-hold", 0, 0),
        ("hold", 0, 1),
        ("glance", 0, 0),
        ("no-phone", 0, 0),
        ("done", 0, 0),
    ];
    let at = |name: &str| {
        log.find(&format!("] {name}\n"))
            .unwrap_or_else(|| panic!("{name} echoes: {log}"))
    };
    for pair in sections.windows(2) {
        let [(name, playpause, next), (following, _, _)] = pair else {
            unreachable!("windows of two")
        };
        let section = &log[at(name)..at(following)];
        let counts = (
            section.matches(r#""n":"playpause""#).count(),
            section.matches(r#""n":"next""#).count(),
        );
        assert_eq!(counts, (*playpause, *next), "{name}: {log}");
    }
}

/// Taps are timed as the touch task saw them, not as the UI got round to
/// them, which it does only once it has drawn what came before (`tap
/// X,Y MS LATE`: an event LATE ms after the lift). After a heavy tap
/// wakes the screen from a glance, a second tap that lifted 150 ms after
/// the first, but is handled only once a slow wake has drawn (0.43 s on),
/// still plays or pauses. A first tap that lifted while a glance drew,
/// handled 150 ms late, then a second 0.3 s after it's handled (0.45 s
/// after the lift), is a retry, which wakes the screen, not a pair.
#[test]
fn a_quick_second_tap_during_a_wake_s_drawing_still_pairs() {
    let dir = out("late-taps");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "connect\nwait 11s\n\
         echo slow-wake\nglance\ntap 40,40 90\nexpect not dim\nwait 200ms\n\
         tap 40,40 50 280\nexpect buzzing\nwait 11s\nexpect not screen-on\n\
         echo late-first\nglance\ntap 40,40 30 150\nwait 300ms\nexpect dim\n\
         tap 40,40 30\nexpect screen-on\nexpect not dim\n\
         echo done\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let at = |name: &str| {
        log.find(&format!("] {name}\n"))
            .unwrap_or_else(|| panic!("{name} echoes: {log}"))
    };
    let slow_wake = &log[at("slow-wake")..at("late-first")];
    let late_first = &log[at("late-first")..at("done")];
    assert_eq!(slow_wake.matches(r#""n":"playpause""#).count(), 1, "{log}");
    assert_eq!(late_first.matches(r#""n":"playpause""#).count(), 0, "{log}");
}

/// On a glance, with a phone connected, a deliberate tap that isn't
/// heavy (40–74 ms) waits to wake the screen until no second touch can
/// follow it: alone, it wakes the screen 0.3 s on, even past the
/// glance's own time (the tick that would end the glance, aligned here
/// by `until`, comes while it waits); with a second tap, it plays or pauses, and with a
/// hold, skips, the glance staying either way. A lighter tap alone does
/// nothing, and a heavy one wakes the screen at once.
#[test]
fn a_deliberate_tap_on_a_glance_wakes_the_screen_unless_a_second_follows() {
    let dir = out("glance-wait");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "time 2026-11-09 12:00:00 +01:00\nconnect\nwait 11s\n\
         echo alone\nglance\ntap 40,40 60\nexpect dim\nwait 250ms\nexpect dim\n\
         wait 100ms\nexpect not dim\nexpect screen-on\nwait 11s\nexpect not screen-on\n\
         until 12:01\necho late\nglance\nwait 4600ms\ntap 40,40 60\nwait 250ms\n\
         expect dim\nwait 100ms\nexpect not dim\nexpect screen-on\nwait 11s\n\
         echo double\nglance\ntap 40,40 60\nwait 150ms\ntap 40,40 50\nexpect dim\n\
         expect buzzing\nwait 1s\nexpect dim\nwait 6s\nexpect not screen-on\n\
         echo hold\nglance\ntap 40,40 60\nwait 200ms\npress 40,40\nwait 610ms\n\
         expect buzzing\nexpect dim\nlift\nwait 1s\nexpect dim\nwait 6s\n\
         expect not screen-on\n\
         echo light\nglance\ntap 40,40 30\nwait 1s\nexpect dim\nwait 5s\n\
         expect not screen-on\n\
         echo heavy\nglance\ntap 40,40 90\nexpect not dim\nexpect screen-on\n\
         echo done\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    // Each section, from its echo to the next one's: how many times it
    // played or paused, and skipped.
    let sections = [
        ("alone", 0, 0),
        ("late", 0, 0),
        ("double", 1, 0),
        ("hold", 0, 1),
        ("light", 0, 0),
        ("heavy", 0, 0),
        ("done", 0, 0),
    ];
    let at = |name: &str| {
        log.find(&format!("] {name}\n"))
            .unwrap_or_else(|| panic!("{name} echoes: {log}"))
    };
    for pair in sections.windows(2) {
        let [(name, playpause, next), (following, _, _)] = pair else {
            unreachable!("windows of two")
        };
        let section = &log[at(name)..at(following)];
        let counts = (
            section.matches(r#""n":"playpause""#).count(),
            section.matches(r#""n":"next""#).count(),
        );
        assert_eq!(counts, (*playpause, *next), "{name}: {log}");
    }
}

/// With a phone connected, a tap, then a touch held (a tap-and-hold),
/// skips with the screen off or on a glance, through the touch task's
/// recogniser: the hold must start within 0.5 s of the tap's lift, and in
/// the middle of the screen (see `wake::centred`), a fifth in from the
/// sides, a quarter from the top and bottom. A long press on its own
/// there does nothing, not even a buzz, and leaves the screen (and a
/// glance) as it was; nor does a pair with either touch nearer the edge,
/// where an arm folded over the watch rests. On a glance, a first tap of
/// 60 ms, deliberate from off, still leaves the glance be. After a tap
/// that wakes the screen, the hold skips on the clock face (unless the tap was
/// at the edge of a glance: then it stands alone, and a tap-and-hold of
/// the clock face's own skips). On the awake clock face, a tap-and-hold
/// skips too, its hold well inside the screen and close to its tap, as
/// everywhere (`wake::paired`; it used to count anywhere there), if not
/// quite in the middle, bar for 3 s after a touch woke it (maybe the
/// folded arm): then only in the middle. A long press on its own does
/// nothing there either, nor does a hold too long after the tap.
#[test]
fn a_tap_and_hold_skips_and_a_lone_long_press_does_nothing() {
    let dir = out("tap-and-hold");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "connect\nwait 1s\n\
         echo awake-edge\ntap 40,40 50\nlong 12,40\nexpect not buzzing\nwait 2s\n\
         tap 40,40 50\npress 75,40\nwait 610ms\nexpect not buzzing\nlift\nexpect clock\n\
         wait 1s\ntap 40,52 50\nlong 40,62\nexpect buzzing\n\
         wait 1s\necho awake-lone\nlong 40,40\nexpect not buzzing\npress 40,40\n\
         wait 700ms\nexpect not buzzing\nlift\nwait 1s\ntap 40,40 50\nwait 600ms\n\
         press 40,40\nwait 700ms\nexpect not buzzing\nlift\nexpect clock\n\
         wait 11s\nexpect not screen-on\n\
         echo off-lone\nlong 40,40\nexpect not buzzing\npress 40,40\nwait 700ms\n\
         expect not buzzing\nlift\nexpect not screen-on\nwait 1s\n\
         echo off\ntap 40,40 30\npress 40,40\nwait 610ms\nexpect buzzing\n\
         expect not screen-on\nlift\nwait 2s\n\
         echo off-late\ntap 40,40 30\nwait 600ms\npress 40,40\nwait 700ms\n\
         expect not buzzing\nlift\nwait 1s\n\
         echo off-edge\ntap 40,40 30\nlong 12,40\nexpect not buzzing\n\
         tap 40,40 30\nlong 40,61\nexpect not buzzing\ntap 40,40 30\nlong 40,19\n\
         expect not buzzing\ntap 40,4 30\nlong 40,40\nexpect not buzzing\n\
         expect not screen-on\n\
         echo glance\nglance\ntap 40,40 60\npress 40,40\nwait 610ms\nexpect buzzing\n\
         expect dim\nlift\nwait 10s\n\
         echo glance-edge\nglance\nlong 40,40\nexpect not buzzing\n\
         tap 40,40 30\nlong 64,40\nexpect not buzzing\ntap 40,40 30\nlong 40,12\n\
         expect not buzzing\ntap 40,77 30\nlong 40,40\nexpect not buzzing\n\
         expect dim\nwait 6s\nexpect not screen-on\n\
         echo tap-woke\ntap 40,40\nexpect screen-on\npress 40,40\nwait 610ms\n\
         expect buzzing\nlift\nwait 11s\nexpect not screen-on\n\
         echo tap-woke-edge\ntap 40,40\nexpect screen-on\nwait 1s\ntap 40,52 50\n\
         long 40,62\nexpect not buzzing\nwait 1s\ntap 40,40 50\nlong 12,40\n\
         expect not buzzing\n\
         echo tap-woke-later\ntap 40,40 50\nlong 40,40\nexpect buzzing\nwait 1500ms\n\
         tap 40,52 50\nlong 40,62\nexpect buzzing\nwait 11s\nexpect not screen-on\n\
         echo glance-tap-woke-edge\nglance\ntap 40,4\nexpect screen-on\n\
         long 40,40\nexpect not buzzing\ntap 40,40 50\nlong 40,40\nexpect buzzing\n\
         wait 1s\ntap 40,40 50\nlong 40,70\nexpect not buzzing\n\
         echo done\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    // Each section, from its echo to the next one's: how many times it
    // played or paused, and skipped.
    let sections = [
        // Only the hold beside its tap, well inside the screen: not the
        // one at the edge, nor the one across the screen.
        ("awake-edge", 0, 1),
        ("awake-lone", 0, 0),
        ("off-lone", 0, 0),
        ("off", 0, 1),
        ("off-late", 0, 0),
        ("off-edge", 0, 0),
        ("glance", 0, 1),
        ("glance-edge", 0, 0),
        ("tap-woke", 0, 1),
        ("tap-woke-edge", 0, 0),
        ("tap-woke-later", 0, 2),
        // The tap at the edge can't start a tap-and-hold, so the hold
        // after it stands alone; a tap-and-hold of the clock face's own,
        // in the middle, then skips.
        ("glance-tap-woke-edge", 0, 1),
        ("done", 0, 0),
    ];
    let at = |name: &str| {
        log.find(&format!("] {name}\n"))
            .unwrap_or_else(|| panic!("{name} echoes: {log}"))
    };
    for pair in sections.windows(2) {
        let [(name, playpause, next), (following, _, _)] = pair else {
            unreachable!("windows of two")
        };
        let section = &log[at(name)..at(following)];
        let counts = (
            section.matches(r#""n":"playpause""#).count(),
            section.matches(r#""n":"next""#).count(),
        );
        assert_eq!(counts, (*playpause, *next), "{name}: {log}");
    }
}

/// The touch controller reports a finger held still as lifted, and back
/// ~10 ms later (`blip`): the sealed watch's did it every few hundred ms
/// of a hold, so a tap-and-hold was a tap and several short touches, two
/// of which made a double tap, playing or pausing instead of skipping.
/// Through the touch task's recogniser, with the screen off: a blipped
/// hold after a tap skips, once, and a double tap whose taps blipped
/// still plays or pauses, once. A blip too late to be the finger coming
/// back (see `gesture::REJOIN_WINDOW`) ends the touch, as before: here,
/// a hold cut into taps too short to wake the screen, which play or
/// pause in pairs.
#[test]
fn a_hold_the_touch_controller_blips_still_skips() {
    let dir = out("blipped-hold");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "connect\nwait 11s\nexpect not screen-on\n\
         echo hold\npress 40,40\nwait 30ms\nlift\nwait 100ms\npress 40,40\n\
         wait 200ms\nblip\nwait 150ms\nblip 20\nwait 250ms\nexpect buzzing\n\
         blip\nwait 1s\nlift\nexpect not screen-on\nwait 2s\n\
         echo double\npress 40,40\nwait 10ms\nblip\nwait 10ms\nlift\nwait 100ms\n\
         press 40,40\nwait 10ms\nblip\nwait 10ms\nlift\nwait 50ms\nexpect buzzing\n\
         expect not screen-on\nwait 2s\n\
         echo late\npress 40,40\nwait 10ms\nblip 40\nwait 10ms\nblip 40\n\
         wait 10ms\nblip 40\nwait 10ms\nlift\nwait 2s\necho done\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    // In each section, how many times it played or paused, and skipped.
    let sections = [
        ("hold", 0, 1),
        ("double", 1, 0),
        ("late", 2, 0),
        ("done", 0, 0),
    ];
    let at = |name: &str| {
        log.find(&format!("] {name}\n"))
            .unwrap_or_else(|| panic!("{name} echoes: {log}"))
    };
    for pair in sections.windows(2) {
        let [(name, playpause, next), (following, _, _)] = pair else {
            unreachable!("windows of two")
        };
        let section = &log[at(name)..at(following)];
        let counts = (
            section.matches(r#""n":"playpause""#).count(),
            section.matches(r#""n":"next""#).count(),
        );
        assert_eq!(counts, (*playpause, *next), "{name}: {log}");
    }
}

#[test]
fn a_double_press_ends_the_quiet_night() {
    let dir = out("double-press");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "time 2026-11-09 23:00 +01:00\nasleep on\nwait 2m\nexpect quiet-night\n\
         button 2\nexpect not quiet-night\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// Taps go to the touch controller in a nap, as by day; on a desk, it
/// sleeps, as in the night's quiet, until the watch is picked up; and in
/// the night, a stir wakes it, though the night still ignores taps with
/// the screen off (see `desk::touch_sleeps`). A touch through the
/// recogniser (`press`, `lift`), as the controller would report it.
#[test]
fn the_touch_controller_sleeps_in_bed_and_on_a_desk() {
    let dir = out("touch-sleeps");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    let tap = "press 40,40\nwait 150ms\nlift\nwait 1s\n";
    std::fs::write(
        &script,
        format!(
            "time 2026-11-14 15:00 +01:00\nasleep on\nwait 30s\nexpect quiet-night\n\
             expect not screen-on\nexpect not touch-asleep\n{tap}expect screen-on\nexpect dim\n\
             asleep off\nwait 10m\nexpect not quiet-night\n\
             until 17:00\nexpect not screen-on\ndesk on\nwait 1s\nexpect touch-asleep\n\
             {tap}expect not screen-on\ndesk off\nwait 1s\nexpect not touch-asleep\n\
             {tap}expect screen-on\n\
             until 23:00\nasleep on\nwait 30s\nexpect quiet-night\nexpect not screen-on\n\
             expect touch-asleep\n{tap}expect not screen-on\n\
             movement 1000\nwait 1s\nexpect not touch-asleep\n{tap}expect not screen-on\n\
             movement 30\nwait 1s\nexpect touch-asleep\n"
        ),
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// Dozing off again after a morning alarm is quiet, as the night was, but
/// ends after `sleep::NAP_AWAKE` (7) minutes up, not `QUIET_AWAKE` (22).
#[test]
fn a_doze_after_a_morning_alarm_ends_sooner() {
    let dir = out("alarm-doze");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "time 2026-11-09 06:00 +01:00
alarm 1 07:00 on
asleep on
wait 2m
         expect quiet-night
until 07:00
wait 1s
expect buzzing
expect not quiet-night
         button
asleep off
wait 2m
asleep on
wait 10m
expect quiet-night
         asleep off
wait 6m
expect quiet-night
wait 2m
expect not quiet-night
",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// Ending the night with a double press in the morning counts as an alarm
/// does: dozing off again ends after `sleep::NAP_AWAKE` (7) minutes up.
#[test]
fn a_doze_after_a_morning_double_press_ends_sooner() {
    let dir = out("double-press-doze");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "time 2026-11-09 06:00 +01:00
asleep on
wait 2m
expect quiet-night
until 07:00
button 2
expect not quiet-night
asleep off
wait 2m
asleep on
wait 10m
expect quiet-night
asleep off
wait 6m
expect quiet-night
wait 2m
expect not quiet-night
",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// A call (or a notification) over a ringing alarm leaves it ringing:
/// the motor goes back to the alarm once the call is over.
#[test]
fn an_alarm_rings_on_after_a_call() {
    let dir = out("alarm-call");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "time 2026-11-09 06:59 +01:00\nalarm 1 07:00 on\nuntil 07:00\nexpect buzzing\n\
         call Kari\nnotify Signal Kari\ncall over\nexpect buzzing\n\
         button\nexpect not buzzing\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let buzzes: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once("buzz: ").map(|(_, buzz)| buzz))
        .collect();
    assert_eq!(buzzes, ["alarm", "ring", "alarm", "stop"], "{log}");
}

/// An alarm left to ring out over the smart alarm's latest time: the
/// smart alarm rings as soon as it's done, rather than not that morning
/// at all, as it did when it rang only if a check fell in its very
/// minute (and none do while another alarm rings).
#[test]
fn a_smart_alarm_rings_after_another_rings_out_over_its_time() {
    let dir = out("smart-held-up");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "# A Monday.\n\
         time 2026-11-09 06:50 +01:00\nsmart on 07:00 09:00\nalarm 1 06:58 on\n\
         until 06:58\nexpect buzzing\nuntil 07:01\nwait 5s\nexpect buzzing\n\
         button\nexpect not buzzing\nuntil 08:30\nexpect not buzzing\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    // 06:58 rings out at 07:01, and the smart alarm takes over in the
    // same second: no "stop" between them.
    let buzzes: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once("] buzz: "))
        .map(|(at, buzz)| (&at[at.len() - 8..], buzz))
        .map(|(at, buzz)| if buzz == "alarm" { at } else { buzz })
        .collect();
    assert_eq!(buzzes, ["06:58:00", "07:01:00", "stop"], "{log}");
}

/// Smart wake rings early only at a stir in light sleep: a stir out of
/// other sleep in its window doesn't ring it; one once the sleep is light
/// does. And with no stir in light sleep, it rings at its time.
#[test]
fn smart_wake_waits_for_light_sleep() {
    let dir = out("smart-light");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "# A Monday.\n\
         time 2026-11-09 06:00 +01:00\nsmart on 07:00 09:00\nasleep on\n\
         # A stir in the window, from deep or REM sleep.\n\
         until 06:35\nmovement 500\nwait 5s\nexpect not buzzing\nmovement 30\n\
         # Light sleep, but still.\n\
         light-sleep on\nwait 2m\nexpect not buzzing\n\
         # A stir now rings it.\n\
         movement 500\nwait 2s\nexpect buzzing\nbutton\nmovement 30\n\
         # The next morning: stirring, never light, until its time.\n\
         light-sleep off\nuntil 06:30\nmovement 500\nuntil 06:59\nexpect not buzzing\n\
         until 07:00\nwait 2s\nexpect buzzing\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let rang: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once("] buzz: "))
        .filter(|(_, buzz)| *buzz == "alarm")
        .map(|(at, _)| &at[at.len() - 8..at.len() - 3])
        .collect();
    assert_eq!(rang, ["06:37", "07:00"], "{log}");
}

/// The phone setting the clock back while a timer runs (host fuzzing's
/// find, as it was found): the timer counted local seconds, so 8.7 days
/// back left over 200 hours on a 3-minute timer, and opening it in the
/// editor, with its two digits of hours, panicked. A timer counts uptime
/// now: it opens, and rings on time.
#[test]
fn a_running_timer_survives_the_clock_set_back() {
    let dir = out("timer-clock-back");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "connect\n\
         gb setTime(1793254721);E.setTimeZone(-5.0);(s=>s&&(s.timezone=-5.0,require('Storage').write('setting.json',s)))(require('Storage').readJSON('setting.json',1))\n\
         wait 1s\n\
         left 14,16\n\
         # Timer 2 (3 minutes): a long press starts it.\n\
         long 70,70\n\
         gb setTime(1792501729);E.setTimeZone(-8.0);(s=>s&&(s.timezone=-8.0,require('Storage').write('setting.json',s)))(require('Storage').readJSON('setting.json',1))\n\
         wait 1107ms\n\
         # Its editor, counting down.\n\
         tap 64,79\n\
         shot editor.png\n\
         wait 170s\n\
         expect not buzzing\n\
         wait 10s\n\
         expect buzzing\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(
        script.to_str().expect("UTF-8"),
        &["--out", dir.to_str().expect("UTF-8")],
    );
    assert!(ok, "{log}");
}

/// A 10-minute timer takes 10 minutes, even across three time zones (it
/// took 3 h 10 min when it counted local time).
#[test]
fn a_timer_ignores_a_new_time_zone() {
    let dir = out("timer-time-zone");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "time 2026-11-09 12:00 +01:00\ntimer 1 10\nleft\nlong 20,70\nwait 1m\n\
         time 2026-11-09 09:01 -02:00\nwait 530s\nexpect not buzzing\n\
         wait 20s\nexpect buzzing\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// "Find my watch" rings until found (a touch), and gives up after two
/// minutes; under a ringing alarm it waits its turn, and neither it nor
/// a call ending silences the alarm.
#[test]
fn find_my_watch_rings_until_found_and_never_silences_an_alarm() {
    let dir = out("find");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "time 2026-11-09 06:58 +01:00\nfind on\nexpect buzzing\nwait 2s\ntap\n\
         expect not buzzing\nexpect clock\n\
         alarm 1 07:00 on\nuntil 07:00\nexpect buzzing\n\
         find on\nfind off\nexpect buzzing\ncall Kari\ncall over\nexpect buzzing\n\
         button\nexpect not buzzing\n\
         find on\nwait 119s\nexpect buzzing\nwait 2s\nexpect not buzzing\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let buzzes: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once("buzz: ").map(|(_, buzz)| buzz))
        .collect();
    assert_eq!(
        buzzes,
        [
            "find", "stop", "alarm", "ring", "alarm", "stop", "find", "stop"
        ],
        "{log}"
    );
}

/// Gadgetbridge's own lines, through the firmware's parser: each reaches
/// the UI as what it says.
#[test]
fn gadgetbridge_lines() {
    let log = check_shots(Shots {
        name: "gadgetbridge",
        script: "gadgetbridge.txt",
        approved: "shots/gadgetbridge",
        unchecked: &[],
    });
    for line in [
        "time set (UTC offset 60 min)",
        r#"to the phone: {"t":"gps_power","status":false}"#,
        "location set: 59.9127, 10.7461",
        "notification: Signal: Åse Nordmann",
        "notification: Signal: Lin ?",
        "text as bitmaps",
        "music: Ida Moreau: Night Signals",
        "incoming call: Kari Nordmann",
        "call over",
        "2 alarms from the phone",
        "navigation: Left 150 m Storgata",
        "navigation over",
        "find my watch: true",
        "ignoring weather message",
        "not a line the watch understands",
        r#"to the phone: {"t":"actfetch","state":"end"}"#,
        "live activity: heart rate true, steps true, every 10 s",
        r#"to the phone: {"t":"act","stp":0,"hrm":72,"rt":1}"#,
        "live activity: stop",
    ] {
        assert!(log.contains(line), "{line:?} missing from:\n{log}");
    }
}

/// Gadgetbridge's live activity (`live`): a report every interval, with
/// the steps since the last and this session's latest heart rate, until
/// Gadgetbridge stops it or the phone disconnects, however long that
/// takes (the chart is open on the phone: no time limit).
#[test]
fn live_activity() {
    let dir = out("live");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    let start = |interval: u32| {
        format!("gb GB({{\"t\":\"act\",\"hrm\":true,\"stp\":true,\"int\":{interval}}})\n")
    };
    let stop = "gb GB({\"t\":\"act\",\"hrm\":false,\"stp\":false,\"int\":10})\n";
    // The time first, as Gadgetbridge sends it on connecting: today's
    // steps need it.
    let text = [
        "gb setTime(1794150000);E.setTimeZone(1.0)\nheart 60\n".to_string(),
        start(10),
        "wait 5s\nsteps 12\nheart 72\nwait 10s\nsteps 3\nwait 10s\n".into(),
        stop.into(),
        "wait 30s\necho disconnecting\n".into(),
        start(5),
        "wait 6s\ndisconnect\nwait 30s\necho long\n".into(),
        start(60),
        "wait 30m\nwait 30s\necho end\n".into(),
    ]
    .concat();
    std::fs::write(&script, text).expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let reports = |part: &str| {
        part.lines()
            .filter_map(|line| line.split_once("to the phone: "))
            .map(|(_, json)| json.to_owned())
            .collect::<Vec<_>>()
    };
    let (stopping, rest) = log.split_once("live activity: stop").expect("it stops");
    let (stopped, rest) = rest.split_once("disconnecting").expect("it goes on");
    let (disconnecting, rest) = rest.split_once("long").expect("it goes on");
    let (long, _) = rest.split_once("end").expect("it ends");
    // The reading from before the session isn't this session's.
    assert_eq!(
        reports(stopping),
        [
            r#"{"t":"act","stp":12,"hrm":72,"rt":1}"#,
            r#"{"t":"act","stp":3,"hrm":72,"rt":1}"#,
        ],
        "{log}"
    );
    assert_eq!(reports(stopped), [] as [&str; 0], "{log}");
    assert_eq!(
        reports(disconnecting),
        [r#"{"t":"act","stp":0,"hrm":0,"rt":1}"#],
        "{log}"
    );
    // A report a minute for the half hour, with no end in sight.
    assert_eq!(
        reports(long),
        [r#"{"t":"act","stp":0,"hrm":0,"rt":1}"#; 30],
        "{log}"
    );
}

/// The script for [`activity_fetch_in_buckets`] and
/// [`activity_fetch_after_minute_samples`]: steps in each of 15 minutes
/// from `t0` (2026-11-10 15:00 UTC, a bucket's start), buckets of 71, 120
/// and 34, with heart rates in the first; a fetch at 15:07:20 if `first`
/// asks from somewhere, and one at 15:15:10 asking from `second`.
fn activity_fetches(t0: i64, first: Option<i64>, second: i64) -> String {
    let steps = [11, 0, 23, 37, 0, 41, 53, 7, 0, 19, 5, 0, 0, 29, 0];
    let mut text = format!("gb setTime({t0});E.setTimeZone(1.0)\nwait 10s\n");
    for (minute, steps) in steps.into_iter().enumerate() {
        if steps > 0 {
            text += &format!("steps {steps}\n");
        }
        match minute {
            2 => text += "heart 64\n",
            3 => text += "heart 70\n",
            _ => {}
        }
        match first.filter(|_| minute == 7) {
            // Mid-way through the second bucket.
            Some(first) => {
                text += &format!(
                    "wait 20s\necho first fetch\n\
                     gb GB({{\"t\":\"actfetch\",\"ts\":{first}}})\nwait 40s\n"
                )
            }
            None => text += "wait 1m\n",
        }
    }
    text + &format!("echo second fetch\ngb GB({{\"t\":\"actfetch\",\"ts\":{second}}})\n")
}

/// The `act` samples a fetch's part of the log sent.
fn activity_samples(part: &str) -> Vec<String> {
    part.lines()
        .filter_map(|line| line.split_once("to the phone: "))
        .map(|(_, json)| json.to_owned())
        .filter(|json| json.starts_with(r#"{"t":"act","#))
        .collect()
}

/// An activity fetch (`gb_buckets`): a sample per 5-minute bucket, stamped
/// with its last second and carrying its steps, the bucket under way left
/// for later. The next fetch, which Gadgetbridge asks from mid-way through
/// that bucket (a minute before the first ended), starts where the first
/// stopped: that bucket whole, and the ones since, and nothing it already
/// has. The same steps as `tmp/gbbuckets/check.py`'s on a dev kit.
#[test]
fn activity_fetch_in_buckets() {
    let dir = out("activity-fetch");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    let t0: i64 = 1_794_150_000;
    let text = activity_fetches(
        t0,
        // Ten minutes before, by an earlier fetch.
        Some((t0 - 600) * 1000),
        // As Gadgetbridge saves it: a minute before the first ended.
        (t0 + 7 * 60) * 1000,
    );
    std::fs::write(&script, text).expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let (first, second) = log.split_once("second fetch").expect("both fetch");
    assert_eq!(
        activity_samples(first),
        [r#"{"t":"act","ts":1794150299000,"stp":71,"mov":0,"hrm":70}"#],
        "{log}"
    );
    assert_eq!(
        activity_samples(second),
        [
            r#"{"t":"act","ts":1794150599000,"stp":120,"mov":0,"hrm":0}"#,
            r#"{"t":"act","ts":1794150899000,"stp":34,"mov":0,"hrm":0}"#,
        ],
        "{log}"
    );
}

/// The first fetch a watch answers (since it started, or was updated from
/// a build that sent a sample a minute) starts at the first bucket after
/// all the phone may have: Gadgetbridge asks from 15:06:30, a minute before
/// its last fetch ended, which may have sent up to 15:08 (the minute after,
/// and one more for the clocks). A bucket over minutes it has as samples a
/// minute apart would count their steps twice; so 15:05 to 15:10 isn't
/// sent, and minute 15:09's 19 steps are lost, once.
#[test]
fn activity_fetch_after_minute_samples() {
    let dir = out("activity-fetch-upgrade");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    let t0: i64 = 1_794_150_000;
    let text = activity_fetches(t0, None, (t0 + 6 * 60 + 30) * 1000);
    std::fs::write(&script, text).expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    assert_eq!(
        activity_samples(&log),
        [r#"{"t":"act","ts":1794150899000,"stp":34,"mov":0,"hrm":0}"#],
        "{log}"
    );
}

/// A time that arrives late (`time_sync`): Gadgetbridge reads its clock
/// when the link comes up, and on a poor link the message takes a while.
/// One that's behind the clock by no more than the phone has been
/// connected for leaves the clock alone, though its time zone is taken;
/// one that's further behind than that sets the clock back, as does any
/// that's behind by more than half a minute, and one that's ahead always
/// sets it forward.
#[test]
fn a_late_time_keeps_the_clock() {
    let dir = out("late-time");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    // 2026-11-10 15:00 UTC.
    let t0: i64 = 1_794_150_000;
    let set_time = |utc: i64, zone: &str| format!("gb setTime({utc});E.setTimeZone({zone})\n");
    // The first time, on connecting.
    let mut text = set_time(t0, "1.0");
    // 15:05: a poor link drops, and the next takes 15 s to carry the
    // time, read off the phone's clock 12 s ago.
    text += "wait 285s\ndisconnect\nconnect\nwait 15s\n";
    text += &set_time(t0 + 300 - 12, "1.0");
    // 15:06: the same again, from a phone that's since changed time zone.
    text += "wait 45s\ndisconnect\nconnect\nwait 15s\n";
    text += &set_time(t0 + 360 - 12, "2.0");
    // 15:07: a good link's message, 2 s after the connect, from a phone
    // whose clock is 12 s behind the watch's: it's the watch that's wrong.
    text += "wait 58s\ndisconnect\nconnect\nwait 2s\n";
    text += &set_time(t0 + 420 - 12, "2.0");
    // A minute on (by the clock just set), still connected: the phone's
    // clock is set back by 40 s, more than any message is late; then by
    // another 20 s, which the watch can't tell from a late message until
    // the phone next connects; then forward by 5 s.
    let now = t0 + 420 - 12 + 60;
    text += "wait 1m\n";
    text += &set_time(now - 40, "2.0");
    text += &set_time(now - 60, "2.0");
    text += &set_time(now - 40 + 5, "2.0");
    std::fs::write(&script, text).expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let times: Vec<&str> = log
        .lines()
        .filter_map(|line| line.find("time ").map(|at| &line[at..]))
        .filter(|line| line.starts_with("time set") || line.starts_with("time kept"))
        .collect();
    assert_eq!(
        times,
        [
            "time set (UTC offset 60 min)",
            "time kept, 12 s ahead of the phone's (UTC offset 60 min)",
            "time kept, 12 s ahead of the phone's (UTC offset 120 min)",
            "time set (UTC offset 120 min)",
            "time set (UTC offset 120 min)",
            "time kept, 20 s ahead of the phone's (UTC offset 120 min)",
            "time set (UTC offset 120 min)",
        ],
        "{log}"
    );
}

/// A phone whose clock was 3 hours ahead (`gb_buckets`' "A clock put
/// right"): it sets the watch's to 18:00 (really 15:00), fetches at
/// 18:10, puts its own clock right and the watch's back to 15:10, then
/// fetches at 15:30 from its clock at the last fetch, 18:09: its future.
/// That fetch sends what the watch recorded from 15:10 on, rather than
/// nothing (the watch's last fetch had stopped at 18:10).
#[test]
fn activity_fetch_after_the_clock_is_put_right() {
    let dir = out("activity-fetch-put-right");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    // 2026-11-10 15:00 UTC, a bucket's start.
    let t0: i64 = 1_794_150_000;
    let ahead = t0 + 3 * 60 * 60;
    let mut text = format!("gb setTime({ahead});E.setTimeZone(1.0)\nwait 10s\n");
    text += &"steps 10\nwait 1m\n".repeat(10);
    text += &format!(
        "echo fetch ahead\ngb GB({{\"t\":\"actfetch\",\"ts\":{}}})\n",
        (ahead - 10 * 60) * 1000
    );
    text += &format!("gb setTime({});E.setTimeZone(1.0)\n", t0 + 10 * 60 + 10);
    text += &"steps 7\nwait 1m\n".repeat(20);
    text += &format!(
        "echo fetch put right\ngb GB({{\"t\":\"actfetch\",\"ts\":{}}})\n",
        (ahead + 9 * 60 + 10) * 1000
    );
    std::fs::write(&script, text).expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let (ahead_part, right) = log.split_once("fetch put right").expect("both fetch");
    // 18:00 and 18:05, by the clock that was ahead.
    assert_eq!(activity_samples(ahead_part).len(), 2, "{log}");
    // 15:10 to 15:30 by the clock put right, 7 steps a minute.
    let expected: Vec<String> = (0..4)
        .map(|i| {
            let ts = (t0 + 10 * 60 + i * 5 * 60 + 299) * 1000;
            format!(r#"{{"t":"act","ts":{ts},"stp":35,"mov":0,"hrm":0}}"#)
        })
        .collect();
    assert_eq!(activity_samples(right), expected, "{log}");
}

/// A night held back (`sleep_hold`): a fetch at 07:00, half an hour after
/// waking, sends nothing from the night's start on; one at 09:00, past
/// 06:30 plus the 135 minutes its stages may still change in, sends the
/// whole night, from its start (though Gadgetbridge asks from 07:00), as
/// light sleep, and the morning's steps after it.
#[test]
fn activity_fetch_holds_back_the_night() {
    let dir = out("activity-fetch-night");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    // 2026-11-11 07:00 local, 06:00 UTC.
    let t0: i64 = 1_794_204_000;
    let text = format!(
        "gb setTime({t0});E.setTimeZone(1.0)\n\
         last-night 23:00 06:30\n\
         steps 50\nwait 1m\n\
         echo morning fetch\n\
         gb GB({{\"t\":\"actfetch\",\"ts\":{evening}}})\n\
         wait 2h\n\
         echo later fetch\n\
         gb GB({{\"t\":\"actfetch\",\"ts\":{morning}}})\n",
        // 21:50 the evening before: the first fetch a watch answers starts
        // a few minutes after (see `activity_fetch_after_minute_samples`),
        // before the night.
        evening = (t0 - 9 * 60 * 60 - 10 * 60) * 1000,
        // As Gadgetbridge saves it: a minute before its last fetch.
        morning = t0 * 1000,
    );
    std::fs::write(&script, text).expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let samples = |part: &str| {
        part.lines()
            .filter_map(|line| line.split_once("to the phone: "))
            .map(|(_, json)| json.to_owned())
            .filter(|json| json.starts_with(r#"{"t":"act","#))
            .collect::<Vec<_>>()
    };
    let (first, second) = log.split_once("later fetch").expect("both fetch");
    // 23:00 local, 22:00 UTC.
    let night = (t0 - 8 * 60 * 60) / 60;
    assert!(
        first.contains(&format!("holding back from UTC minute {night}")),
        "{log}"
    );
    assert_eq!(samples(first), Vec::<String>::new(), "{log}");
    let second = samples(second);
    // 23:00 to 06:30 in 5-minute buckets, then the one with the steps.
    assert_eq!(second.len(), 91, "{log}");
    assert_eq!(
        second[0],
        format!(
            r#"{{"t":"act","ts":{},"stp":0,"mov":0,"hrm":0,"act":"LIGHT_SLEEP"}}"#,
            (night * 60 + 299) * 1000
        )
    );
    assert!(
        second[..90]
            .iter()
            .all(|s| s.ends_with(r#""act":"LIGHT_SLEEP"}"#))
    );
    assert_eq!(
        second[90],
        format!(
            r#"{{"t":"act","ts":{},"stp":50,"mov":0,"hrm":0}}"#,
            (t0 + 299) * 1000
        )
    );
}

/// A night let go once the wearer is clearly up (`sleep_hold::settles`):
/// up from 06:30, walking at 06:35 and 06:40, a fetch at 07:10 still gets
/// nothing from the night's start on; one at 07:20, past the 46 minutes
/// awake that settle it at 07:16 (but well before 06:30 plus 135
/// minutes), gets the whole night and the steps after it.
#[test]
fn activity_fetch_sends_the_night_once_up() {
    let dir = out("activity-fetch-up");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    // 2026-11-11 06:31 local, 05:31 UTC.
    let t0: i64 = 1_794_202_260;
    let text = format!(
        "gb setTime({t0});E.setTimeZone(1.0)\n\
         last-night 23:00 06:30\n\
         wait 4m\nsteps 30\nwait 5m\nsteps 30\n\
         wait 30m\n\
         echo early fetch\n\
         gb GB({{\"t\":\"actfetch\",\"ts\":{evening}}})\n\
         wait 10m\n\
         echo settled fetch\n\
         gb GB({{\"t\":\"actfetch\",\"ts\":{early}}})\n",
        // 21:50 the evening before, as in `activity_fetch_holds_back_the_night`.
        evening = (t0 - 8 * 60 * 60 - 41 * 60) * 1000,
        // As Gadgetbridge saves it: a minute before its last fetch.
        early = (t0 + 38 * 60) * 1000,
    );
    std::fs::write(&script, text).expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    let samples = |part: &str| {
        part.lines()
            .filter_map(|line| line.split_once("to the phone: "))
            .map(|(_, json)| json.to_owned())
            .filter(|json| json.starts_with(r#"{"t":"act","#))
            .collect::<Vec<_>>()
    };
    let (first, second) = log.split_once("settled fetch").expect("both fetch");
    // 23:00 local, 22:00 UTC; settled at 07:16 local, the last minute
    // asleep (06:29) 47 minutes back.
    let night = (t0 - 7 * 60 * 60 - 31 * 60) / 60;
    let settled = (t0 + 45 * 60) / 60;
    assert!(
        first.contains(&format!("holding back from UTC minute {night}")),
        "{log}"
    );
    assert_eq!(samples(first), Vec::<String>::new(), "{log}");
    assert!(
        second.contains(&format!("settled before UTC minute {settled}")),
        "{log}"
    );
    assert!(!second.contains("holding back"), "{log}");
    let second = samples(second);
    // 23:00 to 06:30 in 5-minute buckets, then the morning's with steps
    // (the simulator's history has no others): 06:35 and 06:40.
    assert_eq!(second.len(), 92, "{log}");
    assert!(
        second[..90]
            .iter()
            .all(|s| s.ends_with(r#""act":"LIGHT_SLEEP"}"#)),
        "{log}"
    );
    assert_eq!(
        second[90],
        format!(
            r#"{{"t":"act","ts":{},"stp":30,"mov":0,"hrm":0}}"#,
            (night * 60 + 7 * 60 * 60 + 35 * 60 + 299) * 1000
        ),
        "{log}"
    );
}

/// Summer time's changes, as Gadgetbridge sends them (the new offset a
/// few seconds after the change): an alarm every day at 02:30 rings once
/// the night the clock goes back, rather than in both 02:00s, and the
/// night it goes forward over 02:30, at the change, rather than not at
/// all.
#[test]
fn summer_time_rings_each_alarm_once() {
    let dir = out("summer-time");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "# 2026-10-25: 03:00 CEST is 02:00 CET, at 01:00 UTC.\n\
         time 2026-10-25 01:55 +02:00\nconnect\nphone-alarms 02:30/127\n\
         until 02:30\nexpect buzzing\nbutton\nuntil 03:00\nwait 5s\n\
         gb setTime(1792890005);E.setTimeZone(1.0);\n\
         until 02:30\nexpect not buzzing\nuntil 03:00\nexpect not buzzing\n\
         # 2026-03-29: 02:00 CET is 03:00 CEST, at 01:00 UTC.\n\
         time 2026-03-29 01:55 +01:00\nuntil 02:00\nwait 5s\n\
         gb setTime(1774746005);E.setTimeZone(2.0);\n\
         wait 2s\nexpect buzzing\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// Today's steps across a time zone change, as phones count them: on a
/// new date that midnight didn't bring, the steps since the new zone's
/// midnight, which the Today screen shows too (`expect steps` checks
/// both). Flying west across midnight, the evening after landing used to
/// count from 0 as a new day (STEPS 5 under Today's 1,205), and start
/// over again at the real midnight.
#[test]
fn steps_today_follow_a_new_time_zone() {
    let dir = out("steps-time-zone");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "# West over midnight: Oslo to London, landing on the 9th again.\n\
         time 2026-11-09 23:40 +01:00\nsteps 1000\nexpect steps 1000\n\
         until 00:10\nsteps 200\nexpect steps 200\n\
         time 2026-11-09 23:12 +00:00\nexpect steps 1200\n\
         steps 5\nexpect steps 1205\n\
         until 00:10\nexpect steps 0\nsteps 7\nexpect steps 7\n\
         # East over midnight: London to Oslo, landing on the 12th.\n\
         time 2026-11-11 22:30 +00:00\nsteps 3000\nuntil 23:40\nsteps 50\n\
         expect steps 3050\n\
         time 2026-11-12 00:41 +01:00\nexpect steps 50\nsteps 8\nexpect steps 58\n\
         # The same date an hour over: as it was.\n\
         time 2026-11-13 15:00 +01:00\nsteps 100\nexpect steps 100\n\
         time 2026-11-13 14:01 +00:00\nexpect steps 100\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// Today's steps from hours ago, which the watch's history no longer
/// holds by the minute (it holds 14½ hours: `minute_ring::MINUTES`), are
/// still on the Today screen, and in the total a new time zone's day
/// starts from: they come from the sums of the hours the history has let
/// go of (`aged`). `expect steps` checks the clock face's total and the
/// Today screen's alike.
#[test]
fn steps_today_outlast_the_minutes_of_the_history() {
    let dir = out("steps-aged");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "# A long day in Kathmandu, whose hours start on UTC's quarter.\n\
         time 2026-11-09 00:20 +05:45\nsteps 300\nuntil 06:10\nsteps 40\n\
         until 23:50\nsteps 5\nexpect steps 345\n\
         # An early walk in London, then a flight west late that night,\n\
         # landing on the same date: the day is still the whole day.\n\
         time 2026-11-11 05:00 +00:00\nsteps 3000\nuntil 22:00\nsteps 50\n\
         expect steps 3050\n\
         time 2026-11-11 17:30 -05:00\nexpect steps 3050\n\
         # And one east, into the next date: only what's since its midnight.\n\
         time 2026-11-12 01:40 +03:00\nexpect steps 50\nsteps 8\nexpect steps 58\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// The screen going off closes the alarm editor, keeping what was edited
/// (it was saved as it changed): the next wake is to the clock face, as
/// every wake is, where the button turns the screen off again. The
/// editor used to survive under the dark screen and come back over the
/// clock face the wake went to, which the UI took for the clock face
/// (measuring the heart rate for it), and where the button only closed
/// the editor.
#[test]
fn the_screen_going_off_closes_the_alarm_editor() {
    let dir = out("editor-sleep");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "time 2026-11-10 12:00 +01:00\nalarm 1 06:45 on\nleft\nwait 1s\n\
         # ALARM 1's editor, an hour later.\n\
         tap 20,40\nup 20,40\nwait 15s\nexpect not screen-on\n\
         button\nwait 1s\nexpect clock\nsettings\n\
         button\nwait 1s\nexpect not screen-on\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    assert!(log.contains("alarms: 07:45 on"), "{log}");
}

/// A notification's own wake ends with its banner, whatever came in
/// between. Here, a second notification arrived once the quiet night had
/// started, while the first's banner showed, under an alarm editor left
/// open in the dark: it waited to be seen, which under the editor never
/// came, so the screen stayed on (dimly) until the next input, all night.
#[test]
fn a_notification_wake_always_ends() {
    let dir = out("brief-wake-ends");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "time 2026-11-10 23:00 +01:00\nconnect\nwait 1s\nleft\nwait 1s\n\
         tap 20,40\nwait 15s\nexpect not screen-on\n\
         notify Signal Kari\nwait 1s\nexpect screen-on\n\
         asleep on\nwait 1s\nexpect quiet-night\n\
         notify Signal Ola\nwait 5s\nexpect not screen-on\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
}

/// Runs `script` (its screenshots into the fresh directory `name`), which
/// must pass, and returns the directory and the log.
fn passes(name: &str, script: &str) -> (PathBuf, String) {
    let dir = out(name);
    let file = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(&file, script).expect("the target dir is writable");
    let (ok, log) = run(
        file.to_str().expect("UTF-8"),
        &["--out", dir.to_str().expect("UTF-8")],
    );
    assert!(ok, "{log}");
    (dir, log)
}

/// A notification that came with the screen off shows for 4 s, to nobody
/// if the wrist was busy. Turning the wrist to look just after it went
/// dark shows it again: the same screen, for as long, without a second
/// buzz. Once: the look after that is a glance, with the time.
#[test]
fn a_look_just_after_a_notification_shows_it_again() {
    let (dir, log) = passes(
        "missed-notification",
        "connect\nwait 11s\nexpect not screen-on\n\
         notify Signal \"Nora Lindqvist\"\nwait 1s\n\
         expect dim\nexpect notification\nshot first.png\n\
         wait 5s\nexpect not screen-on\n\
         glance\nwait 1s\n\
         expect dim\nexpect notification\nshot again.png\n\
         wait 2s\nexpect screen-on\nwait 3s\nexpect not screen-on\n\
         glance\nwait 1s\nexpect dim\nexpect glance\n",
    );
    assert_eq!(log.matches("buzz: notify").count(), 1, "{log}");
    assert_eq!(log.matches("buzz: ").count(), 1, "{log}");
    let shot = |name| std::fs::read(dir.join(name)).expect("the script took it");
    assert!(shot("first.png") == shot("again.png"), "{log}");
}

/// Until MORSE is set, a notification has the plain buzz. At LEARN, it
/// buzzes a cue (a tick, and half a second's pause),
/// then the Morse code of its app's and its sender's first letters
/// (`S A`: 2.29 s in all, so the motor is still at it long after a tick
/// alone would be over, and the one that came with MORSE off is no code
/// for it to repeat); the same again soon after is the tick alone
/// (over within a tenth of a second), though another sender with the
/// same initial isn't, and nor is the same one five minutes on. With no
/// sender, the app's letter alone (`E`: the cue and a dot); with nothing
/// to spell, the plain buzz; and the longest there is (`0 0`) is over
/// in 5.19 s. A repeat that comes while its code still plays, or in the
/// cue's pause before it, doesn't cut it short with a tick. At TRAINED,
/// the same cue, then the code at the brisk pace: `S A` in 1.61 s.
#[test]
fn notifications_buzz_in_morse() {
    let (_, log) = passes(
        "morse-buzz",
        "connect\nnotify Signal Alice\nwait 20s\nmorse learn\n\
         notify Signal Alice\nwait 0.3s\nexpect buzzing\nwait 20s\n\
         notify Signal Alice\nwait 0.1s\nexpect not buzzing\nwait 20s\n\
         notify Signal Anna\nwait 20s\nnotify Signal Alice\nwait 20s\n\
         notify 11\nwait 20s\nnotify 10\nwait 20s\nnotify 10\nwait 20s\n\
         notify 9\nwait 5.1s\nexpect buzzing\nwait 0.2s\nexpect not buzzing\n\
         wait 5m\nnotify Signal Alice\nwait 0.3s\nnotify Signal Alice\nwait 1s\n\
         notify Signal Alice\nwait 0.9s\n\
         expect buzzing\nwait 0.2s\nexpect not buzzing\nnotify Signal Alice\nwait 20s\n\
         morse trained\nwait 5m\nnotify Signal Alice\nwait 0.3s\nnotify Signal Alice\n\
         wait 1.2s\nexpect buzzing\nwait 0.2s\nexpect not buzzing\n\
         notify Signal Alice\nwait 20s\n",
    );
    let buzzes: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once("buzz: ").map(|(_, buzz)| buzz))
        .collect();
    assert_eq!(
        buzzes,
        [
            "notify",
            "morse, 2 symbols, 2290 ms",
            "tick",
            "morse, 2 symbols, 2290 ms",
            "tick",
            "morse, 1 symbol, 630 ms",
            "notify",
            "tick",
            "morse, 2 symbols, 5190 ms",
            "morse, 2 symbols, 2290 ms",
            "tick",
            "morse, 2 symbols, 1610 ms",
            "tick",
        ],
        "{log}"
    );
}

/// Later than that (20 s after it went dark), a look is for the time, as
/// ever: the notification is in the history, with the clock face's handle
/// to say so.
#[test]
fn a_later_look_after_a_notification_is_a_glance() {
    // 23 s after it arrived (so 19 after it went dark), still; 25 s, not.
    for (wait, again) in [(22, true), (24, false)] {
        passes(
            "missed-notification-late",
            &format!(
                "connect\nwait 11s\nexpect not screen-on\n\
                 notify Signal \"Nora Lindqvist\"\nwait 1s\nexpect notification\n\
                 wait {wait}s\nexpect not screen-on\n\
                 glance\nwait 1s\nexpect dim\nexpect {}\n",
                if again { "notification" } else { "glance" }
            ),
        );
    }
}

/// Nor does a notification show again that the wearer was there for: one
/// they touched as it showed (which wakes the clock face under its
/// banner), one that came with the screen already on, or one they've
/// since woken the screen after.
#[test]
fn a_notification_the_wearer_saw_doesnt_show_again() {
    for (name, seen) in [
        // Tapped as it showed.
        ("touched", "notify Signal Kari\nwait 1s\ntap\nwait 12s\n"),
        // A banner over the clock face they were looking at.
        ("banner", "button\nwait 1s\nnotify Signal Kari\nwait 12s\n"),
        // Missed, but then the button: the clock face says there's one.
        (
            "woken",
            "notify Signal Kari\nwait 6s\nexpect not screen-on\nbutton\nwait 1s\nbutton\nwait 1s\n",
        ),
        // Read in the history.
        (
            "read",
            "notify Signal Kari\nwait 6s\nbutton\nwait 1s\ndown\nwait 1s\nbutton\nwait 1s\nbutton\nwait 1s\n",
        ),
    ] {
        passes(
            &format!("missed-notification-{name}"),
            &format!(
                "connect\nwait 11s\nexpect not screen-on\n{seen}\
                 expect not screen-on\nglance\nwait 1s\nexpect dim\nexpect glance\n"
            ),
        );
    }
}

/// Of several in a row, the look shows the newest, as its own wake did:
/// here the second arrives while the first still shows, and a third after
/// both went dark.
#[test]
fn a_look_after_several_notifications_shows_the_newest() {
    let (dir, log) = passes(
        "missed-notification-newest",
        "connect\nwait 11s\nexpect not screen-on\n\
         notify Signal \"Nora Lindqvist\"\nwait 2s\n\
         notify Parcelly \"Emil Dahl\"\nwait 1s\nshot second.png\n\
         wait 5s\nexpect not screen-on\n\
         notify Signal \"Team Ur\"\nwait 1s\nshot third.png\n\
         wait 5s\nexpect not screen-on\n\
         glance\nwait 1s\nexpect notification\nshot again.png\n\
         wait 5s\nexpect not screen-on\n\
         glance\nwait 1s\nexpect glance\n",
    );
    let shot = |name| std::fs::read(dir.join(name)).expect("the script took it");
    assert!(shot("third.png") == shot("again.png"), "{log}");
    assert!(shot("second.png") != shot("again.png"), "{log}");
}

/// A notification from nobody (no sender, and no title: only its body,
/// which never shows) has its app where the name would be, as big, on a
/// screen of its own, rather than small in the corner of an empty one;
/// one with a title is as before. The banner is as before for both.
#[test]
fn a_notification_from_nobody_shows_its_app_as_the_name() {
    let line = |src: &str, title: &str, sender: &str| {
        format!(
            "gb GB({{\"t\":\"notify\",\"id\":1,\"src\":\"{src}\",\"title\":\"{title}\",\
             \"body\":\"Ready for pickup\",\"sender\":\"{sender}\"}})\n"
        )
    };
    let script = |first: &str, second: &str| {
        format!(
            "time 2026-11-09 15:42 +01:00\nconnect\nwait 11s\nexpect not screen-on\n\
             {first}wait 1s\nexpect dim\nshot quiet.png\n\
             wait 6s\nbutton\nwait 1s\n{second}wait 1s\nshot banner.png\n\
             down\nwait 1s\nshot history.png\n"
        )
    };
    // From nobody: as one from someone called what the app is, from an
    // app with no name, on a screen of its own. (The same app twice in
    // the history, so the other pages' handles match too.)
    let nobody = line("Parcelly", "", "");
    let (nobody_dir, log) = passes("nobody", &script(&nobody, &nobody));
    let named = "notify \"\" Parcelly\n";
    let (named_dir, _) = passes("nobody-named", &script(named, named));
    let shot = |dir: &Path, name| std::fs::read(dir.join(name)).expect("the script took it");
    assert!(log.contains("notification: Parcelly: \n"), "{log}");
    for name in ["quiet.png", "history.png"] {
        assert!(
            shot(&nobody_dir, name) == shot(&named_dir, name),
            "{name}: {log}"
        );
    }
    // The banner keeps the app on its own line: as before.
    assert!(
        shot(&nobody_dir, "banner.png") != shot(&named_dir, "banner.png"),
        "{log}"
    );

    // With a title, or a sender, the app stays in its corner.
    let titled = line("Parcelly", "Emil Dahl", "");
    let sent = line("Parcelly", "", "Emil Dahl");
    let (titled_dir, _) = passes("nobody-titled", &script(&titled, &titled));
    let (sent_dir, _) = passes("nobody-sent", &script(&sent, &sent));
    let both = "notify Parcelly \"Emil Dahl\"\n";
    let (both_dir, _) = passes("nobody-both", &script(both, both));
    for name in ["quiet.png", "banner.png", "history.png"] {
        assert!(shot(&titled_dir, name) == shot(&both_dir, name), "{name}");
        assert!(shot(&sent_dir, name) == shot(&both_dir, name), "{name}");
        assert!(shot(&titled_dir, name) != shot(&nobody_dir, name), "{name}");
    }
}

/// A client that won't pair, reconnecting (as `ble` cuts it off after
/// 40 s): its NOT PAIRED banner shows, and buzzes, at most once every five
/// minutes, while the wearer's own phone saying PAIRING LOST meanwhile
/// still shows at once (see `unpaired::Banners`).
#[test]
fn a_client_that_wont_pair_is_shown_every_five_minutes() {
    let dir = out("unpaired");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    std::fs::write(
        &script,
        "connect\nwait 30s\n\
         unpaired not-paired\nexpect screen-on\nwait 45s\nunpaired off\n\
         unpaired not-paired\nexpect not screen-on\nwait 45s\nunpaired off\n\
         unpaired not-paired\nexpect not screen-on\nwait 45s\nunpaired off\n\
         unpaired pairing-lost\nexpect screen-on\nwait 45s\nunpaired off\n\
         wait 150s\nunpaired not-paired\nexpect screen-on\n",
    )
    .expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    assert_eq!(
        log.matches("input: unpaired: NOT PAIRED").count(),
        4,
        "{log}"
    );
    assert_eq!(log.matches("buzz: notify").count(), 3, "{log}");
}

/// A crash mid-night (a hard fault at 06:19, as on a sealed watch, which
/// then lost the night and five hours of steps and heart rate): the
/// watch resets, its clock and today's steps carry on (RAM that resets
/// keep), and its activity comes back from the last checkpoint (see
/// `snapshot`), so the morning's fetch still has the night, and the
/// steps and heart rate the phone hadn't fetched. Only what came after
/// the last checkpoint, a minute or two, is lost.
#[test]
fn a_crash_mid_night_keeps_the_night_and_the_unsynced_minutes() {
    let dir = out("crash");
    let script = dir.join("script.txt");
    std::fs::create_dir_all(&dir).expect("the target dir is writable");
    // Midnight starting 2026-11-15, in UTC+1, and a local time that day
    // as Gadgetbridge's `ts` (UTC ms).
    let midnight: i64 = 1_794_697_200;
    let ms = |hours: i64, minutes: i64| (midnight + hours * 3600 + minutes * 60) * 1000;
    let text = format!(
        "gb setTime({});E.setTimeZone(1.0)\n\
         wait 1m\nsteps 40\nheart 62\n\
         until 00:40\necho first fetch\n\
         gb GB({{\"t\":\"actfetch\",\"ts\":{}}})\n\
         until 03:10\nsteps 25\n\
         until 04:00\nheart 55\n\
         until 06:16\nlast-night 01:25 06:15 deep=60 rem=70 awake=10\n\
         until 06:18\nwait 30s\nheart 58\n\
         wait 1m\ncrash\n\
         expect steps 25\n\
         until 06:25\nsteps 30\nwait 1m\nsteps 30\n\
         until 07:10\necho second fetch\n\
         gb GB({{\"t\":\"actfetch\",\"ts\":{}}})\n",
        ms(0, -20) / 1000,
        ms(-1, -20),
        ms(0, 40),
    );
    std::fs::write(&script, text).expect("the target dir is writable");
    let (ok, log) = run(script.to_str().expect("UTF-8"), &[]);
    assert!(ok, "{log}");
    assert!(
        log.contains("from a checkpoint, with sleep from UTC minute"),
        "{log}"
    );
    let (first, second) = log.split_once("second fetch").expect("it fetches again");
    // Yesterday evening's minute went to the phone before the night.
    assert!(
        activity_samples(first)
            .iter()
            .any(|json| json.contains(r#""stp":40"#)),
        "{log}"
    );
    // Each sample of the morning's fetch: its time, steps, heart rate, and
    // kind (none: awake).
    type Sample = (i64, u32, u32, Option<String>);
    let samples: Vec<Sample> = activity_samples(second)
        .iter()
        .map(|json| {
            let field = |name: &str| {
                let (_, rest) = json.split_once(&format!("\"{name}\":"))?;
                Some(rest.split([',', '}']).next()?.trim_matches('"').to_owned())
            };
            let number = |name: &str| -> i64 { field(name).expect(name).parse().expect(name) };
            let count = |name: &str| u32::try_from(number(name)).expect(name);
            (number("ts"), count("stp"), count("hrm"), field("act"))
        })
        .collect();
    let between = |from: i64, to: i64| {
        samples
            .iter()
            .filter(move |(ts, _, _, _)| (from..to).contains(ts))
    };
    // Not the minute the phone has.
    assert!(samples.iter().all(|s| s.1 != 40), "{samples:?}");
    // The night's trip, and its heart rate, which the phone hadn't fetched.
    assert_eq!(
        between(ms(3, 10), ms(3, 15)).map(|s| s.1).sum::<u32>(),
        25,
        "{samples:?}"
    );
    assert!(
        between(ms(4, 0), ms(4, 5)).any(|s| s.2 == 55),
        "{samples:?}"
    );
    // The night, asleep from 01:25 to 06:15, as the checkpoint kept it.
    let night: Vec<_> = between(ms(1, 30), ms(6, 15)).collect();
    assert!(night.len() > 40, "{samples:?}");
    assert!(
        night.iter().all(|s| s.3.as_deref() == Some("LIGHT_SLEEP")),
        "{samples:?}"
    );
    assert!(between(ms(0, 45), ms(1, 25)).all(|s| s.3.is_none()));
    // The heart rate measured after the last checkpoint (06:18) is gone:
    // a crash loses that minute or two.
    assert!(
        between(ms(6, 15), ms(6, 25)).all(|s| s.2 == 0),
        "{samples:?}"
    );
    // And the morning's walk, after the crash, is there.
    assert_eq!(
        between(ms(6, 25), ms(6, 35)).map(|s| s.1).sum::<u32>(),
        60,
        "{samples:?}"
    );
}
