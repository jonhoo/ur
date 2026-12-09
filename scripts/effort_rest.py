"""What resting the heart rate sensor would have made of the efforts in a
decoded field log, after each reading and while it waits for one: the
replay that `workout::EFFORT_REST`, `EFFORT_WAIT` and `EFFORT_BREAK` in
src/workout.rs were chosen by.

It says most of logs from builds that kept the sensor on through an
effort's readings (0.11.3-rc.5 to 0.12.2): those have every reading a
sensor that never rests can take, a line each at `debug` (`heart: N
BPM`), so what a rest would have left of them can be counted. A later
log's efforts are rested already, and have one reading a pause at the
most: of those it can only say which of the readings they have a sensor
that was off for more of the time would still have had. A reading that
the log never had, because its sensor was off, can't be replayed.

The model, for each effort (`workout: started, Effort` or `now Effort`
to the next `workout:` line):

- The sensor is on only where the log's was (`heart: workout session
  (Effort)` to `heart: workout session over`), so an effort handed to
  the schedule after twenty unread minutes stays handed over.
- A reading the log has is had if the sensor has been on for WARM
  seconds by then (12: a session on a calm wrist reads ~11 s in; 18 is
  the cautious figure for one that starts as the wrist settles).
- After a reading the sensor is off for REST seconds, then on until the
  next reading it can have.
- With --cap (and --off), the wait for a reading is a cycle instead, as
  in `workout::measured_through`: on for CAP seconds, off for OFF, from
  the effort's start and afresh from the end of each rest. Where a
  rested log's session ended with a reading that the cycle misses, the
  cycle runs on through the log's rest, reading nothing (the log has
  nothing there), up to the log's next session.
- An effort the replay leaves unread for --dry seconds (1200, as
  `workout::EFFORT_DRY`), where the log's had a reading by then, is the
  schedule's: it reads the next pause that lasts SEEK seconds (6) past
  its first reading, which is about what a session that must first see
  the wrist calm needs, and the sensor then cycles again. Marked `DRY`.

A pause is a run of the log's readings no more than 30 s apart: one calm
stretch. Printed for each effort and each case: the sensor's seconds, the
readings kept, the minutes that have one (the phone keeps one a minute),
the highest, how many pauses kept a reading, and the highest peaks among
the pauses that didn't.

Where the cycle stands as a pause comes is chance, and a replay is one
throw of it: a pause missed moves every on-period after it. With
--trials N, each wait's cycle starts at a random point instead, N times
over (seeded, so a run repeats), and the totals are the means, with how
many of each effort's five highest pauses were read, and the fewest
pauses any one trial read.

With --waits, it says instead how long the sensor was on for each
reading the first REST alone keeps, and for a few lengths of on-period
how many of the readings came within the first one of their wait, and
how much of the sensor's time lay beyond it (which is all that a break
can save): what `EFFORT_WAIT` was set by.

Usage: python3 -I scripts/effort_rest.py [--rest S[,S...]] [--warm S]
           [--cap S[,S...]] [--off S[,S...]] [--dry S] [--trials N]
           [--totals] [--waits] [--from "MM-DD HH:MM"]
           [--to "MM-DD HH:MM"] DECODED_LOG...

Each log as `scripts/expand_log.py` writes it (see CONTRIBUTING's Field
logs). Times are UTC, by the log's `clock:` lines. An effort that
several logs hold (successive fetches overlap) is counted once.
"""
import argparse
import random
import re
from datetime import datetime, timezone

LINE = re.compile(r"^(\d+\.\d+) \w+\s+(.*)")
# Readings further apart than this belong to different pauses.
PAUSE_GAP = 30
# How close to a logged session's end a reading must be to have ended it
# (a rested build's sessions end at their reading).
ENDS = 2
# How far into a pause's readings the schedule's first can come, once an
# effort is its own: it starts a session after three calm polls (6 s)
# where a sensor that's on needs none.
SEEK = 6
# How many of an effort's highest pauses to count on their own.
TOP = 5


