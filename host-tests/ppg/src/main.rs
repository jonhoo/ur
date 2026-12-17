//! Host tests for the firmware's `ppg` module, against synthetic PPG.
//!
//! `cargo run --release` prints a report across scenarios; `cargo test
//! --release` asserts on them. `cargo run --release -- SESSIONS
//! [--strict]` replays sessions from a field log (see
//! `scripts/ppg_sessions.py`), `--strict` as before calm pairs. With
//! `--as B` (or `E`, `ESmooth`), as another timing of the sensor
//! would have sampled them, and with `--schemes`, a table of what each
//! timing makes of them (see `Scheme`; `--past` for only the sessions
//! recorded past their reading). `cargo run --release -- --period
//! 75000` prints the report for a sensor converting that far apart, and
//! `--runs 2000` its last part over more runs; `-- --bench` counts what
//! every rate makes of the bench gate's pulses.

#[path = "../../../src/ppg.rs"]
#[allow(dead_code)]
mod ppg;

/// For [`heart_schedule::hopeless`], which the replay applies.
#[path = "../../../src/heart_schedule.rs"]
#[allow(dead_code)]
mod heart_schedule;

use ppg::{Consensus, Conversions, Ppg, Rate, Rejection};

/// The sample rate the synthetic sensor converts at.
const RATE: &Rate = &Rate::HZ_27;

// ==============================================================================
// Synthetic signals
// ==============================================================================

/// xorshift64*, so runs are reproducible without dependencies.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn uniform(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn gauss(&mut self) -> f64 {
        let (u, v) = (self.uniform().max(1e-12), self.uniform());
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
    }
}

#[derive(Clone)]
struct Scenario {
    /// Mean heart rate; `None` for no pulse at all.
    bpm: Option<f64>,
    /// Beat-to-beat interval variation (standard deviation, as a fraction).
    hrv: f64,
    /// Constant light level, in counts.
    dc: f64,
    /// Pulse amplitude, in counts.
    ac: f64,
    /// White sensor noise (standard deviation), in counts.
    noise: f64,
    /// Breathing (0.25 Hz) amplitude, in counts.
    breathing: f64,
    /// Slow drift (0.02 Hz) amplitude, in counts.
    drift: f64,
    /// Arm movements: (start s, duration s, amplitude in counts). Each also
    /// shifts the light level, as the sensor settles somewhere new.
    motion: Vec<(f64, f64, f64)>,
    seconds: f64,
    seed: u64,
    /// The rate the sensor converts at.
    rate: &'static Rate,
    /// The pulse's second peak, the diastolic wave: its height against
    /// the first's, and where in the beat it's centred (see
    /// [`pulse_shape`]).
    second: (f64, f64),
}

/// The usual second peak: two fifths of the first, half a beat in.
const SECOND_PEAK: (f64, f64) = (0.4, 0.5);

impl Scenario {
    fn pulse(bpm: f64, seed: u64) -> Self {
        Self {
            bpm: Some(bpm),
            hrv: 0.03,
            dc: 8000.0,
            ac: 80.0,
            noise: 8.0,
            breathing: 40.0,
            drift: 240.0,
            motion: Vec::new(),
            seconds: 30.0,
            seed,
            rate: RATE,
            second: SECOND_PEAK,
        }
    }
}

/// The pulse's shape over one beat (phase 0..1): a sharp systolic peak and
/// a smaller, later diastolic wave after the dicrotic notch, `second`'s
/// height and place.
fn pulse_shape(phase: f64, second: (f64, f64)) -> f64 {
    let g = |centre: f64, width: f64| (-((phase - centre) / width).powi(2)).exp();
    g(0.2, 0.08) + second.0 * g(second.1, 0.1)
}

/// How far off the sensor's oscillator may be (either way).
const OSCILLATOR_TOLERANCE: f64 = 0.05;
/// The firmware's poll interval at the first rate.
const POLL_US: u64 = 10_000;
/// And at `rate`: what `heart`'s `Timing`s poll at, three or four times a
/// conversion.
fn poll_us(rate: &Rate) -> u64 {
    match rate.period_us {
        37_500 => POLL_US,
        75_000 => 20_000,
        62_500 => 15_000,
        other => panic!("no timing converts every {other} µs"),
    }
}
/// Chance that the first poll after a conversion catches the sensor
/// mid-update and reads a mix of old and new bytes.
const TORN_CHANCE: f64 = 0.03;
/// Chance that a poll is delayed (by up to `LATE_US`) because the executor
/// was busy elsewhere.
const LATE_CHANCE: f64 = 0.02;
const LATE_US: f64 = 15_000.0;

/// One poll of the sensor's result register, as the firmware sees it.
#[derive(Clone, Copy)]
struct Poll {
    raw: u32,
    at_us: u64,
    /// Which conversion the sensor was showing (for checking the tracker).
    #[cfg_attr(not(test), allow(dead_code))]
    conversion: usize,
}

/// Polls as the firmware would make them: the HRS3300 converts on its own
/// oscillator (nominally every period of the scenario's rate, up to 5% off),
/// each result quantised and clipped to 14 bits; the firmware polls every
/// 10 ms with some jitter, occasionally late, and occasionally reads a
/// result mid-update.
fn generate_with_beats(s: &Scenario) -> (Vec<Poll>, Vec<f64>) {
    let mut rng = Rng::new(s.seed);
    let conversion_s = f64::from(s.rate.period_us) / 1e6
        * (1.0 + 2.0 * OSCILLATOR_TOLERANCE * (rng.uniform() - 0.5));
    let first_conversion_s = rng.uniform() * conversion_s;
    let drift_phase = rng.uniform() * 6.3;
    let breath_phase = rng.uniform() * 6.3;

    // Beat times, with independent interval jitter.
    let mut beats = vec![-rng.uniform()];
    if let Some(bpm) = s.bpm {
        while *beats.last().unwrap() < s.seconds + 2.0 {
            let interval = 60.0 / bpm * (1.0 + s.hrv * rng.gauss());
            beats.push(beats.last().unwrap() + interval);
        }
    }

    // Each movement: three random wobbles between 0.7 and 3 Hz.
    let motions: Vec<_> = s
        .motion
        .iter()
        .map(|&(start, duration, amplitude)| {
            let wobbles: Vec<(f64, f64)> = (0..3)
                .map(|_| (0.7 + 2.3 * rng.uniform(), rng.uniform() * 6.3))
                .collect();
            let shift = amplitude * (rng.uniform() - 0.5) * 4.0;
            (start, duration, amplitude, wobbles, shift)
        })
        .collect();

    let light = |t: f64| {
        let tau = std::f64::consts::TAU;
        let mut v = s.dc
            + s.drift * (tau * 0.02 * t + drift_phase).sin()
            + s.breathing * (tau * 0.25 * t + breath_phase).sin();
        if s.bpm.is_some() {
            let k = beats.partition_point(|&b| b <= t).saturating_sub(1);
            let phase = (t - beats[k]) / (beats[k + 1] - beats[k]);
            // More blood, less light back.
            v -= s.ac * pulse_shape(phase, s.second);
        }
        for (start, duration, amplitude, wobbles, shift) in &motions {
            if t >= *start && t < start + duration {
                let envelope = (std::f64::consts::PI * (t - start) / duration).sin();
                let wobble: f64 = wobbles.iter().map(|(f, p)| (tau * f * t + p).sin()).sum();
                v += amplitude * envelope * wobble;
            }
            if t >= *start {
                v += shift * ((t - start) / duration).min(1.0);
            }
        }
        v
    };

    // Every conversion result, then the polls that observe them.
    let conversions: Vec<u32> = (0..)
        .map(|c| first_conversion_s + f64::from(c) * conversion_s)
        .take_while(|&t| t < s.seconds + 1.0)
        .map(|t| {
            (light(t) + s.noise * rng.gauss())
                .round()
                .clamp(0.0, 16383.0) as u32
        })
        .collect();
    let mut polls = Vec::new();
    let mut last_seen = None;
    let mut at_us = 0u64;
    let mut previous_t = 0.0f64;
    while (at_us as f64) < s.seconds * 1e6 {
        let mut late = rng.uniform() * 2000.0;
        if rng.uniform() < LATE_CHANCE {
            late += rng.uniform() * LATE_US;
        }
        // A late poll delays the next one too (embassy's `Ticker` catches
        // up rather than overlapping).
        let t = ((at_us as f64 + late) / 1e6).max(previous_t + 0.0005);
        previous_t = t;
        at_us += poll_us(s.rate);
        let since_first = (t - first_conversion_s) / conversion_s;
        if since_first < 0.0 {
            continue;
        }
        let latest = since_first.floor() as usize;
        let mut raw = conversions[latest];
        if last_seen != Some(latest) && latest > 0 && rng.uniform() < TORN_CHANCE {
            // High byte from the old result, the rest from the new.
            raw = (conversions[latest - 1] & !0xFF) | (raw & 0xFF);
            // ...and the next poll sees it whole.
        } else {
            last_seen = Some(latest);
        }
        polls.push(Poll {
            raw,
            at_us: (t * 1e6) as u64,
            conversion: latest,
        });
    }
    (polls, beats)
}

#[cfg(test)]
fn generate(s: &Scenario) -> Vec<Poll> {
    generate_with_beats(s).0
}

/// The actual mean heart rate between two times, from the beats in it.
/// With beat-to-beat variation this differs from the scenario's nominal
/// rate, and it's what a reading should match.
fn realised_bpm(beats: &[f64], from: f64, to: f64) -> f64 {
    let inside: Vec<f64> = beats
        .iter()
        .copied()
        .filter(|&b| b >= from && b <= to)
        .collect();
    match inside.as_slice() {
        [first, .., last] => 60.0 * (inside.len() - 1) as f64 / (last - first),
        _ => f64::NAN,
    }
}

// ==============================================================================
// Running the estimator
// ==============================================================================

#[derive(Default)]
struct Outcome {
    /// (time s, BPM or why not) for every window, at the measured rate.
    windows: Vec<(f64, Result<f32, Rejection>)>,
    /// (time s, BPM) for every consensus reading.
    readings: Vec<(f64, u8)>,
    /// The conversion period measured by the end.
    period_us: f32,
}

/// Feeds polls through conversion tracking, the estimator, and consensus,
/// as the firmware does. `gate` may veto windows by time (the firmware
/// vetoes those during movement). With `pairs`, a window the gate lets
/// through counts as calm, for `Consensus`'s calm pairs (the firmware
/// judges that from the accelerometer, which synthetic signals don't
/// have); without, none does, as before calm pairs. Strong pairs count
/// either way, as on any wrist that isn't stepping.
fn run(rate: &'static Rate, polls: &[Poll], gate: impl Fn(f64) -> bool, pairs: bool) -> Outcome {
    let mut conversions = Conversions::new(rate.period_us);
    let mut ppg = Ppg::new(rate);
    let mut consensus = Consensus::new();
    let mut outcome = Outcome::default();
    for poll in polls {
        let t = poll.at_us as f64 / 1e6;
        let mut verdicts = Vec::new();
        conversions.poll(poll.raw, poll.at_us, |raw| {
            if let Some(verdict) = ppg.push(raw) {
                verdicts.push(verdict);
            }
        });
        for verdict in verdicts {
            let period = conversions.period_us();
            outcome.windows.push((t, verdict.map(|e| e.bpm_at(period))));
            let reading = match verdict {
                _ if !gate(t) => {
                    consensus.reject();
                    None
                }
                Ok(e) => {
                    let bpm = e.bpm_at(period);
                    let strong = consensus.push_strong(bpm, e.quality);
                    consensus.push(bpm, pairs).or(strong)
                }
                Err(Rejection::Faint(e)) => consensus.push_faint(e.bpm_at(period), pairs, false),
                Err(_) => {
                    consensus.reject();
                    None
                }
            };
            if let Some(bpm) = reading {
                outcome.readings.push((t, bpm));
            }
        }
    }
    outcome.period_us = conversions.period_us();
    outcome
}

fn no_gate(_: f64) -> bool {
    true
}

/// Window accuracy and reading outcomes over many seeds of one scenario.
struct Summary {
    runs: usize,
    /// Runs with at least one reading.
    with_reading: usize,
    /// Largest error of any reading, in BPM.
    worst_reading_error: f64,
    /// Readings, and those more than 10% off the true rate.
    readings: usize,
    wrong_readings: usize,
    /// Time of the first reading, averaged over runs that had one.
    mean_time_to_reading: f64,
    windows: usize,
    accepted_windows: usize,
    worst_window_error: f64,
    /// Accepted windows more than 10% off the true rate.
    wrong_windows: usize,
}

