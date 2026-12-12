"""Sample queue discharge and cut-in responses with eclipse-sumo 1.24.0."""

import csv
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET

import sumo

HERE = Path(__file__).resolve().parent
BIN = Path(sumo.__file__).parent / "bin"
MODELS = [("Krauss", 2.4, 4.5, 1), ("IDM", 2, 3, 1.4)]


def run(work, tool, *args):
    return subprocess.check_output([BIN / (tool + ".exe"), *args], cwd=work, text=True)


def car_type(model, a, b, tau):
    return f"""<vType id="car" length="4.4" sigma="0" speedFactor="1" speedDev="0" maxSpeed="10"
        carFollowModel="{model}" accel="{a}" decel="{b}" emergencyDecel="{2.5 * b}"
        tau="{tau}" minGap="2.5"/>"""


def queue(work):
    (work / "nodes.xml").write_text("""<nodes>
    <node id="a" x="0" y="0"/><node id="b" x="200" y="0" type="traffic_light"/>
    <node id="c" x="650" y="0"/></nodes>""")
    (work / "edges.xml").write_text("""<edges>
    <edge id="e" from="a" to="b" speed="10" length="200"/>
    <edge id="f" from="b" to="c" speed="10"/></edges>""")
    run(work, "netconvert", "-n", "nodes.xml", "-e", "edges.xml", "-o", "road.net.xml")
    net = ET.parse(work / "road.net.xml")
    logic = net.find("tlLogic")
    logic[:] = [ET.Element("phase", duration="45", state="r"),
                ET.Element("phase", duration="45", state="G"),
                ET.Element("phase", duration="3", state="y")]
    net.write(work / "road.net.xml")
    cars = "".join(f'<vehicle id="{i}" route="r" type="car" depart="0" '
                   f'departPos="{165 - 30*i}" departSpeed="10"/>' for i in range(6))
    for params in MODELS:
        (work / "cars.xml").write_text(f"""<routes>{car_type(*params)}
        <route id="r" edges="e f"/>{cars}</routes>""")
        for dt in (0.1, 0.2):
            run(work, "sumo", "-n", "road.net.xml", "-r", "cars.xml",
                "--step-method.ballistic", "true", "--step-length", str(dt),
                "--end", "65", "--fcd-output", "trace.xml", "--no-step-log",
                "--precision", "9", "--collision.action", "warn")
            frames = list(ET.parse(work / "trace.xml").iter("timestep"))
            for i in range(6):
                samples = [(float(frame.get("time")), frame.find(f"vehicle[@id='{i}']"))
                           for frame in frames if float(frame.get("time")) >= 45 - dt]
                first = samples[0][1]
                assert float(first.get("speed")) < 0.05, first.attrib
                stop = float(first.get("pos"))
                start = next(t for t, c in samples if float(c.get("speed")) >= 0.1)
                passed = next(t for t, c in samples if c.get("lane") != "e_0")
                # FCD timestamps name the start of the step whose output is recorded.
                yield params[0], dt, i, stop, round(start + dt - 45, 3), round(passed + dt - 45, 3)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir=HERE.parents[3] / ".cache") as folder:
        path = Path(folder)
        if "Version 1.24.0" not in run(path, "sumo", "--version").splitlines()[0]:
            raise RuntimeError("Expected SUMO 1.24.0")
        data = list(queue(path))
    with (HERE / "queue.csv").open("w", newline="") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow(["model", "dt", "order", "stop_position_m", "start_s", "pass_s"])
        writer.writerows(data)
