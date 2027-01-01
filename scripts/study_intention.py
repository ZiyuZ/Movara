"""Independent tests of a crossing-time intention and a fallible belief.

Queensway data: Kalantari et al. (2025), OSF ZBFXU, ODbL.
See docs/zh/core/agents/decision-intention.md for definitions and limitations.
"""

import argparse
import hashlib
from collections import Counter
from dataclasses import dataclass, replace
from itertools import pairwise, product
from math import inf
from pathlib import Path
from statistics import mean
from zipfile import ZipFile

import study_reciprocal as base
from study_naturalness import HASH, turns

DT = base.DT
PAIR = (base.car, base.walk)
SPEEDS = (1.0, 0.75, 1.15, 0.5, 0.0)
FINE = tuple(k / 20 for k in range(24))


@dataclass(frozen=True)
class Policy:
    hold: float = 0.0
    trust: float = 0.0
    speeds: tuple = SPEEDS
    fade: bool = False


@dataclass(frozen=True)
class Decision:
    target: float
    until: float
    weight: float
    sample: int


def estimate(samples, k, body, other, trust):
    last, (x, w) = samples[-1]
    age = (k - last) * DT
    left = x - (body.width + other.length) / 2
    belief = 0.0
    if left > 0 and len(samples) == 7 and last - samples[0][0] == 6 and trust:
        # Compare evidence of sustained slowing with the deceleration needed
        # to stop short of the shared space, not the other actor’s true plan.
        velocities = [v for _, (_, v) in samples]
        braking = sum(b < a - 1e-8 for a, b in pairwise(velocities)) / 6
        decel = max(0.0, (velocities[0] - w) / 0.6)
        needed = w * w / (2 * left)
        if needed <= other.down:
            belief = trust * braking * min(1.0, decel / max(0.1, needed))
    return base.window(x - w * age, w, w, other, body), belief


def choose(k, state, samples, until, preferred, body, other, policy):
    d, v = state
    now = k * DT
    (t0, t1), weight = estimate(samples, k, body, other, policy.trust)
    if policy.fade:
        weight *= max(0.0, 1.0 - (k - body.delay - samples[-1][0]) / 6)
    if t1 == 0 or d <= (body.length + other.width) / 2 or until <= now:
        until = 0.0
    scores = []
    for f in policy.speeds:
        u = f * preferred
        s0, s1 = base.window(d, v, u, body, other)
        gap = max(t0 - s1, s0 - t1) if max(t0, s0) < 4 and min(s1, t1) > 0 else inf
        risk = max(0.0, 0.6 - gap) ** 2
        loss = (f - 1) ** 2 + 0.1 * ((u - v) / preferred) ** 2 + 3 * (1 - weight) * risk
        loss += policy.hold * max(0.0, until - now - s0) ** 2
        scores.append((loss, u, s0))
    _, target, entry = min(scores)
    # Remember a lower bound on entry time, never a mandatory speed.
    if (
        policy.hold
        and not until
        and target < preferred
        and t0 < 4
        and 0 < t1 <= entry
        and t1 < inf
    ):
        until = now + min(4.0, entry, t1 + 0.6)
    return Decision(target, until, weight, samples[-1][0])


def run(start, policy, bodies=PAIR, steps=30, reverse=False, vary=None):
    states = [start]
    trace = []
    until = [0.0, 0.0]
    inbox = []
    for i in range(2):
        d, v = start[1 - i]
        inbox.append(
            [
                (k, (d - k * DT * v, v))
                for k in range(-6 - bodies[i].delay, -bodies[i].delay)
            ]
        )
    for k in range(steps):
        row = [None, None]
        for i in (1, 0) if reverse else (0, 1):
            n = k - bodies[i].delay
            x, w = states[max(0, n)][1 - i]
            if n < 0:
                x -= w * n * DT
            inbox[i] = (inbox[i] + [(n, (x, w))])[-7:]
            row[i] = choose(
                k,
                states[k][i],
                inbox[i],
                until[i],
                start[i][1],
                bodies[i],
                bodies[1 - i],
                policy if vary is None or vary == i else Policy(),
            )
        trace.append(row)
        until = [a.until for a in row]
        states.append(
            tuple(base.move(states[k][i], row[i].target, bodies[i]) for i in (0, 1))
        )
    if policy == Policy():
        base.check(states == base.run(start, bodies, steps=steps))
    return states, trace


