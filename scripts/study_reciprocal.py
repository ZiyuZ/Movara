"""Independent reciprocal response experiment. See decision-reciprocal.md.

Field comparison: Kalantari et al. (2025), OSF ZBFXU, Queensway (ODbL).
No Movara controller or data downloads are invoked here.
"""

import argparse
import hashlib
import json
from bisect import bisect_left
from collections import Counter, defaultdict
from dataclasses import dataclass
from datetime import datetime
from itertools import pairwise, product
from math import inf, sqrt
from pathlib import Path
from statistics import mean, median
from zipfile import ZipFile

DT = 0.1


@dataclass(frozen=True)
class Body:
    length: float
    width: float
    up: float
    down: float
    delay: int


car = Body(4.5, 1.8, 1.8, 4, 3)
walk = Body(0.5, 0.5, 1.4, 2, 2)
bike = Body(1.8, 0.65, 1.3, 3, 3)


def eta(d, v, u, a):
    if d <= 0:
        return 0.0
    t = abs(u - v) / a
    ramp = (u + v) * t / 2
    if d < ramp:
        return 2 * d / (v + sqrt(max(0, v * v + (2 * a * d if v < u else -2 * a * d))))
    return t + (d - ramp) / u if u > 0 else inf


def window(d, v, u, body, other):
    w = (body.length + other.width) / 2
    a = body.up if u >= v else body.down
    return eta(d - w, v, u, a), eta(d + w, v, u, a)


def decide(person, state, seen, bodies, preferred):
    i = person
    body, other = bodies[i], bodies[1 - i]
    d, v = state
    x, w = seen
    t0, t1 = window(x, w, w, other, body)
    scores = []
    for f in (1.0, 0.75, 1.15, 0.5, 0.0):
        u = f * preferred
        s0, s1 = window(d, v, u, body, other)
        gap = max(t0 - s1, s0 - t1) if max(t0, s0) < 4 and min(s1, t1) > 0 else inf
        penalty = max(0.0, 0.6 - gap) ** 2
        cost = (f - 1) ** 2 + 0.1 * ((u - v) / preferred) ** 2 + 3 * penalty
        scores.append((cost, u, gap))
    return min(scores)[1]


def move(state, u, body):
    d, v = state
    nxt = max(v - body.down * DT, min(v + body.up * DT, u))
    return d - (nxt + v) * DT / 2, nxt


def run(
    start,
    bodies=(car, walk),
    pulse=None,
    replay=None,
    steps=30,
    walking_floor=0.0,
    reverse=False,
):
    free = tuple(
        max(q[1], walking_floor) if b == walk else q[1] for q, b in zip(start, bodies)
    )
    states = [start]
    for k in range(steps):
        actions = [None, None]
        for i in (1, 0) if reverse else (0, 1):
            delay = bodies[i].delay
            j = 1 - i
            n = k - delay
            x, v = states[max(0, n)][j]
            if n < 0:
                x -= v * n * DT  # constant-speed prehistory
            u = decide(i, states[k][i], (x - v * delay * DT, v), bodies, free[i])
            if pulse and i == pulse[0] and 3 <= k < 7:
                u = pulse[1] * free[i]
            actions[i] = u
        states.append(
            tuple(
                replay[1][k + 1][i]
                if replay and i == replay[0]
                else move(states[k][i], actions[i], bodies[i])
                for i in (0, 1)
            )
        )
    return states


def tracks(z, n):
    out = defaultdict(list)
    with z.open(n) as f:
        next(f)
        for line in f:
            ident, time, x, y, _, kind, est = line.strip().split(b";")
            if est != b"0":
                continue
            x, y = float(x), float(y)
            t = datetime.fromisoformat(time.decode()).timestamp()
            out[(ident, int(kind))].append((t, (x - y) / sqrt(2), (x + y) / sqrt(2)))
    return out


def at(r, t):
    i = bisect_left(r, (t,))
    if i < len(r) and abs(r[i][0] - t) < 1e-6:
        return r[i][1:3]
    if not i or i == len(r):
        return None
    a, b = r[i - 1 : i + 1]
    if b[0] - a[0] > 0.321:
        return None
    return tuple(a[j] + (b[j] - a[j]) * (t - a[0]) / (b[0] - a[0]) for j in (1, 2))


