"""Regenerate lane-change events with the eclipse-sumo 1.24.0 wheel."""

import csv
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path

import sumo

HERE = Path(__file__).resolve().parent
BIN = Path(sumo.__file__).parent / "bin"


def simulate(work, length, action, dt, head_start):
    def run(tool, *args):
        return subprocess.check_output(
            [BIN / (tool + ".exe"), *args], cwd=work, text=True
        )

    if "Version 1.24.0" not in run("sumo", "--version").splitlines()[0]:
        raise RuntimeError("Expected SUMO 1.24.0")
    merge = action == "merge"
    (work / "nodes.xml").write_text(f"""<nodes>
<node id="a" x="0" y="0"/><node id="b" x="{length}" y="0"/>
<node id="c" x="{length + 600}" y="0"/></nodes>""")
    (work / "edges.xml").write_text(f"""<edges>
<edge id="e" from="a" to="b" speed="10" length="{length}" numLanes="2"/>
<edge id="f" from="b" to="c" speed="10"/></edges>""")
    (work / "connections.xml").write_text("""<connections>
<connection from="e" to="f" fromLane="1" toLane="0"/></connections>""")
    run("netconvert", "-n", "nodes.xml", "-e", "edges.xml", "-x",
        "connections.xml", "-o", "road.net.xml")
    rear = ('<vehicle id="rear" route="r" type="car" depart="0" '
            'departLane="1" departPos="15" departSpeed="10"/>') if head_start else ""
    (work / "cars.rou.xml").write_text(f"""<routes>
<vType id="car" length="4.4" sigma="0" speedFactor="1" speedDev="0" maxSpeed="10"
 laneChangeModel="LC2013" carFollowModel="Krauss" tau="1" decel="4.5"
 accel="2.4" emergencyDecel="11.25" minGap="2.5"/>
<route id="r" edges="{'e f' if merge else 'e'}"/>
<vehicle id="ego" route="r" type="car" depart="0" departPos="{15 + head_start}"
 departLane="{0 if merge else 1}" departSpeed="10"/>
{rear}
</routes>""")
    run("sumo", "-n", "road.net.xml", "-r", "cars.rou.xml",
        "--step-method.ballistic", "true", "--step-length", str(dt),
        "--end", "14", "--lanechange-output", "changes.xml", "--fcd-output",
        "trace.xml", "--precision", "12", "--no-step-log")
    event = next(c for c in ET.parse(work / "changes.xml").iter("change")
                 if c.get("id") == "ego")
    minimum = min((float(c.get("speed")) for c in ET.parse(work / "trace.xml").iter("vehicle")
                   if c.get("id") == "rear"), default=10)
    return event.get("reason"), event.get("time"), event.get("pos"), minimum


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=HERE.parents[3] / ".cache") as tmp:
        rows = []
        for length, action, head_start in [
            (1200, "right", 0), (450, "right", 0), (120, "merge", 0),
            (300, "merge", 0), (120, "merge", 12), (120, "merge", 16),
        ]:
            for dt in (0.1, 0.5):
                case = length, action, dt, head_start
                rows.append((*case, *simulate(Path(tmp), *case)))
    with (HERE / "lane_changes.csv").open("w", newline="") as output:
        writer = csv.writer(output, lineterminator="\n")
        writer.writerow(["length", "action", "dt", "head_start", "reason",
                         "time", "station", "minimum_rear_speed"])
        writer.writerows(rows)
