"""Regenerate the longitudinal reference with the eclipse-sumo 1.24.0 wheel."""

import csv
import subprocess
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path

import sumo

HERE = Path(__file__).resolve().parent
BIN = Path(sumo.__file__).parent / "bin"


def generate(work, road):
    def run(tool, *args):
        return subprocess.check_output(
            [BIN / (tool + ".exe"), *args], cwd=work, text=True
        )

    if "Version 1.24.0" not in run("sumo", "--version").splitlines()[0]:
        raise RuntimeError("Expected SUMO 1.24.0")
    (work / "nodes.xml").write_text(
        '<nodes><node id="a" x="0" y="0"/><node id="b" x="1000" y="0"/></nodes>'
    )
    (work / "edges.xml").write_text(
        '<edges><edge id="e" from="a" to="b" speed="13"/></edges>'
    )
    run("netconvert", "-n", "nodes.xml", "-e", "edges.xml", "-o", "road.net.xml")
    for model, a, b, tau in [("Krauss", 2.4, 4.5, 1.0), ("IDM", 2, 3, 1.4)]:
        lead_b = b if road else 6
        lead_model = model if road else "Krauss"
        cruise = 10 if road else 13
        (work / "cars.rou.xml").write_text(f"""<routes>
<vType id="front" length="4.4" sigma="0" speedFactor="1" speedDev="0" maxSpeed="10"
 carFollowModel="{lead_model}" tau="{tau}" decel="{lead_b}" apparentDecel="{lead_b}"
 accel="{a}" emergencyDecel="{2.5 * lead_b}" minGap="2.5"/>
<vType id="rear" length="4.4" sigma="0" speedFactor="1" speedDev="0" maxSpeed="{cruise}"
 carFollowModel="{model}" accel="{a}" decel="{b}" emergencyDecel="{2.5 * b}" tau="{tau}" minGap="2.5"/>
<route id="r" edges="e"/>
<vehicle id="lead" route="r" type="front" depart="0" departPos="70" departSpeed="10">
 <stop lane="e_0" endPos="105" duration="30"/>
</vehicle>
<vehicle id="follow" route="r" type="rear" depart="0" departPos="40" departSpeed="10"/>
</routes>""")
        for ballistic in (True,) if road else (True, False):
            for dt in (0.1,) if road else (0.1, 0.5):
                run(
                    "sumo",
                    "-n",
                    "road.net.xml",
                    "-r",
                    "cars.rou.xml",
                    "--step-method.ballistic",
                    str(ballistic).lower(),
                    "--step-length",
                    str(dt),
                    "--end",
                    str(12 + dt),
                    "--fcd-output",
                    "trace.xml",
                    "--precision",
                    "12",
                    "--no-step-log",
                    *(["--insertion-checks", "none"] if road else []),
                )
                for step in ET.parse(work / "trace.xml").iter("timestep"):
                    cars = {car.get("id"): car for car in step}
                    yield (
                        model,
                        "ballistic" if ballistic else "euler",
                        dt,
                        step.get("time"),
                        *(
                            cars[name].get(field)
                            for name in ("lead", "follow")
                            for field in ("x", "speed")
                        ),
                    )


def write_reference(filename, road):
    cache = HERE.parents[3] / ".cache"
    cache.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=cache) as folder:
        rows = list(generate(Path(folder), road))
    with (HERE / filename).open("w", newline="") as output:
        writer = csv.writer(output, lineterminator="\n")
        writer.writerow(
            [
                "model",
                "method",
                "dt",
                "time",
                "lead_x",
                "lead_v",
                "follow_x",
                "follow_v",
            ]
        )
        writer.writerows(rows)


if __name__ == "__main__":
    write_reference("longitudinal.csv", False)
    write_reference("road.csv", True)