def efforts_in(path):
    """The finished efforts of one log: start, end, the sensor's
    on-intervals and the readings (time, BPM), all in UTC seconds."""
    offset, effort, on_since, last = None, None, None, 0.0
    for line in open(path, encoding="utf-8", errors="replace"):
        m = LINE.match(line)
        if not m:
            continue
        up, text = float(m.group(1)), m.group(2)
        # The uptime starting over is a reboot: what was under way is lost.
        if up < last - 1:
            offset, effort, on_since = None, None, None
        last = up
        if c := re.match(r"clock: (\d+) UTC", text):
            offset = int(c.group(1)) - up
        if offset is None:
            continue
        t = up + offset
        if re.match(r"workout: (started, |now )Effort", text):
            effort = {"start": t, "on": [], "bpm": []}
        elif effort and text.startswith("workout: "):
            if on_since is not None:
                effort["on"].append((on_since, t))
            effort["end"] = t
            yield effort
            effort, on_since = None, None
        elif effort and text.startswith("heart: workout session (Effort)"):
            on_since = t
        elif effort and text.startswith("heart: workout session over"):
            if on_since is not None:
                effort["on"].append((on_since, t))
            on_since = None
        elif effort and (b := re.match(r"heart: (\d+) BPM", text)):
            effort["bpm"].append((t, int(b.group(1))))


def pauses(readings):
    runs = []
    for reading in readings:
        if runs and reading[0] - runs[-1][-1][0] <= PAUSE_GAP:
            runs[-1].append(reading)
        else:
            runs.append([reading])
    return runs


def replay(effort, rest, warm, cap=None, off=None, dry_after=1200, rng=None):
    """The sensor's seconds and the readings kept, resting `rest` s after
    each, and whether the replay handed the effort to the schedule as dry
    where the log hadn't.

    With `cap`, the wait for a reading is on for `cap` s and off for
    `off` s, over and over. The cycle starts with each wait (at the
    effort's start, and as each rest ends), or with `rng` at a random
    point of itself.
    """
    led, kept, dry = 0.0, [], False
    period = None if cap is None else cap + off
    # When each pause's first reading came, by each of its readings.
    first = {r: run[0][0] for run in pauses(effort["bpm"]) for r in run}

    def cycle_from(wait):
        return (wait, rng.uniform(0, period) if rng and period else 0.0)

    # Where the cycle counts from, and since when the effort is unread.
    anchor = cycle_from(effort["start"])
    unread = effort["start"]
    spans = effort["on"]
    for i, (start, end) in enumerate(spans):
        # A session that the log's reading ended, in a build that rests:
        # if the replay misses that reading, its sensor cycles on through
        # the log's rest, blind (the log's sensor was off, so nothing can
        # be read there), up to the log's next session.
        ended_read = any(end - ENDS <= r[0] <= end + ENDS for r in effort["bpm"])
        blind_to = end
        if ended_read:
            later = spans[i + 1][0] if i + 1 < len(spans) else effort["end"]
            if later - end <= rest + ENDS:
                blind_to = later
        t = max(start, unread)
        # A session that the log starts with the effort already unread for
        # that long is the schedule's, after the log's own hand-over: it
        # runs as the log has it, and a reading in it makes the effort the
        # sensor's again.
        handed = t - unread >= dry_after
        while t < blind_to:
            if t - unread >= dry_after and not handed:
                # Dry where the log wasn't: the schedule's from here, which
                # takes the next pause that lasts long enough for it.
                dry = True
                reading = next(
                    (r for r in effort["bpm"] if t <= first[r] and first[r] + SEEK <= r[0] <= end),
                    None,
                )
                if reading is None:
                    break
                kept.append(reading)
                led += reading[0] - first[reading] + SEEK
                unread = t = reading[0] + rest
                anchor = cycle_from(t)
                continue
            if period is None or handed:
                on, until = t, blind_to
            else:
                wait, chance = anchor
                if t - wait < cap:
                    # The first on-period is the wait's start, whatever
                    # the trial.
                    phase = t - wait
                else:
                    # Off, then on. A trial is some way into that as the
                    # first on-period ends (so, if far enough, on).
                    phase = (t - wait - cap + chance + cap) % period
                if phase >= cap:
                    # (And a millisecond, or a float's rounding could leave
                    # it short of the on-period for ever.)
                    t += period - phase + 1e-3
                    continue
                on, until = t - phase, min(blind_to, t - phase + cap)
                # No later than the hand-over.
                until = min(until, unread + dry_after)
                if until <= t:
                    # At the hand-over; or a float's rounding has left this
                    # at the very end of an on-period, which a millisecond
                    # gets it past.
                    t = max(t + 1e-3, min(until, unread + dry_after))
                    continue
            # The sensor counts as warm from the on-period's start, though
            # the log's own session began later: in a blind stretch it was
            # on all the same.
            reading = next(
                (r for r in effort["bpm"] if max(t, on + warm) <= r[0] <= min(until, end + ENDS)),
                None,
            )
            if reading is None:
                led += until - t
                t = until
            else:
                kept.append(reading)
                led += reading[0] - t
                unread = t = reading[0] + rest
                anchor = cycle_from(t)
    return led, kept, dry


