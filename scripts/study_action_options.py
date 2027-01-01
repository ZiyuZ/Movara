"""Observed movements, recall and a separate synthetic search experiment.

Sources and limits: docs/zh/core/agents/decision-options.md.
No production policy or simulator state is used.
"""

import argparse
import csv
import hashlib
import io
import re
from collections import Counter
from dataclasses import dataclass
from itertools import permutations, product
from pathlib import Path
from statistics import mean, median
from xml.etree import ElementTree
from zipfile import ZipFile

import study_active_vision as vision

OVERTAKE = "9ab157f76a7ae503c78879783aecf7f36a1610b9023ba603fad47ce5ed6cd3af"
RECALL = "785409f69f601f22952e7c6eb7d6d1c770f85ca47a75f53254337ec764b17876"
TIMES = (-0.5, 0.5, 1, 1.5)


def verify(path, expected):
    with path.open("rb") as f:
        if hashlib.file_digest(f, "sha256").hexdigest() != expected:
            raise ValueError(f"Unexpected data version: {path}")


def recall(path):
    verify(path, RECALL)
    with ZipFile(path) as f:
        sheet = ElementTree.fromstring(f.read("xl/worksheets/sheet1.xml"))
    cells = {c.get("r"): c.findtext("{*}v") for c in sheet.findall(".//{*}c")}

    def column(name, n):
        return [float(cells[f"{name}{i}"]) for i in range(2, n + 2)]

    print(
        "recall N=45 misses (car, motorcycle)",
        column("B", 45).count(0),
        column("C", 45).count(0),
    )
    # This separate paired block has no common row key with A:C.
    for label, cols in (("ms", "TU"), ("head turns", "XY")):
        a, b = (column(c, 11) for c in cols)
        differences = [x - y for x, y in zip(a, b)]
        print(
            label,
            "miss/recall means, paired median difference, positive",
            round(mean(a), 2),
            round(mean(b), 2),
            median(differences),
            sum(d > 0 for d in differences),
        )


def decisions(z, name):
    with z.open(f"processed/measures/measures_{name}.csv") as f:
        rows = csv.DictReader(io.TextIOWrapper(f), delimiter=";")
        result = {}
        for r in rows:
            key = tuple(
                int(float(r[k]))
                for k in ("Participant_ID", "Run", "Trial", "Condition_Dist")
            )
            if key in result:
                raise ValueError(key)
            result[key] = r["Decision"]
        return result


@dataclass(frozen=True)
class Trial:
    person: int
    distance: int
    accepted: int
    offsets: tuple[float, ...]


def sample(z, name, key, label):
    person, _, road, distance = key
    sign = 1 if road == 3 else -1
    start = None
    samples = {}
    with z.open(name) as stream:
        fields = stream.readline().strip().split(b";")
        time, x, y, gap, lat = (
            fields.index(c)
            for c in (
                b"time",
                b"opposite_x",
                b"opposite_y",
                b"d_ego_opposite",
                b"lat_err",
            )
        )
        for line in stream:
            row = line.strip().split(b";")
            t = float(row[time])
            if start is None and (float(row[x]) or float(row[y])):
                if abs(abs(float(row[gap])) - distance) > 5:
                    return "distance"
                start = t
            if start is not None and t > start + max(TIMES):
                break
            samples[t] = sign * float(row[lat])
    if start is None:
        return "no onset"
    offsets = []
    for dt in TIMES:
        t = max((t for t in samples if t <= start + dt), default=None)
        if t is None or start + dt - t > 0.05:
            return "stale"
        change = samples[t] - samples[start]
        offsets.append(-change if dt < 0 else change)
    return Trial(person, distance, label, tuple(offsets))


def forecast(trials, index, threshold):
    # Leave each driver out. Baseline knows the designed distance even before onset.
    total, yes, own, own_yes = (Counter() for _ in range(4))

    def group(t):
        return (t.distance, index is not None and t.offsets[index] >= threshold)

    for t in trials:
        g = group(t)
        total[g] += 1
        yes[g] += t.accepted
        own[t.person, g] += 1
        own_yes[t.person, g] += t.accepted
    loss = []
    for t in trials:
        g = group(t)
        p = (1 + yes[g] - own_yes[t.person, g]) / (2 + total[g] - own[t.person, g])
        loss.append((p - t.accepted) ** 2)
    return round(mean(loss), 5)


def describe(trials):
    print(
        "N, drivers, accepted",
        len(trials),
        len({t.person for t in trials}),
        sum(t.accepted for t in trials),
    )
    print("distance, accepted, N, >=0.4m by window")
    for distance, accepted in product((160, 220), (0, 1)):
        rows = [t for t in trials if t.distance == distance and t.accepted == accepted]
        print(
            distance,
            accepted,
            len(rows),
            [sum(t.offsets[i] >= 0.4 for t in rows) for i in range(len(TIMES))],
        )
    print("Brier distance only", forecast(trials, None, 0))
    for cutoff in (0.2, 0.4, 0.8):
        print(
            "pre-onset",
            cutoff,
            Counter(t.accepted for t in trials if t.offsets[0] >= cutoff),
        )
        print(
            "Brier",
            cutoff,
            TIMES,
            [forecast(trials, i, cutoff) for i in range(len(TIMES))],
        )