fn summarise(
    scenario: &Scenario,
    seeds: u64,
    gate: impl Fn(f64) -> bool + Copy,
    pairs: bool,
) -> Summary {
    let mut s = Summary {
        runs: 0,
        with_reading: 0,
        worst_reading_error: 0.0,
        readings: 0,
        wrong_readings: 0,
        mean_time_to_reading: 0.0,
        windows: 0,
        accepted_windows: 0,
        worst_window_error: 0.0,
        wrong_windows: 0,
    };
    for seed in 0..seeds {
        let scenario = Scenario {
            seed: scenario.seed * 1000 + seed,
            ..scenario.clone()
        };
        let (polls, beats) = generate_with_beats(&scenario);
        let outcome = run(scenario.rate, &polls, gate, pairs);
        // Any reading at all is infinitely wrong without a pulse.
        let error = |bpm: f32, from: f64, to: f64| match scenario.bpm {
            Some(_) => (f64::from(bpm) - realised_bpm(&beats, from, to)).abs(),
            None => f64::INFINITY,
        };
        s.runs += 1;
        if let Some(&(t, _)) = outcome.readings.first() {
            s.with_reading += 1;
            s.mean_time_to_reading += t;
        }
        // A reading is the median of the last three accepted windows'
        // estimates (8 s each, 2 s apart, though rejected windows may come
        // between them), so it should match the true rate of one of the
        // recent windows.
        for &(t, bpm) in &outcome.readings {
            let error = [0.0, 2.0, 4.0, 6.0, 8.0]
                .map(|back| error(f32::from(bpm), t - back - 8.0, t - back))
                .into_iter()
                .fold(f64::INFINITY, f64::min);
            s.worst_reading_error = s.worst_reading_error.max(error);
            s.readings += 1;
            if error > 0.1 * scenario.bpm.unwrap_or(0.0) {
                s.wrong_readings += 1;
            }
        }
        for &(t, verdict) in &outcome.windows {
            s.windows += 1;
            if let Ok(bpm) = verdict {
                s.accepted_windows += 1;
                let error = error(bpm, t - 8.0, t);
                s.worst_window_error = s.worst_window_error.max(error);
                if error > 0.1 * scenario.bpm.unwrap_or(0.0) {
                    s.wrong_windows += 1;
                }
            }
        }
    }
    if s.with_reading > 0 {
        s.mean_time_to_reading /= s.with_reading as f64;
    }
    s
}

fn print_row(name: &str, s: &Summary) {
    println!(
        "{name:<34} readings {:>3}/{:<3} worst err {:>5.1}  t1 {:>5.1}s | windows ok {:>4}/{:<4} worst err {:>5.1} >10% off {:>3}",
        s.with_reading,
        s.runs,
        s.worst_reading_error,
        s.mean_time_to_reading,
        s.accepted_windows,
        s.windows,
        s.worst_window_error,
        s.wrong_windows
    );
}

/// The scenarios, by name, shared by the report and the tests.
fn scenarios() -> Vec<(String, Scenario)> {
    let mut all = Vec::new();
    for bpm in [
        45.0, 50.0, 60.0, 72.0, 90.0, 110.0, 130.0, 150.0, 165.0, 180.0, 190.0,
    ] {
        all.push((format!("clean {bpm}"), Scenario::pulse(bpm, 1)));
    }
    for bpm in [50.0, 75.0, 120.0, 170.0] {
        all.push((
            format!("noisy {bpm} (noise 0.3 AC)"),
            Scenario {
                noise: 24.0,
                ..Scenario::pulse(bpm, 2)
            },
        ));
        all.push((
            format!("wander {bpm} (breath 2 AC)"),
            Scenario {
                breathing: 160.0,
                drift: 1600.0,
                ..Scenario::pulse(bpm, 3)
            },
        ));
        all.push((
            format!("weak {bpm} (AC 6, noise 1.5)"),
            Scenario {
                ac: 6.0,
                noise: 1.5,
                breathing: 3.0,
                drift: 20.0,
                ..Scenario::pulse(bpm, 4)
            },
        ));
        all.push((
            format!("hrv 8% {bpm}"),
            Scenario {
                hrv: 0.08,
                ..Scenario::pulse(bpm, 5)
            },
        ));
        all.push((
            format!("motion {bpm} (2 bursts, 15 AC)"),
            Scenario {
                motion: vec![(4.0, 2.0, 1200.0), (20.0, 1.5, 1200.0)],
                seconds: 40.0,
                ..Scenario::pulse(bpm, 6)
            },
        ));
    }
    all
}

/// The bench gate's pulses (see `every_rate_passes_the_bench`): every
/// 5 BPM from 45 to 190, each with the usual pulse, one whose second
/// peak is nearly the first's size (the shape likeliest to be read as
/// two beats), and one with no second peak at all; each clean, and in
/// noise of 0.3 of the pulse.
fn bench_pulses() -> Vec<(String, Scenario)> {
    let mut all = Vec::new();
    for bpm in (45..=190).step_by(5) {
        for (shape, second) in [
            ("usual", SECOND_PEAK),
            ("two-peaked", (0.8, 0.55)),
            ("single", (0.0, 0.5)),
        ] {
            for (kind, noise) in [("clean", 8.0), ("noisy", 24.0)] {
                all.push((
                    format!("{kind} {shape} {bpm}"),
                    Scenario {
                        noise,
                        second,
                        ..Scenario::pulse(f64::from(bpm), 8)
                    },
                ));
            }
        }
    }
    all
}

/// Seeds for each of the bench's pulses: 12 of each of 180, 2,160
/// sessions a rate. And for each of its five kinds of no pulse: 10,000
/// runs of 300 s a rate.
const BENCH_SEEDS: u64 = 12;
const BENCH_GARBAGE_SEEDS: u64 = 2000;

/// Readings of a noisy two-peaked pulse over 10% off at 75 and at
/// 62.5 ms, as counted (of 1,522 and 1,801): what the bench holds them
/// to (see `every_rate_passes_the_bench`). The first rate has 3 of
/// 2,455.
#[cfg(test)]
const TWO_PEAKED: (usize, usize) = (20, 16);

/// What a rate made of the bench (see `every_rate_passes_the_bench`).
struct Bench {
    /// Sessions with a pulse, and how many read.
    sessions: usize,
    read: usize,
    /// Their readings, and the worst, as a fraction of its true rate.
    readings: usize,
    worst: f64,
    /// The scenarios with a reading more than 10% off, and how many.
    wrong: Vec<(String, usize)>,
    /// Readings, and those over 10% off, by kind: a clean pulse's, a
    /// noisy two-peaked one's, and any other noisy one's.
    kinds: [(usize, usize); 3],
    /// Runs with no pulse, and how many read anyway (from a calm pair;
    /// the accelerometer's veto applies, as on a wrist).
    pulseless: usize,
    misread: usize,
}

/// Runs the bench at `rate`: the same seeds at every rate, so a count at
/// one is comparable with the same count at another.
fn bench_at(rate: &'static Rate) -> Bench {
    let mut bench = Bench {
        sessions: 0,
        read: 0,
        readings: 0,
        worst: 0.0,
        wrong: Vec::new(),
        kinds: [(0, 0); 3],
        pulseless: 0,
        misread: 0,
    };
    for (name, scenario) in bench_pulses() {
        let scenario = Scenario { rate, ..scenario };
        let s = summarise(&scenario, BENCH_SEEDS, no_gate, true);
        bench.sessions += s.runs;
        bench.read += s.with_reading;
        bench.readings += s.readings;
        let bpm = scenario.bpm.expect("a pulse");
        bench.worst = bench.worst.max(s.worst_reading_error / bpm);
        let kind = if name.starts_with("clean") {
            0
        } else if name.contains("two-peaked") {
            1
        } else {
            2
        };
        bench.kinds[kind].0 += s.readings;
        bench.kinds[kind].1 += s.wrong_readings;
        if s.wrong_readings > 0 {
            bench.wrong.push((name, s.wrong_readings));
        }
    }
    for (_, scenario) in garbage() {
        let scenario = Scenario { rate, ..scenario };
        let s = summarise(
            &scenario,
            BENCH_GARBAGE_SEEDS,
            accelerometer_gate(&scenario),
            true,
        );
        bench.pulseless += s.runs;
        bench.misread += s.with_reading;
    }
    bench
}

/// Fisher's exact test, one-sided: the chance of `wrong` or more of
/// `of` readings being the wrong ones, if the `wrong + others_wrong`
/// wrong readings there were fell among these `of` and the others'
/// `others_of` alike. Small when a rate misreads more than the rate
/// it's compared with.
#[cfg(test)]
fn no_worse(wrong: usize, of: usize, others_wrong: usize, others_of: usize) -> f64 {
    // The logarithm of a binomial coefficient, summed: the counts are a
    // few tens of thousands.
    let choose = |n: usize, k: usize| -> f64 {
        (0..k)
            .map(|i| ((n - i) as f64).ln() - ((i + 1) as f64).ln())
            .sum()
    };
    let all_wrong = wrong + others_wrong;
    let every = choose(of + others_of, all_wrong);
    (wrong..=all_wrong.min(of))
        .map(|here| (choose(of, here) + choose(others_of, all_wrong - here) - every).exp())
        .sum()
}

/// Scenarios with no pulse: none should ever produce a reading.
fn garbage() -> Vec<(String, Scenario)> {
    let base = Scenario {
        bpm: None,
        seconds: 300.0,
        ..Scenario::pulse(0.0, 7)
    };
    vec![
        (
            "no contact (flat, noise 2)".into(),
            Scenario {
                dc: 300.0,
                noise: 2.0,
                breathing: 0.0,
                drift: 0.0,
                ..base.clone()
            },
        ),
        (
            "exactly constant".into(),
            Scenario {
                noise: 0.0,
                breathing: 0.0,
                drift: 0.0,
                ..base.clone()
            },
        ),
        (
            "noise only (sigma 30)".into(),
            Scenario {
                noise: 30.0,
                ..base.clone()
            },
        ),
        (
            "breathing + drift only".into(),
            Scenario {
                noise: 2.0,
                breathing: 200.0,
                drift: 2000.0,
                ..base.clone()
            },
        ),
        (
            "constant motion, no pulse".into(),
            Scenario {
                motion: (0..60).map(|i| (f64::from(i) * 5.0, 4.0, 300.0)).collect(),
                ..base.clone()
            },
        ),
    ]
}

/// What the firmware's accelerometer veto does: a window is only used if
/// no movement overlapped it.
fn accelerometer_gate(s: &Scenario) -> impl Fn(f64) -> bool + Copy + '_ {
    let window_s = s.rate.window as f64 * f64::from(s.rate.period_us) / 1e6;
    move |t| {
        s.motion
            .iter()
            .all(|&(start, duration, _)| start + duration < t - window_s || start > t)
    }
}

/// How far off a reading may be from the true rate: 3.5 BPM (readings are
/// rounded to whole BPM, which accounts for up to half of that), or 3% at
/// high rates, where one sample of lag is a lot of BPM.
#[cfg(test)]
fn tolerance(scenario: &Scenario) -> f64 {
    (scenario.bpm.expect("a pulse") * 0.03).max(3.5)
}

// ==============================================================================
// Replaying real wrists
// ==============================================================================

/// What `heart::MOTION_LIMIT` is: movement above which the firmware
/// doesn't trust a window (when most of its seconds are above it).
const MOTION_LIMIT: u16 = 1500;
/// Samples per level check in the firmware at the first rate (a
/// `heart::Timing`'s `level_check_samples`): one movement reading each.
#[cfg(test)]
const LEVEL_CHECK_SAMPLES: usize = 27;
/// What `heart::CALM` is: movement above which the wrist is busy.
const CALM: u16 = 150;

