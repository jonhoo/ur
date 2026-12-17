# Contributing to ur

ur is `no_std` Rust on [embassy], for the [PineTime]'s [nRF52832], booted by
the [MCUBoot] bootloader every PineTime ships with ([PINE64's
build][pinetime-bootloader]). This covers how it's built, how to iterate
on it with a dev kit (the way it was developed), how to get logs off a
sealed watch, and how releases are made.

Images (`*.png`, `*.gif`: the README's screenshots and GIFs, and the
simulator's approved screenshots) are in [Git LFS]: run `git lfs install`
once before cloning, or `git lfs pull` after, or the simulator's tests
will compare against pointer files. Adding or re-approving an image then
needs nothing special; LFS stores it.

[Git LFS]: https://git-lfs.com

## Layout

- `src/`: the firmware. `main.rs` starts the tasks and runs the UI loop;
  each module's documentation explains its part. The hardware-free ones
  (`ppg`, `sleep`, `stages`, `alarm`, `aranet` and `bthome_sensor`,
  `glance`, `heart_schedule` and `heart_trial` (how the LED is timed),
  `brightness`, `temperature`, `battery`,
  `game` (the hidden puzzle's rules),
  `snapshot`, `nav`, `day`, `route`, `arrival`, `calendar` (`clock`'s dates),
  `time_sync` (which of the phone's times `clock` believes), `decimal`, `gesture`,
  `wake`, `touch_lock` (telling bedding and water from a finger), `gb`, `phone`,
  `gb_buckets` and `sleep_hold` (the activity as
  Gadgetbridge fetches it), `live`, `link`, `buttons`, `qr`, `font`,
  `mcuboot`, `backoff` (retrying sensor setup), `morse` (a
  notification's buzz), `step_counter` (which
  of the accelerometer's step counts to believe), `workout` (telling a
  workout from ordinary activity),
  `on_time` (`power`'s hourly split), `fault` (what a HardFault's
  registers say),
  `minute_ring` (`activity`'s history as the clock moves), `aged` (what
  it keeps of the minutes it lets go of, for the screens that show a
  day), `dfu_slot`
  (where `dfu` erases and writes an update), `log_ring` (where
  `field_log`'s sectors are in the flash), `rtt_ring` (which bytes
  `field_log` reads of the log's buffer), and `bthome`'s
  encoding) are pure logic, tested on the computer, as are retro's
  colours (`palette`, and `themes/retro/schemes.rs`: that those with
  different meanings differ in every colour scheme).
- `src/themes/<name>/`: a theme each, how every screen looks; see
  [Themes](#themes).
- `host-tests/<module>/`: one crate per hardware-free module (`sleep`'s
  covers `stages` too, `gb`'s `phone`, `gb_buckets`'s `sleep_hold`,
  `aranet`'s `bthome_sensor`, and `dfu`'s is of `dfu_slot`), which
  includes the firmware's source file with `#[path]` and tests it on the
  host; `packet_pool`'s does the same for the Bluetooth host's packet
  buffers, which aren't pure logic but build there. Some also replay
  real data (see [Field logs](#field-logs)).
- `sim/`: a simulator that runs the UI on the computer; see
  [The simulator](#the-simulator).
- `scripts/`: packaging (`package.py`, `release.sh`), flashing and
  screenshots over SWD (`run-esprobe.sh`, `screenshot.py`), and Bluetooth tools
  (`dfu.py`, `fetch-log.py`).
- `.cargo/config.toml`: the target and the runner for `cargo run`; see
  [Iterating](#iterating). `build.rs` passes the linker scripts.
- `memory.x`: the flash and RAM layout around the bootloader.
- `docs/`: the designs behind features (Aranet4, BTHome, the power
  plan), the guides the README links (the button grid, Gadgetbridge's
  settings), and the README's screenshots.

## Building

```sh
cargo build --release
```

`rust-toolchain.toml` pins the compiler ([rustup] installs it on first
use), with the `thumbv7em-none-eabihf` target. `.cargo/config.toml` makes
that target the default, and `build.rs` passes the linker scripts (`link.x` from
`cortex-m-rt`, which includes `memory.x`, and [defmt]'s `defmt.x`). The
release profile is what runs on watches; unoptimised builds are too large
and slow.

The Bluetooth stack's crates (`nrf-sdc-sys`, `nrf-mpsl-sys`) generate
their bindings to Nordic's C headers with [bindgen] as they build, which
needs libclang (Debian and Ubuntu: `libclang-dev`; Arch: `clang`). Any
recent release does. Where several are installed (GitHub's Ubuntu 26.04
runners have three), bindgen's libclang and the `clang` on your `PATH`
may be different releases; `.cargo/config.toml` parses the headers
freestanding, which makes that work.

To build what a release ships, both variants, packaged for the
bootloader, into `dist/`:

```sh
scripts/release.sh
```

This needs Python 3.11 or later, and `llvm-objcopy` (from rustup's
`llvm-tools` component, which `rust-toolchain.toml` asks for, if not on
your `PATH`). The version is Cargo.toml's, with the commit appended
(`0.9.0+1a2b3c4`, plus `.dirty` with uncommitted changes); `--pre pr.12`
makes it a prerelease (`0.9.0-pr.12+1a2b3c4`). The watch shows it on its
Info screen. The variants:

- `ur`: logs at `info` over [RTT], read through a debug probe.
- `ur-logging`: keeps its log in the watch's SPI flash, for fetching
  over Bluetooth; see [Field logs](#field-logs). It writes to flash
  constantly, and costs a little battery.
- `ur-<theme>`: `ur` with only that theme, for each theme other than the
  default (see [Themes](#themes)); one with colour schemes of one side
  only shows them by day and by night alike. Only its `-dfu.zip`
  (`release.sh` checks its ELF fits first, with `scripts/size.py`).

Both `ur` and `ur-logging` have the default theme, retro. Each comes as `-dfu.zip` (to send over Bluetooth), `.img` (the raw MCUBoot
image), `-slot.elf` (the image as an ELF, for flashing over SWD), and
`.elf` (with symbols, for decoding logs). Neither has the dev kit's
injected input (the `debug-input` feature; see [Iterating](#iterating)):
`release.sh` refuses a build that does.

The host tests run from each crate's directory, where its own
`.cargo/config.toml` points cargo at the host instead of the watch:

```sh
cd host-tests/ppg && cargo test --release
```

CI lints them there too, tests included:
`cargo clippy --release --all-targets -- -D warnings`.

### Size checks

`scripts/size.py check` holds built ELFs to every size constraint, with
a table of each one's limit, use and headroom:

- the MCUBoot image (header, code, hash) fits the slot, short of its
  trailer, which is also what an update over Bluetooth may take;
- static RAM (`.data`, `.bss`, `.uninit`) ends below memory.x's `RAM`,
  where the retained block and the stack begin;
- the stack region is at least as deep as the deepest stack measured on
  a dev kit (`STACK_PEAK` in `size.py`: raise it when the hourly
  `power:` log shows deeper);
- the layout agrees everywhere it's written down: memory.x,
  `package.py`, and the Rust constants for storage, the image-OK flag,
  the retained block, the stack's end and the SPI flash's regions.

CI runs it on both released variants and on `compare` (which must fit
too, and has the least RAM to spare), and the release workflow on what it
ships. On a PR, CI also builds where it branched off, and one bot
comment, updated on each push, shows how each variant's sections and
headroom changed. To compare two builds locally, see the top of
`size.py`.

### Flash size

The image must fit the bootloader's slot; `package.py` prints how full it
is, and `size.py` (above) what's left. Only the loaded sections count
(`.text`, `.rodata`, `.data`'s initial values): symbols, debug info and
defmt's strings stay in the ELF, so `debug = 2` is free. `cargo bloat
--release --crates` (or `-n 50`) shows where the rest goes. Some things cost far more than they look:

- `str::parse::<f32>()` or `f64`: 18 KB of tables and code. Use
  `decimal::parse`.
- Any `f64` arithmetic: the FPU is single precision, so it's soft-float
  routines, ~3 KB of them, and none is linked now. That includes libm's
  `sinf` and `cosf`, which compute in `f64` (`geo::sin_deg` doesn't), and
  libm's `f64` functions, ~7 KB more.
- `defmt::Debug2Format(&e)`: puts every variant name of `e`'s type in
  flash (bt-hci's errors alone are 2 KB). Log `e` itself when it
  implements `defmt::Format`, as trouble-host's types do.
- A static that isn't all zeros goes in `.data`, whose initial image takes
  as much flash as the static takes RAM.
- `f32::clamp` (or `f64`'s) with bounds that aren't constants: its
  check of the bounds formats floats into its panic message, ~12 KB.
  Use `.max(low).min(high)`.

### Stack

Every task and interrupt shares one 11 KiB stack (see `memory.x`), and
the hourly `power:` log line reports each hour's deepest use. Pairing and
booting go deepest: both run trouble-host's P-256 maths, ~4 KB of it,
under the Bluetooth host's task. rustc can say how big each function's
frame is (nightly only, so this borrows the pinned compiler with
`RUSTC_BOOTSTRAP`; it changes no code):

```sh
RUSTC_BOOTSTRAP=1 CARGO_TARGET_DIR=target/stack-sizes cargo build --release \
  --config "target.thumbv7em-none-eabihf.rustflags=['-Zemit-stack-sizes']"
llvm-readobj --stack-sizes target/stack-sizes/thumbv7em-none-eabihf/release/ur
```

Summing them along call chains takes the call graph from the
disassembly, and that includes `blx rN`: to save flash, LLVM calls many
functions through a register loaded from a literal pool (p256's field
maths, for one). On a dev kit, the painted stack is the ground truth:
read 0x2000D520 up to 0x20010000 over SWD (`esprobe fast-dump --address
536925472 --size 10976 stack.bin`, in decimal), and the lowest word that
isn't 0xCCCCCCCC is the peak. After a reset,
give the bootloader a few seconds before reading: until our startup
code repaints, what's there is the previous run's.

With `opt-level = "z"`, what makes frames big:

- Big values returned or moved by value: each function on the way may
  build its own copy, in its own frame. Fill a `&mut` the caller keeps
  instead (as `font::wrap` does), or copy into place.
- A task's `async` body is polled by one function with everything it
  awaits or joins inlined, so its frame holds all their locals at once,
  under every poll. A future beside a deep path can be polled in a frame
  of its own (`ble::OwnFrame`); a scope of its own isn't enough.

## The simulator

`sim/` runs the firmware's UI on the computer, in a window (the watch drawn
to scale, the mouse as the finger) or from a script, against a clock it
controls:

```sh
cd sim && cargo run --release
cargo run --release -- tour.txt --out ../tmp/tour
```

It renders exactly what the panel would, so most UI work can be checked
there before a dev kit; `sim/readme-screenshots.txt` and `readme-gifs.txt` make the
README's screenshots and GIFs. It takes the dev kit's inputs, every message from the phone
(also as Gadgetbridge's own lines), and sensor readings, and skips ahead
in time, for alarms and the quiet night.

With a dev kit, it checks itself against the watch: flash a build with
the `compare` feature (`cargo run --release --features compare`), and
`ur-sim --devkit <elf> devkit-compare.txt` follows it frame for frame,
failing if any pixel differs. See [sim/README.md] for its commands, and
what it can't simulate (sensors, Bluetooth, the SPI flash). It runs the
UI loop itself (`src/ui_loop.rs`) and the settings' storage, so a change
there needs nothing in `sim/` to match.

### Approved screenshots

The simulator draws the same pixels on every run and every computer, so
its scripts' screenshots are committed, and `cargo test` in `sim/` fails
if any screen changes: it names each screenshot that differs (and
writes an image of it before, after, and where, in magenta), each that's
new, and each no longer taken. Those of `readme-screenshots.txt` are the
README's own, in `docs/screenshots/`; each theme's, in
`src/themes/<name>/shots/`, are its README's few (`shots.txt`), while
its every screen (`screens.txt`) is only drawn, as a smoke test, and
never approved or committed. When a change to what the watch
shows is meant, look at those images, then approve the new screenshots
and commit them with it:

```sh
cd sim && UPDATE_SHOTS=1 cargo test
```

See [sim/README.md](sim/README.md#approved-screenshots) for what's
checked, and the README's `info.png`, which isn't. CI's `sim` job
uploads what the tests drew, and the images of any differences, as its
`screenshots` artifact.

On every pull request that touches what the simulator draws from
(`src/`, `sim/`, `gbmock/`, `Cargo.toml`, the toolchain), CI draws the
screenshots for its head and for where it branched off its base, and
keeps one comment on the PR up to date with each screen that changed
(before, after, and where, side by side), was added, or was removed. It
says so when a push leaves no screen changed, but doesn't comment at all
on a PR that never changed one. Two workflows do this, so that a PR
from a fork never runs with write access:

- `screenshots.yml` runs on the PR, with read-only access: it builds the
  simulator from both commits, draws both sets, compares them
  (`ur-sim --diff`), and uploads the differences, with the PR's number,
  as an artifact.
- `screenshots-comment.yml` runs after it, on `workflow_run`, from the
  default branch's copy of itself, never the PR's code. It treats the
  artifact as untrusted: the PR must exist, be open, and have the commit
  the run was for, and every file must be a PNG with a plain name, of
  limited size and number. It uploads the images as assets of one
  pre-release, `pr-screenshots` (made the first time; a tag, but nothing
  in the repository's history), named `pr<N>-<commit>-<path>.png`, then
  edits its comment in place to show them. It skips Dependabot's PRs,
  whose runs only get read access.

A release holds at most 1000 assets, so once the comment shows a new
push's images, the PR's earlier ones are deleted (an older revision of
the comment, in its edit history, then shows broken images), and when
the PR closes, the rest are. The `pr-screenshots` pre-release is CI's,
not a release of ur: it's never "Latest", which the README's download
links go to.

If the images can't be uploaded, the comment still says what changed,
with each screen's name and how many pixels differ, notes that the
images couldn't be uploaded, and links the artifact of the run that
drew them (kept for 7 days).

## Themes

How every screen looks, where its buttons are, and its colours are a
theme's: a type implementing `themes::Theme`, its colour schemes
statics of it (see `src/themes/mod.rs`). Retro, in `src/themes/retro/`,
is the watch's own. Each theme is a Cargo feature, `theme-<name>`, so a
build has only the themes it names; `theme-retro` is the default,
`themes-all` every one, and a build needs one (`--no-default-features`
alone fails, on purpose). The settings' THEME row steps through every
built-in theme's schemes for the side of the day in use. To build
another mix:

```sh
cargo build --release --no-default-features --features theme-retro,theme-<name>
scripts/release.sh   # ur and ur-logging with the default; ur-<theme> for each other theme
```

The simulator takes the same features (with none, it has the firmware's
default: `sim/build.rs` reads it from Cargo.toml); its web page has
every theme.

[AUTHORING-THEMES.md](AUTHORING-THEMES.md) is how to add one: a colour
scheme of Retro's (a palette in `src/themes/retro/schemes/`, part of
`theme-retro`), or a theme of its own, which draws every screen with
its own code, starting from a copy of Retro's (`scripts/new-theme.sh
IDENT "Name"` makes one) and the shared `themes::helpers`: the trait,
where to list it, its README and screenshots, and what CI checks. The
themes there are, are listed in
[src/themes/README.md](src/themes/README.md).

## Finding bugs

Beyond the tests, several tools look for what nobody thought to test. All
but the dev kit's run on the computer; the heavy ones can take a lot of
memory, so run them in a capped scope (`systemd-run --user --scope -p
MemoryMax=6G --quiet …`): on a machine without much swap, an
out-of-memory kill can take down the terminal it ran from.

### Fuzzing the simulator

`sim/fuzz` drives the simulator (the firmware's UI, storage and
Gadgetbridge handling) with libFuzzer, guided by branch coverage: each
input's bytes choose the settings in storage and a script of steps, as
`ur-sim --fuzz` makes from a seed. It fails on a panic (overflows and
`debug_assert!`s included), on a step that never ends (the UI spinning),
and when the settings the UI has aren't the ones it would boot with:

```sh
cd sim && cargo +nightly fuzz run -s none steps -- -fork=16 -timeout=20
```

(`-s none`: it's safe Rust, so no sanitizer; `--` passes the rest to
libFuzzer.)

A finding is an input file; `ur-sim --fuzz-input FILE --out DIR` writes the
script and storage image it makes, to run in the simulator (`--flash
DIR/storage.bin`) or on a dev kit (`--devkit … --storage`, with
`--storage BASE` to keep a dev kit's bonds).

### Fuzzing a dev kit

`ur-sim --fuzz ELF` runs random scripts on a dev kit with a `compare`
build, each from random settings, and follows it as `--devkit` does: any
difference from the simulator, a restart the script didn't ask for (with
the dev kit's log of why), a step that leaves less than 512 bytes of
stack, or a grid hold without its release, is shrunk to a repro. See
[sim/README.md]. Two ways to make it less random:

- `--corpus DIR` runs the simulator fuzzer's inputs instead: what it
  found, by branch coverage, checked against the hardware. Distil the
  corpus first, to one input per branch (see sim/README.md). With
  `--gadgetbridge`, the corpus is the `gadgetbridge` target's: sessions
  with the model of Gadgetbridge (below) as the dev kit's phone, which
  hears every line the dev kit sends.
- `--guided`, with a build from `sim/coverage-build.sh`, extends the runs
  that reached functions no run had before. It's function coverage, not
  branches (those don't fit in flash), but of everything on the watch,
  Bluetooth and the hardware included, which the simulator can't run;
  `--out`'s `coverage.txt` lists what's not been reached.

### Proofs

Most host test crates (`scripts/kani-affected.sh --all` names them)
have [Kani] proofs at the end of their
`src/main.rs` (`gb`'s also in `src/mock_proofs.rs`): what the tests
check for some inputs, for every input, within bounds. `cargo kani` in
the crate runs them; `--harness NAME` one (and one at a time). They
need tight `kani::unwind` and `kani::assume` bounds: CBMC's memory grows
fast with loops (one unbounded alarm proof took 18 GB). A proof should
also have a `kani::cover!` of the case it's about (a branch taken, a
bound reached): Kani reports it satisfied only if some input the
`assume`s allow reaches it, so an unsatisfied one means the proof checks
nothing there, though Kani still calls it verified (CI and the
[release gate](#local-release-gate) fail on it). CI runs the proofs of
the crates a change touches (see [In CI](#in-ci)); the release gate,
all of them. For [Bolero] property tests, see [Fuzzing the host
tests](#fuzzing-the-host-tests).

### Fuzzing the host tests

Many host test crates have [Bolero] harnesses: properties of what the
module promises, for any input, where the tests try a few. They're in
the crate's `src/fuzz.rs` mostly (in `src/main.rs` for `gb`, and `day`'s
`properties`), in the crates whose Cargo.toml depends on `bolero`:
`aranet` (Bluetooth adverts from any device nearby), `gb`
(Gadgetbridge's lines) and `mcuboot` (firmware updates) among them.
`cargo test` runs each for a second of random inputs; to fuzz
one properly, with [cargo-bolero] and nightly (for the sanitizer), in
the crate:

```sh
cargo +nightly bolero test fuzz::bthome_objects_read_as_the_spec_says --engine libfuzzer -T 10min
```

`cargo bolero list` names them. What a run finds is kept in
`src/__fuzz__/` (ignored by git), which `cargo test` replays too: an
input worth keeping becomes a test.

### A Gadgetbridge to test against

`gbmock/` is a model of Gadgetbridge's Bangle.js support, written from
its source at one commit (named in its crate docs, with how to move it):
what it sends, spelled as it spells it, and what it makes of the watch's
answers, down to the activity samples in its database. Three things use
it:

- `host-tests/gb`'s `src/mock.rs`: whatever Gadgetbridge sends means to
  the watch what it meant, whatever the watch sends is understood, and
  a model of the watch's activity fetch fills the mock's database with
  what the watch sent. Tests, and Bolero harnesses (`mock::fuzz::…`).
- `host-tests/gb`'s `src/mock_proofs.rs`: Kani proofs of the same, where the
  state is small (`cargo kani --harness NAME`).
- The simulator: `sim/tests/gadgetbridge.rs` runs sessions of the mock
  with the simulated watch, and a second fuzz target does so for as long
  as it's left to:

  ```sh
  cd sim && cargo +nightly fuzz run -s none gadgetbridge -- -fork=8 -timeout=20
  ```

  Its corpus also runs on a dev kit, the mock hearing what the dev kit
  sends over the air (`ur-sim --fuzz ELF --peer ADDRESS --corpus DIR
  --gadgetbridge`; see "Fuzzing a dev kit").

### Mutation testing

[cargo-mutants] turns the tests on themselves: it makes a small change
to a host-tested module (`>` to `>=`, `+` to `-`, a function's body to
`Default::default()`), reruns the tests, and reports each change no test
failed on, a *missed* mutant: a behaviour nothing checks.
`scripts/mutants.sh` runs it (`cargo install --locked cargo-mutants`
first), on modules, or on the code a diff touches:

```sh
systemd-run --user --scope -p MemoryMax=6G --quiet scripts/mutants.sh decimal gesture
systemd-run --user --scope -p MemoryMax=6G --quiet scripts/mutants.sh --in-diff <(git diff main)
```

With neither, it does every module (`--list` names them), which takes
about an hour: the [release gate](#local-release-gate) does that.
cargo-mutants only mutates files
inside a crate, and the host-test crates include their modules from
`src/` by `#[path]`, so the script works on a scratch copy with the
modules moved into the crates, and never touches the checkout. A module
several crates include (`sleep`, `stages`, ...) is mutated in each, and
a mutant counts as missed only if all of them missed it. Its output
(`tmp/mutants/`, or `-o DIR`) has a `summary.md` of the missed mutants,
one a line:

```
src/gesture.rs:308:29: replace > with >= in Tracking::classify
```

That one, from the first run (November 2026), is `dx.abs() > dy.abs()`
as `>=`, which no test told apart: none swiped at exactly 45°, so which
way such a swipe went was unchecked (one does now). The mutant's diff
and test output are in `crates/<crate>/mutants.out/` (`diff/`, `log/`).
Each missed mutant is
either a test to write or an *equivalent* mutant, one that means the
same as the code for every input it can get (`|` for `^` on disjoint
bits): about a quarter of them in the first run (November 2026). The
known equivalent ones are excluded in `.cargo/mutants.toml`, each with
why; add one there only with that argument. So results are advisory: a
missed mutant is for a person to judge, and never fails CI.

### In CI

No CI job may run for hours, so CI runs the part of all this that
fits in minutes, and the [release gate](#local-release-gate) the rest.
On every PR and push to main:

- `test.yml` compiles every Kani proof without running it, gives every
  Bolero harness its second (`cargo test`), and runs each of the
  simulator's fuzz seeds (`sim/fuzz/seeds.tar.zst`) once.
- `kani.yml` runs the Kani proofs of the host-test crates the change
  affects: those whose own directory changed (Cargo.toml and Cargo.lock
  included), that include a changed module of `src/` by `#[path]`, or
  that depend on a changed directory by path (`gbmock/`, for `gb`).
  `scripts/kani-affected.sh BASE` names them for a change since `BASE`.
  Most changes affect none, and the workflow then ends in seconds;
  otherwise the crates are dealt into jobs that should each take under
  half an hour (`KANI_SHARDS` in the workflow, with what each weighs),
  and each job's summary is a table of its proofs' times. A change to
  the workflow or the script runs every crate's, as does running it on
  demand (Actions → kani → Run workflow). If a job nears its hour's
  limit, split its shard there.
- `mutants.yml` runs [mutation testing](#mutation-testing) on only the
  code a PR changes, and shows each missed mutant as a warning on its
  line. It never fails.

On every release tag, rc's included, and on demand, `verify.yml` runs
Miri on the crates with `unsafe` code (named in the workflow: in safe
Rust, Miri finds nothing a normal run doesn't, a thousand times
slower) and measures [coverage](#coverage). It doesn't hold up the
release a tag starts; a failure on an rc is what to fix before the
final release.

### Local release gate

The long runs happen on your computer, once per release, before the
tag is pushed:

```sh
scripts/release-gate.sh
```

from a clean checkout of the commit to be tagged. It runs four stages
side by side:

- `kani`: every proof of every crate. Fails on a proof that fails or
  times out, and on an unsatisfied `kani::cover!`.
- `bolero`: every Bolero harness, with libFuzzer, four minutes each.
  Fails on a crash.
- `sim-fuzz`: each of the simulator's fuzz targets for half an hour,
  from its seeds. Fails on a crash.
- `mutants`: `scripts/mutants.sh` on every module. Advisory: read what
  it missed; it never fails the gate.

It needs cargo-kani, [cargo-bolero], cargo-fuzz, [cargo-mutants], jq,
and the nightly that `verify.yml` pins, and says which are missing. On
32 cores with 30 GB it takes under an hour (48 minutes in November
2026, mutation testing the longest), using most of the cores. How
much runs at once is set from the environment (`GATE_KANI_JOBS`,
`GATE_BOLERO_JOBS`, `GATE_SIM_FUZZ_FORKS`, `GATE_MUTANTS_JOBS`), as is
memory: with systemd, every command runs in its own scope in one slice
capped at `GATE_MEMORY` (24G), a crate's proofs at `GATE_KANI_MEMORY`
(12G) and mutation testing at `GATE_MUTANTS_MEMORY` (10G), each
mutated test run at 4G of address space (`GATE_MUTANTS_TEST_AS`), so a
proof or a mutated test that blows up fails alone rather than taking
the other stages, or the terminal, with it. Give it the memory: a slice
at its cap stalls whatever runs in it while the kernel reclaims, and a
fuzzer stalled for 10 seconds reports a timeout, which fails `bolero`
with an input that runs in milliseconds. With less to spare, run the
stages in two goes on the same commit (`--only kani,sim-fuzz`, then
`--only bolero,mutants`): the stamp counts each stage's last verdict.
Without systemd nothing is capped, and the gate says so and runs one
thing at a time. Only one gate runs in a target directory
(`CARGO_TARGET_DIR`) at once, as two `cargo kani`s in one break each
other's contract proofs: a second gate there refuses to start, as does
one started while a killed gate's proofs are still finishing.
`scripts/release-gate.sh --help` has the rest.

The results go to `tmp/release-gate/<commit>/`: `summary.md` with each
stage's verdict and time, each stage's logs, `kani/timing.md` (every
proof, slowest first), the inputs that crashed a fuzzer
(`bolero/crashes/`, `sim-fuzz/artifacts/`), and `mutants/summary.md`.
When `kani`, `bolero` and `sim-fuzz` have passed and `mutants` has run,
all in full on the clean commit, it writes the stamp, `passed`, and
exits zero; if a stage failed, non-zero.

To run one stage, or try the gate out quickly:

```sh
scripts/release-gate.sh --only kani
scripts/release-gate.sh --only bolero,sim-fuzz --bolero-seconds 10 --sim-fuzz-seconds 30
scripts/release-gate.sh --only kani --kani-crates "alarm decimal" --allow-dirty
```

Each stage leaves its verdict in the results, so a stage repeated alone
(after it ran out of memory, say) completes an earlier run of the same
commit. A stage that was shortened or narrowed is *reduced*: it can
pass, but doesn't count towards the stamp, and neither does anything
run with `--allow-dirty`, as the stamp is for a commit.

Nothing enforces the gate: it's a step of [Releasing](#releasing), to
remember. The stamp is the record that a commit passed it.

### cargo-careful and Miri

`cargo +nightly careful test` (a standard library with its debug checks)
and `cargo +nightly miri test` (an interpreter that catches undefined
behaviour) both run the host tests unchanged. Neither found anything in
November 2026; Miri can't run `ppg` (libm's x86 square root is inline
assembly) and takes over 15 minutes on `gb`, `mcuboot` and `sleep`.

### Coverage

`scripts/coverage.sh OUT` measures line and branch coverage of the
firmware's modules (src/) through every host-test crate and the
simulator, and of the simulator (sim/src/) through its tests, merged
into one report: `OUT/html/index.html`, line by line, and
`OUT/summary.md`, each file least covered first, with the functions no
test reaches, and the files of src/ that no test builds at all (the
hardware's). It needs [cargo-llvm-cov] and the nightly `verify.yml` pins,
with `llvm-tools`; `scripts/coverage.sh OUT host-tests/alarm` does just
one crate. `verify.yml` runs it on every release tag, into the run's
summary and the `coverage` artifact. It's for finding what's untested,
not a target: no number fails it.

[cargo-llvm-cov]: https://github.com/taiki-e/cargo-llvm-cov

## A dev kit

A PineTime dev kit is a PineTime with its SWD port exposed. With a debug
probe on that port you can flash builds in seconds, read the logs live,
and take screenshots, instead of updating over Bluetooth and waiting.

### The probe

ur was developed with an [ESP32-C3] Super Mini board running [esprobe-rs]
as the SWD probe, wired to the dev kit as PINE64's [dev kit wiring] page
shows. Only SWDIO, SWDCLK and GND are needed: leave 3.3V unconnected with
the battery in, or the battery feeds power back into it.

| Dev kit | ESP32-C3 Super Mini |
| ------- | ------------------- |
| SWDIO   | GPIO 1              |
| SWDCLK  | GPIO 0              |
| GND     | GND                 |

Build the probe's firmware, and flash it with [espflash]:

```sh
git clone git@github.com:perara/esprobe-rs.git
cd esprobe-rs/crates/esprobe-firmware
cp wifi.env.example .env.local
openssl rand -hex 32  # the password for the probe's fallback Wi-Fi:
$EDITOR .env.local    # put it in here
paru -S clang21       # or your distribution's clang 21
rustup override set nightly-2026-10-17
rustup component add rust-src
# Pin scripts/build.sh to the same nightly, because of
# https://github.com/rust-lang/rust/issues/164555
$EDITOR scripts/build.sh
env LIBCLANG_PATH=/usr/lib/llvm21/lib/ \
  PIN_SWDIO=1 PIN_SWCLK=0 PIN_RESET=21 PIN_UART_TX=3 PIN_UART_RX=4 \
  ./scripts/build.sh
espflash flash --monitor target/riscv32imc-esp-espidf/release/esprobe-firmware
```

Then the host side, the [`esprobe`][esprobe] command:

```sh
cargo install esprobe --locked
ls /dev/ttyACM0   # the probe, over USB
id                # you need to be in the group that owns it (uucp on Arch)
esprobe pin-map   # check the pins
esprobe identify  # finds the nRF52832
esprobe lines     # SWD line levels, if it doesn't
```

Before flashing anything, back up the watch's internal flash (the
bootloader and InfiniTime):

```sh
esprobe --target nRF52832_xxAA fast-dump pinetime-factory.bin --size 524288
```

**Other probes** work too: PINE64's [reprogramming] page covers J-Link,
ST-Link, CMSIS-DAP (DAPLink), the Black Magic Probe, and a Raspberry Pi's
GPIO, with OpenOCD and nrfjprog; [probe-rs] also supports most of them.
Only the scripts that talk to the probe need changing; see below.

### Iterating

```sh
cargo run --release
```

`.cargo/config.toml` sets `scripts/run-esprobe.sh` as the runner, which packages
the build, flashes it into the bootloader's slot, and streams its defmt
logs (for `RTT_SECS` seconds, 25 by default). The bootloader must be at
0x0, as it ships; `memory.x` describes the layout. Flashing this way skips
the bootloader's swap and confirmation, so a broken build doesn't roll
back: flash a working one.

`scripts/screenshot.py` reads the screen out of RAM, and can inject input
first, so UI changes can be checked without looking at the watch. Input
needs a build with the `debug-input` feature (`compare` implies it);
releases leave it out, as a sealed watch has no probe to write it:

```sh
cargo run --release --features debug-input
python3 scripts/screenshot.py target/thumbv7em-none-eabihf/release/ur clock.png
python3 scripts/screenshot.py target/thumbv7em-none-eabihf/release/ur alarms.png --input left
python3 scripts/screenshot.py target/thumbv7em-none-eabihf/release/ur day.png --theme HANDHELD
```

Inputs are taps, swipes, the button, a glance, test notifications, and
more (a battery voltage, steps, the wearer asleep for the quiet night,
which a dev kit on a desk never reaches, a panic or a hang, to test the
crash reports); see the script's documentation. They act as on the watch, so
with the screen off, start with `button` to wake it. Features combine:
`--features field-log,debug-input` to drive a field-log build. (The README's screenshots come
from the [simulator](#the-simulator), which matches these pixel for
pixel.)

`scripts/flash-stress.py` checks that saving to the internal flash can't
reset the watch: a build with the `flash-stress` feature saves back to
back (a page erase every few seconds), while the script reads RAM over
the probe as fast as it goes, and reports resets (with the boot log's
reason), failed or stalled saves, and how long erases took. Run it after
changing `src/nvmc.rs` or `src/storage.rs`:

```sh
RTT_SECS=3 cargo run --release --features flash-stress
python3 scripts/flash-stress.py target/thumbv7em-none-eabihf/release/ur --minutes 10
```

(`RTT_SECS=3`, so the runner detaches before the saving starts: see
below.) Its saves stay behind under a key of their own
(`storage::key::STRESS`), harmless to a normal build.

A build with the `field-log-lap` feature checks the field log's ring
(`src/log_ring.rs`: its two stretches of the SPI flash) on the dev kit's
own flash: it opens a new sector every second, each holding a line that
names it (`field log: lap test, sector 512 (#1300)`), so the log goes
round all 745 in about a quarter of an hour, where a worn watch takes
days. Let it run that long, fetch the log (see [Field logs](#field-logs)),
and every sector should be present, in order, each with its own line;
then check that an update still installs and that
`scripts/crash-keeps-activity.py` passes, as the secondary slot and the
checkpoints are the ring's neighbours. Run it after changing where the
ring is. Never on a watch that's worn: it erases a sector a second.

```sh
DEFMT_LOG=info cargo build --release --features field-log-lap
```

A build with the `wedge-i2c` feature checks that the sensors come back
from a stuck bus by themselves, as they must when a reset (a probe's, a
watchdog's, an update's) leaves one holding it: for its first 5 s, it
keeps switching the I2C controller off, so every transfer hangs (see
`wedge_task` in `src/i2c.rs`). Each driver's setup times out and retries,
slower each time; within ~12 s of boot, the log should show
`activity: accelerometer running` and `heart: sensor ready`, and a tap
should still register:

```sh
RTT_SECS=30 cargo run --release --features wedge-i2c
```

`scripts/crash-keeps-activity.py` checks that a crash keeps the
activity the phone hasn't fetched (see `src/snapshot.rs`'s checkpoints,
and `src/spill.rs` for the log the rest is in):
standing in for Gadgetbridge (with `scripts/gb-peer.py`, so the computer
must be paired with the dev kit), it sets the clock, walks some steps,
waits for a checkpoint, hard-faults the dev kit (input 26), checks the
boot's log, and fetches the activity again, which must have the steps.
(Up to that fetch it walks a few steps a minute: a dev kit lying still,
whose sensor takes a lit desk for skin, has its last 25 minutes or so
held back, as they may yet turn out the start of a sleep.)

```sh
RTT_SECS=3 cargo run --release --features debug-input
python3 scripts/crash-keeps-activity.py target/thumbv7em-none-eabihf/release/ur <ADDRESS>
```

On a build with `field-log` too, pass `--field-log`: the boot's lines are
in the SPI flash by the time the script looks for them over RTT, so it
fetches the field log for them instead.

The log itself (which minutes go in, a fetch reading them back, what a
clock set back takes out again, and all of that across resets cut in
mid-write) is tested on the computer, against a model of the flash:
`cd host-tests/spill && cargo test --release`, and with
`SPILL_TESTS=100000` after a change to its format.

**Probe sessions halt the core.** Most `esprobe` commands (`core read`
and `core write`, `rtt`, `flash`) are a probe-rs session, which halts
the core for ~20 ms as it attaches and again as it detaches (to clear
breakpoints). A halt in the middle of a flash timeslot overruns it, and
MPSL resets the watch, so a dev kit that saves while being read that
way can reset (a watch without a probe can't). So whatever reads
often (`screenshot.py`, `ur-sim --devkit`, the stress script) reads
with `esprobe fast-dump`, which doesn't halt; only their writes (an
injected input) and resets still halt. An injected input that saves
something (a setting, say) used to reset the dev kit every few taps,
as the save started before the `core write` had detached; the flash
driver now waits for a probe's session to end first (`src/nvmc.rs`), so
only a session that *starts* mid-save can still do it. (`esprobe
dap-poke` doesn't help: it doesn't halt, but its writes don't land.)
The stress script's `--halting` reads with `core read`, to see it.

**With a different probe**, nothing in the repository needs to change.
Write your own runner, doing what `scripts/run-esprobe.sh` does, and
point cargo at it for yourself: the environment variable overrides the
`runner` in `.cargo/config.toml` (in your shell's profile, or a `.envrc`):

```sh
export CARGO_TARGET_THUMBV7EM_NONE_EABIHF_RUNNER=~/bin/ur-run-jlink.sh
```

Two scripts talk to the probe, so these are what a runner (or a port of
the screenshot script) has to replace:

- `scripts/run-esprobe.sh` gets the ELF's path from cargo, packages it
  (`scripts/package.py`, which writes `<elf>-slot.elf` next to it: the
  image at the bootloader's slot), flashes that, waits for the
  firmware's RTT control block, then pipes RTT into
  [`defmt-print`][defmt-print]. With probe-rs, that's
  roughly `probe-rs download --chip nRF52832_xxAA "$ELF-slot.elf"`, a
  reset, and `probe-rs attach --chip nRF52832_xxAA "$ELF"`. Note that the
  nRF52 aliases its RAM at 0x00800000, so tools that scan RAM for the RTT
  control block find it twice: give them its address (the script reads it
  from the ELF's `_SEGGER_RTT` symbol).
- `scripts/screenshot.py` reads and writes words of RAM (`fast-dump`,
  `core write`), in `read_words` and `write_word`. A read mustn't halt
  the core (see above).

A runner for another probe, tested on one, would be a welcome
contribution (as `scripts/run-<probe>.sh`).

## Field logs

A sealed watch has no debug probe. The `ur-logging` build instead keeps
everything it logs in the watch's 4 MB SPI flash (3 MB of it, about 5
days), and serves it over Bluetooth. Install it like any update (see
the README), wear the watch, then, from a computer paired with it (the
phone can stay connected), fetch the log with `scripts/fetch-log.py`
(which needs [bleak]), decode it with that build's ELF and
[`defmt-print`][defmt-print], and expand it:

```sh
python3 scripts/fetch-log.py --address <MAC> --out logs
defmt-print -e ur-logging-0.9.0.elf < logs/field-log-0.9.0.defmt \
  | python3 -I scripts/expand_log.py > decoded.log
```

To set up a computer for this, from a checkout of this repository:

- **The tools.** `bleak` (in a venv: `python3 -m venv tmp/venv &&
  tmp/venv/bin/pip install bleak`, then run the scripts with
  `tmp/venv/bin/python`) and `defmt-print` (`cargo install
  defmt-print`). On Linux, Bluetooth goes through BlueZ.
- **The ELF.** It must be the exact build that wrote the log. For a
  release, that's the `ur-logging-<version>.elf` among its assets (`gh
  release download v<version> -R jonhoo/ur -p
  'ur-logging-<version>.elf'`). For your own build, use the one
  `scripts/package.py` keeps next to the package. `fetch-log.py` writes
  one file per firmware version found in the log, so a log that spans
  an update needs each version's ELF.
- **Pairing, once per computer.** The watch only serves its log to a
  device paired with the passkey it shows. In `bluetoothctl`: `agent
  KeyboardOnly`, `default-agent`, `scan on` until the watch shows up
  (its address is the `<MAC>` above), `pair <MAC>`, then type the
  passkey the watch shows. If the watch says NOT PAIRED or PAIRING
  LOST, see the README's C01 and C02.
- **Connections.** The watch takes two at a time, the phone and one
  computer, so the phone can stay connected. If a fetch can't connect,
  something else holds the second slot (see the README's B05).

The first fetch from a watch reads all of it (a few minutes); later
ones read only the sectors written since, from a cache of what was fetched
before (`--cache`, by default under `~/.cache/ur/field-log/`), so they take
seconds. `--full` reads everything again.

A field build packs its busiest lines, which were most of the log (see
`src/log_pack.rs`): a minute of the accelerometer's polls to a line, and
the heart rate sensor's samples as differences, with each second's level
check on the same line. `scripts/expand_log.py` writes them back as the
lines other builds log, which is what every script and replay here
reads: each poll at its time to within ~0.1 s, with the step counter as
it was then and the minute's last orientation. Everything else, and an
older build's log, passes through as it is. `python3 -I
scripts/expand_log_test.py [decoded.log]` tests it (on an older build's
log too, if given one: packed and expanded, it comes back).

Every build also logs why the chip last reset, and, after a panic or a
watchdog reset, where the previous run was, with a backtrace: the call
sites found on the stack, innermost first. A few are stale leftovers, but
the real chain is among them. Decode them with the build's ELF (`-i`
unfolds what was inlined into each):

```sh
llvm-addr2line -fipe ur-logging-0.9.0.elf 0x2b8b2 0x25c0a
```

A HardFault's report (`the previous run hard-faulted`) also names the
kind of fault, from the Cortex-M4's fault status registers (CFSR and
HFSR, logged raw too), the address it was at when the hardware kept it,
and r0-r12 as the faulting code had them, which with the disassembly at
the PC (`llvm-objdump -d --start-address=…`) say what it was doing. Mind
the kind: for an `ImpreciseBus` fault (a store to no memory's address,
reported only once the bus said so), the PC is a few instructions on
from the store, possibly in other code, and the address isn't kept. A
field build makes every bus fault precise (`field_log::precise_bus_faults`),
at a little speed, so its faults name the store.
Debug input `hardfault` (`hardfault:1,0` imprecise) tests the report on a
dev kit.

A panic's report has the start of its message too, if it's a plain
string (`explicit panic`, a `panic!("…")` without arguments): a
formatted one (`expect`'s, an index out of bounds, …) shows as
`(formatted: not kept)`, since formatting it would cost flash; its
location and backtrace say where it was, and the source says what. A
fault in Nordic's SoftDevice Controller or MPSL reports the assert's own
file and line, which identify it to Nordic, in place of the location:
`panicked at <file>:<line>: SoftDevice Controller ASSERT`. A
`defmt::panic!` (or `defmt::unwrap!`, as dependencies use) only shows
`explicit panic` at defmt's own location: its message went to the log,
which the reset lost, so the backtrace is what says where it was. (So
`ur-logging` leaves out the log lines of the dependencies that log
nothing else; see `scripts/release.sh`.) A hang with interrupts masked
can't be caught: the watchdog's interrupt never runs, so only the reset
reason says it happened.

From 0.11.3-rc.4 the log also says what has the screen, each time
that changes, and what changed it, so which screens and gestures get
used (and which happen by accident) can be counted from a log alone:

```text
input: Glance
ui: Glance by Glance
ui: Off by Tick after 3 s
input: Button
ui: Clock by Button
input: Touch(Touch { gesture: SwipeUp, … })
ui: Music by SwipeUp
input: Touch(Touch { gesture: Tap, … })
media: PlayPause on the music screen
```

- **`ui: WHAT by WHY`** (`UiLoop::log_view` in `src/ui_loop.rs`; match
  it as `ui: \S+ by`, since two older lines also start `ui:`). `WHAT`
  is a screen (`Clock`, `Today`, `LastNight`, `Alarms`, `PhoneAlarms`,
  `Notification(N)` for the history's page `N`, `Music`, `Buttons`,
  `Settings(Look)`, `Settings(Grid)`, `Air`, `Info`, `Storage`, `HaQr`,
  `HaKey`, `Game`) or what has the screen over it: `Glance`, `Banner` (a
  notification that arrived with the screen off, or another banner
  that lit it), `Call`, `Ringing` (an alarm or a timer), `Find`,
  `Editor` (an alarm's), `Charge` and `Charged` (on the charger),
  `Takeover` (pairing or an update), and `Off`. `WHY` is what woke the
  UI loop: `Button`, a touch (`Tap`, `LongPress`, `SwipeUp`,
  `SwipeDown`, `SwipeLeft`, `SwipeRight`, `Release`), `Glance` (a turn
  of the wrist), `Notification`, `Call`, `Phone` (anything else from
  it), `Attention` (a passkey to show), `Tick` (a time running out: the
  screen's, a glance's, a banner's; or an alarm ringing), `Timer` (a
  tap on a glance waking the screen 0.3 s later) or `State` (the
  charger, the phone or the room sensor going with its screen showing,
  and the first frame after boot). The `input:` line just before has
  the touch's place and length, and which message the phone sent.
- **`ui: Off by WHY after N s`**: the screen went off, having been on
  for `N` seconds (in whole seconds of uptime, so a second either way;
  it wraps at 18 hours). The line after an `Off` is the screen coming
  on, and says to what.
- **What was done on a screen:** `media: CMD on the music screen` (its
  buttons; the clock face's, the glance's and the dark's gestures log
  `media: CMD sent`, the last after `media: CMD with the screen off`),
  `buttons: CODE GESTURE` (the grid), `alarm: ROW switched, on: BOOL`
  (an alarm switched, or a timer started or stopped, from its row or
  its editor), `alarm: ROW switched on by DONE` (the editor's DONE,
  which switches an alarm on unless its switch was tapped there),
  `alarm: ROW set to H:MM, on: BOOL` (what the editor left as it
  closed, changed or not; a timer's duration), `alarm: ROW switched
  back, on: BOOL` (see the lockout, below), `alarm: stopped` and
  `alarm: snoozed` (one ringing, by
  the button and by a tap), `call: Accept`, `Reject` or `Ignore`,
  `find: found`, `2^: opened`, and the settings: `theme: ID, for the
  day: BOOL` (a scheme's ID, `palette::id` of its name), `force:`,
  `brightness:`, `buttons:`, `grid:` and `morse:` (OFF, LEARN or
  TRAINED).
- **`touch: locked: held still N ms`**: a long press on the lit screen
  was held on for 3 s (`touch_lock`), so the screen went off (the `ui:
  Off by Timer` line after it) and every touch is ignored (their
  `touch:` and `input:` lines still come, but nothing follows them)
  until **`touch: unlocked by the button`**, or **`touch: unlocked
  after two quiet minutes`** (the first touch to start 2 minutes after
  the last one ended, which then does what it does). A hold that had switched
  an alarm from its row is put back as it locks: `alarm: ROW switched
  back`. How often it locks by day, and whether a `ui:` line shows the
  wearer pressing the button right after, says whether 3 s is too
  short.
- **`touch: locked: N touches across M px in K ms`**: the same lockout,
  for a burst of touches all over the screen that woke it (`touch_lock`'s
  `Burst`: 4 or more started within 0.7 s, one of them waking the
  screen, two of them 120 px or more apart; M is the widest pair's
  distance, in the `touch:` lines' pixels, and K from the first's start
  to the last's): water, or fabric dragged across. If the touch that
  woke the screen is the one that locks, no `ui:` line comes, the
  screen being off again before the loop looks; otherwise `ui: Off by
  Tap` (or by whatever the last touch was). A wearer pressing the
  button right after one, by day, would say the burst was theirs.

A banner over a screen that's already on isn't a change of screen: its
`input: Phone(Notification)` line is all there is. Nothing a
notification or a call says is ever logged, nor its app or sender. A
look at the wrist is two lines (on and off) of ~17 bytes; the four days
of 0.11.3-rc.3's log would have had under 2000 of them, 2% more log.

Where the watch was, a log says only to within a kilometre: **`ble:
location now 59.91, 10.75`**, the latitude and the longitude (east
positive) to the nearest hundredth of a degree, each time the phone's
location has moved by about a kilometre. That's how `geo::Location`
logs, wherever it's logged (`hundredths` in `src/geo.rs`). Builds up to
0.12.2 logged it to the millionth of a degree (`Location {
latitude_micro: …, longitude_micro: … }`), about 10 cm: mind that before
passing one of their logs on.

Some host-test crates replay decoded logs, to tune against real wrists:

- `host-tests/sleep`: `cargo run --release -- decoded.log [stages.txt]`
  reclassifies and stages the log's sleep, minute by minute, from its
  movement and heart rate readings. With `stages.txt`, it prints another
  watch's stages under ours, and how well they agree;
  `scripts/hc-stages.py export.db > stages.txt` gets a Garmin's from a
  [Health Connect] export.
- `host-tests/ppg`: `cargo run --release -- sessions.txt` replays the
  heart rate sensor's raw samples. `scripts/ppg_sessions.py` extracts
  them from a decoded log, alongside another watch's heart rate from an
  Android [Health Connect] export (the tuning so far compared against a
  Garmin worn on the other wrist).
- `host-tests/workout`: `cargo run --release -- decoded.log...` puts the
  log's minutes (its accelerometer polls, summed as `activity` sums
  them) through the workout rules as they are now, and prints each
  workout they find: when, how long, which kinds, its steps and movement
  a minute, and the heart rate readings the log has inside it. That's
  how to tune `workout`'s thresholds against a day whose workouts are
  known, and it needs no build with workouts in it to have made the log.

  Logs after 0.10.0-rc.3 have whole sessions on a busy wrist too (a
  background session no longer stops early for movement), the data for
  making the estimator tolerate motion; up to rc.3, they end within 3-19
  s. After rc.4, sessions also start on a busy wrist, two minutes after
  they were due (and, up to 0.11.3-rc.2, at once when a reading was
  overdue), each marked by a `heart: busy start (N s)` line. A session's
  samples, movement and verdicts take ~100 bytes of log a second of LED
  (before packing, see above).

  From 0.11.3-rc.3 the log says of every background session what it
  takes to judge the schedule without another watch alongside:

  - **Why and how it started:** `heart: due (WHY); budget B s, resting
    A/S; round R drive D arm T; calm start after N s, M min since a
    reading` (to 0.12.3-rc.3, `round R ARM drive D`, without the `arm`;
    see below for both). `WHY` is the schedule's reason (`Rest`, `Moved`, `Asleep`,
    `Elevated`, `Retry`, `Overdue`, `Budget`, `First`; or `Calm`, from
    0.11.3-rc.5, for a session that wasn't due but took a calm moment
    because no reading had come for 20 minutes, see `heart_schedule`'s
    "Seeking calm"; or `Ran`, after 0.12.2-rc.1, for one that took the
    wrist's first settled moment after a run, see below); `calm` or `busy`
    is whether it found the calm wrist it waited `N` s for (a busy one
    also has the `busy start` line); and `M` of 30 or more means a
    reading was overdue. (`Why::Overdue` alone doesn't: it only marks a
    retry that being overdue brought forward.) After 0.12.2-rc.2 the
    resting estimates `A/S` carry over a reset (an update, a crash,
    System OFF), where every boot before started from `0/0`: a boot that
    took them up says `heart: resting A/S restored` once, as it restores
    the activity.
  - **How it ended, and its LED time:** one of `heart: N BPM after S s`
    (and, at `debug`, `heart: strong pair` just before it if two
    strongly periodic windows made it rather than three, or a calm
    pair), `heart: no reading after S s` (it ran out its 30 s on a busy
    wrist), `… ; wrist calm` (on a calm one), `… ; stopped early (busy
    B/19)` (no sign of a pulse by 19 s on a busy wrist: see
    `heart_schedule::hopeless`), `heart: not on a wrist (after S s)`,
    `heart: too much light (after S s)`, or `heart: on the charger;
    stopped after S s`. `S` is the LED's time. After 0.12.1, a session
    that read and then went on to end without a reading (a workout's, or
    a long look's, more than half a minute after its last; or one that
    lost the skin) also says `heart: last read N BPM S s before the
    end`: the schedule counts that reading from when it came.
  - **When, against the phone's buckets:** asleep, sessions should start
    4 minutes into each UTC-aligned 5 minutes (`heart_schedule::in_phase`);
    the log's `clock:` lines date them.
  - **After a run** (after 0.12.2-rc.1; see `heart_schedule`'s "After a
    run"): `heart: running pace (N steps in a minute)` when the last
    60 s first had 150 steps or more, once a run (not again until the
    pace has been gone for three minutes). The try it leads to is a
    session like any other, `heart: due (Ran); … ; busy start after N s,
    …`, where `N` is the seconds since the pace last held, not a wait
    for calm (`calm` or `busy` is how the wrist was, as ever: settled is
    all that try waits for); and it ends on the usual lines. So whether
    the peak was caught is the `running pace` line, a `due (Ran)` within
    three minutes or so of it, and that session's `N BPM after S s`. A
    `running pace` line with no `due (Ran)` after it is a wrist that
    didn't settle within three minutes of the pace (the polls' steps
    and movement say: three in a row with no steps and movement of 1500
    or less), a reading that came first, an effort under way (not a
    walk: a run of three minutes is one, and gets its try), or the
    budget.

  And of every workout (0.11.3-rc.5 on; see `workout`, and `heart`'s
  "Through a workout"):

  - **Detection:** `workout: started, KIND (steps A, B, C; N/10 min
    moving)` as a minute ends, `KIND` being `Walk` or `Effort`, with what
    the rules went by: the last three minutes' steps (a walk is three at
    80 or more), and how many of the last ten moved hard since any
    walking, three minutes in a row at that pace (an effort is eight; a
    walk's own minutes don't count, so its end reads `N/10` with `N` at
    most 3). `workout: now KIND (…)` when one turns into the other, and
    `workout: over (…)` when it ends (three minutes under 40 steps; or,
    for an effort, five quiet minutes in a row or ten with none moving
    hard, which reads `0/10 min moving`; `; asleep` if that's what ended
    it). After 0.12.1, `started` and `now` go on `; the ten averaged
    movement M, S steps)`: the last ten minutes' mean movement and steps
    a minute, which no rule goes by, for telling later how an errand's
    start differs from a workout's (see `workout::window_means`: the one
    errand known started at 2744 and 35, the one strength session at
    3336 and 46).
  - **The session through it**, if it's an effort (a walk has none
    since 0.12.0-rc.3: the schedule's sessions carry on through it,
    with their usual lines): `heart: workout session (Effort)` when the
    sensor goes on for it (there's no `heart: due` line: the schedule
    didn't start it), and `heart: workout session over after S s` when
    it goes off, which a walk taking over makes it do. In between,
    `heart: N BPM after S s` for its first
    reading and, at `debug`, `heart: N BPM` for each one after (one
    every 2 s while the wrist is calm), and each window's verdict as for
    any session. (`heart: window rejected: walking (N BPM)`, in any
    session during a walk, is one left
    out as the arm's swing, see `workout::swing`.) Its samples are only
    logged for its first two minutes: `heart: workout session; samples
    no longer logged` marks where they stop. If it finds no skin, it
    ends as any session does (`heart: not on a wrist`), and another
    starts two minutes later. After 0.12.1, it also ends once the
    effort has gone 20 minutes without a reading (from its start or its
    last one): `heart: effort unread for 20 min; left to the schedule`
    after the `over` line (and `heart: last read N BPM S s before the
    end`, if it had read). The effort goes on, and the schedule's
    sessions through it have their usual lines (`heart: due (Calm)` for
    the calm moments it takes, being twenty minutes from a reading)
    between a `heart: workout session (Effort)` and an `over` of their
    own; one that reads makes the effort one that's measured through
    again, which says `unread` once more if that too runs dry. After
    0.12.2, an effort's session ends at its first reading, and the
    sensor is off for a minute and a half from it
    (`workout::EFFORT_REST`): `heart: effort read; sensor off for S s`
    after the `over` line, and the next `heart: workout session
    (Effort)` as it comes on again, to wait for the next. So each
    reading of an effort has `heart: N BPM after S s` (`S` being how
    long the sensor had been on when it came), there are no `debug`
    readings after it, and every session's samples are logged for its
    first two minutes. A session someone looked at the clock face
    through, or one of the schedule's, says `sensor off for` too when
    it ends within a minute and a half of a reading, with what's left
    of that. After 0.12.3-rc.1, the wait for a reading has breaks
    (`workout::EFFORT_WAIT` and `EFFORT_BREAK`): a session that has
    read nothing after two and a half minutes ends, with `heart:
    workout session over after 150 s` (or so), `heart: effort unread
    for N s; sensor off for 60 s`, where `N` counts from the effort's
    start or its last reading (so 150, 360, 570, … from its start, and
    240, 450, … after a reading and its rest), and its own `heart: no
    reading after 150 s`; a minute later, the next `heart: workout
    session (Effort)`. So how long an effort waited for a reading is
    the `N` of the last `unread` line before it, a minute's break, and
    the reading's own `S`; and the sensor's seconds are the `over
    after` lines'. Samples are logged for the first two minutes of
    sensor in each wait, over its sessions: a later session of the
    same wait says `samples no longer logged` in its first second. A
    look at the clock face that ends in a break says `unread` too,
    with what's left of the break. The twenty minutes of `left to the
    schedule` are by the clock, breaks included.
    `scripts/effort_rest.py` replays the efforts of a log with a rest
    of any length, and with on-periods and breaks of any length
    (`--cap`, `--off`): best of a log from before the rest
    (0.11.3-rc.5 to 0.12.2), which has every reading a sensor that
    stays on can take; of a later one it can only say which of its
    readings fewer seconds of sensor would have kept.

  So, from a log alone: how many workouts a day and how long; whether a
  known workout was found, and how late; readings an effort, and where
  in it they fell (its pauses, its last minutes); how long an effort
  went unread, and whether the schedule caught the pauses after it was
  handed one; and, from the windows'
  verdicts, what kept the rest from reading.

  So, from a log alone: readings an hour by `WHY` and by calm or busy
  start; LED seconds a reading; how many overdue tries read; how many
  sessions stopped early; how many readings were strong pairs; and the
  longest gaps. `scripts/ppg_sessions.py` and `host-tests/ppg` replay
  the sessions themselves as before.

  **The LED's timing is on trial** in the logging build, after
  0.12.3-rc.3 (see `heart_trial`, and docs/power-plan.md's "The trial
  of the LED's timings"). The LED is lit only while the sensor converts,
  so each arm lights it for a different share of the time:

  | Arm | Conversion | Wait | Sample period | LED lit | Against A | Sessions |
  |---|---:|---:|---:|---:|---:|---:|
  | A (the control, and the plain build's) | 14 bits, 25 ms | 12.5 ms | 37.5 ms | 2/3 | 1 | 40% |
  | B | 14 bits, 25 ms | 50 ms | 75 ms | 1/3 | 1/2 | 20% |
  | E | 13 bits, 12.5 ms | 50 ms | 62.5 ms | 1/5 | 3/10 | 40% |

  Every session draws its arm as it starts, independently of every
  other, from a seed the hardware generator gives at boot: the
  schedule's sessions awake and asleep, and a look at the clock face.
  An effort's on-periods are dealt instead, each run of five holding A,
  A, B, E and E in a random order. After a third of all readings (drawn
  apart from the arm), and after every reading in an effort, the sensor
  reads again for up to 12 s at arm A's timing, which is the only
  reference a watch has for whether an arm read the right pulse; that
  second reading is only logged. In the log:

  - `heart: trial: boot 3fa9 session N, arm T (HOW), re-read
    true|false; live A B E`, as every session starts. `boot` names the
    boot, so that `(boot, N)` is the same session in two fetches of the
    log that overlap. `HOW` is `drawn`, `effort K/5` (dealt: its place
    in its run), `bout` (see below), or on a dev kit `forced`; `re-read`
    is what was drawn for its reading, if it has one; `live` is the arms
    then drawn from.
  - `arm T` on each `heart: due` line, as above.
  - `heart: level …, period P µs` through every session, as ever:
    ~37,100 for A, ~74,600 for B and ~61,900 for E, each a second's
    samples (27, 14 and 16 of them). Arm E's counts are half of what
    the same light reads at A and B; the level's thresholds allow for
    that, so every arm steps its level at the same light. Only arm A's
    sessions log the accelerometer's samples (`accel:`), to keep the
    ring to its days; each second's movement is on its `level` line in
    every arm. An effort's sessions log their samples to the end for
    now, not only for their wait's first 120 s.
  - `heart: re-reading at A`, after the session's `N BPM after` line,
    when it reads again: the samples that follow are at arm A's timing
    (after arm A, the same recording going on; after another arm, the
    sensor started over), judged by a pipeline started afresh. Then
    `heart: re-read M BPM after T ms` if that made a reading by the
    usual rules, and always `heart: re-read over after T ms; windows J,
    accepted K`. It ends at its reading after arms B and E, and runs its
    12 s after arm A, whose samples through it are what arm B would
    have had past the first reading. Not while someone watches the
    clock face or the phone's chart.
  - `heart: session N arm T, CONTEXT; read at R ms; lit L ms, re-read
    lit P ms; windows J, accepted A, faint F; movement M over S s; die
    D/4 C`, as every session ends, whoever started it: `CONTEXT` is
    `asleep` or `awake` (the schedule's), `watched`, `effort` or `bout`;
    `read at` is when it first read (0: never); `lit` is the
    conversions' time alone, to the reading or the end, and `re-read
    lit` the second reading's; `windows` are those `ppg` judged;
    `movement` is the mean over the first 8 level checks (or the `S`
    there were); `die` is the die's temperature, in quarter degrees, at
    most a minute old (-32768: not read yet).
  - `power: trial: ur VERSION BUILD; live A B E, shares 8/4/8 of 20;
    led lit ms A a B b E e, re-reads r`, after each hourly `power:`
    line: the firmware and the trial's settings, which the boot's own
    lines roll out of the ring too soon to say, and how long the LED
    was lit under each arm that hour (sessions count in the hour they
    end in). The `led a/b/c/d` on the line before it is still the
    sensor's time by drive, whatever the arm.

  The budget counts a session's seconds whatever its arm, and nothing
  for a second reading, so every arm gets the same tries, and the
  schedule treats A as it always has.

  Two settings, on the logging build's own settings screen (LED TRIAL,
  after NOTIFICATIONS), let the trial be steered from the wrist:

  - **ARMS** drops an arm without a new build: a tap goes from `A B E`
    to `A E` (B dropped), `A B` (E dropped), `A` (the trial over) and
    back. A dropped arm's share goes half to A and half to the arm
    that's left (50/50 without B, 60/40 without E). It's kept across
    reboots, takes effect from the next session, and is logged:
    `heart: trial: live A B (was A B E), shares
    12/8/0 of 20`.
  - **BOUT** starts a three-minute recording, for a pulse just raised
    by exertion (an ordinary day has almost no fast ones, and a fast
    pulse is where a slower arm would misread): the sensor stays on, at
    one arm, logging its samples, with nothing drawn and no second
    reading. Bouts take turns at arm A (which replays as arm B too) and
    arm E. `heart: bout started` (and `heart: bout stopped`, if tapped
    again before its time), and its sessions say `bout`.

  `scripts/ppg_sessions.py` marks each session `timing=T`, an arm A
  session that sampled on through a second reading `past` (with
  `weight=3` if that was the draw's doing), and another arm's second
  reading `reread`, a segment of its own. The replay analyses each
  session at its own rate (it goes by the period) and ends with a line
  per arm: sessions, readings, the sensor's time and the LED's. To see
  what the other arms would have made of sessions recorded at A, `cargo
  run --release -- sessions.txt --schemes` thins each out to their
  samples and prints how many each reads and how far its readings are
  from A's (see `Scheme` in host-tests/ppg for what that can and can't
  show). `--schemes --past` keeps to arm A's sessions whose recording
  doesn't stop at A's reading (those that didn't read, and those that
  sampled on), and weighs them; `--as B` replays window by window; `--
  --period 75000` (or `62500`) runs the synthetic pulses at an arm's
  rate, and `-- --bench` counts what every rate makes of the bench that
  `cargo test --release` holds them to (see
  `every_rate_passes_the_bench`). On a dev kit with `debug-input`,
  `--input trial:3,0` times every session as arm E (1 to 3 for A, B and
  E; 0 for the draw again), `trial:N,1` also reads again after every
  reading, `trial:N,3` also takes each session's first window for a
  reading (a desk has no pulse), and `trial:0,2` starts a bout; such a
  build logs the sensor's registers as each session starts (`heart: arm
  E: ENABLE 0xd0, PDRIVER 0x2f, RES 0x56`).

  A brighter LED was an experiment from 0.10 to 0.12.3-rc.3, which
  ended without it reading more (see `heart_schedule`'s "The LED's
  drive"): every session now starts at its level's drive, 12.5 mA on a
  wrist, and the `due` line no longer has an `ARM` (`Dim`, `Bright` or
  `Asleep`) before its `drive`. What follows is for those versions'
  logs. For 0.10's rounds, awake, taking turns at starting two drive
  settings up, the replay's last
  lines compare the awake background sessions that started dim with
  those that started bright: sessions, readings (replayed, and as
  recorded), readings per minute of LED (and per minute at 12.5 mA's
  cost), error against the reference, and the median pulse/DC and
  window quality; and, for logs after 0.10.0-rc.3, the rounds of tries
  (a scheduled session and its retries, which share an arm), how many
  read, and sessions a round. The rounds are the fair comparison: an
  arm is chosen per round, before its first try. Bright helps if it
  reads more often at no worse error, ideally even per minute at
  12.5 mA's cost; a pulse/DC that doesn't change says the extra light
  only lit the same tissue. (Up to 0.11.3-rc.2 a session that ran out
  on a calm wrist could also go on with a brighter LED, `heart:
  brighter after`: 1 of 12 such phases read, and they're gone; the
  replay leaves them out of older logs.)

  From 0.11.3-rc.5 to 0.12.3-rc.3 the logging build asked the
  experiment's question
  within a session instead: rounds taking turns couldn't answer it in
  under six weeks,
  as one moment's wrist differs from the next far more than the LED
  could change it. An awake background session from a calm start ran
  13 s at its level's drive and 13 s at the brighter one, the round's
  `ARM` saying which came first (`Dim`: 12.5 mA first), and every other
  session stayed at 12.5 mA, so those logs' `ARM` doesn't mean a
  bright session. Of 1,461 pairs, the bright phase alone read in 144 and
  the dim alone in 139. The lines:

  - `heart: paired session, drive A then B` after the `due` line, or
    `heart: not paired (busy start)` (or `(no brighter drive)`: the
    budget or the light level allowed none);
  - `heart: pair phase N at D/G: W windows, A accepted, F faint; read B
    BPM at window K (check C)`, or `…; no reading (check C)`, as each
    phase ends: what that phase's own windows (three) made of the wrist,
    as if the session had been the phase alone. The windows' verdicts
    and the samples before each line are that phase's;
  - `heart: pair void (level moved)` if the light clipped or the level
    control stepped, after which the session is an ordinary one.

  A reading is logged (and published) as it comes, `heart: N BPM after
  S s` for the session's first and `heart: N BPM` at `debug` for any
  later one; a paired session ran both phases whatever it had read, so
  one that read at 10 s still ended at 26. `scripts/led-paired.py`
  compares the phases: which read, with McNemar's
  test and an interval; window quality; the pulse against the noise from
  the samples; and how many more pairs it needs.

  Logging builds from 0.11.0 to 0.11.3-rc.2 ran a field experiment for
  a busy wrist: an awake background session that reached 30 s without a
  reading went on to 90 s on half the rounds (`heart: due` lines ending
  `Longer` or `Usual`, `heart: longer after 30 s`), and one that read
  early recorded on (`heart: recording on after a reading`, `heart:
  record-only N BPM`, `heart: recorded to N s`). It cost 278 s of LED a
  reading and has ended (see `heart::SESSION_LIMIT`); the replay counts
  only such a session's first 30 s. What stays is that every awake
  session logs the accelerometer's samples (`accel: [x, y, z, …]`,
  every 2 s, ~12 Hz, in 1/64 g), to find a walk's cadence and the
  readings that lock onto it: ~42 bytes a second of session. From
  0.11.3-rc.3 a poll through which the wrist lay at rest (no axis
  ranging over a quarter of a g, nor the magnitude over an eighth; see
  `log_pack::still`) logs `accel: still, N samples within 8 of [x, y,
  z]` instead, a seventh the size: 56% of rc.2's polls, so read a gap
  between `accel: [` lines as stillness. Packed (see above),
  0.11.3-rc.2's worn days took 28 KB an hour (32 to 40 awake, ~14
  asleep), which without those still polls is ~24.5, so the log's 3 MB
  (745 sectors of 4 KiB; it was 512, 2 MB, up to 0.11.2) holds about 5
  days. Fetch the log at least every fourth day. (0.12.3-rc.3's worn
  days took 26.7 KB an hour. The LED's timing trial, below, logs these
  samples through arm A's sessions only, and fewer of the sensor's a
  second in the other arms, which by the decoded bytes more than makes
  up for its second readings and new lines: about 23 KB an hour, 5.4
  days, or 4.7 with an hour's workout a day. An estimate until a fetch
  measures it.)

Steps come from the accelerometer's own counter, which a log can't
replay, but its polls show how the counter behaves: `scripts/step_runs.py
decoded.log` lists its runs of counting by their opening burst (6 steps
or more, as `STEP_BUFFER_SIZE` in `src/activity.rs` sets the chip up; 8
with Bosch's defaults) and by their length, which is how to judge a
change to that setting without another watch to compare with. A capture build, `UR_ACTIVITY_LOG=trace scripts/release.sh --pre
accel tmp/accel`, also logs the accelerometer's samples while the wrist
moves, and each poll's own line besides the minute's (several times the
packed log on a busy day, so fetch it twice a day), and
`scripts/accel_samples.py decoded.log samples.txt [export.db]` extracts
them, with the counter's steps and a Garmin's, for tuning a step counter
of our own.

## Releasing

[CHANGELOG.md]'s `[Unreleased]` section is kept up to date as changes
land: add an entry with each user-visible change (`/append-to-changelog`
in Claude Code does this). Releases are cut now and then, when there's
something worth having, not for every build tried on a watch; CI's
snapshot packages cover those.

Which number to bump, from what `[Unreleased]` holds:

- **Patch** (0.9.0 → 0.9.1): everything that isn't one of the below: fixes,
  tuning, small improvements, documentation.
- **Minor** (0.9.0 → 0.10.0): significant new features that keep working
  with what's already on a watch.
- **Major** (1.0.0 → 2.0.0): only when upgrading may lose configuration or
  data (settings, bonds, unsynced activity), or substantially changes how
  the watch is used, and only with the maintainer's say-so.

While ur is in early testing and development, it stays on 0.x: a change
that would be major is a minor bump instead (still flagged to the
maintainer first, and called out in the changelog).

Cargo.toml's version is the source of truth. To release:

1. Finalise `[Unreleased]` (`/populate-changelog` audits it against the
   commits since the last tag), then move its entries under a heading
   for the new version and update the compare links at the bottom.
2. Set the version in Cargo.toml, and run any cargo build without
   `--locked` (e.g. `cargo check`) to update Cargo.lock to match. (The
   approved screenshots don't show it: their scripts pin a version of
   their own.)
3. Commit, and run the [release gate](#local-release-gate) on that
   commit, an hour or so:

   ```sh
   scripts/release-gate.sh
   ```

   It must pass before the tag exists anywhere but here: nothing in CI
   runs every proof or fuzzes for long, and nothing else will remind
   you. Check that `tmp/release-gate/<commit>/passed` names the commit
   you're tagging, and read its `mutants/summary.md` too.
   A fix is a new commit, and the gate again.
4. Tag (annotated, with a very brief summary of what changed
   since the last release: the key user-facing effects, naming new
   concepts as the README does, and any particularly impactful change
   behind the scenes) and push:

   ```sh
   git tag -a v0.9.0 -m "ur 0.9.0: <headline>" -m "New: <…>" -m "Also: <…>"
   git push origin main v0.9.0
   ```

   Each `-m` is a paragraph: don't wrap them. GitHub shows every newline
   in a tag's message as a line break, and the message (minus its first
   line) leads the release's notes.

The release workflow refuses a tag that doesn't match Cargo.toml. It
builds with `scripts/release.sh`, attests every file's build provenance
([artifact attestations]), and publishes them as a GitHub release; a
version like `0.9.0-rc.1` makes a prerelease. The tags before v0.9.0
mark development builds from before Cargo.toml carried the version, so
they have no GitHub release.

Releases are [reproducible][reproducible builds]: the same commit gives
the same files, byte for byte, wherever it's built. The toolchain is
pinned, dependencies come from Cargo.lock (`--locked`), paths are
remapped out of the output, and the zip has no timestamps. To check a
release against its published checksums:

```sh
git checkout v0.9.0
scripts/release.sh
gh release download v0.9.0 --pattern sha256.sum --dir published
(cd dist && sha256sum -c ../published/sha256.sum)
```

## CI

- `check.yml`: rustfmt (every crate), clippy (both variants, the dev
  kit's `compare` and `flash-stress` builds, and every theme; and the
  simulator, with every theme too), [shellcheck], and that the Python
  scripts parse. Two jobs, `fmt` and `clippy`, each going through
  everything it checks, so a new crate needs no list in CI.
- `features.yml`: that every theme builds alone (as its package is) and
  all together with every feature (`--all-features`), and that the
  simulator builds with everything. `test.yml`'s heavier jobs, the
  simulator and firmware, wait for it.
- `test.yml`: the host tests and their clippy, that their Kani proofs
  compile (only Kani compiles `#[cfg(kani)]` code), the simulator's
  tests and screenshots
  (as the run's `screenshots` artifact; every theme's own too, with
  `themes-all`) and its browser build (`sim-web`), every seed of the
  simulator's fuzz targets once (`sim-fuzz-seeds`; see [In
  CI](#in-ci)), and a packaged build
  (by `release.sh`, so without `debug-input`) of every PR and every
  commit on main, to try on a watch:
  `0.9.0-pr.<number>+<commit>`, or `0.9.0-snap.<commits>+<commit>`. The
  run's artifacts include each variant's `-dfu.zip` on its own, unzipped,
  ready to send to a watch, and everything (with the ELFs that decode
  logs) as one zip.
- `kani.yml`: runs the Kani proofs of the host-test crates a PR or
  push affects, in jobs of under half an hour, and nothing when it
  affects none; every crate's on demand. See [In CI](#in-ci).
- `blueprints.yml`: the Home Assistant blueprints (`blueprints/`), in
  Home Assistant's own test harness; only when a PR or push changes
  something under `blueprints/`, as nothing else can break them.
- `release.yml`: on a version tag; see [Releasing](#releasing).
- `verify.yml`: on a version tag too (rc's included), and on demand:
  Miri, and the tests' coverage (see [Coverage](#coverage)).
  It doesn't hold up the release.
- `mutants.yml`: [mutation testing](#mutation-testing) of the code a
  PR changes. Advisory: it never fails.
- `beta.yml`: weekly, and on demand, the firmware's clippy and the host
  tests on beta, for early warning of the next stable Rust. Not per PR:
  beta changes on its own schedule, not the PR's.

No job in any of them may run for hours; the ones that could
(`kani.yml`'s, `verify.yml`'s, `mutants.yml`'s) have a `timeout-minutes`
of an hour at most. What takes longer (every Kani proof, fuzzing for
minutes per harness, every module's mutants) ran on release tags until
November 2026, failed there unwatched, and now runs before a release
in the [local release gate](#local-release-gate).

Dependabot proposes updates to the actions, the firmware's and host
tests' Cargo.lock, and the pinned toolchain quarterly.

[embassy]: https://embassy.dev
[PineTime]: https://pine64.org/devices/pinetime/
[nRF52832]: https://www.nordicsemi.com/Products/nRF52832
[MCUBoot]: https://github.com/mcu-tools/mcuboot
[pinetime-bootloader]: https://github.com/InfiniTimeOrg/pinetime-mcuboot-bootloader
[rustup]: https://rustup.rs
[defmt]: https://defmt.ferrous-systems.com
[bindgen]: https://rust-lang.github.io/rust-bindgen/
[defmt-print]: https://crates.io/crates/defmt-print
[RTT]: https://defmt.ferrous-systems.com/setup
[ESP32-C3]: https://www.espressif.com/en/products/socs/esp32-c3
[esprobe-rs]: https://github.com/perara/esprobe-rs
[esprobe]: https://crates.io/crates/esprobe
[espflash]: https://github.com/esp-rs/espflash
[dev kit wiring]: https://pine64.org/documentation/PineTime/Further_information/Devkit_wiring/
[reprogramming]: https://pine64.org/documentation/PineTime/Software/Reprogramming/
[probe-rs]: https://probe.rs
[bleak]: https://github.com/hbldh/bleak
[Health Connect]: https://developer.android.com/health-and-fitness/guides/health-connect
[artifact attestations]: https://docs.github.com/en/actions/security-for-github-actions/using-artifact-attestations/using-artifact-attestations-to-establish-provenance-for-builds
[reproducible builds]: https://reproducible-builds.org
[CHANGELOG.md]: CHANGELOG.md
[sim/README.md]: sim/README.md
[shellcheck]: https://www.shellcheck.net
[Kani]: https://model-checking.github.io/kani/
[Bolero]: https://camshaft.github.io/bolero/
[cargo-bolero]: https://crates.io/crates/cargo-bolero
