"""Regenerate lane-change events with the eclipse-sumo 1.24.0 wheel."""

import csv
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path

import sumo

HERE = Path(__file__).resolve().parent
BIN = Path(sumo.__file__).parent / "bin"


def simulate(work, length, action, dt, head_start, tail=0):
    def run(tool, *args):
        return subprocess.check_output(
            [BIN / (tool + ".exe"), *args], cwd=work, text=True
        )

    if "Version 1.24.0" not in run("sumo", "--version").splitlines()[0]:
        raise RuntimeError("Expected SUMO 1.24.0")
    parallel = action == "parallel"
    offset = action == "offset"
    merge = action == "merge" or parallel or offset
    split = length - tail
    node = f'<node id="s" x="{split}" y="0"/>' if tail else ""
    edge = f'<edge id="t" from="s" to="b" speed="10" length="{tail}" numLanes="2"/>' if tail else ""
    last = "t" if tail else "e"
    route = "e t f" if tail else "e f" if merge else "e"
    (work / "nodes.xml").write_text(f"""<nodes>
<node id="a" x="0" y="0"/>{node}<node id="b" x="{length}" y="0"/>
<node id="c" x="{length + 600}" y="0"/></nodes>""")
    (work / "edges.xml").write_text(f"""<edges>
<edge id="e" from="a" to="{'s' if tail else 'b'}" speed="10" length="{split}" numLanes="2"/>{edge}
<edge id="f" from="b" to="c" speed="10"/></edges>""")
    (work / "connections.xml").write_text(f"""<connections>
<connection from="{last}" to="f" fromLane="1" toLane="0"/></connections>""")
    run("netconvert", "-n", "nodes.xml", "-e", "edges.xml", "-x",
        "connections.xml", "-o", "road.net.xml")
    front = ('<vehicle id="front" route="r" type="car" depart="0" '
             'departLane="1" departPos="45" departSpeed="10"/>') if parallel else ""
    rear = ('<vehicle id="rear" route="r" type="car" depart="0" '
            'departLane="1" departPos="15" departSpeed="10"/>') if head_start or parallel else ""
    (work / "cars.rou.xml").write_text(f"""<routes>
<vType id="car" length="4.4" sigma="0" speedFactor="1" speedDev="0" maxSpeed="10"
 laneChangeModel="LC2013" carFollowModel="Krauss" tau="1" decel="4.5"
 accel="2.4" emergencyDecel="11.25" minGap="2.5"/>
<route id="r" edges="{route}"/>
{front}
<vehicle id="ego" route="r" type="car" depart="0" departPos="{15 + head_start}"
 departLane="{0 if merge else 1}" departSpeed="10"/>
{rear}
</routes>""")
    run("sumo", "-n", "road.net.xml", "-r", "cars.rou.xml",
        "--step-method.ballistic", "true", "--step-length", str(dt),
        "--end", "20" if parallel or offset else "14", "--lanechange-output", "changes.xml", "--fcd-output",
        "trace.xml", "--precision", "12", "--no-step-log")
    event = next(c for c in ET.parse(work / "changes.xml").iter("change")
                 if c.get("id") == "ego")
    trace = ET.parse(work / "trace.xml")
    if parallel or offset:
        cars = trace.findall("timestep")[-1].findall("vehicle")
        expected = ("ego", "rear", "front") if parallel else ("ego", "rear")
        if len(cars) != len(expected) or any(c.get("lane") != "f_0" for c in cars):
            raise RuntimeError("Expected all cars downstream")
        order = sorted(cars, key=lambda c: float(c.get("x")), reverse=True)
        minimum = [min(float(c.get("speed")) for c in trace.iter("vehicle") if c.get("id") == car)
                   for car in expected]
        return event.get("time"), event.get("pos"), *minimum, ">".join(c.get("id") for c in order)
    minimum = min((float(c.get("speed")) for c in trace.iter("vehicle")
                   if c.get("id") == "rear"), default=10)
    return event.get("reason"), event.get("time"), event.get("pos"), minimum


def write_rows(name, headers, rows):
    with (HERE / name).open("w", newline="") as output:
        writer = csv.writer(output, lineterminator="\n")
        writer.writerow(headers.split())
        writer.writerows(rows)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=HERE.parents[3] / ".cache") as tmp:
        work = Path(tmp)
        steps = (0.1, 0.5)
        events = "dt head_start reason time station minimum_rear_speed"
        requests = [
            (1200, "right", 0), (450, "right", 0), (120, "merge", 0),
            (300, "merge", 0), (120, "merge", 12), (120, "merge", 16),
        ]
        write_rows("lane_changes.csv", "length action " + events, [
            (length, action, dt, head, *simulate(work, length, action, dt, head))
            for length, action, head in requests for dt in steps
        ])
        splits = [(120, 20, 0), (300, 30, 0), (120, 20, 12), (120, 20, 16)]
        write_rows("split_merges.csv", "length tail " + events, [
            (length, tail, dt, head, *simulate(work, length, "merge", dt, head, tail))
            for length, tail, head in splits for dt in steps
        ])
        metrics = "dt time station minimum_ego_speed minimum_rear_speed"
        write_rows("parallel_merges.csv", f"length {metrics} minimum_front_speed order", [
            (length, dt, *simulate(work, length, "parallel", dt, 0))
            for length in (120, 150) for dt in steps
        ])
        write_rows("offset_merges.csv", f"head_start {metrics} order", [
            (head, dt, *simulate(work, 120, "offset", dt, head))
            for head in (1, 3, 5, 7, 10) for dt in steps
        ])