def crossing_pairs(a, stats):
    bytime = defaultdict(list)
    for (i, k), r in a.items():
        if k != 2:
            continue
        if any(b[0] <= a[0] for a, b in pairwise(r)):
            stats["bad time"] += 1
            continue
        for t in range(int(r[0][0]), int(r[-1][0]) + 1):
            bytime[t].append((i, r))
    for (_, k), p in a.items():
        if k != 0 or any(y[0] <= x[0] for x, y in pairwise(p)):
            continue
        for l, h in pairwise(p):
            if l[2] < -6.1 <= h[2] and abs(h[1] + 2.7) < 2.0 and h[0] - l[0] <= 0.321:
                break
        else:
            continue
        stats["approach"] += 1
        t = l[0] + (h[0] - l[0]) * (-6.1 - l[2]) / (h[2] - l[2])
        pairs = []
        for j, c in bytime[int(t)]:
            q = at(c, t)
            if q and abs(q[1] + 3.1) < 1.4 and 0 < -2.7 - q[0] <= 45:
                pairs.append((-2.7 - q[0], j, c))
        if not pairs:
            continue
        stats["car"] += 1
        d, j, c = min(pairs)
        samples = [(at(p, t + m / 10), at(c, t + m / 10)) for m in range(-4, 31)]
        if any(not x or not y for x, y in samples[:5]):
            continue
        stats["history"] += 1
        vp = (-6.1 - samples[0][0][1]) / 0.4
        vc = (-2.7 - d - samples[0][1][0]) / 0.4
        if not (0.5 <= vp <= 2.5 and 2 <= vc <= 20 and 0.8 <= d / vc <= 5):
            continue
        stats["speed"] += 1

        series = []
        for x, y in samples[4:]:
            if not x or not y:
                break
            series.append((-2.7 - y[0], -3.1 - x[1]))
        yield j, ((d, vc), (3.0, vp)), series


def reached(r, i):
    return any(p[i] <= 0 for p in r)


def report(name, data):
    print(
        name,
        "N",
        len(data),
        "reached, MAE, median signed distance error, mean speed change",
    )
    for i in (0, 1):
        errors = [pred[-1][i] - obs[-1][i] for _, obs, pred in data]
        changes = [
            (pred[-11][i] - pred[-1][i]) - start[i][1] for start, _, pred in data
        ]
        print(
            "car" if not i else "ped",
            sum(reached(pred, i) for _, _, pred in data),
            *(
                round(x, 3)
                for x in (mean(map(abs, errors)), median(errors), mean(changes))
            ),
        )


def field(path, viewer):
    with path.open("rb") as f:
        if (
            hashlib.file_digest(f, "sha256").hexdigest()
            != "6dd1131e1a142b2f3ab1cb2dded2513a30c078404a6f76707aa509c121b95240"
        ):
            raise ValueError("expected original Queensway zip")
    stats = Counter()
    pairs = []
    with ZipFile(path) as z:
        for n in sorted(z.namelist()):
            for j, start, obs in crossing_pairs(tracks(z, n), stats):
                pairs.append(((n, j), start, obs))
    print(stats)
    for sec in (1, 2, 3):
        m = 10 * sec
        group = [
            (key, start, obs[: m + 1]) for key, start, obs in pairs if len(obs) > m
        ]
        print("seconds", sec, "distinct vehicle tracks", len({k for k, _, _ in group}))
        report("field", [(s, r, r) for _, s, r in group])
        report(
            "constant",
            [
                (s, r, [[d - v * k * DT for d, v in s] for k in range(m + 1)])
                for _, s, r in group
            ],
        )
        plots = [{"field": r} for _, _, r in group]
        for floor in (0.0, 1.4):
            data = []
            for _, s, r in group:
                pred = run(s, steps=m, walking_floor=floor)
                data.append((s, r, [[q[0] for q in row] for row in pred]))
            for plot, (_, _, predicted) in zip(plots, data):
                plot["floor" if floor else "live"] = predicted
            report("model floor=" + str(floor), data)
            if not floor:
                unique = {}
                for (key, _, _), row in zip(group, data):
                    unique.setdefault(key, row)
                print(
                    "deduplicated reached: N, field vs model (ped)",
                    len(unique),
                    sum(reached(r, 1) for _, r, _ in unique.values()),
                    sum(reached(r, 1) for _, _, r in unique.values()),
                )
        # One participant at a time, exposed to the other's recorded motion.
        # Use a backward difference only. The other participant cannot react.
        errors = [[], []]
        passed = Counter()
        for plot, (_, s, r) in zip(plots, group):
            plot["recorded"] = [[], []]
            tape = [s]
            for k in range(1, len(r)):
                row = []
                for i in (0, 1):
                    earlier = (
                        r[k - 4][i] if k >= 4 else s[i][0] + s[i][1] * (4 - k) * DT
                    )
                    row.append((r[k][i], max(0.0, (earlier - r[k][i]) / (4 * DT))))
                tape.append(row)
            for i in (0, 1):
                simulated = run(s, replay=(1 - i, tape), steps=m)
                plot["recorded"][i] = [row[i][0] for row in simulated]
                errors[i].append(abs(simulated[-1][i][0] - r[-1][i]))
                passed[i] += int(any(row[i][0] <= 0 for row in simulated))
        print(
            "recorded partner: (reached, MAE) by car then pedestrian",
            [(passed[i], round(mean(errors[i]), 3)) for i in (0, 1)],
        )

        if viewer and sec == 3:
            template = Path(__file__).with_suffix(".html").read_text(encoding="utf-8")
            viewer.write_text(
                template.replace("__SERIES__", json.dumps(plots, allow_nan=False)),
                encoding="utf-8",
            )


