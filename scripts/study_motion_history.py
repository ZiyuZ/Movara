"""Offline trajectory probes. No simulator or policy dependencies.

Murakami et al., Mendeley Data v1, DOI 10.17632/rv89pk8cj2.1, S1 (CC BY 4.0).
Definitions, caveats and replication: docs/zh/core/agents/decision-memory.md.
"""

import argparse
import hashlib
import io
from collections import Counter
from dataclasses import dataclass
from math import pi, sin
from pathlib import Path
from statistics import mean
from zipfile import ZipFile

S1_HASH = "88f6d083b17c9a0c0aadadd211f387ee40df7efcd8a0f153a18ae31f987ff84a"
ROLES = {"BASE": 1, "NMG": 2, "NMA": 3}
FPS = 60


@dataclass(frozen=True)
class Encounter:
    condition: str
    separation: list[float]
    offset: list[float]

    def at(self, distance):
        return next(i for i, x in enumerate(self.separation) if x <= distance)


def parse_track(raw, condition):
    # File coordinates are in cm. Rotate both axes if P2 starts at negative x.
    p1, p2 = [], []
    for line in raw.splitlines():
        frame, x, y, role = line.split()
        if int(role) not in (0, ROLES[condition]):
            raise ValueError("Unexpected role")
        track = p2 if int(role) == 0 else p1
        if int(frame) != len(track) + 1:
            raise ValueError("Missing or repeated frame")
        track.append((float(x), float(y)))
    direction = 1 if p2[0][0] > p1[0][0] else -1
    dx = [direction * (b[0] - a[0]) for a, b in zip(p1, p2)]
    dy = [direction * (b[1] - a[1]) for a, b in zip(p1, p2)]
    if not (dx[0] > 600 and dx[-1] < 0):
        raise ValueError("Incomplete approach")
    return Encounter(condition, dx, dy)


def load(path):
    raw = path.read_bytes()
    with ZipFile(io.BytesIO(raw)) as bundle:
        for name in bundle.namelist():
            if name.endswith("/dataS1.zip"):
                raw = bundle.read(name)
                break
    if hashlib.sha256(raw).hexdigest() != S1_HASH:
        raise ValueError("Expected the original dataS1.zip from Mendeley Data v1")
    with ZipFile(io.BytesIO(raw)) as records:
        return [
            parse_track(records.read(f"dataS1/coordinates_{c}_{n}.txt"), c)
            for c in ROLES
            for n in range(1, 121)
        ]


def forecast(now, then, elapsed, horizon):
    """Secant extrapolation using only previously available samples."""
    if elapsed <= 0 or horizon < 0:
        raise ValueError("Invalid forecast interval")
    return now + horizon * (now - then) / elapsed


def evaluate(trials, distance, horizon, lookback):
    cells = Counter()
    errors = []
    for trial in trials:
        i = trial.at(distance) if distance is not None else 90
        end = trial.at(0)
        if not (0 <= lookback <= i and i + horizon < end):
            raise ValueError("Window not fully before passing")
        y = trial.offset
        prediction = y[i]
        if lookback:
            prediction = forecast(y[i], y[i - lookback], lookback, horizon)
        if 0 in (y[end], prediction, y[i]):
            raise ValueError("Side unclear")
        errors.append(abs(prediction - y[i + horizon]))
        actual = y[end] > 0
        cells[actual, prediction > 0, y[i] > 0] += 1
    correct = sum(n for (a, b, _), n in cells.items() if a == b)
    gains = sum(n for (a, b, c), n in cells.items() if a == b and a != c)
    losses = sum(n for (a, b, c), n in cells.items() if a != b and a == c)
    recalls = [
        sum(n for (a, b, _), n in cells.items() if a == b == side)
        / sum(n for (a, _, _), n in cells.items() if a == side)
        for side in (False, True)
    ]
    return round(mean(errors), 2), correct, round(mean(recalls), 4), gains, losses