def waits(efforts, rest, warm):
    """Prints how long each reading that a rest of `rest` s keeps was
    waited for, and what on-periods of a few lengths would make of that."""
    every, unread, total = [], [], 0.0
    for effort in efforts:
        led, kept, _ = replay(effort, rest, warm)
        # From the sensor coming on (the effort's first session, then the
        # end of each rest) to the reading. Across a hand-over to the
        # schedule this counts the time between its sessions too, which
        # is for the efforts that read (few were handed over) to say.
        on = effort["on"][0][0] if effort["on"] else effort["start"]
        mine = []
        for reading in kept:
            mine.append(round(reading[0] - on))
            on = reading[0] + rest
        when = datetime.fromtimestamp(effort["start"], timezone.utc).strftime("%m-%d %H:%M")
        print(f"{when}Z: waits {mine}, sensor {led:.0f} s")
        every += mine
        unread.append(max(0, round(led - sum(mine))))
        total += led
    print(f"all: {len(every)} readings, sensor {total:.0f} s")
    for cap in (30, 60, 90, 120, 150, 180, 240, 300, 600):
        within = sum(1 for wait in every if wait <= cap)
        # What the sensor spent past the first `cap` s of a wait: of the
        # waits that read, and of what each effort had left unread after
        # its last reading, taken as one wait.
        beyond = sum(max(0, wait - cap) for wait in every + unread)
        print(
            f"  on {cap:3d} s: {within}/{len(every)} readings in a wait's first on-period, "
            f"{100 * beyond / total if total else 0:.0f}% of the sensor's time beyond one"
        )


def read_of(runs, kept):
    return [run for run in runs if any(r in kept for r in run)]


