"""Offline action changes and counterexamples. No simulation policy is imported.

Siebinga et al., 4TU 10.4121/19550377.v1, and Murakami et al., Mendeley
10.17632/rv89pk8cj2.1, both CC BY 4.0. See decision-revision.md for scope.
"""

import argparse
import csv
import hashlib
import io
from collections import Counter
from dataclasses import dataclass
from itertools import pairwise, product
from pathlib import Path
from zipfile import ZipFile

import study_dyadic_merge as merge
import study_motion_history as walking


@dataclass(frozen=True)
class Approach:
    name: str
    phase: str
    condition: tuple
    outcome: str
    position: tuple
    # The first four observations are one second apart.
    speed: tuple
    terminal: tuple
    elapsed: float


def approaches(path):
    raw = path.read_bytes()
    with ZipFile(io.BytesIO(raw)) as bundle:
        if "experiment_data.zip" in bundle.namelist():
            raw = bundle.read("experiment_data.zip")
    if hashlib.sha256(raw).hexdigest() != merge.EXPECTED_SHA256:
        raise ValueError("Expected 4TU v1")
    with ZipFile(io.BytesIO(raw)) as data:
        for name in sorted(data.namelist()):
            if "_iter_" not in name or not name.endswith(".csv"):
                continue
            with io.TextIOWrapper(data.open(name)) as stream:
                rows = list(csv.DictReader(stream))
            if (
                float(rows[0]["dt"]) != 50
                or float(rows[0]["simulation_constants.track_section_length"]) != 50
            ):
                raise ValueError("Unexpected units or geometry")
            x = [
                tuple(float(r[f"travelled_distance.{s}"]) for s in ("left", "right"))
                for r in rows
            ]
            start = next(i for i, p in enumerate(x) if min(p) >= 50)
            if start + 60 >= len(x) - 1 or any(max(p) >= 100 for p in x[: start + 61]):
                raise ValueError("Not a complete 3 s pre-merge window")
            speed = tuple(
                tuple(
                    float(rows[start + k][f"velocities.{s}"]) for s in ("left", "right")
                )
                for k in range(0, 61, 20)
            )
            state = rows[0]["end_state"]
            condition, outcome, _ = merge.trial(rows)
            if state == "Collided":
                phase = ("neither", "one", "both")[sum(d >= 100 for d in x[-1])]
            elif state == "Finished":
                phase = "finished"
            else:
                raise ValueError(state)
            yield Approach(
                Path(name).stem,
                phase,
                condition,
                outcome,
                tuple(x[start : start + 61 : 20]),
                speed,
                x[-1],
                (len(x) - 1 - start) / 20,
            )


def direction(value, threshold):
    return (value > threshold) - (value < -threshold)


def classify(speed, threshold):
    moves = [
        [direction(b[s] - a[s], threshold) for a, b in pairwise(speed)] for s in (0, 1)
    ]
    initial = moves[0][0] * moves[1][0]
    first = {1: "same", 0: "unclear", -1: "opposite"}[initial]
    flip = any(m[0] and -m[0] in m[1:] for m in moves)
    return first, flip


def merging(trials):
    cells = Counter((t.name.split("_iter_")[0], t.condition) for t in trials)
    if len(cells) != 99 or set(cells.values()) != {10}:
        raise ValueError("Incomplete sample")
    print("terminal", Counter(t.phase for t in trials))
    for threshold in (0.05, 0.1, 0.2):
        counts = Counter()
        for t in trials:
            kind, flip = classify(t.speed, threshold)
            mirrored = [pair[::-1] for pair in t.speed]
            if classify(mirrored, threshold) != (kind, flip):
                raise AssertionError("Side dependence")
            counts[kind, flip, t.phase] += 1
        for kind in ("same", "opposite", "unclear", "all"):
            for flip in (False, True):
                cells = [
                    sum(
                        n
                        for (k, f, p), n in counts.items()
                        if (k == kind or kind == "all") and f == flip and p == phase
                    )
                    for phase in ("finished", "neither", "one", "both")
                ]
                print("merge", threshold, kind, flip, sum(cells), *cells)
    for t in trials:
        if t.phase in ("one", "both") or (
            t.name.startswith("experiment_5_iter_") and t.condition == (-2, 0.8)
        ):
            print(
                t.name,
                t.condition,
                t.outcome,
                *classify(t.speed, 0.1),
                t.phase,
                t.elapsed,
                *(round(v, 3) for v in t.terminal),
                [[round(x, 3) for x in pair] for pair in t.speed],
                "right_minus_left_m",
                *[round(b - a, 3) for a, b in t.position],
            )


def passing(trials):
    # A crossing of the lateral centre difference is an observed event only.
    for limit in (0, 2, 5, 10):
        counts = Counter()
        for t in trials:
            first, last = t.at(600), t.at(300)
            signs = [direction(y, limit) for y in t.offset[first : last + 1]]
            changes = []
            for sign in signs:
                if sign and (not changes or changes[-1] != sign):
                    changes.append(sign)
            counts[len(changes) - 1] += 1
        print(
            "lateral_cm",
            limit,
            "unresolved",
            counts.pop(-1, 0),
            "changes",
            sorted(counts.items()),
        )


def request(mode, prior, previous, evidence):
    """Return first request for deceleration, indexed by delivered sample."""
    score = prior
    for i, observation in enumerate(evidence):
        score = max(-2, min(2, score + observation))
        if mode == "latest":
            stop = observation > 0
        elif mode == "history":
            stop = score > 0
        elif mode == "plan":
            stop = score >= 2 or (score > -2 and previous == "yield")
            previous = "yield" if stop else "go"
        else:
            raise ValueError(mode)
        if stop:
            return i
    return None


def stopping_distance(tick, ramp, progress=0.0):
    # An already active ramp can be resumed only at the current instant.
    v, b = 10, 5
    if (
        tick < 0
        or ramp <= 0
        or b * ramp / 2 >= v
        or not 0 <= progress <= 1
        or (progress and tick)
    ):
        raise ValueError("Outside probe domain")
    duration = ramp * (1 - progress)
    remaining = v - b * (1 + progress) * duration / 2
    during = v * duration - b * (1 + 2 * progress) * duration**2 / 6
    return v * tick / 10 + during + remaining**2 / (2 * b)


def probe():
    print(
        "probe prior plan model sustained_tick pulse_tick margin_T02 T04 T06 entries_of_9"
    )
    for prior, previous, mode in product(
        (-1, 0, 1), ("go", "yield"), ("latest", "history", "plan")
    ):
        sustained = request(mode, prior, previous, (1, 1, 1, 1))
        transient = request(mode, prior, previous, (1, -1, -1, -1))
        distances = [stopping_distance(sustained, ramp) for ramp in (0.2, 0.4, 0.6)]
        misses = sum(d >= line for d, line in product(distances, (12.5, 13.5, 14.5)))
        print(
            "probe",
            prior,
            previous,
            mode,
            sustained,
            transient,
            *(round(13.5 - d, 4) for d in distances),
            misses,
        )
    for progress in (0, 0.5, 1):
        print(
            "execution", progress, round(11.5 - stopping_distance(0, 0.4, progress), 4)
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("merge_zip", type=Path)
    parser.add_argument("walking_zip", type=Path)
    args = parser.parse_args()
    merging(list(approaches(args.merge_zip)))
    passing(walking.load(args.walking_zip))
    probe()