def revisions(trials, window):
    # Lock the target time. Compare frozen vs updated estimates with 0.2 s
    # of new observations. Never use a residual from an unobserved future.
    old_errors, new_errors = [], []
    for t in trials:
        i = t.at(500)
        y = t.offset
        target = i + 30
        for k, errors in ((i, old_errors), (i + 12, new_errors)):
            estimate = forecast(y[k], y[k - window], window, target - k)
            errors.append(abs(estimate - y[target]))
    print(
        "update",
        window / FPS,
        round(mean(old_errors), 2),
        round(mean(new_errors), 2),
        "improved",
        sum(b < a for a, b in zip(old_errors, new_errors)),
        "worse",
        sum(b > a for a, b in zip(old_errors, new_errors)),
    )


def report(trials):
    print("group n positive distance_cm horizon_s lookback_s MAE_cm hits BA gain loss")
    for group in ("all", *ROLES):
        selected = [t for t in trials if group in ("all", t.condition)]
        positive = sum(t.offset[t.at(0)] > 0 for t in selected)
        for d in (600, 500, 400, 300, None):
            for h in (12, 30):
                for window in (0, 12, 24, 36, 48):
                    print(
                        group,
                        len(selected),
                        positive,
                        d if d is not None else "1.5s",
                        h / FPS,
                        window / FPS,
                        *evaluate(selected, d, h, window),
                    )

    for d in (600, 500, 400, 300):
        for small in (True, False):
            subset = [t for t in trials if (abs(t.offset[t.at(d)]) <= 5) == small]
            hits = sum(t.offset[t.at(d)] * t.offset[t.at(0)] > 0 for t in subset)
            print(
                "distance_cm", d, "within_5cm", small, "hits", hits, "of", len(subset)
            )
    for window in (12, 24, 36, 48):
        revisions(trials, window)
    for number in (2, 22):
        trial = trials[number - 1]
        i, end = trial.at(500), trial.at(0)
        y = trial.offset
        print(
            trial.condition,
            number,
            "frames",
            i + 1,
            end + 1,
            "offsets",
            *(round(y[k], 2) for k in (i - 48, i - 12, i, i + 30, end)),
            "predictions",
            *(round(forecast(y[i], y[i - w], w, 30), 2) for w in (12, 48)),
            "revised",
            *(round(forecast(y[i + 12], y[i + 12 - w], w, 18), 2) for w in (12, 48)),
        )


def paired_history(sign, hidden, delay, duration=60):
    # 20 Hz. Relative progress in metres against a reference at 10 m/s.
    samples = {}
    for k in range(61):
        if hidden and 0 < k < duration:
            continue
        offset = (
            0.0 if k == 0 or k >= duration else sign * 0.6 * sin(pi * k / duration) ** 4
        )
        if k + delay <= 60:
            samples[k] = offset
    return samples


def controls():
    print("paired forecasts at t=3s: horizon=0.5s, relative metres")
    for hidden in (False, True):
        for delay in (0, 4):
            sets = [paired_history(sign, hidden, delay) for sign in (1, 0, -1)]
            if hidden and not sets[0] == sets[1] == sets[2]:
                raise AssertionError("Hidden movement leaked")
            for window in (4, 8, 12, 16):
                forecasts = []
                for samples in sets:
                    i = max(samples)
                    j = i - window
                    # Missing data: report unavailability, never replace by truth.
                    value = (
                        forecast(samples[i], samples[j], window, 70 - i)
                        if j in samples
                        else None
                    )
                    forecasts.append(None if value is None else round(value, 5))
                print(
                    "hidden",
                    hidden,
                    "delay",
                    delay / 20,
                    "last",
                    i / 20,
                    "lookback",
                    window / 20,
                    *forecasts,
                )
    # Same last 0.2 s including the current sample, but different older motion.
    for sign in (1, 0, -1):
        samples = paired_history(sign, False, 0, duration=56)
        if any(samples[k] for k in range(56, 61)):
            raise AssertionError("Recent evidence differs")
        print(
            "common_tail",
            sign,
            *(
                round(forecast(samples[60], samples[60 - w], w, 10), 5)
                for w in (4, 8, 12, 16)
            ),
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("zipfile", type=Path)
    report(load(parser.parse_args().zipfile))
    controls()
