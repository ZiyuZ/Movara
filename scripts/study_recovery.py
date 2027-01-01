"""Isolated crossing experiments. No Movara simulation or human calibration.

See docs/zh/core/agents/decision-recovery.md. Distances are in metres, clocks
are integer milliseconds, and the opposing motion is a controlled intervention.
"""

from dataclasses import dataclass, replace
from functools import lru_cache
from itertools import product
from math import isclose
from statistics import mean
from typing import NamedTuple

import study_reciprocal as base


@dataclass(frozen=True)
class Actor:
    name: str
    body: base.Body
    speed: float
    ramp: int = 0
    step: int = 0
    phase: int = 0
    support: int = 0

    def ready(self, time):
        if not self.step:
            return time
        return time + (self.phase - time) % self.step


WALK = Actor("walk", base.walk, 1.4, step=400)
BIKE = Actor("bike", base.bike, 4.0, ramp=200, support=500)
CAR = Actor("car", base.car, 6.0, ramp=300)


class State(NamedTuple):
    s: float
    v: float
    a: float


def integrate(state, command, who, dt):
    s, v, a = state
    if who.ramp:
        delta = who.body.down * dt * 1000 / who.ramp
        end = max(a - delta, min(a + delta, command))
        accel = (a + end) / 2
    else:
        end = accel = command
    speed = max(0.0, min(1.15 * who.speed, v + dt * accel))
    if speed == 0 or speed == 1.15 * who.speed:
        end = 0.0
    return State(s + (v + speed) * dt / 2, speed, end)


class Plan(NamedTuple):
    initial: float
    revisions: tuple[tuple[int, float], ...] = ()

    def revise(self, due, command):
        return Plan(self.initial, (*self.revisions, (due, command)))

    def command(self, who, k):
        if k < who.phase:
            return 0.0
        for due, command in reversed(self.revisions):
            if k >= due:
                return command
        return self.initial