def describe(led, kept, runs):
    read = read_of(runs, kept)
    missed = sorted((max(b for _, b in run) for run in runs if run not in read), reverse=True)
    minutes = len({int(t // 60) for t, _ in kept})
    highest = max((b for _, b in kept), default="-")
    return (
        f"sensor {led:5.0f} s, {len(kept):3d} readings in {minutes:2d} min, highest {highest}, "
        f"pauses {len(read)}/{len(runs)}, missed peaks {missed[:4]}"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("logs", nargs="+", metavar="DECODED_LOG")
    parser.add_argument("--rest", default="30,60,90,120,180", help="seconds, comma-separated")
    parser.add_argument("--warm", type=float, default=12)
    parser.add_argument("--cap", default="", help="seconds, comma-separated")
    parser.add_argument("--off", default="", help="seconds, comma-separated; --rest's if not given")
    parser.add_argument("--dry", type=float, default=1200)
    parser.add_argument("--trials", type=int, default=0)
    parser.add_argument("--totals", action="store_true", help="only the totals")
    parser.add_argument("--waits", action="store_true", help="the waits, not the replays")
    parser.add_argument("--from", dest="lo", default="", metavar="MM-DD HH:MM")
    parser.add_argument("--to", dest="hi", default="~", metavar="MM-DD HH:MM")
    args = parser.parse_args()

    def numbers(text):
        return [int(n) for n in text.split(",") if n]

    # Every combination asked for: (rest, cap, off), the last two `None`
    # for a sensor that waits for as long as it takes.
    cases = []
    for rest in numbers(args.rest):
        for cap in numbers(args.cap) or [None]:
            offs = [None] if cap is None else numbers(args.off) or [rest]
            cases += [(rest, cap, off) for off in offs]

    def name(case):
        rest, cap, off = case
        return f"rest {rest:3d} s" + ("" if cap is None else f", on {cap:3d} s, off {off:3d} s")

    def stamp(t):
        return datetime.fromtimestamp(t, timezone.utc).strftime("%m-%d %H:%M")

    # By the minute they started, so a later fetch's copy replaces an
    # earlier one's (they are the same lines).
    efforts = {}
    for path in args.logs:
        for effort in efforts_in(path):
            if args.lo <= stamp(effort["start"]) <= args.hi:
                efforts[round(effort["start"] / 60)] = effort

    if args.waits:
        waits([effort for _, effort in sorted(efforts.items())], numbers(args.rest)[0], args.warm)
        return

    # Per case, summed over the efforts: the sensor's seconds, the
    # readings, the pauses read and those of each effort's highest that
    # were (all means over the trials, if any), the fewest pauses a trial
    # read, and the efforts that some trial handed over dry.
    totals = {case: [0.0, 0.0, 0.0, 0.0, 0, 0] for case in cases}
    logged = [0.0, 0, 0, 0]
    for _, effort in sorted(efforts.items()):
        runs = pauses(effort["bpm"])
        top = sorted(runs, key=lambda run: -max(b for _, b in run))[:TOP]
        led = sum(end - start for start, end in effort["on"])
        minutes = (effort["end"] - effort["start"]) / 60
        if not args.totals:
            print(f"{stamp(effort['start'])}Z, {minutes:.0f} min")
            print(f"  as logged: {describe(led, effort['bpm'], runs)}")
        logged = [
            logged[0] + led,
            logged[1] + len(effort["bpm"]),
            logged[2] + len(runs),
            logged[3] + len(top),
        ]
        for case in cases:
            rest, cap, off = case
            led, kept, dry = replay(effort, rest, args.warm, cap, off, args.dry)
            if not args.totals:
                print(f"  {name(case)}: {describe(led, kept, runs)}" + ("; DRY" if dry else ""))
            # Chance only has a part in a cycle.
            trials = args.trials if cap is not None else 0
            results = [(led, kept, dry)]
            if trials:
                rng = random.Random(1)
                results = [
                    replay(effort, rest, args.warm, cap, off, args.dry, rng) for _ in range(trials)
                ]
            total, n = totals[case], len(results)
            for led, kept, dry in results:
                read = read_of(runs, kept)
                total[0] += led / n
                total[1] += len(kept) / n
                total[2] += len(read) / n
                total[3] += sum(1 for run in top if run in read) / n
            total[4] += min(len(read_of(runs, kept)) for _, kept, _ in results)
            total[5] += any(dry for _, _, dry in results)
    if not efforts:
        print("no finished effort in these logs")
        return
    print(f"all {len(efforts)}" + (f", {args.trials} trials" if args.trials else ""))
    print(f"  as logged: sensor {logged[0]:5.0f} s, {logged[1]} readings, {logged[2]} pauses")
    for case, (led, kept, read, top, fewest, gave_up) in totals.items():
        share = 100 * led / logged[0] if logged[0] else 0
        line = (
            f"  {name(case)}: sensor {led:5.0f} s ({share:.0f}%), {kept:.3g} readings, "
            f"pauses {read:.3g}/{logged[2]}"
        )
        if args.trials and case[1] is not None:
            line += f" (highest {top:.3g}/{logged[3]}; fewest {fewest})"
        if gave_up:
            line += f"; {gave_up} DRY"
        print(line)


main()