def load(path):
    with path.open("rb") as source:
        if hashlib.file_digest(source, "sha256").hexdigest() != HASH:
            raise ValueError("expected Queensway zip")
    pairs = []
    with ZipFile(path) as z:
        for name in sorted(z.namelist()):
            for _, start, obs in base.crossing_pairs(base.tracks(z, name), Counter()):
                if len(obs) == 31:
                    pairs.append((start, obs))
    base.check(len(pairs) == 25)
    return pairs


def stats(pairs, policy, cases=(), vary=None):
    values = Counter()
    errors = [[], []]
    for number, (start, obs) in enumerate(pairs, 1):
        states, trace = run(start, policy, steps=120, vary=vary)
        base.check(
            (states, trace) == run(start, policy, steps=120, reverse=True, vary=vary)
        )
        values["overlap"] += base.first_overlap(states, PAIR) < len(states)
        values["unfinished"] += any(
            states[-1][i][0] >= -(b.length + PAIR[1 - i].width) / 2
            for i, b in enumerate(PAIR)
        )
        states, trace = states[:31], trace[:30]
        path = [[p[0] for p in row] for row in states]
        for i in (0, 1):
            errors[i].append(abs(path[-1][i] - obs[-1][i]))
            values["cross", i] += base.reached(path, i)
            values["turn", i] += turns(path, i, 0.1)
            values["switch", i] += sum(
                a[i].target != b[i].target for a, b in pairwise(trace)
            )
            values["stop", i] += sum(
                a[i][1] > 0 and b[i][1] == 0 for a, b in pairwise(states)
            )
            values["creep", i] += any(
                all(0 < r[i][1] < 0.4 for r in states[t : t + 10]) for t in range(1, 22)
            )
            values["held", i] += any(
                a[i].until == b[i].until > 0 and a[i].target != b[i].target
                for a, b in pairwise(trace)
            )
        if policy.hold:
            # Remove only the previous entry-time preference at one decision.
            # Both re-evaluations see the same state and identical observations.
            for i, body in enumerate(PAIR):
                changed = False
                for k in range(1, len(trace)):
                    if not trace[k - 1][i].until:
                        continue
                    samples = []
                    for n in range(k - body.delay - 6, k - body.delay + 1):
                        d, v = states[max(0, n)][1 - i]
                        samples.append((n, (d - min(0, n) * v * DT, v)))
                    args = (start[i][1], body, PAIR[1 - i], policy)
                    normal = choose(
                        k, states[k][i], samples, trace[k - 1][i].until, *args
                    )
                    base.check(normal == trace[k][i])
                    erased = choose(k, states[k][i], samples, 0.0, *args)
                    if normal.target != erased.target:
                        changed = True
                        if number in cases:
                            print("erase", number, k, i, normal.target, erased.target)
                        break
                values["affected", i] += changed
        if number in cases:
            print(number, policy)
            for k, row in enumerate(trace):
                if k % 5 == 0 or any(
                    row[i].target != trace[k - 1][i].target
                    or row[i].until != trace[k - 1][i].until
                    for i in (0, 1)
                ):
                    print(
                        k,
                        *[
                            tuple(
                                round(v, 2)
                                for v in (states[k][i][1], a.target, a.until, a.weight)
                            )
                            for i, a in enumerate(row)
                        ],
                    )
    print(
        policy.hold,
        policy.trust,
        len(policy.speeds),
        values["overlap"],
        values["unfinished"],
        *[
            (
                [
                    values[key, i]
                    for key in (
                        "switch",
                        "turn",
                        "stop",
                        "creep",
                        "cross",
                        "held",
                        "affected",
                    )
                ],
                round(mean(errors[i]), 3),
            )
            for i in (0, 1)
        ],
    )


POLICIES = [Policy(h, t) for h, t in product((0.0, 1.0), (0.0, 0.9))]


def probe(d, e, policy, history, accelerate, hide=0, body=base.walk):
    lag = body.delay
    samples = []
    for h in range(6, -1, -1):
        t = h * DT
        b = t if history else min(t, 0.1)
        samples.append(
            (-lag - h, (d + (lag + h) * DT * 6 + b * b + 2 * b * (t - b), 6 + 2 * b))
        )
    car = (d, 6.0)
    person = (e, 1.4 if body == base.walk else 4.0)
    states = [(car, person)]
    intents = []
    until = 0.0
    for k in range(60):
        n = k - lag
        if n > -lag and (n <= 0 or n > hide):
            # Between the last braking sample and zero, the car coasts at 6 m/s.
            observation = (d - n * DT * 6, 6.0) if n < 0 else states[n][0]
            samples = (samples + [(n, observation)])[-7:]
        response = choose(
            k, states[k][1], samples, until, person[1], body, base.car, policy
        )
        intents.append(response)
        until = response.until
        states.append(
            (
                base.move(states[k][0], 9.0 if accelerate else 0.0, base.car),
                base.move(states[k][1], response.target, body),
            )
        )
    for k, act in enumerate(intents):
        n = k - lag
        base.check(act.sample == (0 if 0 < n <= hide else n))
        base.check(0 <= act.weight <= policy.trust)
    return states, intents