class Experiment:
    def __init__(self, resolution):
        self.ms = resolution
        self.dt = resolution / 1000
        self.reserve = lru_cache(maxsize=1024)(self._reserve)
        self.clear = lru_cache(maxsize=4096)(self._clear)
        self.stop = lru_cache(maxsize=2048)(self._stop)
        self.prefix = lru_cache(maxsize=2048)(self._prefix)

    def _prefix(self, who, time, first):
        state = State(0.0, who.speed, 0.0)
        for k in range(0, who.ready(time), self.ms):
            state = integrate(state, first.command(who, k), who, self.dt)
        return state

    def _stop(self, who, time, first):
        state = self.prefix(who, time, first)
        for _ in range(5000 // self.ms):
            if state.v == 0:
                return state.s
            state = integrate(state, -who.body.down, who, self.dt)
        raise AssertionError("did not stop")

    def _clear(self, who, time, first, exit_distance):
        # Earliest clearance for this prefix. On a complete bicycle stop, the
        # request to start includes time for support and re-engagement.
        state = State(0.0, who.speed, 0.0)
        switch = who.ready(time)
        restart = None
        for k in range(0, 15000, self.ms):
            request = first.command(who, k)
            if k >= switch:
                if state.v == 0 and restart is None:
                    restart = k + who.support
                request = 0.0 if restart is not None and k < restart else who.body.up
            nxt = integrate(state, request, who, self.dt)
            if nxt.s >= exit_distance:
                return k / 1000 + self.dt * (exit_distance - state.s) / (
                    nxt.s - state.s
                )
            state = nxt
        raise AssertionError("did not clear")

    def late(self, who, time, first, entry, end):
        # A braking trajectory can also enter *after* the other has gone.
        state = State(0.0, who.speed, 0.0)
        for k in range(0, int(end * 1000) + 1, self.ms):
            request = first.command(who, k) if k < who.ready(time) else -who.body.down
            nxt = integrate(state, request, who, self.dt)
            if nxt.s >= entry:
                return k / 1000 + self.dt * (entry - state.s) / (nxt.s - state.s) > end
            state = nxt
        return True

    def _reserve(self, who, time, room, prior=None, due=None):
        def distance(command):
            candidate = Plan(command) if prior is None else prior.revise(due, command)
            return self.stop(who, time, candidate)

        # Largest approach acceleration at or below zero retaining the option
        # of stopping just outside the crossing after the expected observation.
        if distance(0.0) <= room:
            return 0.0
        lo, hi = -who.body.down, 0.0
        if distance(lo) > room:
            return lo
        for _ in range(20):
            mid = (lo + hi) / 2
            if distance(mid) <= room:
                lo = mid
            else:
                hi = mid
        return lo


def scenarios(who):
    for d, e in product(range(8, 21, 2), range(8)):
        if who.name == "car":
            yield d, 2 + e * 0.5, WALK
        else:
            yield (1.5 + e * 0.5) * who.speed / 1.4, d, CAR


@dataclass(frozen=True)
class Outcome:
    stop: bool
    clear: bool
    delay: float
    halted: bool
    margin: float
    headway: float
    first: Plan
    late: bool


def plan(exp, who, scenario, expected, mode):
    # No realized observation time or future trajectory is available here.
    d, e, other = scenario
    width = (who.body.length + other.body.width) / 2
    cross = (other.body.length + who.body.width) / 2
    # Use the quickest plausible arrival based on the last known approach.
    limit = 9.0 if other.name == "car" else 1.61
    arrival = base.eta(e - cross, other.speed, limit, other.body.up)
    lag = 100 * (who.body.delay + 1)
    forecast = lag + expected
    if mode == "hold":
        first = Plan(0.0)
    elif mode == "ease":
        first = Plan(-0.6)
    elif mode == "brake":
        first = Plan(-who.body.down)
    elif mode in ("reserve", "review", "replan", "rolling", "dual"):
        command = exp.reserve(who, forecast, d - width - 0.05)
        first = Plan(command)
        if mode == "review":
            # A missed expected observation triggers another request only
            # after its due time. A real observation takes precedence.
            first = first.revise(who.ready(forecast), -who.body.down)
        if mode in ("replan", "rolling"):
            # Precompute the path while reports are missing. Evaluating a
            # report supersedes every pending revision from that point on.
            for offset in (0,) if mode == "replan" else (0, 600, 1200):
                due = who.ready(forecast + offset)
                revised = exp.reserve(
                    who, forecast + offset + 600, d - width - 0.05, first, due
                )
                first = first.revise(due, revised)
        if (
            mode == "dual"
            and exp.stop(who, forecast, first) >= d - width
            and exp.clear(who, forecast, Plan(0.0), d + width) + 0.2 < arrival
        ):
            # Test a different prefix when even immediate braking is too late.
            first = Plan(0.0)
    else:
        raise ValueError(mode)
    return first


def evaluate(exp, who, scenario, hidden, expected, mode, perceived=None):
    first = plan(exp, perceived or who, scenario, expected, mode)
    d, e, other = scenario
    width = (who.body.length + other.body.width) / 2
    cross = (other.body.length + who.body.width) / 2
    # One intervention stops short, the other reaccelerates.
    assert e - other.speed**2 / (2 * other.body.down) > cross
    limit = 9.0 if other.name == "car" else 1.61
    arrival = base.eta(e - cross, other.speed, limit, other.body.up)
    time = 100 * (who.body.delay + 1) + hidden
    margin = d - width - exp.stop(who, time, first)
    finish = exp.clear(who, time, first, d + width)
    headway = arrival - finish
    lost = finish - exp.clear(who, time, Plan(0.0), d + width)
    departed = base.eta(e + cross, other.speed, limit, other.body.up)
    late = margin <= 0 and exp.late(who, time, first, d - width, departed)
    return Outcome(
        margin > 0,
        headway > 0,
        lost,
        exp.prefix(who, time, first).v == 0,
        margin,
        headway,
        first,
        late,
    )


def report(out):
    return (
        sum(x.stop for x in out),
        sum(x.clear for x in out),
        sum(x.late for x in out),
        sum(not (x.stop or x.clear or x.late) for x in out),
        sum(x.halted for x in out),
        round(mean(x.delay for x in out), 3),
    )


def sweep(exp, who, hidden, expected, mode):
    return [evaluate(exp, who, s, hidden, expected, mode) for s in scenarios(who)]


def matrix(exp):
    results = {}
    for who in (WALK, BIKE, CAR):
        for hidden in (0, 100, 600, 1400):
            schedules = {
                "hold": (hidden,),
                "ease": (hidden,),
                "reserve": sorted({0, 600, hidden}),
                "brake": (hidden,),
                "review": (0,),
                "replan": (0,),
                "rolling": (0,),
                "dual": (hidden,),
            }
            for mode, forecasts in schedules.items():
                for expected in forecasts:
                    out = sweep(exp, who, hidden, expected, mode)
                    # No command can change the result before it takes effect.
                    same = None
                    if not hidden and mode in ("review", "replan", "rolling"):
                        same = "reserve"
                    elif hidden <= 600 and mode == "rolling":
                        same = "replan"
                    if same:
                        ref = results[who.name, hidden, 0, same]
                        assert [
                            replace(x, first=y.first) for x, y in zip(out, ref)
                        ] == ref
                    results[who.name, hidden, expected, mode] = out
    return results


def check(exp):
    for who in (WALK, BIKE, CAR):
        v, b, r = who.speed, who.body.down, who.ramp / 1000
        for time in (300, 400, 900, 1000):
            # Constant speed, linear pressure buildup, then full braking.
            distance = (
                v * (who.ready(time) / 1000 + r)
                - b * r**2 / 6
                + (v - b * r / 2) ** 2 / (2 * b)
            )
            assert isclose(exp.stop(who, time, Plan(0.0)), distance, abs_tol=0.0001)
            for d, _, other in scenarios(who):
                room = d - (who.body.length + other.body.width) / 2 - 0.05
                a = exp.reserve(who, time, room)
                if -b < a < 0:
                    assert 0 <= room - exp.stop(who, time, Plan(a)) < 0.00001
    # Delay entry until after a known departure even if stopping short fails.
    assert exp.late(WALK, 900, Plan(0), 1.4, 0.99)
    assert not exp.late(WALK, 900, Plan(0), 1.4, 1.01)


def main():
    exp = Experiment(10)
    rows = matrix(exp)
    fine = Experiment(5)
    refined = matrix(fine)
    check(exp)
    check(fine)
    print("actor missing forecast plan stop clear late neither halted delay")
    change = []
    for key, group in rows.items():
        print(*key, *report(group))
        for x, y in zip(group, refined[key]):
            change.append(
                (
                    x.stop != y.stop
                    or x.clear != y.clear
                    or x.late != y.late
                    or x.halted != y.halted,
                    abs(x.margin - y.margin),
                    abs(x.headway - y.headway),
                )
            )
    print(
        "refinement",
        len(change),
        sum(x[0] for x in change),
        max(x[1] for x in change),
        max(x[2] for x in change),
    )
    for who in (WALK, BIKE, CAR):
        simple = replace(who, ramp=0, step=0)
        for hidden in (0, 600):
            biased = [
                evaluate(exp, who, s, hidden, hidden, "reserve", simple)
                for s in scenarios(who)
            ]
            print("instant", who.name, hidden, report(biased))
    for phase in range(0, 400, 100):
        who = replace(WALK, phase=phase)
        for mode in ("hold", "ease", "reserve", "brake"):
            example = evaluate(exp, who, (2.5, 16, CAR), 600, 600, mode)
            print(
                "phase",
                phase,
                mode,
                report(sweep(exp, who, 600, 600, mode)),
                round(example.margin, 4),
                round(example.first.initial, 4),
            )
    for mode in ("hold", "ease", "reserve", "dual"):
        print("near", mode, evaluate(exp, WALK, (1.5, 20, CAR), 600, 600, mode))
    for support in (0, 500):
        bike = replace(BIKE, support=support)
        for mode in ("reserve", "brake"):
            print("support", support, mode, report(sweep(exp, bike, 1400, 1400, mode)))


if __name__ == "__main__":
    main()
