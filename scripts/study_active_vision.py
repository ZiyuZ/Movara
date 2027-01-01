"""Paired visibility experiments. Only measured point trajectories are replayed.

Zernetsch et al., VRU Trajectory Dataset, DOI 10.5281/zenodo.6303669
(CC BY 4.0). The intersection, observer and response are synthetic.
See docs/zh/core/agents/decision-vision.md for assumptions and interpretation.
"""

import argparse
import csv
import hashlib
import io
import json
import math
import tarfile
from bisect import bisect_left
from collections import Counter
from dataclasses import dataclass
from itertools import pairwise
from pathlib import Path
from statistics import median

SHA256 = "e97c1440a43d47cb0a5a82b4d1a3f4e51d6964cc29ec19e73e4f9a97b0912c70"
PLANS = {
    "keep": (0, 0),
    "side": (0, 0.65),
    "slow": (2.5, 0),
    "both": (2.5, 0.65),
    "return": (0, 0.65),
}
KINDS = ("pedestrians", "cyclists")


def interpolate(track, t):
    i = bisect_left(track, (t,))
    if track[i][0] == t:
        return track[i][1:]
    if not i:
        raise ValueError("Missing start")
    t0, x0, y0 = track[i - 1]
    t1, x1, y1 = track[i]
    u = (t - t0) / (t1 - t0)
    return x0 + u * (x1 - x0), y0 + u * (y1 - y0)


def transform(track):
    if not track or track[0][0] != 0 or any(a[0] >= b[0] for a, b in pairwise(track)):
        raise ValueError("Invalid time axis")
    if track[-1][0] < 4:
        return "short"
    if any(b[0] - a[0] > 0.200001 for a, b in pairwise(track) if a[0] < 4):
        return "gap"
    x, y = interpolate(track, 4)
    u, v = x - track[0][1], y - track[0][2]
    norm = math.hypot(u, v)
    if norm < 3:
        return "chord"
    # Rigid rotation and translation: the four-second chord ends at (0,0).
    points = [
        (t, ((a - x) * v - (b - y) * u) / norm, ((a - x) * u + (b - y) * v) / norm)
        for t, a, b in track
        if t < 4
    ] + [(4.0, 0.0, 0.0)]
    if any(abs(a) > 1 for _, a, _ in points):
        return "width"
    return points


def tracks(path):
    raw = path.read_bytes()
    if hashlib.sha256(raw).hexdigest() != SHA256:
        raise ValueError("Expected the original VRUT_Dataset_complete.tar.gz")
    stats = Counter()
    selected = {k: {} for k in KINDS}
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:gz") as data:
        for m in data:
            name = Path(m.name)
            if not m.isfile() or name.suffix != ".csv" or name.parent.name != "moving":
                continue
            kind = name.parts[1]
            reader = csv.reader(io.TextIOWrapper(data.extractfile(m)))
            if next(reader)[1:] != ["timestamp", "x", "y"]:
                raise ValueError(name)
            result = transform(
                [(float(t), float(x), float(y)) for _, t, x, y in reader]
            )
            if isinstance(result, str):
                stats[kind, result] += 1
            else:
                selected[kind][name.stem] = result
                stats[kind, "used"] += 1
    for kind, n in zip(KINDS, (288, 86)):
        if sum(count for (k, _), count in stats.items() if k == kind) != n:
            raise ValueError(kind)
        print(
            "tracks",
            kind,
            [(r, stats[kind, r]) for r in ("short", "gap", "chord", "width", "used")],
        )
    return selected


def motion(t, drop):
    # Displacement in road x, dx/dt and d²x/dt². Half-cosine speed transition.
    if t >= 2:
        return 10 - drop + (5 - drop) * (t - 2), 5 - drop, 0.0
    angle = math.pi * t / 2
    return (
        (5 - drop / 2) * t + drop * math.sin(angle) / math.pi,
        5 - drop * (1 - math.cos(angle)) / 2,
        -drop * math.pi * math.sin(angle) / 4,
    )


def pose(s, shift, recenter=False):
    # Rear axle, heading from path tangent. Coordinates in metres.
    returning = recenter and s > 10
    u = max(0, 2 - s / 10) if returning else min(1, s / 10)
    y = shift * u**3 * (10 - 15 * u + 6 * u * u)
    slope = shift * 3 * u * u * (1 - u) ** 2 * (-1 if returning else 1)
    c = 1 / math.hypot(1, slope)
    return s - 23.5, y, c, slope * c


def eye(s, plan):
    x, y, c, b = pose(s, PLANS[plan][1], plan == "return")
    return x + 1.5 * c, y + 1.5 * b


def front(s, plan):
    x, _, c, b = pose(s, PLANS[plan][1], plan == "return")
    return x + 3.5 * c + 0.9 * abs(b)


def visible(view, target, corner):
    # Opaque quadrant x <= -corner, y <= -2.5, target x >= -1.
    x, y = view
    a, b = target
    return x > -corner or y + (b - y) * (-corner - x) / (a - x) > -2.5


def stop_at(t, drop):
    s, v, a = motion(t, drop)
    ramp, b = 0.3, 4
    w = v + (a - b) * ramp / 2
    if w <= 0:
        raise ValueError("Stop during brake ramp")
    return s + v * ramp + (2 * a - b) * ramp**2 / 6 + w * w / (2 * b)