/// A session extracted from a field log by `scripts/ppg_sessions.py`, one
/// per line: UTC start, a reference rate (another watch's, or 0), the
/// conversion period, the firmware's outcome, then raw samples, after a
/// `|`, the movement at each level check (older extracts have none), and
/// after another, `asleep` if the sleep classifier said so, and
/// `background` if the schedule started the session (older extracts never
/// say, so replay as watched), the LED's `drive=N` (0 if not said), and
/// `timing=A`, `B` or `E` for the arm of the LED's timing trial it was
/// recorded at (see `heart_trial`), with `past` if it sampled on past
/// its reading, to read again, and `weight=N` for what such a session
/// counts for (see [`schemes`]); a line marked `reread` is a second
/// reading's own recording, after a session of another arm, and no
/// session: it's left out,
/// `brighter` if the segment carries on the one before it with a brighter
/// LED (which sessions did up to 0.11.3-rc.2, and no longer do: the replay
/// leaves those out), `cont` if it carries on after a level change, and `arm=dim` or `arm=bright` for an awake background
/// session in the LED experiment (0.10 to 0.12.3-rc.3; see
/// `heart_schedule`'s "The LED's drive"), with its
/// `round=N` of tries (logs after 0.10.0-rc.3), and `steps=N` if steps
/// were counted while it ran.
#[derive(Clone)]
struct Recorded {
    start: String,
    reference: f32,
    period: f32,
    outcome: String,
    samples: Vec<u32>,
    movement: Vec<u16>,
    asleep: bool,
    background: bool,
    drive: u8,
    brighter: bool,
    cont: bool,
    /// The LED experiment's arm: `Some(true)` bright, `Some(false)` dim.
    bright: Option<bool>,
    /// The round of tries the session belongs to, which share an arm.
    round: Option<u16>,
    /// Steps counted while it ran (0 if not said).
    steps: u32,
    /// The arm of the timing trial it was recorded at (`timing=B`), in a
    /// logging build after 0.12.3-rc.3 (see `heart_trial`).
    timing: Option<Scheme>,
    /// Whether it sampled on past its reading (`past`), to read again:
    /// an arm A session that arm B's replay has all the samples for.
    past: bool,
    /// What it counts for among the sessions recorded so (`weight=N`, 1
    /// if not said): a session that read was only recorded past its
    /// reading if the trial drew that, one time in three, so each stands
    /// for three; one that didn't read is all there, and stands for
    /// itself.
    weight: u32,
    /// The rate its samples came at: the one whose nominal period is
    /// nearest the recorded one.
    rate: &'static Rate,
    /// Samples per movement reading, as a fraction: a level check's, as
    /// recorded (`rate.second()`), or what's left of them once thinned
    /// out to a slower rate (see [`Scheme::of`]).
    check: (usize, usize),
}

impl Recorded {
    /// Movement readings by the time sample `i` is in.
    fn checks(&self, i: usize) -> usize {
        ((i + 1) * self.check.1 / self.check.0).min(self.movement.len())
    }

    /// Samples by the `checks`th movement reading.
    fn samples_by(&self, checks: usize) -> usize {
        (checks * self.check.0).div_ceil(self.check.1)
    }
}

/// The rate whose nominal period is nearest `period_us`.
fn rate_at(period_us: f32) -> &'static Rate {
    [&Rate::HZ_27, &Rate::HZ_13, &Rate::HZ_16]
        .into_iter()
        .min_by(|a, b| {
            let off = |r: &Rate| (r.period_us as f32 - period_us).abs();
            off(a).total_cmp(&off(b))
        })
        .expect("there are rates")
}

fn parse_sessions(text: &str) -> Vec<Recorded> {
    let number = |v: &str| -> f32 { v.parse().expect("a number") };
    text.lines()
        // A second reading's recording is no session (see `Recorded`).
        .filter(|line| {
            let flags = line.rsplit(" | ").next().unwrap_or("");
            !flags.split_whitespace().any(|f| f == "reread")
        })
        .map(|line| {
            let (signal, rest) = line.split_once(" | ").unwrap_or((line, ""));
            let (movement, sleep) = rest.split_once(" | ").unwrap_or((rest, ""));
            let mut fields = signal.split_whitespace();
            let mut next = || fields.next().expect("session line has its header");
            let (start, reference, period, outcome) = (next(), next(), next(), next());
            let rate = rate_at(number(period));
            Recorded {
                rate,
                check: (rate.second() as usize, 1),
                start: start.into(),
                reference: number(reference),
                period: number(period),
                outcome: outcome.into(),
                samples: fields.map(|v| v.parse().expect("a number")).collect(),
                movement: movement
                    .split_whitespace()
                    .map(|v| v.parse().expect("a number"))
                    .collect(),
                asleep: sleep.split_whitespace().any(|f| f == "asleep"),
                background: sleep.split_whitespace().any(|f| f == "background"),
                drive: sleep
                    .split_whitespace()
                    .find_map(|f| f.strip_prefix("drive="))
                    .map_or(0, |d| d.parse().expect("a drive")),
                brighter: sleep.split_whitespace().any(|f| f == "brighter"),
                cont: sleep.split_whitespace().any(|f| f == "cont"),
                bright: sleep
                    .split_whitespace()
                    .find_map(|f| f.strip_prefix("arm="))
                    .map(|arm| arm == "bright"),
                round: sleep
                    .split_whitespace()
                    .find_map(|f| f.strip_prefix("round="))
                    .map(|r| r.parse().expect("a round")),
                steps: sleep
                    .split_whitespace()
                    .find_map(|f| f.strip_prefix("steps="))
                    .map_or(0, |n| n.parse().expect("a step count")),
                timing: sleep
                    .split_whitespace()
                    .find_map(|f| f.strip_prefix("timing="))
                    .map(|arm| Scheme::named(arm).expect("an arm of the timing trial")),
                past: sleep.split_whitespace().any(|f| f == "past"),
                weight: sleep
                    .split_whitespace()
                    .find_map(|f| f.strip_prefix("weight="))
                    .map_or(1, |n| n.parse().expect("a weight")),
            }
        })
        .collect()
}

/// A window's verdict in a replay: the estimator's, or the firmware's
/// movement vetoes over an estimate.
enum Verdict {
    Window(Result<ppg::Estimate, Rejection>),
    Moving,
    SlowWhileBusy,
}

/// Every window of a recorded session, with the sample it ended at, as the
/// firmware would have judged it, and whether the wrist was calm (at most
/// `CALM`) through it.
fn windows(session: &Recorded) -> Vec<(usize, Verdict, bool)> {
    let mut ppg = Ppg::new(session.rate);
    let mut verdicts = Vec::new();
    for (i, &sample) in session.samples.iter().enumerate() {
        let Some(verdict) = ppg.push(sample) else {
            continue;
        };
        let checks = session.checks(i);
        let recent = &session.movement[checks.saturating_sub(8)..checks];
        let moving = recent.iter().filter(|&&m| m > MOTION_LIMIT).count();
        // Older extracts have no movement: not calm, to be safe.
        let calm = !recent.is_empty() && recent.iter().all(|&m| m <= CALM);
        verdicts.push((
            i,
            match verdict {
                Ok(_) if moving * 2 > recent.len() => Verdict::Moving,
                Ok(estimate)
                    if ppg::slow_while_busy(
                        estimate.bpm_at(session.period),
                        recent,
                        CALM,
                        session.asleep,
                    ) =>
                {
                    Verdict::SlowWhileBusy
                }
                verdict => Verdict::Window(verdict),
            },
            calm,
        ));
    }
    verdicts
}

/// What `heart::SESSION_LIMIT` is: when a session's first phase runs out.
const SESSION_LIMIT: f32 = 30.0;

/// Where the firmware would end this session early, in samples, if it
/// would: an awake background session that, by its
/// `heart_schedule::HOPELESS_CHECKS`th level check, has had no accepted or
/// faint window on a wrist busy at half of them (see
/// `heart_schedule::hopeless`, and `heart::measure`, which looks at that
/// check, before the window a sample then may complete).
///
/// Not a segment that carries on another (after a level change): the
/// firmware counts its checks from the session's start,
/// which a segment doesn't know, so those run on, as they did.
fn gives_up(session: &Recorded, windows: &[(usize, Verdict, bool)]) -> Option<usize> {
    let checks = usize::from(heart_schedule::HOPELESS_CHECKS);
    let end = session.samples_by(checks);
    if !session.background
        || session.asleep
        || session.cont
        || session.samples.len() < end
        || session.movement.len() < checks
    {
        return None;
    }
    let hopeful = windows.iter().any(|(i, verdict, _)| {
        *i < end && matches!(verdict, Verdict::Window(Ok(_) | Err(Rejection::Faint(_))))
    });
    let busy = session.movement[..checks]
        .iter()
        .filter(|&&m| m > CALM)
        .count();
    (!hopeful && heart_schedule::hopeless(busy as u8, checks as u8)).then_some(end)
}

/// A segment's light, for comparing one drive with another on the same
/// wrist: its mean level (DC), the median of its seconds' peak over their
/// mean (about the pulse's height, at rest), and the median quality of its
/// windows that had one.
struct Light {
    dc: f32,
    pulse: f32,
    quality: f32,
}

fn light(session: &Recorded, windows: &[(usize, Verdict, bool)]) -> Light {
    let samples = &session.samples;
    let dc = samples.iter().sum::<u32>() as f32 / samples.len().max(1) as f32;
    let median = |mut v: Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(f32::NAN)
    };
    // The first second holds the LED's warm-up.
    let pulse = median(
        samples
            .chunks_exact(session.samples_by(1))
            .skip(1)
            .map(|second| {
                let mean = second.iter().sum::<u32>() as f32 / second.len() as f32;
                *second.iter().max().expect("a whole second") as f32 - mean
            })
            .collect(),
    );
    let quality = median(
        windows
            .iter()
            .filter_map(|(_, verdict, _)| match verdict {
                Verdict::Window(Ok(e) | Err(Rejection::Faint(e))) => Some(e.quality),
                Verdict::Window(Err(Rejection::Aperiodic { quality, .. })) => Some(*quality),
                _ => None,
            })
            .filter(|q| q.is_finite())
            .collect(),
    );
    Light { dc, pulse, quality }
}

/// The reading the firmware would make from a recorded session's windows
/// before `end` (seconds): the BPM, and when. `strict`: as before calm
/// and strong pairs (see `replay`).
fn reading(
    session: &Recorded,
    windows: &[(usize, Verdict, bool)],
    end: f32,
    strict: bool,
) -> Option<(u8, f32)> {
    let mut consensus = Consensus::new();
    for (i, verdict, calm) in windows {
        let at = *i as f32 * session.period / 1e6;
        if at >= end {
            return None;
        }
        let pushed = match verdict {
            Verdict::Window(Ok(estimate)) => {
                let bpm = estimate.bpm_at(session.period);
                // A strong pair, unless the wrist was stepping: the
                // firmware goes by the half minute up to the window
                // (`heart::STRONG_STEPLESS_POLLS`), which an extract
                // doesn't have, so by the session's steps here.
                let strong = consensus
                    .push_strong(bpm, estimate.quality)
                    .filter(|_| !strict && session.steps == 0);
                consensus.push(bpm, *calm && !strict).or(strong)
            }
            Verdict::Window(Err(Rejection::Faint(estimate))) if !strict => {
                consensus.push_faint(estimate.bpm_at(session.period), *calm, session.asleep)
            }
            _ => {
                consensus.reject();
                None
            }
        };
        if let Some(bpm) = pushed {
            return Some((bpm, at));
        }
    }
    None
}

// ==============================================================================
// Other timings of the sensor, from sessions recorded at the first
// ==============================================================================

/// A way to time the sensor that lights the LED for less of each second
/// than the 25 ms of every 37.5 that every session so far was recorded
/// at (see `heart`'s `Timing`), and what such a session would have looked
/// like at it, as near as its samples can say.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Scheme {
    /// As recorded: 14 bits (25 ms) every 37.5 ms.
    A,
    /// 14 bits every 75 ms: every other sample. Exact: the sensor would
    /// have made those very conversions, and slept through the others.
    B,
    /// 13 bits (12.5 ms) every 62.5 ms. Samples 62.5 ms apart aren't in
    /// a recording whose own are 37.5 ms apart, so each is the recorded
    /// one nearest its time: up to 12.5 ms early or late, a jitter the
    /// real sensor wouldn't have. Halved, as half the conversion's
    /// counts are; that's the counts' coarseness, but not their noise,
    /// which half the light would leave larger beside the pulse.
    E,
    /// `E` again, by interpolating between the two recorded samples
    /// either side of each time instead: no jitter, but two conversions'
    /// noise averaged at two times in three, which the real sensor
    /// wouldn't do. Between this and `E` is where the real one should
    /// be, but for its noise.
    ESmooth,
}

impl Scheme {
    const ALL: [Self; 4] = [Self::A, Self::B, Self::E, Self::ESmooth];