def compare(policy, history, hide, body):
    counts = Counter()
    bodies = (base.car, body)
    # Identical time-to-centre grid for walking and cycling.
    for d, e in product(range(8, 21, 2), (1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5, 5.0)):
        if body == base.bike:
            e *= 4 / 1.4
        slow, t = probe(d, e, policy, history, False, hide, body)
        fast, u = probe(d, e, policy, history, True, hide, body)
        boundary = 1 + hide + body.delay
        base.check(t[:boundary] == u[:boundary])
        base.check(
            all(
                a[1] == b[1] for a, b in zip(slow[: boundary + 1], fast[: boundary + 1])
            )
        )
        frozen = [(b[0], a[1]) for a, b in zip(slow, fast)]
        counts["initial"] += t[0].target >= slow[0][1][1]
        counts["slow"] += base.first_overlap(slow, bodies) < len(slow)
        fixed_hit = base.first_overlap(frozen, bodies) < len(frozen)
        live_hit = base.first_overlap(fast, bodies) < len(fast)
        counts[fixed_hit, live_hit] += 1
    print(
        "walk" if body == base.walk else "bike",
        policy.hold,
        policy.trust,
        policy.fade,
        history,
        hide,
        *[
            counts[key]
            for key in (
                "initial",
                "slow",
                (True, False),
                (True, True),
                (False, True),
                (False, False),
            )
        ],
    )


def counterfactuals():
    print(
        "body hold trust fade long_history hidden initial_free slow_overlap fixed_only both live_only neither"
    )
    for body in (base.walk, base.bike):
        for policy in [*POLICIES, replace(POLICIES[-1], fade=True)]:
            for history, hide in product((False, True), (0, 6)):
                compare(policy, history, hide, body)
    for hidden in (0, 6):
        slow, _ = probe(16.0, 2.5, POLICIES[-1], True, False, hidden)
        fast, acts = probe(16.0, 2.5, POLICIES[-1], True, True, hidden)
        replay = [(b[0], a[1]) for a, b in zip(slow, fast)]
        print(
            "example hidden, first overlap endpoint (61 = none), replay endpoint",
            hidden,
            base.first_overlap(fast, PAIR),
            base.first_overlap(replay, PAIR),
        )
        base.check(base.first_overlap(replay, PAIR) == 18)
        if hidden:
            base.check(base.first_overlap(fast, PAIR) == 18 and acts[9].sample == 7)
        else:
            base.check(
                base.first_overlap(fast, PAIR) == len(fast) and acts[3].target == 0
            )
        for k in (0, 2, 3, 4, 8, 9, 13):
            a = acts[k]
            print(
                "time, sample, distance, speed, request, belief",
                k,
                a.sample,
                *(round(x, 4) for x in (*fast[k][1], a.target, a.weight)),
            )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--queensway", type=Path)
    parser.add_argument(
        "--cases", type=int, nargs="+", default=[], choices=range(1, 26)
    )
    args = parser.parse_args()
    counterfactuals()
    if args.queensway:
        pairs = load(args.queensway)
        print(
            "hold trust speeds overlap unfinished; car and walker: switches turns stops creep reached maintained affected, MAE"
        )
        for speeds in (SPEEDS, FINE):
            for p in POLICIES:
                stats(pairs, replace(p, speeds=speeds), args.cases)
        print("only add 25%, only refine above 50%, only refine below 50%")
        for speeds in (
            SPEEDS + (0.25,),
            tuple(f for f in FINE if f == 0 or f >= 0.5),
            SPEEDS + tuple(f for f in FINE if 0 < f < 0.5),
        ):
            stats(pairs, Policy(speeds=speeds))
        for i in (0, 1):
            print("vary", ("car", "walker")[i], "only")
            for speeds in (SPEEDS + (0.25,), FINE):
                stats(pairs, Policy(speeds=speeds), args.cases, vary=i)


if __name__ == "__main__":
    main()
