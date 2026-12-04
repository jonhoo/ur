"""What resting the heart rate sensor after each reading would have made
of the efforts in a decoded field log: the replay that
`workout::EFFORT_REST` in src/workout.rs was chosen by.

It only says something of logs from builds that kept the sensor on
through an effort's readings (0.11.3-rc.5 to 0.12.2): those have every
reading a sensor that never rests can take, a line each at `debug`
(`heart: N BPM`), so what a rest would have left of them can be counted.
A later log's efforts are rested already.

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
- With --cap, an on-period that has read nothing after that many
  seconds ends too, and the sensor rests as after a reading. (Not what
  the firmware does: for the TODO on what the waiting costs.)

A pause is a run of the log's readings no more than 30 s apart: one calm
stretch. Printed for each effort and each REST: the sensor's seconds, the
readings kept, the minutes that have one (the phone keeps one a minute),
the highest, how many pauses kept a reading, and the highest peaks among
the pauses that didn't.

Usage: python3 -I scripts/effort_rest.py [--rest S[,S...]] [--warm S]
           [--cap S] [--from "MM-DD HH:MM"] [--to "MM-DD HH:MM"] DECODED_LOG...

Each log as `scripts/expand_log.py` writes it (see CONTRIBUTING's Field
logs). Times are UTC, by the log's `clock:` lines. An effort that
several logs hold (successive fetches overlap) is counted once.
"""
import argparse
import re
from datetime import datetime, timezone

LINE = re.compile(r"^(\d+\.\d+) \w+\s+(.*)")
# Readings further apart than this belong to different pauses.
PAUSE_GAP = 30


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


def replay(effort, rest, warm, cap):
    """The sensor's seconds and the readings kept, resting `rest` s."""
    led, kept = 0.0, []
    for start, end in effort["on"]:
        on = start
        while on < end:
            until = end if cap is None else min(end, on + cap)
            reading = next((r for r in effort["bpm"] if on + warm <= r[0] <= until), None)
            if reading is None:
                led += until - on
                on = until + rest
            else:
                kept.append(reading)
                led += reading[0] - on
                on = reading[0] + rest
    return led, kept


def describe(led, kept, runs):
    read = [run for run in runs if any(r in kept for r in run)]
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
    parser.add_argument("--cap", type=float)
    parser.add_argument("--from", dest="lo", default="", metavar="MM-DD HH:MM")
    parser.add_argument("--to", dest="hi", default="~", metavar="MM-DD HH:MM")
    args = parser.parse_args()
    rests = [int(rest) for rest in args.rest.split(",")]

    def stamp(t):
        return datetime.fromtimestamp(t, timezone.utc).strftime("%m-%d %H:%M")

    # By the minute they started, so a later fetch's copy replaces an
    # earlier one's (they are the same lines).
    efforts = {}
    for path in args.logs:
        for effort in efforts_in(path):
            if args.lo <= stamp(effort["start"]) <= args.hi:
                efforts[round(effort["start"] / 60)] = effort

    totals = {rest: [0.0, 0, 0] for rest in rests}
    logged = [0.0, 0, 0]
    for _, effort in sorted(efforts.items()):
        runs = pauses(effort["bpm"])
        led = sum(end - start for start, end in effort["on"])
        minutes = (effort["end"] - effort["start"]) / 60
        print(f"{stamp(effort['start'])}Z, {minutes:.0f} min")
        print(f"  as logged: {describe(led, effort['bpm'], runs)}")
        logged = [logged[0] + led, logged[1] + len(effort["bpm"]), logged[2] + len(runs)]
        for rest in rests:
            led, kept = replay(effort, rest, args.warm, args.cap)
            print(f"  rest {rest:3d} s: {describe(led, kept, runs)}")
            total = totals[rest]
            total[0] += led
            total[1] += len(kept)
            total[2] += sum(1 for run in runs if any(r in kept for r in run))
    if not efforts:
        print("no finished effort in these logs")
        return
    print(f"all {len(efforts)}")
    print(f"  as logged: sensor {logged[0]:5.0f} s, {logged[1]} readings, {logged[2]} pauses")
    for rest, (led, kept, read) in totals.items():
        share = 100 * led / logged[0] if logged[0] else 0
        print(f"  rest {rest:3d} s: sensor {led:5.0f} s ({share:.0f}%), {kept} readings, pauses {read}/{logged[2]}")


main()