    fn named(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|s| format!("{s:?}").eq_ignore_ascii_case(name))
    }

    /// The LED's share of the time the sensor is on: the conversion's of
    /// the period.
    fn lit(self) -> f32 {
        match self {
            Self::A => 25.0 / 37.5,
            Self::B => 25.0 / 75.0,
            Self::E | Self::ESmooth => 12.5 / 62.5,
        }
    }

    /// `session`, recorded at the first rate, as this scheme would have
    /// sampled it.
    fn of(self, session: &Recorded) -> Recorded {
        assert_eq!(session.rate.period_us, Rate::HZ_27.period_us);
        let s = &session.samples;
        // Recorded samples per new one, as a fraction: 2, or 62.5 ms over
        // 37.5, 5/3.
        let (rate, (up, down)) = match self {
            Self::A => (&Rate::HZ_27, (1, 1)),
            Self::B => (&Rate::HZ_13, (2, 1)),
            Self::E | Self::ESmooth => (&Rate::HZ_16, (5, 3)),
        };
        let samples = (0..)
            .map(|k| {
                let at = k * up;
                let (before, nearest) = (at / down, (at + down / 2) / down);
                Some(match self {
                    Self::A | Self::B => *s.get(nearest)?,
                    Self::E => *s.get(nearest)? / 2,
                    Self::ESmooth => {
                        let part = (at % down) as u32;
                        let (a, b) = (*s.get(before)?, *s.get(before + 1).or(s.get(before))?);
                        (a * (down as u32 - part) + b * part) / (2 * down as u32)
                    }
                })
            })
            .map_while(|sample| sample)
            .collect();
        Recorded {
            start: session.start.clone(),
            outcome: session.outcome.clone(),
            samples,
            movement: session.movement.clone(),
            period: session.period * up as f32 / down as f32,
            rate,
            check: (session.check.0 * down, session.check.1 * up),
            ..*session
        }
    }
}

/// What the firmware would now make of a session: its reading, and how
/// long the sensor was on for it, in seconds (see [`replay`]).
fn judged(session: &Recorded, strict: bool) -> (Option<(u8, f32)>, f32) {
    let mut length = session.samples.len() as f32 * session.period / 1e6;
    if session.background {
        length = length.min(SESSION_LIMIT);
    }
    let windows = windows(session);
    if let Some(end) = gives_up(session, &windows) {
        length = length.min(end as f32 * session.period / 1e6);
    }
    let reading = reading(session, &windows, length, strict);
    (reading, 0.5 + reading.map_or(length, |(_, at)| at))
}

/// Replays sessions recorded at the first rate as each [`Scheme`] would
/// have sampled them, and prints what each makes of them beside what the
/// first does: the control, on the same wrists at the same moments.
///
/// A recording ends where the firmware that made it stopped: at its
/// reading, mostly. A scheme that would have read a window later than
/// the recording did has no such window to read, so its count of
/// readings is a lower bound, and `cut` says how loose: the sessions it
/// didn't read whose recording ended within 4 s of the control's reading
/// (two more windows).
///
/// `past`: only the sessions that don't end so. Those are the trial's
/// arm A sessions that the firmware didn't read (all there, to their
/// limit), and those it read and then sampled on past the reading, to
/// read again (see `heart_trial::Session::reread`). What arm B makes of
/// those is what it would have made on the wrist, and a last line
/// weighs them: each session by its `weight`, the inverse of the odds
/// that it was recorded so, which makes the two kinds add up to all of
/// arm A's sessions; a scheme with no reading by the recording's end
/// didn't read.
fn schemes(path: &str, strict: bool, past: bool) {
    let text = std::fs::read_to_string(path).expect("readable sessions file");
    let mut skipping = false;
    let sessions: Vec<Recorded> = parse_sessions(&text)
        .into_iter()
        .filter(|session| {
            // As `replay` leaves out.
            skipping = session.brighter || (session.cont && skipping);
            let unread = session.outcome.parse::<u8>().is_err();
            !skipping
                && session.rate.period_us == Rate::HZ_27.period_us
                && (!past || session.timing == Some(Scheme::A) && (session.past || unread))
        })
        .collect();
    let control: Vec<_> = sessions.iter().map(|s| judged(s, strict)).collect();
    println!(
        "{} segments; `both`: read by the scheme and the control; `gained`, `lost`: by one only",
        sessions.len()
    );
    println!(
        "scheme   read      both gained lost (cut) | at s | on s   lit s  lit s/read | \
         vs control: MAE  >5 off | vs reference: n  MAE  >8 off"
    );
    let mut rows = Vec::new();
    let mut weighed = Vec::new();
    for scheme in Scheme::ALL {
        let mut heavy = 0u32;
        let (mut read, mut both, mut gained, mut lost, mut cut) = (0, 0, 0, 0, 0);
        let (mut at_sum, mut on) = (0.0f32, 0.0f32);
        let (mut apart, mut far) = (0.0f32, 0);
        let (mut referenced, mut error, mut wrong) = (0, 0.0f32, 0);
        // By the control's rate, in bands: sessions it read, those the
        // scheme read too, how far apart, and how many by over 10%.
        let mut bands = [(0, 0, 0.0f32, 0); BANDS.len()];
        for (session, (control, _)) in sessions.iter().zip(&control) {
            let recorded = session.samples.len() as f32 * session.period / 1e6;
            let (reading, lit) = judged(&scheme.of(session), strict);
            on += lit;
            if reading.is_some() {
                heavy += session.weight;
            }
            if let Some((theirs, _)) = control {
                let band = &mut bands[BANDS.iter().rposition(|&b| *theirs >= b).unwrap_or(0)];
                band.0 += 1;
                if let Some((bpm, _)) = reading {
                    let off = (f32::from(bpm) - f32::from(*theirs)).abs();
                    band.1 += 1;
                    band.2 += off;
                    band.3 += usize::from(off > f32::from(*theirs) / 10.0);
                }
            }
            match (reading, control) {
                (Some((bpm, at)), control) => {
                    read += 1;
                    at_sum += at;
                    if let Some((theirs, _)) = control {
                        both += 1;
                        let off = (f32::from(bpm) - f32::from(*theirs)).abs();
                        apart += off;
                        far += usize::from(off > 5.0);
                    } else {
                        gained += 1;
                    }
                    if session.reference > 0.0 {
                        let off = (f32::from(bpm) - session.reference).abs();
                        referenced += 1;
                        error += off;
                        wrong += usize::from(off > 8.0);
                    }
                }
                (None, Some((_, at))) => {
                    lost += 1;
                    cut += usize::from(recorded < at + 4.0);
                }
                (None, None) => {}
            }
        }
        weighed.push(format!("{scheme:?} {heavy}"));
        let lit = on * scheme.lit();
        println!(
            "{:8} {read:4} {:3.0}% {both:5} {gained:6} {lost:4} ({cut:3}) | {:4.1} | {on:6.0} {lit:6.0} {:6.1} | \
             {:15.1} {far:7} | {referenced:15} {:4.1} {wrong:7}",
            format!("{scheme:?}"),
            read as f32 * 100.0 / sessions.len().max(1) as f32,
            at_sum / read.max(1) as f32,
            lit / read.max(1) as f32,
            apart / both.max(1) as f32,
            error / referenced.max(1) as f32,
        );
        if scheme != Scheme::A {
            rows.push(format!(
                "{:8} {}",
                format!("{scheme:?}"),
                bands
                    .iter()
                    .map(|(all, both, apart, far)| format!(
                        "{both:4}/{all:<4} {:4.1} {far:3}",
                        apart / (*both).max(1) as f32
                    ))
                    .collect::<Vec<_>>()
                    .join(" | ")
            ));
        }
    }
    println!(
        "by the control's rate: read/of the control's, MAE, over 10% off\n         {}",
        BANDS
            .iter()
            .map(|b| format!("{:<18}", format!("from {b} BPM")))
            .collect::<Vec<_>>()
            .join(" | ")
    );
    for row in rows {
        println!("{row}");
    }
    if past {
        println!(
            "weighed by the odds of being recorded so, of {}: read {}",
            sessions.iter().map(|s| s.weight).sum::<u32>(),
            weighed.join(", ")
        );
    }
}

/// Where the bands of [`schemes`]' second table start, in BPM.
const BANDS: [u8; 5] = [0, 60, 90, 110, 130];

/// One arm of the LED experiment (0.10 to 0.12.3-rc.3; see
/// `heart_schedule`'s "The LED's drive"), over a
/// replay: what the sessions that started on it made of their LED, and
/// its rounds of tries.
#[derive(Default)]
struct Arm {
    sessions: usize,
    /// Sessions by the drive they started at (a bright arm falls back to
    /// 20 mA, or the usual drive, without the headroom or budget).
    drives: [usize; 4],
    /// Readings, in the replay and by the firmware that recorded them.
    read: usize,
    recorded: usize,
    /// LED seconds, and their cost at 12.5 mA's rate (the budget's).
    led: f32,
    weighted: f32,
    /// Error against the reference, over the readings that have one.
    error: f32,
    referenced: usize,
    /// Each session's first phase: pulse over DC, and median window
    /// quality (its median over the sessions is what's printed: a few
    /// sessions on a moving wrist would swamp a mean).
    pulse_dc: Vec<f32>,
    quality: Vec<f32>,
    /// Rounds (logs after 0.10.0-rc.3), and whether each read, in the
    /// replay and as recorded: the fair comparison, as a round's arm is
    /// chosen before any of its tries, while which sessions there are
    /// depends on how the ones before them went.
    rounds: std::collections::BTreeMap<u16, (bool, bool)>,
}

impl Arm {
    fn print(&self, name: &str) {
        let median = |v: &[f32]| {
            let mut v: Vec<_> = v.iter().copied().filter(|x| x.is_finite()).collect();
            v.sort_by(f32::total_cmp);
            v.get(v.len() / 2).copied().unwrap_or(f32::NAN)
        };
        println!(
            "  {name:6} {:3} sessions (at drive {:?}), {:2} read ({} recorded), {:.2} per \
             LED minute ({:.2} at 12.5 mA's cost), LED {:.0} s; MAE {:.1} BPM over {}; \
             pulse/DC {:.2}‰, quality {:.2}",
            self.sessions,
            self.drives,
            self.read,
            self.recorded,
            self.read as f32 * 60.0 / self.led.max(1.0),
            self.read as f32 * 60.0 / self.weighted.max(1.0),
            self.led,
            self.error / self.referenced.max(1) as f32,
            self.referenced,
            median(&self.pulse_dc) * 1000.0,
            median(&self.quality),
        );
        if !self.rounds.is_empty() {
            let count =
                |f: fn(&(bool, bool)) -> bool| self.rounds.values().filter(|r| f(r)).count();
            println!(
                "  {:6} {:3} rounds, {:2} read ({} recorded), {:.1} sessions a round",
                "",
                self.rounds.len(),
                count(|r| r.0),
                count(|r| r.1),
                self.sessions as f32 / self.rounds.len() as f32,
            );
        }
    }
}

