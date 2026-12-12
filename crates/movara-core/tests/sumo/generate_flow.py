"""Fixed demand at a lane drop. Requires eclipse-sumo 1.24.0."""

import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path

from generate_interactions import car_type, run
from generate_lanes import HERE, write_rows

# Approach length (m), through headway and first right departure (ds).
CASES = [(length, period, 10) for length in (120, 80) for period in (35, 25, 20)]
CASES += [
    (80, 20, 1),
    (80, 21, 11),
    (90, 19, 8),
    (100, 20, 10),
    (100, 22, 12),
    (110, 21, 5),
    (120, 19, 10),
    (120, 20, 17),
    (140, 20, 6),
    (150, 22, 8),
    (75, 20, 7),
    (95, 21, 14),
    (105, 19, 13),
    (115, 20, 15),
    (130, 21, 9),
    (145, 20, 12),
    (85, 19, 5),
    (96, 20, 9),
    (108, 21, 16),
    (125, 19, 12),
    (135, 20, 3),
    (155, 21, 10),
]


def record(work, length, period, offset):
    (work / "nodes.xml").write_text(f"""<nodes>
    <node id="a" x="0" y="0"/><node id="b" x="{length}" y="0"/>
    <node id="c" x="{length + 120}" y="0"/></nodes>""")
    (work / "edges.xml").write_text(f"""<edges>
    <edge id="e" from="a" to="b" speed="10" length="{length}" numLanes="2"/>
    <edge id="f" from="b" to="c" speed="10" length="120"/></edges>""")
    (work / "connections.xml").write_text("""<connections>
    <connection from="e" to="f" fromLane="1" toLane="0"/></connections>""")
    run(
        work,
        "netconvert",
        "-n",
        "nodes.xml",
        "-e",
        "edges.xml",
        "-x",
        "connections.xml",
        "--no-internal-links",
        "true",
        "-o",
        "net.xml",
    )
    # Deciseconds. Use separate lane queues and prohibit teleportation.
    trips = [
        (tick, lane)
        for lane, first, step in [(1, 0, period), (0, offset, 2 * period)]
        for tick in range(first, 900, step)
    ]
    trips.sort()
    cars = "".join(
        f'<vehicle id="{i}" route="r" type="car" depart="{tick / 10}" '
        f'departLane="{lane}" departPos="0" departSpeed="max"/>'
        for i, (tick, lane) in enumerate(trips)
    )
    (work / "cars.xml").write_text(f"""<routes>{car_type("Krauss", 2.4, 4.5, 1)}
        <route id="r" edges="e f"/>{cars}</routes>""")
    run(
        work,
        "sumo",
        "-n",
        "net.xml",
        "-r",
        "cars.xml",
        "--step-length",
        "0.1",
        "--end",
        "180",
        "--step-method.ballistic",
        "true",
        "--time-to-teleport",
        "-1",
        "--no-step-log",
        "--fcd-output",
        "trace.xml",
        "--tripinfo-output",
        "trips.xml",
        "--collision-output",
        "collisions.xml",
    )
    assert not list(ET.parse(work / "collisions.xml").iter("collision"))
    entries, passes = {}, {}
    for step in ET.parse(work / "trace.xml").iter("timestep"):
        tick = round(10 * float(step.get("time")))
        for car in step:
            i = int(car.get("id"))
            entries.setdefault(i, tick)
            if car.get("lane") == "f_0":
                passes.setdefault(i, tick)
    finishes = {
        int(t.get("id")): round(10 * float(t.get("arrival")))
        for t in ET.parse(work / "trips.xml").iter("tripinfo")
    }
    assert len(finishes) == len(trips)
    print(
        length,
        period,
        offset,
        len(trips),
        sum(t <= 900 for t in passes.values()),
        max(passes.values()),
        max(entries[i] - t for i, (t, _) in enumerate(trips)),
    )
    for i, (tick, lane) in enumerate(trips):
        yield length, period, offset, tick, lane, entries[i], passes[i], finishes[i]


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=HERE.parents[3] / ".cache") as folder:
        work = Path(folder)
        if "Version 1.24.0" not in run(work, "sumo", "--version").splitlines()[0]:
            raise RuntimeError("Expected SUMO 1.24.0")
        data = [row for case in CASES for row in record(work, *case)]
    write_rows(
        "merge_flow.csv",
        "length_m headway_ds right_offset_ds planned_ds lane entered_ds passed_ds finished_ds",
        data,
    )