def first_change(a, b, i):
    return next(
        (k for k, (x, y) in enumerate(zip(a, b)) if abs(x[i][1] - y[i][1]) > 1e-8), None
    )


def check(condition):
    if not condition:
        raise AssertionError("observation, replay or scheduling mismatch")


def first_overlap(states, bodies):
    # Axis-aligned footprints. Linear interpolation of the two sampled paths.
    widths = [(b.length + bodies[1 - i].width) / 2 for i, b in enumerate(bodies)]
    for k, (row, nxt) in enumerate(pairwise(states), 1):
        lo, hi = 0.0, 1.0
        for i, w in enumerate(widths):
            d = row[i][0]
            change = d - nxt[i][0]
            if change > 0:
                lo = max(lo, (d - w) / change)
                hi = min(hi, (d + w) / change)
            elif abs(d) > w:
                hi = -1.0
        if lo <= hi:
            return k
    return len(states)


def sensitivity(name, bodies, speeds):
    summary = Counter()
    examples = {}
    for times in product((1.6, 2.1, 2.6, 3.1, 3.6), repeat=2):
        start = tuple((v * t, v) for v, t in zip(speeds, times))
        baseline = run(start, bodies)
        check(baseline == run(start, bodies, reverse=True))
        end = first_overlap(baseline, bodies)
        summary["baseline overlap"] += end < len(baseline)
        for i in (0, 1):
            j = 1 - i
            check(run(start, bodies, replay=(j, baseline)) == baseline)
            for force in (0.0, 1.0):
                pulse = (i, force)
                live = run(start, bodies, pulse)
                frozen = run(start, bodies, pulse, (j, baseline))
                live_end = first_overlap(live, bodies)
                frozen_end = first_overlap(frozen, bodies)
                summary["intervention overlap"] += live_end < len(live)
                summary["replay overlap"] += frozen_end < len(frozen)
                # A replay cannot respond to contact. Compare the common prefix.
                stop = min(end, live_end, frozen_end)
                live, frozen = live[:stop], frozen[:stop]
                changed = first_change(live, baseline, i)
                response = first_change(live, baseline, j)
                returned = first_change(live, frozen, i)
                if changed is None:
                    check(response is None and returned is None)
                    continue
                summary[i, "moved"] += 1
                if response is not None:
                    check(response >= changed + bodies[j].delay + 1)
                    summary[i, "responded"] += 1
                if returned is not None:
                    check(
                        response is not None
                        and returned >= response + bodies[i].delay + 1
                    )
                    summary[i, "returned"] += 1
                outbound = (
                    max(abs(x[j][1] - y[j][1]) for x, y in zip(live, baseline))
                    / speeds[j]
                )
                inbound = (
                    max(abs(x[i][1] - y[i][1]) for x, y in zip(live, frozen))
                    / speeds[i]
                )
                for threshold in (0.02, 0.05, 0.1):
                    if min(outbound, inbound) >= threshold:
                        summary[i, threshold] += 1
                if min(outbound, inbound) >= 0.05 and i not in examples:
                    examples[i] = (
                        times,
                        force,
                        changed,
                        response,
                        returned,
                        round(outbound, 3),
                        round(inbound, 3),
                    )
    print(name, summary, examples)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--queensway", type=Path)
    parser.add_argument(
        "--viewer", type=Path, help="local comparison HTML (requires --queensway)"
    )
    args = parser.parse_args()
    if args.viewer and not args.queensway:
        parser.error("--viewer requires --queensway")
    if args.viewer and args.viewer.suffix.lower() != ".html":
        parser.error("expected HTML output")
    sensitivity("car-walk", (car, walk), (8.0, 1.4))
    sensitivity("bike-walk", (bike, walk), (4.0, 1.4))
    sensitivity("car-bike", (car, bike), (8.0, 4.0))
    if args.queensway:
        field(args.queensway, args.viewer)


if __name__ == "__main__":
    main()
