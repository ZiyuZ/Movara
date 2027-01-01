"""Isolated decision-boundary experiment, not a Movara controller.

Run from the repository root with Python 3.11+. See decision-lifecycle.md.
"""

import argparse
import json
import subprocess
import sys
from contextlib import contextmanager
from pathlib import Path

import study_active_vision as geometry
from study_action_options import extent

DT = 0.1
END = 56
WIDTHS = {"keep": 0.9, "side": extent((0, 0.65, False))}


def encode(x):
    return json.dumps(x, allow_nan=False, sort_keys=True, separators=(",", ":"))


def initial(actor=1, **changes):
    return {
        "actor": actor,
        "tick": 0,
        "version": 0,
        "generation": 0,
        "model": "A",
        "private": False,
        "motion": [0.0, 5.0, 0.0],
        "path": None,
        "queue": [],
        "history": [],
        "config": {
            "delay": 4,
            "side_cost": 0,
            "width": 1.85,
            "propose": True,
            "target": True,
            "switch": None,
            "takeover": None,
        }
        | changes,
    }


def eye_time(path):
    # Hypothetical sight line to a known location. No target trajectory here.
    return next(
        k
        for k in range(41)
        if geometry.visible(geometry.eye(k * 0.5, path), (0, -6), 4.5)
    )


def decide(view):
    """A and B differ only in the number of fixes required to estimate speed."""
    s, v, _ = view["motion"]
    path = view["path"]
    proposals = {}
    if path is None:
        for name in ["keep", "side"] if view["propose"] else ["keep"]:
            proposals[name] = eye_time(name) if WIDTHS[name] <= view["width"] else None
        path = min(
            (n for n, t in proposals.items() if t is not None),
            key=lambda n: proposals[n] + (view["side_cost"] if n == "side" else 0),
        )
    n = {"A": 2, "B": 3}[view["model"]]
    fixes = view["history"][-n:]
    stopping = view["private"]
    prediction = None
    reason = "continue_stop" if stopping else "insufficient_fixes"
    if not stopping and len(fixes) == n and v > 0:
        first, last = fixes[0], fixes[-1]
        vy = (last["y"] - first["y"]) / ((last["sample"] - first["sample"]) * DT)
        if vy > 0:
            crossing = last["sample"] * DT - last["y"] / vy
            now = view["tick"] * DT
            window = [now + (line - s) / v for line in (20, 24.5)]
            prediction = [crossing, *window]
            stopping = window[0] <= crossing <= window[1]
        reason = "overlap" if stopping else "no_overlap"
    return {
        "path": path,
        "proposals": proposals,
        "prediction": prediction,
        "brake": stopping,
        "private": stopping,
        "reason": reason,
    }


def local(request):
    return {"key": request["key"], "answer": decide(request["view"])}


@contextmanager
def external():
    # The child owns no mutable authoritative state. Changes return as proposals.
    with subprocess.Popen(
        [sys.executable, __file__, "--worker"],
        text=True,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    ) as proc:

        def request(row):
            proc.stdin.write(encode(row) + "\n")
            proc.stdin.flush()
            line = proc.stdout.readline()
            if not line:
                raise RuntimeError("provider stopped")
            return json.loads(line)

        try:
            yield request
        finally:
            proc.stdin.close()
            proc.wait(timeout=5)


def observe(state, path):
    k = state["tick"]
    cfg = state["config"]
    s = state["motion"][0]
    point = (0, -6 + 4 * (k * DT - 2.7))
    if cfg["target"] and geometry.visible(geometry.eye(s, path), point, 4.5):
        return {"sample": k, "due": k + cfg["delay"], "y": point[1]}
    return None


def advance(motion, brake):
    # Linear buildup to 4 m/s² in 0.3 s. No release in the tested scenarios.
    s, v, b = motion
    if b and not brake:
        raise ValueError("release outside experiment")
    end = min(4.0, b + 4 / 3) if brake else 0.0
    jerk = (end - b) / DT
    delta = (end + b) * DT / 2
    if v < delta:
        if jerk:
            raise ValueError("stop during buildup outside experiment")
        return [s + v * v / (2 * b), 0.0, end]
    return [s + v * DT - b * DT**2 / 2 - jerk * DT**3 / 6, v - delta, end]


def accept(key, reply):
    if not reply or reply["key"] != key:
        raise ValueError("missing or stale response")
    answer = reply["answer"]
    if type(answer["brake"]) is not bool or type(answer["private"]) is not bool:
        raise ValueError("invalid provider output")
    return answer


