"""Reanalyse Siebinga, Zgonnikov & Abbink (2022), 4TU dataset 10.4121/19550377.v1.

Read the original experiment_data.zip or its parent distribution. Only CSV
members are used. See docs/zh/core/agents/decision-theory.md for definitions.
"""

import argparse
import csv
import hashlib
import io
import itertools
from collections import Counter, defaultdict
from pathlib import Path
from statistics import mean
from zipfile import ZipFile

EXPECTED_SHA256 = "fbe791f262fe1a3916c35524ed0e7fe63000ae413f0ccf26b695b4f58658ba28"
TIMES = (0.5, 1, 1.5, 2)
OUTCOMES = ("L", "R", "C")


def trial(rows):
    first = rows[0]
    dt = float(first["dt"]) / 1000
    section = float(first["simulation_constants.track_section_length"])
    if (dt, section) != (0.05, 50):
        raise ValueError("Unexpected recording geometry")

    def values(row, field):
        return tuple(float(row[field + "." + side]) for side in ("left", "right"))

    x, y = values(first, "travelled_distance")
    v, w = values(first, "velocities")
    merge = 2 * section
    arrival = min((merge - x) / v, (merge - y) / w)
    headway = round(x - y + (v - w) * arrival, 6)
    relative = round(v - w, 6)
    distances = [values(r, "travelled_distance") for r in rows]
    if first["end_state"] == "Collided":
        outcome = "C"
    elif first["end_state"] == "Finished":
        a, b = next(d for d in distances if max(d) >= merge)
        if min(a, b) >= merge:
            raise ValueError("Unresolved crossing order")
        outcome = "L" if a > b else "R"
    else:
        raise ValueError(first["end_state"])

    start = next(i for i, d in enumerate(distances) if min(d) >= section)
    p, q = values(rows[start], "velocities")
    changes = {}
    for seconds in TIMES:
        end = start + round(seconds / dt)
        if end >= len(rows) or max(distances[end]) >= merge:
            raise ValueError("Prediction window overlaps outcome or is incomplete")
        l_end, r_end = values(rows[end], "velocities")
        changes[seconds] = l_end - p, r_end - q
    return (headway, relative), outcome, changes


def read_data(path):
    raw = path.read_bytes()
    with ZipFile(io.BytesIO(raw)) as bundle:
        if "experiment_data.zip" in bundle.namelist():
            raw = bundle.read("experiment_data.zip")
    if hashlib.sha256(raw).hexdigest() != EXPECTED_SHA256:
        raise ValueError("Expected original 4TU experiment_data.zip, version 1")
    with ZipFile(io.BytesIO(raw)) as data:
        for name in sorted(data.namelist()):
            if "_iter_" not in name or not name.endswith(".csv"):
                continue
            with io.TextIOWrapper(data.open(name)) as stream:
                yield Path(name).parent.name, *trial(list(csv.DictReader(stream)))


def score(trials, key):
    """Three-class Brier score with one whole pair held out per fold."""
    folds = {}
    for pair in sorted({t[0] for t in trials}):
        counts = Counter((key(t), t[2]) for t in trials if t[0] != pair)
        errors = []
        for t in trials:
            if t[0] != pair:
                continue
            weights = [counts[key(t), y] + 1 for y in OUTCOMES]
            errors.append(
                sum(
                    (n / sum(weights) - (t[2] == y)) ** 2
                    for n, y in zip(weights, OUTCOMES)
                )
            )
        folds[pair] = mean(errors)
    return folds


def predictors(label, sample):
    base = score(sample, lambda t: t[1])

    def show(feature, result):
        print(
            label,
            feature,
            round(mean(result.values()), 5),
            sum(result[k] < base[k] for k in base),
        )

    show("headway", score(sample, lambda t: t[1][0]))
    show("initial", base)
    for seconds, threshold in itertools.product(TIMES, (0.05, 0.1, 0.2)):

        def feature(t, time=seconds, limit=threshold):
            left, right = t[3][time]
            delta = left - right
            return t[1], (delta > limit) - (delta < -limit)

        show((seconds, threshold), score(sample, feature))


def matched_controls(trials, seconds, threshold):
    """Compare same-trial and off-diagonal pairings in each 10-repeat cell."""
    cells = defaultdict(list)
    for pair, condition, _, changes in trials:
        cells[pair, condition].append(changes[seconds])
    actual, shuffled = Counter(), Counter()
    for (pair, _), repeats in cells.items():
        for i, (left, _) in enumerate(repeats):
            for j, (_, right) in enumerate(repeats):
                if min(abs(left), abs(right)) > threshold and left * right < 0:
                    (actual if i == j else shuffled)[pair] += 1
    pairs = {p for p, _ in cells}
    print(
        seconds,
        threshold,
        f"{sum(actual.values())}/{len(trials)}",
        f"{sum(shuffled.values())}/{9 * len(trials)}",
        sum(9 * actual[p] > shuffled[p] for p in pairs),
    )


def report(trials):
    cells = Counter((pair, condition) for pair, condition, _, _ in trials)
    pairs = sorted({p for p, _ in cells})
    conditions = sorted({c for _, c in cells})
    if (
        len(pairs) != 9
        or len(conditions) != 11
        or any(cells[k] != 10 for k in itertools.product(pairs, conditions))
    ):
        raise ValueError("Incomplete experimental grid")
    print("headway_m relative_speed_mps L R collision")
    for condition in conditions:
        counts = Counter(t[2] for t in trials if t[1] == condition)
        print(*condition, *(counts[y] for y in OUTCOMES))
    print("pair slower_first faster_first collision (projected tie, unequal speeds)")
    for pair in pairs:
        counts = Counter(
            "C" if y == "C" else "S" if (dv > 0) == (y == "R") else "F"
            for p, (h, dv), y, _ in trials
            if pair == p and h == 0 and dv != 0
        )
        print(pair, *(counts[y] for y in "SFC"))
    print("subset, feature, mean Brier, folds better than initial joint condition")
    for label, sample in [
        ("all", trials),
        ("symmetric", [t for t in trials if t[1] == (0, 0)]),
    ]:
        predictors(label, sample)
        print(
            label,
            "seconds threshold opposite_original opposite_cross_trial pairs_higher",
        )
        for seconds, threshold in itertools.product(TIMES, (0.05, 0.1, 0.2)):
            matched_controls(sample, seconds, threshold)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("zipfile", type=Path)
    report(list(read_data(parser.parse_args().zipfile)))
