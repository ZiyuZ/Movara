"""Study heterogeneity, action revision and waiting-time selection offline.

Zgonnikov et al., https://osf.io/x3ns6/ (CC BY 4.0). Use the two published
CSVs, without simulator dependencies. See decision-motivation.md for limits.
"""

import argparse
import csv
import hashlib
from collections import Counter, defaultdict
from itertools import groupby, pairwise, product
from math import exp, log
from operator import itemgetter
from pathlib import Path
from statistics import mean, median

MEASURES = "cb7aad455a58d4cbb36b7578ffc1e183abe2b93d816210111d7cfa81b498a969"
TRACES = "20505e9b8042a74ed808ea14e72628499b670d8622301e5daf19842d8ce6b80e"


def verify(path, expected):
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
            raise ValueError(f"Unexpected OSF file: {path}")


def load(path):
    verify(path, MEASURES)
    with path.open(newline="") as stream:
        data = {}
        for r in csv.DictReader(stream):
            key = tuple(int(r[f]) for f in ("subj_id", "route", "intersection_no"))
            r["driver"], route, _ = key
            r["cell"] = (int(float(r["tta_condition"])), int(float(r["d_condition"])))
            r["go"] = int(r["decision"] == "Go")
            if key in data or int(r["session"]) != 1 + (route > 4):
                raise ValueError(key)
            data[key] = r
    if len(data) != 1878 or len({k[0] for k in data}) != 16:
        raise ValueError("Incomplete sample")
    return data


def logistic(x):
    return 1 / (1 + exp(-x))


def fit(train, person, sequence, penalty):
    """Fit driver offsets and a common lag coefficient over fixed cell logits."""
    counts = Counter((r["cell"], r["go"]) for r in train)
    base = {c: log((counts[c, 1] + 1) / (counts[c, 0] + 1)) for c, _ in counts}
    groups = defaultdict(list)
    if person:
        for r in train:
            groups[r["driver"]].append((r, 1))
    if sequence:
        groups["lag"] = [(r, r["last"]) for r in train if r["last"]]
    offsets = Counter()

    def predict(r):
        return logistic(
            base[r["cell"]] + offsets[r["driver"]] + offsets["lag"] * r["last"]
        )

    for _ in range(100):
        changes = [0.0]
        for key, values in groups.items():
            grad = -penalty * offsets[key]
            curvature = penalty
            for r, x in values:
                p = predict(r)
                grad += x * (r["go"] - p)
                curvature += x * x * p * (1 - p)
            step = grad / curvature
            offsets[key] += step
            changes.append(abs(step))
        if max(changes) < 1e-10:
            return predict, offsets["lag"]
    raise ValueError("Fit did not converge")


def choices(data, drop_collisions=False):
    rows = []
    previous = {}
    for key, r in sorted(data.items()):
        if drop_collisions and r["is_collision"] == "True":
            continue
        rows.append(dict(r, last=previous.get(key[:2], 0)))
        previous[key[:2]] = 2 * r["go"] - 1
    train = [r for r in rows if r["session"] == "1"]
    test = [r for r in rows if r["session"] == "2"]
    drivers = sorted({r["driver"] for r in rows})
    print("drop_collisions", drop_collisions, "sessions", len(train), len(test))
    for cell in sorted({r["cell"] for r in rows}):
        group = [r for r in rows if r["cell"] == cell]
        rt = [float(r["RT"]) for r in group if r["go"]]
        print("cell", *cell, len(rt), len(group), round(median(rt), 3))
    for samples in (train, test):
        counts = [
            (
                sum(r["go"] for r in samples if r["driver"] == d),
                sum(r["driver"] == d for r in samples),
            )
            for d in drivers
        ]
        ratios = [g / n for g, n in counts]
        print(
            "range",
            counts[ratios.index(min(ratios))],
            counts[ratios.index(max(ratios))],
        )
    print("predict penalty person lag lag_coef Brier driver_mean improved_vs_previous")
    for penalty in (1, 2, 4):
        last = None
        for person, lag in ((False, False), (True, False), (True, True)):
            predict, coef = fit(train, person, lag, penalty)
            errors = [(r["go"] - predict(r)) ** 2 for r in test]
            per = [
                mean(e for r, e in zip(test, errors) if r["driver"] == d)
                for d in drivers
            ]
            better = sum(a < b for a, b in zip(per, last)) if last else 0
            print(
                "predict",
                penalty,
                person,
                lag,
                round(coef, 5),
                round(mean(errors), 5),
                round(mean(per), 5),
                better,
            )
            last = per


def sustained(samples, start, column, threshold):
    onset = None
    for i in range(start, len(samples)):
        t, gas, brake, _ = samples[i]
        if (gas if column == "gas" else brake) >= threshold and (
            brake if column == "gas" else gas
        ) <= 0.05:
            if onset is None:
                onset = i
            if t - samples[onset][0] >= 0.1 - 1e-9:
                return onset, i
        else:
            onset = None
    return None