/// Replays sessions extracted from a field log through `Ppg` and
/// `Consensus`, vetoing windows on movement as the firmware does, and
/// prints each window's verdict next to the reference, and the reading the
/// firmware would now make. `strict` replays the rule before calm and
/// strong pairs (see `ppg::Consensus`): only three accepted windows make a
/// reading.
///
/// A session ends at its reading, where the firmware would now give up on
/// it (see `gives_up`), at its 30 s (some were recorded to 90), or where
/// its recording does: the totals count the LED time to then. (Recordings end where the firmware that
/// made them stopped, up to 0.10.0-rc.3 often within seconds on a busy
/// wrist, so sessions are a lower bound on what a longer one would have
/// read.)
///
/// Segments recorded with a brighter LED after a session ran out its time
/// (`brighter`, up to 0.11.3-rc.2), and any that carried on from one, are
/// left out, readings, LED time and all: sessions end where those began
/// now.
fn replay(path: &str, strict: bool, scheme: Option<Scheme>) {
    let text = std::fs::read_to_string(path).expect("readable sessions file");
    let (mut sessions, mut read, mut referenced) = (0, 0, 0);
    let (mut error, mut wrong, mut read_at, mut led) = (0.0, 0, 0.0, 0.0);
    // Brighter phases recorded, which the firmware no longer runs: left
    // out, each with the segments that carried on from it.
    let (mut brighter, mut skipping) = (0, false);
    // The LED experiment's arms: dim, bright.
    let mut arms = [Arm::default(), Arm::default()];
    // The timing trial's, in `Scheme::ALL`'s order: sessions, those read
    // in the replay and as recorded, and the seconds the sensor was on.
    let mut timed = [(0usize, 0usize, 0usize, 0.0f32); Scheme::ALL.len()];
    for session in parse_sessions(&text) {
        if session.brighter || (session.cont && skipping) {
            brighter += usize::from(session.brighter);
            skipping = true;
            continue;
        }
        skipping = false;
        let session = scheme.map_or_else(|| session.clone(), |scheme| scheme.of(&session));
        let seconds = |i: usize| i as f32 * session.period / 1e6;
        let mut length = seconds(session.samples.len());
        if session.background {
            // A logging build's longer arm (0.11.0 to 0.11.3-rc.2) recorded
            // some busy sessions to 90 s; a session ends at 30 s now, so
            // what came later doesn't count. (A recording runs a moment
            // past the limit: the half second before its first sample.)
            length = length.min(SESSION_LIMIT);
        }
        let mut verdicts = Vec::new();
        let windows = windows(&session);
        // A hopeless session ends early, as in the firmware; without a
        // reading, as no window of its had a rate by then.
        if let Some(end) = gives_up(&session, &windows) {
            length = length.min(seconds(end));
            verdicts.push("[stopped early]".into());
        }
        let reading = reading(&session, &windows, length, strict);
        let lit = light(&session, &windows);
        let (lit_pulse, lit_dc, lit_quality) = (lit.pulse, lit.dc, lit.quality);
        for (_, verdict, calm) in windows {
            verdicts.push(match verdict {
                Verdict::Moving => "moving".into(),
                Verdict::SlowWhileBusy => "slow-busy".into(),
                Verdict::Window(Ok(estimate)) => format!(
                    "{:.0}({:.2},{:.0}%)",
                    estimate.bpm_at(session.period),
                    estimate.quality,
                    estimate.drift * 100.0
                ),
                Verdict::Window(Err(Rejection::Faint(estimate))) => format!(
                    "f{:.0}({:.2}{})",
                    estimate.bpm_at(session.period),
                    estimate.quality,
                    if calm { ",calm" } else { "" }
                ),
                Verdict::Window(Err(Rejection::Flat)) => "flat".into(),
                Verdict::Window(Err(Rejection::Unsteady { ratio })) => format!("U{ratio:.1}"),
                Verdict::Window(Err(Rejection::Aperiodic { quality, bpm })) => {
                    format!("a{bpm:.0}({quality:.2})")
                }
                Verdict::Window(Err(Rejection::Drifting { drift, bpm })) => {
                    format!("d{bpm:.0}({:.0}%)", drift * 100.0)
                }
            });
        }
        // A new level is the same session going on.
        sessions += usize::from(!session.cont);
        // The LED is on until the reading, or the end; plus the half
        // second before the first sample.
        let lit_for = 0.5 + reading.map_or(length, |(_, at)| at);
        led += lit_for;
        if let Some(arm) = session.timing {
            let timed = &mut timed[Scheme::ALL.iter().position(|&s| s == arm).expect("listed")];
            timed.0 += usize::from(!session.cont);
            timed.1 += usize::from(reading.is_some());
            timed.2 += usize::from(session.outcome.parse::<u8>().is_ok());
            timed.3 += lit_for;
        }
        if let Some(bright) = session.bright {
            let arm = &mut arms[usize::from(bright)];
            if !session.cont {
                let name = if bright { "bright" } else { "dim" };
                verdicts.insert(0, format!("[{name} at drive {}]", session.drive));
                arm.sessions += 1;
                arm.drives[usize::from(session.drive & 3)] += 1;
                arm.pulse_dc.push(lit_pulse / lit_dc);
                arm.quality.push(lit_quality);
            }
            arm.led += lit_for;
            arm.weighted += lit_for
                * heart_schedule::DRIVE_CURRENT[usize::from(session.drive & 3)] as f32
                / heart_schedule::DRIVE_CURRENT[0] as f32;
            let recorded = session.outcome.parse::<u8>().is_ok();
            arm.recorded += usize::from(recorded);
            if let Some(round) = session.round {
                let read = arm.rounds.entry(round).or_default();
                *read = (read.0 || reading.is_some(), read.1 || recorded);
            }
            if let Some((bpm, _)) = reading {
                arm.read += 1;
                if session.reference > 0.0 {
                    arm.referenced += 1;
                    arm.error += (f32::from(bpm) - session.reference).abs();
                }
            }
        }
        let verdict = match reading {
            Some((bpm, at)) => {
                read += 1;
                read_at += at;
                if session.reference > 0.0 {
                    let off = (f32::from(bpm) - session.reference).abs();
                    referenced += 1;
                    error += off;
                    wrong += usize::from(off > 8.0);
                }
                format!("{bpm} BPM at {at:.0} s")
            }
            None => "none".into(),
        };
        println!(
            "{} ref {:3.0} fw {:>4} replay {verdict:16} {}",
            session.start,
            session.reference,
            session.outcome,
            verdicts.join(" ")
        );
    }
    println!(
        "{read}/{sessions} sessions read, at {:.1} s on average; of {referenced} with a \
         reference, MAE {:.1} BPM, {wrong} more than 8 BPM off",
        read_at / read.max(1) as f32,
        error / referenced.max(1) as f32
    );
    println!("LED {led:.0} s in all");
    if brighter > 0 {
        println!("{brighter} recorded brighter phases left out");
    }
    if arms.iter().any(|arm| arm.sessions > 0) {
        // Awake background sessions, taking turns at a dim and a bright
        // start: the same wrist, day, and rules.
        println!("LED experiment, awake (dim vs bright start):");
        arms[0].print("dim");
        arms[1].print("bright");
    }
    if timed.iter().any(|arm| arm.0 > 0) {
        // Sessions as the trial's draw timed each (see `heart_trial`):
        // not the same moments, so only many sessions compare.
        println!("LED timing trial, by arm:");
        for (scheme, (sessions, read, recorded, on)) in Scheme::ALL.into_iter().zip(timed) {
            if sessions > 0 {
                let lit = on * scheme.lit();
                println!(
                    "  {scheme:?} {sessions:4} sessions, {read:4} read ({recorded} recorded), \
                     sensor on {on:.0} s, LED lit {lit:.0} s, {:.1} lit s a reading",
                    lit / read.max(1) as f32
                );
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        Some(args.get(at + 1).expect("the option's value").as_str())
    };
    // `--period MICROSECONDS`: the report below at another rate's nominal
    // period (75000 or 62500). `--runs N`: its last part over that many
    // runs a scenario instead of 200, as counts of 2 to 4 say little.
    let rate = option("--period").map(|us| rate_at(us.parse().expect("a period in µs")));
    let runs = option("--runs").map_or(200, |n| n.parse().expect("a number of runs"));
    if let Some(path) = args.first().filter(|a| !a.starts_with("--")) {
        let strict = args.iter().any(|a| a == "--strict");
        if args.iter().any(|a| a == "--schemes") {
            return schemes(path, strict, args.iter().any(|a| a == "--past"));
        }
        let scheme =
            option("--as").map(|name| Scheme::named(name).expect("a scheme: A, B, E or ESmooth"));
        return replay(path, strict, scheme);
    }
    // `--bench`: the bench gate's counts at every rate (see
    // `every_rate_passes_the_bench`).
    if args.iter().any(|a| a == "--bench") {
        for rate in [&Rate::HZ_27, &Rate::HZ_13, &Rate::HZ_16] {
            let b = bench_at(rate);
            println!(
                "{} µs: {} of {} sessions read, {} readings, the worst {:.1}% off, {} over 10% off \
                 (clean {}/{}, noisy two-peaked {}/{}, other noisy {}/{}); \
                 {} of {} runs with no pulse read",
                rate.period_us,
                b.read,
                b.sessions,
                b.readings,
                b.worst * 100.0,
                b.wrong.iter().map(|(_, n)| n).sum::<usize>(),
                b.kinds[0].1,
                b.kinds[0].0,
                b.kinds[1].1,
                b.kinds[1].0,
                b.kinds[2].1,
                b.kinds[2].0,
                b.misread,
                b.pulseless
            );
            for (name, wrong) in b.wrong {
                println!("  {name}: {wrong} over 10% off");
            }
        }
        return;
    }
    let rate = rate.unwrap_or(RATE);
    let at_rate = |all: Vec<(String, Scenario)>| {
        all.into_iter()
            .map(move |(name, scenario)| (name, Scenario { rate, ..scenario }))
    };
    println!("== pulses (20 seeds each; readings within a 30 s session, 40 s with motion) ==");
    for (name, scenario) in at_rate(scenarios()) {
        print_row(&name, &summarise(&scenario, 20, no_gate, true));
    }
    println!("== no pulse (20 seeds each, 300 s), three windows must agree ==");
    for (name, scenario) in at_rate(garbage()) {
        print_row(&name, &summarise(&scenario, 20, no_gate, false));
    }
    println!("== no pulse, calm pairs, with the accelerometer veto ({runs} seeds) ==");
    for (name, scenario) in at_rate(garbage()) {
        print_row(
            &name,
            &summarise(&scenario, runs, accelerometer_gate(&scenario), true),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEEDS: u64 = 20;

    /// Every reading from a real pulse is accurate, and most sessions get
    /// one. Noisy and weak fast pulses are the hard case (a narrow pulse
    /// puts little of its energy in the band), so they only have to be
    /// accurate when they're read at all.
    #[test]
    fn pulses_are_measured_accurately() {
        for (name, scenario) in scenarios() {
            let s = summarise(&scenario, SEEDS, no_gate, true);
            assert!(
                s.worst_reading_error <= tolerance(&scenario),
                "{name}: a reading was {:.1} BPM off",
                s.worst_reading_error
            );
            let hard = name.starts_with("noisy") || name.starts_with("weak");
            let required = match scenario.bpm {
                Some(bpm) if hard && bpm > 120.0 => 0,
                _ if hard => SEEDS as usize * 7 / 10,
                _ => SEEDS as usize * 9 / 10,
            };
            assert!(
                s.with_reading >= required,
                "{name}: only {}/{} sessions got a reading",
                s.with_reading,
                s.runs
            );
        }
    }

    /// No pulse, no reading from three agreeing windows: with the
    /// accelerometer veto in place, as in the firmware, and without it. At a
    /// desk the hand moves too little for the veto (`heart::MOTION_LIMIT`),
    /// but plenty to make bursts in the signal, so the signal checks must
    /// keep motion out on their own. (Before motion was masked rather than
    /// rejected whole, sustained random motion passed for a pulse in 18 of
    /// these 20 runs; the steadiness check on what's left after masking now
    /// catches it.)
    #[test]
    fn garbage_never_yields_a_reading() {
        for (name, scenario) in garbage() {
            let s = summarise(&scenario, SEEDS, accelerometer_gate(&scenario), false);
            assert_eq!(s.with_reading, 0, "{name}: got a reading from no pulse");
            let s = summarise(&scenario, SEEDS, no_gate, false);
            assert_eq!(s.with_reading, 0, "{name}: got a reading without the veto");
        }
    }

    /// On a calm wrist two faint windows in a row are enough (see
    /// `ppg::Consensus`), and filtered noise can do that by chance: rarely.
    /// Over 200 runs of 300 s (~2000 sessions' worth) per scenario, that's
    /// what's bounded here, against regressions: 2-4 runs of white noise
    /// made a reading, about one in 500-1000 sessions of a still wrist with
    /// no pulse to be seen. (Motion is never calm, so the veto keeps it
    /// out.)
    #[test]
    fn garbage_rarely_pairs_on_a_calm_wrist() {
        for (name, scenario) in garbage() {
            let s = summarise(&scenario, 200, accelerometer_gate(&scenario), true);
            assert!(
                s.with_reading <= 8,
                "{name}: {} of 200 runs got a reading from no pulse",
                s.with_reading
            );
        }
    }

    /// The bench gate for a slower rate: no arm
    /// of the LED's trial ships unless its rate passes. Of pulses from 45
    /// to 190 BPM, clean and not, no reading is over 10% off, and most
    /// sessions get one.
    ///
    /// Fewer than at the first rate where the pulse is fast or noisy:
    /// the noise is each sample's, so half the samples leave more of it
    /// beside the pulse (a noisy 120 BPM has 57 of 230 windows accepted
    /// at 75 ms, where the first rate has 171 of 225), and what a fast,
    /// sharp pulse folds back is noise to the autocorrelation too. And
    /// less finely: a fast pulse's beat is 4 to 5 samples, and its peak
    /// is pulled by what folded (see `ppg`'s `FOLDING_SAMPLES`), so its
    /// readings are up to 5% off where the first rate's are within 3%.
    #[test]
    fn slower_rates_pass_the_bench() {
        for rate in [&Rate::HZ_13, &Rate::HZ_16] {
            for (name, scenario) in scenarios() {
                let scenario = Scenario { rate, ..scenario };
                let bpm = scenario.bpm.expect("a pulse");
                let s = summarise(&scenario, SEEDS, no_gate, true);
                let at = rate.period_us;
                assert!(
                    s.worst_reading_error <= bpm * 0.1,
                    "{name} at {at} µs: a reading was {:.1} BPM off",
                    s.worst_reading_error
                );
                let hard = name.starts_with("noisy") || name.starts_with("weak");
                let required = match (hard, bpm > 150.0) {
                    (true, true) => SEEDS as usize / 4,
                    (true, false) | (false, true) => SEEDS as usize * 7 / 10,
                    (false, false) => SEEDS as usize * 9 / 10,
                };
                assert!(
                    s.with_reading >= required,
                    "{name} at {at} µs: only {}/{} sessions got a reading",
                    s.with_reading,
                    s.runs
                );
            }
        }
    }

    /// The gate itself, counted (the two tests around this one are its
    /// quicker, coarser halves): 2,160 seeded sessions a rate, of pulses
    /// every 5 BPM from 45 to 190 in three shapes, clean and noisy, and
    /// 10,000 seeded runs of 300 s with no pulse. What's held here:
    ///
    /// - no reading of a clean pulse is more than 10% off, at any rate;
    /// - a slower rate's readings of noisy pulses with the usual shape,
    ///   or with one peak, aren't more often over 10% off than the
    ///   first rate's, by Fisher's exact test, one-sided, at 5%. Not
    ///   "none": the first rate, which every watch has run, has some
    ///   (fast pulses in noise, read at half);
    /// - no more of its runs with no pulse read than the first rate's;
    /// - and four sessions in five read.
    ///
    /// **What isn't held: a noisy pulse with two peaks nearly alike.**
    /// The slower rates read some of those at twice their rate, as
    /// `ppg`'s `MISSING_FUNDAMENTAL` explains, where the first rate
    /// doesn't: see the counts asserted below, which are a ceiling to
    /// keep them from growing, not a pass.
    ///
    /// The readings are several to a session, so not independent, which
    /// makes the test stricter on a rate whose misreadings come in runs.
    ///
    /// Not in a debug build, where it takes many minutes (CI runs
    /// `--release`, where it takes 20 s).
    #[test]
    #[cfg_attr(debug_assertions, ignore = "slow unoptimised")]
    fn every_rate_passes_the_bench() {
        let first = bench_at(RATE);
        assert_eq!(first.sessions as u64, 180 * BENCH_SEEDS);
        assert!(first.sessions >= 2000 && first.pulseless >= 10_000);
        assert_eq!(first.kinds[0].1, 0, "{:?}", first.wrong);
        for (rate, two_peaked) in [(&Rate::HZ_13, TWO_PEAKED.0), (&Rate::HZ_16, TWO_PEAKED.1)] {
            let at = rate.period_us;
            let b = bench_at(rate);
            let [clean, twin, other] = b.kinds;
            assert_eq!(clean.1, 0, "at {at} µs: {:?}", b.wrong);
            let p = no_worse(other.1, other.0, first.kinds[2].1, first.kinds[2].0);
            assert!(
                p >= 0.05,
                "at {at} µs: {} of {} noisy readings over 10% off, to {} of {} (p = {p:.3}): {:?}",
                other.1,
                other.0,
                first.kinds[2].1,
                first.kinds[2].0,
                b.wrong
            );
            assert!(
                twin.1 <= two_peaked,
                "at {at} µs: {} of {} readings of a noisy two-peaked pulse over 10% off",
                twin.1,
                twin.0
            );
            assert!(
                b.misread <= first.misread,
                "at {at} µs: {} runs read no pulse, to the first rate's {}",
                b.misread,
                first.misread
            );
            assert!(b.read * 5 >= b.sessions * 4, "at {at} µs: {} read", b.read);
        }
    }

    /// Fisher's test, on tables small enough to check by hand.
    #[test]
    fn the_exact_test_is_exact() {
        // 1 wrong of 2 against 0 of 2: the one wrong reading is among
        // these two half the time.
        assert!((no_worse(1, 2, 0, 2) - 0.5).abs() < 1e-12);
        // 2 of 2 against 0 of 2: one way in six.
        assert!((no_worse(2, 2, 0, 2) - 1.0 / 6.0).abs() < 1e-12);
        // Nothing wrong anywhere is no evidence of anything.
        assert!((no_worse(0, 100, 0, 100) - 1.0).abs() < 1e-12);
        assert!(no_worse(12, 14_964, 6, 18_147) > 0.05);
        assert!(no_worse(24, 14_850, 6, 18_147) < 0.001);
        // And the other way: fewer wrong than the others is no evidence.
        assert!(no_worse(1, 10_000, 9, 10_000) > 0.99);
    }

    /// The gate's other half: where there's no pulse, a slower rate
    /// reads no more often than the first. Never from three windows, and
    /// from a calm pair (see `garbage_rarely_pairs_on_a_calm_wrist`) in
    /// no more runs than the first rate's, of 1,000 of each scenario: 20
    /// at 37.5 ms, 12 at 75 ms and 10 at 62.5 ms. That many runs, and in
    /// all rather than scenario by scenario, as counts of 2 to 4 in 200
    /// say little. It's each rate's `faint` that holds them there (see
    /// `ppg::Rate`): at the first rate's, the slower read three to five
    /// times as often.
    #[test]
    fn slower_rates_read_garbage_no_more_often() {
        let paired = |rate: &'static Rate| -> usize {
            garbage()
                .into_iter()
                .map(|(_, scenario)| {
                    let scenario = Scenario { rate, ..scenario };
                    summarise(&scenario, 1000, accelerometer_gate(&scenario), true).with_reading
                })
                .sum()
        };
        let first = paired(RATE);
        for rate in [&Rate::HZ_13, &Rate::HZ_16] {
            let at = rate.period_us;
            for (name, scenario) in garbage() {
                let scenario = Scenario { rate, ..scenario };
                let s = summarise(&scenario, SEEDS, accelerometer_gate(&scenario), false);
                assert_eq!(s.with_reading, 0, "{name} at {at} µs: read no pulse");
                let s = summarise(&scenario, SEEDS, no_gate, false);
                assert_eq!(
                    s.with_reading, 0,
                    "{name} at {at} µs: read without the veto"
                );
            }
            let theirs = paired(rate);
            assert!(
                theirs <= first,
                "at {at} µs: {theirs} runs read no pulse, to the first rate's {first}"
            );
        }
    }

    /// A session recorded at the first rate, sampled as each scheme
    /// would have: as many samples as its period fits, the rate and the
    /// movement's pace to match, and `E`'s counts halved.
    #[test]
    fn schemes_thin_a_session_out() {
        let session = Recorded {
            samples: (0..270).map(|i| 3000 + 2 * i).collect(),
            movement: vec![0; 10],
            ..parse_sessions("1 70 37000.0 none 0 | 0 | background").remove(0)
        };
        let of = |scheme: Scheme| scheme.of(&session);
        assert_eq!(of(Scheme::A).samples, session.samples);
        assert_eq!(of(Scheme::B).samples[..3], [3000, 3004, 3008]);
        assert_eq!(of(Scheme::B).samples.len(), 135);
        // Every 5/3 samples: at 0, 1.67, 3.33 and 5, and half the counts.
        assert_eq!(of(Scheme::E).samples[..4], [1500, 1502, 1503, 1505]);
        assert_eq!(of(Scheme::ESmooth).samples[..4], [1500, 1501, 1503, 1505]);
        assert_eq!(of(Scheme::E).samples.len(), 162);
        for scheme in Scheme::ALL {
            let thinned = of(scheme);
            let seconds = |s: &Recorded| s.samples.len() as f32 * s.period / 1e6;
            assert!((seconds(&thinned) - seconds(&session)).abs() < 0.11);
            // Ten movement readings in all (short of a sample), six by
            // three fifths of the way.
            let length = thinned.samples.len();
            assert_eq!(thinned.checks(length * 3 / 5), 6, "{scheme:?}");
            assert!(thinned.samples_by(10).abs_diff(length) <= 1, "{scheme:?}");
        }
        assert_eq!(of(Scheme::B).rate.period_us, 75_000);
        assert_eq!(of(Scheme::E).rate.period_us, 62_500);
        assert_eq!(of(Scheme::E).period, 37_000.0 * 5.0 / 3.0);
    }

    /// Everything except sustained motion is rejected even without the
    /// accelerometer.
    #[test]
    fn garbage_without_motion_is_rejected_by_the_signal_alone() {
        for (name, scenario) in garbage() {
            if !scenario.motion.is_empty() {
                continue;
            }
            let s = summarise(&scenario, SEEDS, no_gate, false);
            assert_eq!(s.accepted_windows, 0, "{name}: accepted a window");
        }
    }

    #[test]
    fn constant_input_is_flat() {
        // A value that never changes still yields samples, one per period.
        let polls: Vec<Poll> = (0..3000)
            .map(|i| Poll {
                raw: 5000,
                at_us: i * POLL_US,
                conversion: 0,
            })
            .collect();
        let outcome = run(RATE, &polls, no_gate, true);
        assert!(!outcome.windows.is_empty());
        assert!(
            outcome
                .windows
                .iter()
                .all(|(_, v)| *v == Err(Rejection::Flat))
        );
    }

    /// A short movement is masked out of the windows it falls in: most are
    /// read from the pulse either side of it, at the true rate, and the
    /// rest rejected. A window that's more than half movement is always
    /// rejected (the movement's edges, where it starts and stops, are
    /// gentle enough to pass for pulse).
    #[test]
    fn motion_is_masked_or_rejected() {
        // (start s, duration s, whether most windows over it are read)
        for (start, duration, readable) in
            [(12.0, 1.5, true), (12.0, 2.0, true), (10.0, 6.0, false)]
        {
            let scenario = Scenario {
                motion: vec![(start, duration, 1200.0)],
                ..Scenario::pulse(70.0, 9)
            };
            let (mut over, mut read) = (0, 0);
            for seed in 0..SEEDS {
                let scenario = Scenario {
                    seed,
                    ..scenario.clone()
                };
                let (polls, beats) = generate_with_beats(&scenario);
                for (t, verdict) in run(RATE, &polls, no_gate, true).windows {
                    // The window ending at `t` covers the 8 s before it.
                    let overlap = t.min(start + duration) - (t - 8.0).max(start);
                    if overlap <= 0.0 {
                        continue;
                    }
                    over += 1;
                    let Ok(bpm) = verdict else { continue };
                    read += 1;
                    let truth = realised_bpm(&beats, t - 8.0, t);
                    assert!(
                        overlap < 4.0,
                        "{duration} s at {start} s, seed {seed}: read {bpm:.1} BPM at {t:.1} s"
                    );
                    assert!(
                        (f64::from(bpm) - truth).abs() <= tolerance(&scenario),
                        "{duration} s at {start} s, seed {seed}: read {bpm:.1} BPM at {t:.1} s, \
                         truth {truth:.1}"
                    );
                }
            }
            println!("{duration} s of motion: {read}/{over} windows over it read");
            if readable {
                assert!(read * 2 > over, "{duration} s: only {read}/{over} read");
            }
        }
    }

    /// The measured conversion rate tracks the sensor's actual oscillator,
    /// despite late polls, torn reads, and repeated values.
    #[test]
    fn conversion_rate_is_measured() {
        for seed in 0..SEEDS {
            let scenario = Scenario {
                seed,
                ..Scenario::pulse(70.0, 10)
            };
            // The same draw `generate` makes first.
            let mut rng = Rng::new(scenario.seed);
            let truth = f64::from(RATE.period_us)
                * (1.0 + 2.0 * OSCILLATOR_TOLERANCE * (rng.uniform() - 0.5));
            let measured = f64::from(run(RATE, &generate(&scenario), no_gate, true).period_us);
            assert!(
                (measured - truth).abs() / truth < 0.002,
                "seed {seed}: measured {measured:.0} µs, truth {truth:.0} µs"
            );
        }
    }

    /// Repeated values (a flat stretch) still count as conversions.
    #[test]
    fn repeats_are_inferred() {
        let mut conversions = Conversions::new(RATE.period_us);
        let mut emitted = Vec::new();
        let period = u64::from(RATE.period_us);
        // Conversions 1, 2, 2, 2, 3, polled every 10 ms.
        let value = |t: u64| match t / period {
            0 => 1,
            1..=3 => 2,
            _ => 3,
        };
        for t in (0..6 * period).step_by(10_000) {
            conversions.poll(value(t), t, |v| emitted.push(v));
        }
        assert_eq!(emitted, [1, 2, 2, 2, 3]);
    }

    /// The accepted windows' rates in a recorded session.
    fn accepted(session: &Recorded) -> Vec<f32> {
        windows(session)
            .into_iter()
            .filter_map(|(_, verdict, _)| match verdict {
                Verdict::Window(Ok(estimate)) => Some(estimate.bpm_at(session.period)),
                _ => None,
            })
            .collect()
    }

    /// Desk sessions from a field log in which the sensor shifted on the
    /// skin, and the shifting passed for a slow pulse: one read 42 BPM
    /// with a Garmin on the other wrist at 67-69. (Its third window isn't
    /// in the log, which ends each session at its last whole second.) And
    /// one from the next day in which a busy wrist (movement 450-950)
    /// swung the light slowly while its level held, at 44-46 BPM with the
    /// Garmin at 71: the warm-up fix let its third window through too,
    /// which made it a reading, until a slow window needed a calm wrist.
    #[test]
    fn a_shifting_sensor_is_not_a_slow_pulse() {
        let text = include_str!("../fixtures/desk-drift.txt");
        for session in parse_sessions(text) {
            let slow: Vec<_> = accepted(&session)
                .into_iter()
                .filter(|&bpm| bpm < 50.0)
                .collect();
            assert!(slow.is_empty(), "{}: accepted {slow:?}", session.start);
        }
    }

    /// The same night's sessions with slow genuine pulses (45-50 BPM,
    /// asleep, the Garmin agreeing): every window the firmware accepted is
    /// still accepted. (The reference is the Garmin's nearest sample, on
    /// the other wrist, which can be a few BPM off a 12 s session.)
    #[test]
    fn slow_night_pulses_are_still_read() {
        let text = include_str!("../fixtures/night-slow.txt");
        for session in parse_sessions(text) {
            let rates = accepted(&session);
            assert!(rates.len() >= 2, "{}: only {rates:?}", session.start);
            for bpm in rates {
                assert!(
                    (bpm - session.reference).abs() <= 10.0,
                    "{}: {bpm:.0} BPM against {}",
                    session.start,
                    session.reference
                );
            }
        }
    }

    /// Sessions (an afternoon at 59 BPM, a night at 46) whose first
    /// conversion came out darker than the rest, as most do. Fed to the
    /// filters, that step drowned the first window's pulse (it was read as
    /// aperiodic, quality ~0.3); skipped, all three windows to a reading
    /// agree with the Garmin.
    #[test]
    fn the_first_window_survives_the_led_warming_up() {
        let text = include_str!("../fixtures/warmup.txt");
        for session in parse_sessions(text) {
            let [first, second, ..] = session.samples[..] else {
                panic!("{}: too short", session.start);
            };
            assert!(
                first * 100 < second * 97,
                "{}: no warm-up step",
                session.start
            );
            let rates = accepted(&session);
            assert!(rates.len() >= 3, "{}: only {rates:?}", session.start);
            assert!(
                (rates[0] - session.reference).abs() <= 3.0,
                "{}: first window {:.1} BPM against {}",
                session.start,
                rates[0],
                session.reference
            );
        }
    }

    /// Desk sessions (today's one of the field log, 2026-11-09, and the
    /// day before's) with a pulse between the hand's bursts: each has a
    /// window with a burst in it that used to be rejected whole, short of
    /// the three a reading needs. Masked out, all of them agree with the
    /// Garmin.
    #[test]
    fn desk_bursts_are_masked_out() {
        let text = include_str!("../fixtures/desk-burst.txt");
        for session in parse_sessions(text) {
            let rates = accepted(&session);
            assert!(rates.len() >= 3, "{}: only {rates:?}", session.start);
            for bpm in rates {
                assert!(
                    (bpm - session.reference).abs() <= 5.0,
                    "{}: {bpm:.0} BPM against {}",
                    session.start,
                    session.reference
                );
            }
        }
    }

    /// The reading a recorded session would now make.
    fn replayed(session: &Recorded, strict: bool) -> Option<(u8, f32)> {
        reading(session, &windows(session), f32::INFINITY, strict)
    }

    /// Calm sessions from field logs whose pulse was too faint for three
    /// windows to pass on their own: lying still awake (2026-11-09, the
    /// Garmin at 67 then 65, two windows of quality 0.46-0.47 near the end),
    /// and asleep (45-49 BPM, the Garmin at 47). Two in a row agree.
    #[test]
    fn a_calm_faint_pulse_is_read() {
        let text = include_str!("../fixtures/calm-faint.txt");
        for session in parse_sessions(text) {
            assert_eq!(replayed(&session, true), None, "{}", session.start);
            let (bpm, at) = replayed(&session, false).expect("a reading");
            assert!(
                (f32::from(bpm) - session.reference).abs() <= 3.0,
                "{}: {bpm} BPM at {at:.0} s against {}",
                session.start,
                session.reference
            );
        }
    }

    /// The same hour's other two sessions, as calm, in which no pulse can
    /// be seen (slower swings, at 30-46 BPM, outweigh it): no reading.
    #[test]
    fn a_calm_wrist_without_a_visible_pulse_is_not_read() {
        let text = include_str!("../fixtures/calm-pulseless.txt");
        for session in parse_sessions(text) {
            assert_eq!(replayed(&session, false), None, "{}", session.start);
        }
    }

    /// A restless desk's sessions (recorded only to 12 s) weren't calm
    /// throughout, as the firmware judges a failure.
    #[test]
    fn a_restless_desk_is_not_calm_throughout() {
        for session in parse_sessions(include_str!("../fixtures/desk-restless.txt")) {
            let busy = session.movement.iter().filter(|&&m| m > CALM).count();
            let checks = session.movement.len();
            assert!(
                !heart_schedule::calm_throughout(busy as u8, checks as u8),
                "{}",
                session.start
            );
        }
    }

    /// An awake background session on a busy wrist without a window that
    /// has a rate ends at 19 s; one asleep, watched, on a mostly calm
    /// wrist, or with a sign of a pulse runs on.
    #[test]
    fn a_hopeless_session_ends_early() {
        // A level that never changes: every window flat.
        let flat = Recorded {
            samples: vec![3000; 30 * LEVEL_CHECK_SAMPLES],
            movement: vec![400; 30],
            ..parse_sessions("1 70 37500.0 none 0 | 0 | background").remove(0)
        };
        let end = 19 * LEVEL_CHECK_SAMPLES;
        assert_eq!(gives_up(&flat, &windows(&flat)), Some(end));
        assert_eq!(replayed(&flat, false), None);
        let but = |change: fn(&mut Recorded)| {
            let mut session = parse_sessions("1 70 37500.0 none 0 | 0 | background").remove(0);
            (session.samples, session.movement) = (flat.samples.clone(), flat.movement.clone());
            change(&mut session);
            gives_up(&session, &windows(&session))
        };
        assert_eq!(but(|_| ()), Some(end));
        assert_eq!(but(|s| s.asleep = true), None);
        assert_eq!(but(|s| s.background = false), None);
        assert_eq!(but(|s| s.cont = true), None);
        // Busy at 9 of the 19 checks isn't half; at 10, it is.
        assert_eq!(but(|s| s.movement[..10].fill(100)), None);
        assert_eq!(but(|s| s.movement[..9].fill(100)), Some(end));
        // Shorter than 19 s (an older firmware's stop): nothing to end.
        assert_eq!(but(|s| s.samples.truncate(18 * LEVEL_CHECK_SAMPLES)), None);
        // A pulse under the movement: windows with a rate, so it runs on.
        let scenario = Scenario {
            noise: 2.0,
            breathing: 0.0,
            drift: 0.0,
            ..Scenario::pulse(70.0, 3)
        };
        let mut conversions = Conversions::new(RATE.period_us);
        let mut pulse = Recorded {
            samples: Vec::new(),
            ..parse_sessions("1 70 37500.0 none 0 | 0 | background").remove(0)
        };
        for poll in generate(&scenario) {
            conversions.poll(poll.raw, poll.at_us, |v| pulse.samples.push(v));
        }
        pulse.movement = vec![400; pulse.samples.len() / LEVEL_CHECK_SAMPLES];
        let windows = windows(&pulse);
        assert!(pulse.samples.len() >= end && pulse.movement.len() >= 19);
        assert!(
            windows
                .iter()
                .any(|(i, v, _)| *i < end && matches!(v, Verdict::Window(Ok(_))))
        );
        assert_eq!(gives_up(&pulse, &windows), None);
    }

    /// The LED experiment's arms (in logs of 0.10 to 0.12.3-rc.3) and
    /// rounds parse.
    #[test]
    fn arms_are_parsed() {
        let line = "1 70 37500.0 none 2500 2510 | 30 | background drive=2 arm=bright";
        let session = &parse_sessions(line)[0];
        assert_eq!(
            (session.bright, session.drive, session.cont),
            (Some(true), 2, false)
        );
        let session = &parse_sessions(&line.replace("drive=2 arm=bright", "cont arm=dim"))[0];
        assert_eq!(
            (session.bright, session.drive, session.cont),
            (Some(false), 0, true)
        );
        assert_eq!(
            parse_sessions(&line.replace(" arm=bright", ""))[0].bright,
            None
        );
        assert_eq!((session.round, session.steps), (None, 0));
        let line = line.replace("arm=bright", "arm=bright round=12 steps=34");
        let session = &parse_sessions(&line)[0];
        assert_eq!((session.round, session.steps), (Some(12), 34));
        // The timing trial's: the arm, the rate its period is nearest,
        // and whether it recorded on past its reading.
        assert_eq!((session.timing, session.past), (None, false));
        let session = &parse_sessions("1 0 61700.0 62 1250 1255 | 30 | drive=0 timing=E")[0];
        assert_eq!((session.timing, session.past), (Some(Scheme::E), false));
        assert_eq!(session.rate.period_us, 62_500);
        let session = &parse_sessions("1 0 37000.0 62 2500 2510 | 30 | timing=A past weight=3")[0];
        assert_eq!((session.timing, session.past), (Some(Scheme::A), true));
        assert_eq!(session.weight, 3);
        // A second reading's own recording is no session.
        let text = "1 0 61700.0 62 1250 1255 | 30 | timing=E\n9 0 37000.0 61 2500 2510 | 30 | timing=E reread";
        assert_eq!(parse_sessions(text).len(), 1);
        assert_eq!(session.rate.period_us, 37_500);
    }

    /// Background sessions at a desk (2026-11-09, the Garmin at 84 and
    /// 80) whose wrist started typing again within seconds: every window
    /// is rejected, so running on through the movement (as sessions now
    /// do) makes no wrong reading of it.
    #[test]
    fn a_restless_desk_is_not_misread() {
        let text = include_str!("../fixtures/desk-restless.txt");
        for session in parse_sessions(text) {
            assert!(session.background, "{}", session.start);
            assert_eq!(replayed(&session, false), None, "{}", session.start);
            assert!(
                windows(&session)
                    .iter()
                    .all(|(_, verdict, _)| !matches!(verdict, Verdict::Window(Ok(_)))),
                "{}",
                session.start
            );
        }
    }

    /// Background sessions at a desk that day (the Garmin at 82 and 67)
    /// whose wrist kept still: both read, one at 28 s.
    #[test]
    fn a_still_desk_is_read() {
        let text = include_str!("../fixtures/desk-calm.txt");
        for session in parse_sessions(text) {
            assert!(session.background, "{}", session.start);
            let (bpm, at) = replayed(&session, false).expect("a reading");
            assert!(
                (f32::from(bpm) - session.reference).abs() <= 5.0,
                "{}: {bpm} BPM at {at:.0} s against {}",
                session.start,
                session.reference
            );
        }
    }

    #[test]
    fn consensus_needs_agreement() {
        let mut c = Consensus::new();
        assert_eq!(c.push(70.0, false), None);
        assert_eq!(c.push(71.0, false), None);
        assert_eq!(c.push(72.4, false), Some(71));
        // One outlier spoils the next two readings.
        assert_eq!(c.push(140.0, false), None);
        assert_eq!(c.push(71.0, false), None);
        assert_eq!(c.push(70.0, false), None);
        assert_eq!(c.push(70.5, false), Some(71));
        // Rejected windows in between don't matter.
        let mut c = Consensus::new();
        assert_eq!(c.push(70.0, false), None);
        c.reject();
        assert_eq!(c.push(71.0, false), None);
        c.reject();
        assert_eq!(c.push(72.0, false), Some(71));
    }

    /// A session that stays on (a workout, a long look) forgets its
    /// accepted windows after a while without one (see
    /// `heart::AGREE_WITHIN`): old ones don't agree with new, but pairs
    /// of windows in a row are as before.
    #[test]
    fn expired_windows_no_longer_agree() {
        let mut c = Consensus::new();
        assert_eq!(c.push(58.0, false), None);
        assert_eq!(c.push(59.0, false), None);
        c.expire();
        // The third would have made a reading of the two before it.
        assert_eq!(c.push(58.5, false), None);
        // Three since do.
        assert_eq!(c.push(59.0, false), None);
        assert_eq!(c.push(58.0, false), Some(59));
        // A calm pair spans it: the windows are in a row.
        let mut c = Consensus::new();
        assert_eq!(c.push(70.0, true), None);
        c.expire();
        assert_eq!(c.push(71.0, true), Some(71));
        // And so does a faint one's.
        let mut c = Consensus::new();
        assert_eq!(c.push_faint(70.0, true, false), None);
        c.expire();
        assert_eq!(c.push_faint(71.0, true, false), Some(71));
    }

    /// Two accepted windows in a row make a reading on any wrist if both
    /// are strongly periodic (a quality of 0.75) and agree closely, at
    /// 50 to 120 BPM; anything else between them, and they don't.
    #[test]
    fn strong_windows_in_a_row_agree() {
        let mut c = Consensus::new();
        assert_eq!(c.push_strong(71.0, 0.75), None);
        assert_eq!(c.push_strong(73.6, 0.9), Some(72));
        // And the next with the one before it.
        assert_eq!(c.push_strong(75.0, 0.8), Some(74));
        // Too far apart.
        assert_eq!(c.push_strong(78.5, 0.8), None);
        // Either of them short of strong.
        let mut c = Consensus::new();
        assert_eq!(c.push_strong(71.0, 0.74), None);
        assert_eq!(c.push_strong(71.0, 0.9), None);
        assert_eq!(c.push_strong(71.0, 0.74), None);
        assert_eq!(c.push_strong(71.0, 0.9), None);
        // A rejected window between them, or a faint one.
        let mut c = Consensus::new();
        assert_eq!(c.push_strong(71.0, 0.9), None);
        c.reject();
        assert_eq!(c.push_strong(71.0, 0.9), None);
        assert_eq!(c.push_faint(71.0, false, false), None);
        assert_eq!(c.push_strong(71.0, 0.9), None);
        // Too slow for a busy wrist, or too fast for two windows.
        let mut c = Consensus::new();
        assert_eq!(c.push_strong(49.0, 0.9), None);
        assert_eq!(c.push_strong(49.9, 0.9), None);
        assert_eq!(c.push_strong(50.0, 0.9), None);
        assert_eq!(c.push_strong(51.0, 0.9), Some(51));
        let mut c = Consensus::new();
        assert_eq!(c.push_strong(120.0, 0.9), None);
        assert_eq!(c.push_strong(121.0, 0.9), None);
        assert_eq!(c.push_strong(119.0, 0.9), None);
        assert_eq!(c.push_strong(120.0, 0.9), Some(120));
        // It doesn't disturb the other ways to agree, told alongside: the
        // third of three accepted windows still reads, strong or not.
        let mut c = Consensus::new();
        for (bpm, expected) in [(70.0, None), (75.0, None), (72.0, Some(72))] {
            assert_eq!(c.push_strong(bpm, 0.5), None);
            assert_eq!(c.push(bpm, false), expected);
        }
    }

    /// What's read should be a rate `ppg` says it reports, 40 to 200 BPM,
    /// whatever the sensor's oscillator: pulses just outside that, on
    /// sensors within the 5% these tests give them.
    ///
    /// TODO: it isn't, so this is ignored (a repro, not a regression test
    /// yet). `Ppg::estimate` holds a window's rate to 40-200 BPM as if
    /// samples came a rate's nominal period apart, while
    /// `heart` (and `run` here) reads it at the measured period
    /// (`Estimate::bpm_at`). So the range that's read moves with the
    /// oscillator: on one 4% fast, a pulse of 206 BPM reads as 206 (and one
    /// of 41 is out of range, and never reads); on one 4% slow, 39 reads as
    /// 39 (and 195 never does). `Conversions` believes periods from 0.75
    /// to 1.33 of the nominal, so at worst that's 30 to 267 BPM, the top of
    /// it saturating the reading's `u8` at 255. The readings here are
    /// right, as it happens (they're the pulses' rates): what's wrong is
    /// that the range isn't the documented one, nor the same on every
    /// watch. Checking the range on `bpm_at`'s rate, in `heart` or by
    /// passing the period to `Ppg`, would fix it.
    #[test]
    #[ignore = "a known bug: see the comment"]
    fn readings_are_within_the_reported_range_on_any_oscillator() {
        for bpm in [39.0, 206.0] {
            for seed in 0..40 {
                let scenario = Scenario {
                    seed,
                    hrv: 0.01,
                    ..Scenario::pulse(bpm, 10)
                };
                let outcome = run(RATE, &generate(&scenario), no_gate, true);
                for &(_, reading) in &outcome.readings {
                    assert!(
                        (40..=200).contains(&reading),
                        "{reading} BPM read from a pulse of {bpm}, at {} µs a sample",
                        outcome.period_us
                    );
                }
            }
        }
    }

    /// On a calm wrist, two windows in a row make a reading if they agree
    /// closely, faint or not; anything else between them, or a busy wrist
    /// through either, and they don't.
    #[test]
    fn calm_windows_in_a_row_agree() {
        let mut c = Consensus::new();
        assert_eq!(c.push_faint(61.8, true, false), None);
        assert_eq!(c.push_faint(62.4, true, false), Some(62));
        // Accepted and faint together.
        let mut c = Consensus::new();
        assert_eq!(c.push(64.0, true), None);
        assert_eq!(c.push_faint(65.0, true, false), Some(65));
        // Too far apart.
        let mut c = Consensus::new();
        assert_eq!(c.push_faint(60.0, true, false), None);
        assert_eq!(c.push_faint(63.5, true, false), None);
        // A rejected window between them.
        let mut c = Consensus::new();
        assert_eq!(c.push_faint(62.0, true, false), None);
        c.reject();
        assert_eq!(c.push_faint(62.0, true, false), None);
        // Not calm, either of them.
        let mut c = Consensus::new();
        assert_eq!(c.push_faint(62.0, false, false), None);
        assert_eq!(c.push_faint(62.0, true, false), None);
        assert_eq!(c.push_faint(62.0, false, false), None);
        // Faint windows never count towards the three accepted ones.
        let mut c = Consensus::new();
        assert_eq!(c.push(70.0, false), None);
        assert_eq!(c.push_faint(70.0, false, false), None);
        assert_eq!(c.push(70.0, false), None);
        assert_eq!(c.push_faint(70.0, false, false), None);
        assert_eq!(c.push(70.0, false), Some(70));
    }

    /// The tracker emits exactly one sample per conversion: after each
    /// poll, the count emitted is the number of conversions before the one
    /// showing (give or take the one just starting, or a torn read).
    #[test]
    fn every_conversion_is_counted_once() {
        for seed in 0..SEEDS {
            let scenario = Scenario {
                seed,
                ..Scenario::pulse(70.0, 11)
            };
            let polls = generate(&scenario);
            let mut conversions = Conversions::new(RATE.period_us);
            let mut emitted = 0usize;
            let first = polls[0].conversion;
            for poll in &polls {
                conversions.poll(poll.raw, poll.at_us, |_| emitted += 1);
                let expected = poll.conversion - first;
                assert!(
                    emitted.abs_diff(expected) <= 1,
                    "seed {seed}: emitted {emitted}, expected {expected} at {} µs",
                    poll.at_us
                );
            }
        }
    }
}

#[cfg(test)]
mod fuzz;

/// Kani proofs (`cargo kani` here, one at a time with `--harness`: CBMC
/// takes memory) of the part of `ppg` that's small enough for them: what
/// [`Consensus`] makes a reading of, for every rate, where the tests try
/// a few.
///
/// The estimator itself (`Ppg`) is out of reach: a verdict takes 226
/// samples through three biquads and an autocorrelation over 34 lags of a
/// 212-sample window, in `f32`, which is far more floating-point
/// arithmetic than CBMC can turn into a formula; and `Conversions` loops
/// once per missed conversion, as many times as its clock says. `fuzz`
/// covers both.
#[cfg(kani)]
mod proofs {
    use super::ppg::{Consensus, slow_while_busy};

    /// A window's rate, as `heart` may pass one: `Ppg` accepts 40 to 200
    /// BPM at the nominal sample period, and `Conversions` believes a
    /// period down to 0.75 of it and up to 1.33, so 30 to 267 BPM.
    fn any_rate() -> f32 {
        let bpm: f32 = kani::any();
        kani::assume((30.0..=267.0).contains(&bpm));
        bpm
    }

    /// Through any four windows, accepted or faint (on any wrist, asleep
    /// or not) or rejected: a reading comes only of windows that agree,
    /// and lies among them. Either the last three accepted windows are
    /// within 6 BPM of each other, and the reading is between the lowest
    /// and the highest of them; or this window and the one just before
    /// were both calm, neither over 120 BPM, within 3 BPM of each other,
    /// and the reading is between the two (and if this one is faint, not
    /// under 50 BPM unless asleep). Rounded to the nearest whole BPM, and
    /// saturating at 255, which a pair can't reach and three windows only
    /// from over 254.5.
    #[kani::proof]
    #[kani::unwind(6)]
    fn a_reading_comes_of_windows_that_agree_and_lies_among_them() {
        let mut consensus = Consensus::new();
        // What the consensus should be going by, kept alongside: the
        // accepted rates so far, and the last window's rate if it could
        // be half of a calm pair.
        let mut accepted = [0.0f32; 4];
        let mut count = 0;
        let mut calm_before: Option<f32> = None;
        for _ in 0..4 {
            let (bpm, calm, asleep) = (any_rate(), kani::any::<bool>(), kani::any::<bool>());
            // The reading, whether this window can be half of a calm pair,
            // and whether it was accepted.
            let (reading, pairs, pushed) = match kani::any::<u8>() % 3 {
                0 => {
                    accepted[count] = bpm;
                    count += 1;
                    (consensus.push(bpm, calm), calm && bpm <= 120.0, true)
                }
                1 => {
                    let counts = calm && (asleep || bpm >= 50.0);
                    let reading = consensus.push_faint(bpm, calm, asleep);
                    (reading, counts && bpm <= 120.0, false)
                }
                _ => {
                    consensus.reject();
                    (None, false, false)
                }
            };
            let pair = calm_before.filter(|&before| pairs && (bpm - before).abs() <= 3.0);
            // The last three accepted windows, this one the last, if
            // they agree: their lowest and highest.
            let three = (pushed && count >= 3)
                .then(|| {
                    let [a, b] = [accepted[count - 3], accepted[count - 2]];
                    (a.min(b).min(bpm), a.max(b).max(bpm))
                })
                .filter(|(low, high)| high - low <= 6.0);
            match (reading, pair, three) {
                (None, None, None) => {}
                (None, ..) => unreachable!("windows that agree make a reading"),
                (Some(_), None, None) => unreachable!("a reading of windows that don't agree"),
                // Three that agree go before a pair: their median.
                (Some(reading), _, Some((low, high))) => {
                    let reading = f32::from(reading);
                    assert!(low.min(255.0) - 0.5 <= reading && reading <= high + 0.5);
                }
                (Some(reading), Some(before), None) => {
                    let (low, high) = (bpm.min(before), bpm.max(before));
                    let reading = f32::from(reading);
                    assert!(low - 0.5 <= reading && reading <= high + 0.5);
                }
            }
            kani::cover!(reading.is_some() && three.is_some(), "three that agree");
            kani::cover!(
                reading.is_some() && three.is_none() && !pushed,
                "a calm pair, ended by a faint window"
            );
            calm_before = pairs.then_some(bpm);
        }
    }

    /// For any eight movement readings (or fewer) through a window: it's
    /// slow while busy only under 50 BPM, awake, with at least half of
    /// the readings (and there are some) above the calm limit.
    #[kani::proof]
    #[kani::unwind(10)]
    fn slow_while_busy_takes_a_slow_rate_awake_on_a_busy_wrist() {
        let movement: [u16; 8] = kani::any();
        let n: usize = kani::any();
        kani::assume(n <= 8);
        let (bpm, calm, asleep): (f32, u16, bool) = (any_rate(), kani::any(), kani::any());
        let mut busy = 0;
        for &m in &movement[..n] {
            busy += usize::from(m > calm);
        }
        let slow = slow_while_busy(bpm, &movement[..n], calm, asleep);
        assert_eq!(slow, bpm < 50.0 && !asleep && n > 0 && 2 * busy >= n);
        kani::cover!(slow && 2 * busy == n, "exactly half of them busy");
    }
}