def step(state, provider=local, session="main", trace=None):
    """Build a new boundary without mutating the last committed state."""
    k = state["tick"]
    cfg = state["config"]
    model, gen = state["model"], state["generation"]
    if cfg["switch"] and k == cfg["switch"][0]:
        model = cfg["switch"][1]
        if model not in ("A", "B"):
            raise ValueError("unsupported migration")
        gen += 1
    # Both paths have identical initial pose. Switches keep the sensor contract.
    fix = observe(state, state["path"] or "keep")
    pending = state["queue"] + ([fix] if fix else [])
    delivered = [f for f in pending if f["due"] == k]
    # A shorter delay for new samples can make an older fix arrive last.
    history = sorted(state["history"] + delivered, key=lambda f: f["sample"])[-3:]
    view = {
        "tick": k,
        "model": model,
        "path": state["path"],
        "motion": state["motion"],
        "private": state["private"],
        "history": history,
        "width": cfg["width"],
        "propose": cfg["propose"],
        "side_cost": cfg["side_cost"],
    }
    key = {
        "session": session,
        "actor": state["actor"],
        "generation": gen,
        "tick": k,
        "version": state["version"],
    }
    request = {"key": key, "view": view}
    answer = accept(key, provider(json.loads(encode(request))))
    if answer["path"] not in WIDTHS or (
        state["path"] and answer["path"] != state["path"]
    ):
        raise ValueError("invalid path continuation")
    override = cfg["takeover"]
    manual = bool(override and override[0] <= k < override[1])
    applied = False if manual else answer["brake"]
    motion = advance(state["motion"], applied)
    committed = state | {
        "tick": k + 1,
        "version": state["version"] + 1,
        "model": model,
        "generation": gen,
        "private": answer["private"],
        "path": answer["path"],
        "queue": [f for f in pending if f["due"] > k],
        "history": history,
        "motion": motion,
    }
    if trace is not None:
        trace.append(
            {
                "request": request,
                "answer": answer,
                "manual": manual,
                "applied": applied,
                "after": motion,
                "sampled": fix,
                "delivered": delivered,
            }
        )
    return committed


def run(state, provider=local, session="main", trace=None):
    states = [state]
    while state["tick"] < END:
        state = step(state, provider, session, trace)
        states.append(state)
    return states


def check(condition, message):
    if not condition:
        raise AssertionError(message)


def margin(state):
    return -geometry.front(state["motion"][0], state["path"])


def first(rows, condition):
    return next((r["request"]["view"]["tick"] for r in rows if condition(r)), None)


def summary(rows, last):
    return [
        last["path"],
        first(rows, lambda r: r["sampled"]),
        first(rows, lambda r: r["delivered"]),
        first(rows, lambda r: r["answer"]["brake"]),
        first(rows, lambda r: r["applied"]),
        first(rows, lambda r: r["after"][1] == 0) + 1,
        round(margin(last), 5),
    ]


def compare():
    examples = {
        "base": {},
        "no_side": {"propose": False},
        "narrow": {"width": 1.60},
        "cost": {"side_cost": 3},
        "early": {"delay": 3},
        "late": {"delay": 5},
        "switch_moving": {"switch": [10, "A"]},
        "switch_pending": {"switch": [31, "A"]},
        "switch_braking": {"switch": [33, "A"]},
        "confirm": {"switch": [31, "B"]},
        "takeover": {"switch": [32, "B"], "takeover": [32, 34]},
        "handover": {"switch": [32, "A"], "takeover": [32, 33]},
    }
    cases = {}
    for name, opts in examples.items():
        trace = []
        states = run(initial(**opts), trace=trace)
        cases[name] = (states, trace)
        result = summary(trace, states[-1])
        print(name, result)
        expected = geometry.stop_at(result[4] * DT, 0)
        check(abs(expected - states[-1]["motion"][0]) < 1e-10, name)
    return cases


def path_trace(states):
    return [(s["path"], s["motion"]) for s in states]