def traces(data, path):
    verify(path, TRACES)
    seen = set()
    labels = Counter()
    counts = Counter()
    actors = defaultdict(set)
    with path.open(newline="") as stream:
        rows = csv.reader(stream)
        fields = next(rows)
        keycols = itemgetter(
            *(fields.index(f) for f in ("subj_id", "route", "intersection_no"))
        )
        values = itemgetter(
            *(fields.index(f) for f in ("t", "throttle", "brake", "ego_v"))
        )
        for raw, chunk in groupby(rows, keycols):
            key = tuple(map(int, raw))
            r = data[key]
            trial = list(chunk)
            if key in seen or len({a[-1] for a in trial}) != 1:
                raise ValueError(key)
            seen.add(key)
            labels[r["decision"], r["is_collision"], trial[0][-1]] += 1
            i = int(float(r["idx_bot_spawn"]))
            k = int(float(r["idx_min_distance"]))
            t0 = float(trial[i][7])
            if abs(float(trial[k][33]) - float(r["min_distance"])) > 1e-6:
                raise ValueError("Misaligned nearest frame")
            if float(trial[k][7]) - t0 < 3:
                counts["short", r["decision"]] += 1
                continue
            samples = []
            for row in trial[i : k + 1]:
                t, g, b, v = map(float, values(row))
                if t - t0 > 3:
                    break
                samples.append((t - t0, g, b, v))
            if any(b[0] <= a[0] for a, b in pairwise(samples)):
                raise ValueError("Non-monotonic time")
            group = "collision" if r["is_collision"] == "True" else r["decision"]
            for threshold in (0.1, 0.2, 0.3):
                counts[threshold, group, "n"] += 1
                gas = sustained(samples, 0, "gas", threshold)
                if not gas or samples[gas[0]][0] > 1:
                    continue
                counts[threshold, group, "gas"] += 1
                brake = sustained(samples, gas[1] + 1, "brake", threshold)
                if not brake:
                    continue
                counts[threshold, group, "brake"] += 1
                actors[threshold, group].add(key[0])
                peak = max(s[3] for s in samples[gas[0] : brake[0] + 1])
                low = min(s[3] for s in samples[brake[0] :])
                if peak - low >= 0.5:
                    counts[threshold, group, "slowed"] += 1
                if samples[gas[0]][3] <= 0.2 and peak >= 1 and low <= 0.2:
                    counts[threshold, group, "restart_stop"] += 1
                    actors[threshold, group, "restart_stop"].add(key[0])
                if key == (129, 1, 8) and threshold == 0.2:
                    print(
                        "example",
                        key,
                        *(
                            round(x, 3)
                            for x in (
                                samples[gas[0]][0],
                                samples[brake[0]][0],
                                samples[gas[0]][3],
                                peak,
                                low,
                            )
                        ),
                    )
    if seen != set(data):
        raise ValueError("Missing traces")
    print("summary_decision collision_flag trace_go", sorted(labels.items()))
    print("short Go Stay", *(counts["short", g] for g in ("Go", "Stay")))
    print(
        "trace threshold group n gas brake slowed restart_stop brake_drivers restart_stop_drivers"
    )
    for threshold, g in product((0.1, 0.2, 0.3), ("Go", "Stay", "collision")):
        print(
            "trace",
            threshold,
            g,
            *(
                counts[threshold, g, k]
                for k in ("n", "gas", "brake", "slowed", "restart_stop")
            ),
            len(actors[threshold, g]),
            len(actors[threshold, g, "restart_stop"]),
        )


def waiting():
    # Equal weights over deterministic preference types and opportunity histories.
    for n in range(4):
        eligible = [
            limit
            for limit in (3, 4, 5)
            for history in product((3, 4, 5), repeat=n)
            if all(g < limit for g in history)
        ]
        print(
            "earlier offers",
            n,
            "accept 4",
            sum(4 >= limit for limit in eligible),
            len(eligible),
        )


def schedule_cost(slack, extra_wait, lateness):
    return extra_wait + lateness * (max(0, extra_wait - slack) - max(0, -slack))


def recovery_distance(observed_at, latency, acceleration=2.0, braking=4.0, ramp=0.2):
    """From rest. Acceleration changes linearly to -braking after the request."""
    t = observed_at + latency
    v = acceleration * t
    after = v + (acceleration - braking) * ramp / 2
    if after <= 0:
        raise ValueError("Stop falls inside ramp")
    return (
        v * t / 2
        + v * ramp
        + (2 * acceleration - braking) * ramp**2 / 6
        + after**2 / (2 * braking)
    )


def counterfactuals():
    # The preference comparison receives no information about subsequent cues.
    for slack, extra in product((10, 3, 1, -2), (2, 4)):
        cost = schedule_cost(slack, extra, 1)
        for premium in (3, 6, 9):
            print(
                "schedule",
                slack,
                extra,
                cost,
                premium,
                "start" if cost > premium else "wait",
            )
    for first, delay in product((1.0, 1.2, 1.4), (0.2, 0.4, 0.6)):
        print("recovery", first, delay, round(5 - recovery_distance(first, delay), 4))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("measures", type=Path)
    parser.add_argument("processed", type=Path)
    args = parser.parse_args()
    data = load(args.measures)
    choices(data)
    choices(data, drop_collisions=True)
    traces(data, args.processed)
    waiting()
    counterfactuals()
