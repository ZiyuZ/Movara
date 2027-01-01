"""Paired motion diagnostics on the Queensway crossing examples.

Queensway observations: Kalantari et al. (2025), https://doi.org/10.17605/OSF.IO/ZBFXU.
See docs/zh/core/agents/decision-naturalness.md for limits and protocol.
"""

import argparse
import hashlib
import itertools
from collections import Counter
from math import inf
from pathlib import Path
from statistics import mean
from zipfile import ZipFile

import study_reciprocal as base

DT = base.DT
BODIES = (base.car, base.walk)
LABELS = (
    "实测投影",
    "原对照",
    "短时外推",
    "调整代价",
    "外推加调整代价",
    "改选门槛 0.02",
    "改选门槛 0.05",
    "改选门槛 0.10",
    "渐变时域",
    "逐步调速",
)
HASH = "6dd1131e1a142b2f3ab1cb2dded2513a30c078404a6f76707aa509c121b95240"


def project(distance, speed, accel, t):
    span = min(t, 0.6, speed / -accel if accel < 0 else inf)
    end = max(0.0, speed + accel * span)
    return distance - (speed + end) * span / 2 - end * (t - span), end


def predict(states, k, i, trend):
    j = 1 - i
    lag = BODIES[i].delay
    n = k - lag
    d, v = states[max(0, n)][j]
    if n < 0:
        d -= v * n * DT
    a = (v - states[max(0, n - 4)][j][1]) / (4 * DT) if trend else 0.0
    if a == 0:
        return base.window(d - v * lag * DT, v, v, BODIES[j], BODIES[i])
    d, v = project(d, v, a, lag * DT)
    half = (BODIES[j].length + BODIES[i].width) / 2
    span = 0.6 - lag * DT
    x, w = project(d, v, a, span)

    def arrival(edge):
        if d <= edge:
            return 0.0
        if x > edge:
            return span + (x - edge) / w if w > 0 else inf
        return base.eta(d - edge, v, w, abs(a))

    return arrival(half), arrival(-half)


def simulate(start, trend=False, cost=0.0, threshold=0.0, mode="base"):
    states = [start]
    previous = [None, None]
    commands = []
    for k in range(30):
        row = []
        targets = []
        for i, body in enumerate(BODIES):
            preferred = start[i][1]
            d, v = states[k][i]
            t0, t1 = predict(states, k, i, trend)
            scores = []
            for f in (1.0, 0.75, 1.15, 0.5, 0.0):
                u = f * preferred
                s0, s1 = base.window(d, v, u, body, BODIES[1 - i])
                horizon = max(t0, s0)
                weight = (
                    min(1.0, max(0.0, (5 - horizon) / 2))
                    if mode == "horizon"
                    else float(horizon < 4)
                )
                gap = max(t0 - s1, s0 - t1) if weight and min(s1, t1) > 0 else inf
                loss = (
                    (f - 1) ** 2
                    + 0.1 * ((u - v) / preferred) ** 2
                    + 3 * weight * max(0.0, 0.6 - gap) ** 2
                )
                if previous[i] is not None:
                    loss += cost * (f - previous[i]) ** 2
                scores.append((loss, u, f))
            best, u, f = min(scores)
            if threshold and previous[i] is not None:
                keep = next(opt for opt in scores if opt[2] == previous[i])
                if keep[0] <= best + threshold:
                    _, u, f = keep
            if mode == "ease":
                u = v + (u - v) * DT / 0.5
            row.append(base.move(states[k][i], u, body))
            targets.append(f)
        previous = targets
        commands.append(targets)
        states.append(tuple(row))
    if not trend and not cost and not threshold and mode == "base":
        base.check(states == base.run(start))
    return states, commands


def turns(path, i, threshold):
    # Six half-second average speeds. Skip speed changes inside the dead band.
    v = [(path[k][i] - path[k + 5][i]) / 0.5 for k in range(0, 30, 5)]
    signs = [y > x for x, y in itertools.pairwise(v) if abs(y - x) > threshold]
    return sum(x != y for x, y in itertools.pairwise(signs))


def variants(start, obs):
    paths = [obs]
    changes = []
    for options in (
        (False, 0.0, 0.0),
        (True, 0.0, 0.0),
        (False, 0.3, 0.0),
        (True, 0.3, 0.0),
        (False, 0.0, 0.02),
        (False, 0.0, 0.05),
        (False, 0.0, 0.1),
        (False, 0.0, 0.0, "horizon"),
        (False, 0.0, 0.0, "ease"),
    ):
        states, commands = simulate(start, *options)
        paths.append([[d for d, _ in row] for row in states])
        changes.append(
            [sum(x[i] != y[i] for x, y in itertools.pairwise(commands)) for i in (0, 1)]
        )
    return paths, changes


def describe(number, start, trend=False):
    states, commands = simulate(start, trend=trend)
    print(
        "case",
        number,
        "trend",
        trend,
        "time, car d/v, pedestrian d/v, target multipliers",
    )
    for k, row in enumerate(states):
        print(
            f"{k * DT:.1f}",
            *(round(x, 2) for body in row for x in body),
            commands[k] if k < len(commands) else "-",
        )


def load_data(path, cases):
    with path.open("rb") as source:
        if hashlib.file_digest(source, "sha256").hexdigest() != HASH:
            raise ValueError("expected original Queensway ZIP")
    result = []
    with ZipFile(path) as z:
        for name in sorted(z.namelist()):
            for _, start, obs in base.crossing_pairs(base.tracks(z, name), Counter()):
                if len(obs) == 31:
                    result.append(variants(start, obs))
                    if len(result) in cases:
                        describe(len(result), start)
                        describe(len(result), start, True)
    base.check(len(result) == 25)
    return result


def diagnostics(data):
    for m, label in enumerate(LABELS):
        print(label)
        for i, name in enumerate(("car", "ped")):
            rows = [paths[m] for paths, _ in data]
            mae = mean(abs(paths[m][-1][i] - paths[0][-1][i]) for paths, _ in data)
            crossed = sum(base.reached(p, i) for p in rows)
            flips = [sum(turns(p, i, h) for p in rows) for h in (0.05, 0.1, 0.2)]
            changes = sum(c[m - 1][i] for _, c in data) if m else None
            print(
                name,
                "reached",
                crossed,
                "MAE",
                round(mae, 3),
                "reversals",
                flips,
                "requests changed",
                changes,
            )


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("zip", type=Path)
    p.add_argument("--cases", type=int, nargs="+", choices=range(1, 26), default=[])
    args = p.parse_args()
    data = load_data(args.zip, args.cases)
    diagnostics(data)


if __name__ == "__main__":
    main()