@dataclass(frozen=True)
class Result:
    first: float
    available: float
    margin: float


def run(track, plan, corner=4.5, hz=10, delay=0.5, phase=0.0):
    drop = PLANS[plan][0]
    first = None
    # The prefix is identical whether or not a target exists.
    for i in range(4 * hz + 1):
        time = i / hz + phase
        if time > 4:
            break
        view = eye(motion(time, drop)[0], plan)
        if visible(view, interpolate(track, time), corner):
            first = time
            break
    if first is None:
        raise ValueError("No sighting")
    response = first + delay
    return Result(first, response, -front(stop_at(response, drop), plan))


def report(samples, **params):
    for kind, group in samples.items():
        results = {
            key: [run(track, key, **params) for track in group.values()]
            for key in PLANS
        }
        for key, values in results.items():
            print(
                "plan",
                kind,
                key,
                len(values),
                round(median(r.first for r in values), 3),
                round(median(r.margin for r in values), 3),
                sum(r.margin >= 0 for r in values),
            )
        for a, b in (
            ("keep", "side"),
            ("keep", "slow"),
            ("slow", "both"),
            ("side", "both"),
            ("side", "return"),
        ):
            pairs = list(zip(results[a], results[b]))
            print(
                "change",
                kind,
                a,
                b,
                sum(x.first > y.first for x, y in pairs),
                sum(x.first < y.first for x, y in pairs),
                sum(x.margin < 0 <= y.margin for x, y in pairs),
                sum(y.margin < 0 <= x.margin for x, y in pairs),
            )


def geometry():
    for key, (drop, shift) in PLANS.items():
        edge = max(
            abs(y + length * b) + 0.9 * c
            for _, y, c, b in (
                pose(i / 100, shift, key == "return") for i in range(2001)
            )
            for length in (-1.0, 3.5)
        )
        print("outer", key, round(edge, 4))
        print("empty_approach", key, (20 - drop) / (5 - drop))
        for t in (0, 1, 2, 3):
            s = motion(t, drop)[0]
            x, y = eye(s, key)
            print(
                "view",
                key,
                t,
                round(s, 3),
                round(2.5 + 4.5 * (y + 2.5) / (-x - 4.5), 3),
                round(-front(stop_at(t + 0.5, drop), key), 3),
            )
        # Hypothetical sight points on the side road, no measured actor input.
        for depth in (4.0, 5.0, 6.0):
            t = next(
                i / 10
                for i in range(80)
                if visible(eye(motion(i / 10, drop)[0], key), (0, -depth), 4.5)
            )
            print("probe", key, depth, t, round(-front(stop_at(t + 0.5, drop), key), 3))


def displacement(t, response, drop):
    if t <= response:
        return motion(t, drop)[0]
    s, v, a = motion(response, drop)
    dt = t - response
    r = 0.3
    b = 4
    u = min(dt, r)
    s += v * u + a * u * u / 2 + (-b - a) * u**3 / (6 * r)
    v += (a - b) * r / 2
    u = max(0, min(dt - r, v / b))
    return s + v * u - b * u * u / 2


def viewer(data, path):
    """Write a standalone visual comparison for two illustrative records."""
    out = []
    for group, ident in [("cyclists", "189"), ("pedestrians", "472_21")]:
        track = data[group][ident]
        paths = []
        for key, (drop, shift) in PLANS.items():
            cases = []
            for delay in (0.3, 0.5, 0.7):
                result = run(track, key, delay=delay)
                frames = []
                for i in range(41):
                    s = displacement(i / 10, result.available, drop)
                    view = eye(s, key)
                    target = interpolate(track, i / 10)
                    x, y, c, b = pose(s, shift, key == "return")
                    frames.append(
                        [
                            round(u, 5)
                            for u in (
                                x,
                                y,
                                math.degrees(math.atan2(b, c)),
                                *view,
                                *target,
                            )
                        ]
                        + [visible(view, target, 4.5)]
                    )
                if (
                    abs(
                        front(displacement(10, result.available, drop), key)
                        + result.margin
                    )
                    > 1e-6
                ):
                    raise ValueError("Inconsistent final position")
                cases.append(
                    {
                        "first": result.first,
                        "response": round(result.available, 2),
                        "margin": round(result.margin, 4),
                        "frames": frames,
                    }
                )
            paths.append(cases)
        out.append(paths)
    template = Path(__file__).with_suffix(".html").read_text(encoding="utf-8")
    path.write_text(
        template.replace("DATA_HERE", json.dumps(out, separators=(",", ":"))),
        encoding="utf-8",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dataset", type=Path)
    parser.add_argument(
        "--viewer", type=Path, help="Write the offline comparison as an HTML file"
    )
    args = parser.parse_args()
    samples = tracks(args.dataset)
    if args.viewer:
        viewer(samples, args.viewer)
    geometry()
    for options in (
        {},
        {"hz": 20},
        {"phase": 0.05},
        {"delay": 0.3},
        {"delay": 0.7},
        {"corner": 3.5},
        {"corner": 5.5},
    ):
        print("options", options)
        report(samples, **options)