def validate(cases):
    states, rows = cases["base"]
    for name in ("switch_moving", "switch_pending", "switch_braking"):
        other, events = cases[name]
        check(path_trace(other) == path_trace(states), name)
        check([r["answer"] for r in events] == [r["answer"] for r in rows], name)
        check(other[-1]["generation"] == 1, name)
    for name in ("no_side", "narrow", "cost"):
        check(path_trace(cases[name][0]) == path_trace(cases["cost"][0]), name)
    check(
        len(
            {
                encode(cases[n][1][0]["answer"]["proposals"])
                for n in ("no_side", "narrow", "cost")
            }
        )
        == 3,
        "missing provenance",
    )
    for name in ("late", "confirm", "handover"):
        check(path_trace(cases[name][0]) == path_trace(cases["late"][0]), name)
    empty = []
    no_target = run(initial(target=False), trace=empty)
    check(no_target[-1]["motion"] == [28.0, 5.0, 0.0], "empty road")
    different = first(
        rows, lambda r: r["request"] != empty[r["request"]["view"]["tick"]]["request"]
    )
    check(
        different == 31 and path_trace(states[:33]) == path_trace(no_target[:33]),
        "truth leak",
    )
    check(cases["takeover"][1][34]["request"]["view"]["model"] == "B", "handover")
    print("empty vs occupied: first different request input", different)

    count = 0
    with external() as remote:
        for name, (baseline, trace) in cases.items():
            # Continuations omit diagnostics and use a new transport namespace.
            check(run(baseline[0], remote) == baseline, name)
            switch = baseline[0]["config"]["switch"]
            if switch:
                # Swap local for subprocess at the same boundary as the binding.
                def handoff(request, boundary=switch[0]):
                    fn = local if request["key"]["tick"] < boundary else remote
                    return fn(request)

                check(run(baseline[0], handoff) == baseline, ("handoff", name))
            for k, state in enumerate(baseline):
                restored = json.loads(encode(state))
                check(run(restored, session="branch") == baseline[k:], (name, k))
                count += 1
                if k in (10, 31, 32, 33, 34):
                    events = []
                    resumed = run(restored, remote, "other", events)
                    check(resumed == baseline[k:], ("external restore", name, k))
                    for event in events:
                        event["request"]["key"]["session"] = "main"
                    check(events == trace[k:], ("trace", name, k))
        # Interleave two independent copies with different actor bindings.
        pair = [initial(switch=[31, "B"]), initial(actor=2)]
        for k in range(END):
            for i in (k % 2, 1 - k % 2):
                pair[i] = step(pair[i], remote)
                ref = (cases["confirm"][0] if i == 0 else states)[k + 1]
                check(pair[i] == ref | {"actor": i + 1}, "actor isolation")
    print("checkpoint suffixes", count, "external suffixes", len(cases) * 5)

    # At tick 31 four fixes have been acquired, none yet delivered.
    mutations = [
        (31, "queue", []),
        (32, "history", []),
        (33, "motion", states[33]["motion"][:2] + [0.0]),
    ]
    for k, field, value in mutations:
        trace = []
        tail = run(states[k] | {field: value}, trace=trace)
        check(margin(tail[-1]) < 0, field)
        print("erase", field, k, round(margin(tail[-1]), 5))
    changed = states[31] | {"config": states[31]["config"] | {"delay": 6}}
    check(path_trace(run(changed)) == path_trace(states[31:]), "old fixes retimed")

    faster = states[29] | {"config": states[29]["config"] | {"delay": 1}}
    events = []
    tail = run(faster, trace=events)
    received = [f["sample"] for row in events[:4] for f in row["delivered"]]
    retained = [f["sample"] for f in tail[4]["history"]]
    check(
        received == [29, 27, 30, 28, 31] and retained == [29, 30, 31],
        "reordered observations",
    )
    print("shorten delay at 29: received through 32", received, "retained", retained)

    # No active round exists during pause. The same Tick can have a new version.
    stale = local(rows[32]["request"])
    test = states[32]
    before = encode(test)
    for change, session, reply in [
        ({}, "branch", stale),
        ({}, "reset", stale),
        ({"actor": 2}, "main", stale),
        ({"version": 33}, "main", stale),
        ({"generation": 1}, "main", stale),
        ({}, "main", local(rows[31]["request"])),
        ({}, "main", None),
        ({"config": test["config"] | {"switch": [32, "unknown"]}}, "main", stale),
    ]:
        pending = test | change
        snapshot = encode(pending)
        try:
            step(pending, lambda _, reply=reply: reply, session)
        except ValueError:
            check(encode(pending) == snapshot, "partial write")
        else:
            raise AssertionError("invalid response or switch accepted")
    check(encode(test) == before, "paused state changed")
    print("rejected 8 invalid cases without commit")
    # Model and generation can coincide even with different sensory histories.
    shadow = test | {"history": []}
    check(not step(shadow, session="fork")["private"], "fork")
    check(step(shadow, lambda _: stale)["private"], "reused session negative control")
    print("reuse parent session: wrong decision accepted in negative control")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--worker", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--trace", type=Path, help="write JSON Lines per case and step")
    args = parser.parse_args()
    if args.worker:
        for line in sys.stdin:
            print(encode(local(json.loads(line))), flush=True)
        return
    cases = compare()
    validate(cases)
    if args.trace:
        with args.trace.open("w", encoding="utf-8") as out:
            for name, (_, events) in cases.items():
                for row in events:
                    print(encode(dict(case=name, **row)), file=out)


if __name__ == "__main__":
    main()