def overtaking(path):
    verify(path, OVERTAKE)
    with ZipFile(path) as z:
        names = {}
        for name in z.namelist():
            m = re.fullmatch(
                r"processed/participant_(\d+)_trial_(\d+)\.(\d+)_condition_tta_[\d.]+_condition_distance_(\d+)\.csv",
                name,
            )
            if m:
                key = tuple(map(int, m.groups()))
                if key in names:
                    raise ValueError(key)
                names[key] = name
        stat = decisions(z, "stat")
        all_rows = decisions(z, "tta")
        print(
            "raw files, measures_stat, measures_tta",
            len(names),
            len(stat),
            Counter(all_rows.values()),
        )
        codes = {"Accepted gap": 1, "Rejected gap": 0}
        labels = {k: codes[v] for k, v in all_rows.items() if v in codes}
        if any(labels[k] != int(v) for k, v in stat.items()):
            raise ValueError("Conflicting decisions")
        data = {k: sample(z, names[k], k, v) for k, v in labels.items()}
    for cohort in (stat, labels):
        print(
            "input N, exclusions",
            len(cohort),
            Counter(data[k] for k in cohort if isinstance(data[k], str)),
        )
        describe([data[k] for k in cohort if isinstance(data[k], Trial)])


def extent(plan):
    _, shift, back = plan
    half = 0
    for i in range(2001):
        _, y, c, b = vision.pose(i / 100, shift, back)
        half = max(half, *(abs(y + length * b) + 0.9 * c for length in (-1, 3.5)))
    return half


def evaluate(plan, depth, corner, delay, hz=10):
    drop, shift, back = plan
    for i in range(8 * hz + 1):
        t = i / hz
        x, y, c, b = vision.pose(vision.motion(t, drop)[0], shift, back)
        eye = x + 1.5 * c, y + 1.5 * b
        if vision.visible(eye, (0, -depth), corner):
            x, _, c, b = vision.pose(vision.stop_at(t + delay, drop), shift, back)
            return t, -(x + 3.5 * c + 0.9 * abs(b))
    raise ValueError("No view within horizon")


def interventions(plans, widths):
    # Fixed physical clearance, independent changes to information, proposals or cost.
    actions = ("slow", "small_slow")
    results = {n: evaluate(plans[n], 6, 4.5, 0.5) for n in actions}
    print("paired plans", results)

    def choose(clearance, propose, cost):
        options = actions if propose else actions[:1]
        scores = {
            n: t + (cost if n == "small_slow" else 0)
            for n in options
            for t, m in (results[n],)
            if widths[n] <= clearance and m >= 2
        }
        return min(scores, key=scores.get)

    for clearance, propose, cost in (
        (1.25, True, 0.1),
        (1.60, False, 0.1),
        (1.60, True, 0.3),
    ):
        print(
            "baseline, restore clearance cue, add proposal, reduce cost",
            choose(clearance, propose, cost),
            choose(1.60, propose, cost),
            choose(clearance, True, cost),
            choose(clearance, propose, 0.1),
        )


def compare(hz, plans, widths):
    base = tuple(vision.PLANS)
    counts = Counter()
    extra = Counter()
    for depth, corner, delay in product((4, 5, 6), (3.5, 4.5, 5.5), (0.3, 0.5, 0.7)):
        results = {n: evaluate(p, depth, corner, delay, hz) for n, p in plans.items()}
        for width, margin in product((1.60, 1.85), (0, 1, 2)):
            valid = {
                n: t
                for n, (t, m) in results.items()
                if widths[n] <= width and m >= margin
            }
            best = min((valid[n] for n in base if n in valid), default=None)
            if not valid:
                outcome = "none"
            elif best is None:
                outcome = "new"
            elif min(valid.values()) < best:
                outcome = "earlier"
            else:
                outcome = "same"
            extra[width, outcome] += 1
            if best is None:
                counts["empty"] += 1
                continue
            counts["possible"] += 1
            for order in permutations(base):
                first = next(valid[n] for n in order if n in valid)
                counts["first", "equal" if first == best else "later"] += 1
                for k in (1, 2, 3, 5):
                    chosen = min(
                        (valid[n] for n in order[:k] if n in valid), default=None
                    )
                    result = (
                        "miss"
                        if chosen is None
                        else ("equal" if chosen == best else "later")
                    )
                    counts[k, result] += 1
    print(hz, "Hz search", counts)
    print("adding 0.35 m", extra)


def search():
    plans = {
        name: (drop, shift, name == "return")
        for name, (drop, shift) in vision.PLANS.items()
    }
    plans.update(small=(0, 0.35, False), small_slow=(2.5, 0.35, False))
    widths = {name: extent(p) for name, p in plans.items()}
    print("max swept extent", widths)
    interventions(plans, widths)
    for hz in (10, 50):
        compare(hz, plans, widths)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--recall", type=Path, help="OSF sker5 xlsx")
    parser.add_argument("--overtaking", type=Path, help="OSF c9v8q zip")
    args = parser.parse_args()
    search()
    if args.recall:
        recall(args.recall)
    if args.overtaking:
        overtaking(args.overtaking)


if __name__ == "__main__":
    main()
