"""Prepare the browser examples without changing local research defaults."""

import json
import sys
from pathlib import Path

output = Path(sys.argv[1])
for name in ("HarborAvenue", "RoadLab", "ConflictLab", "XinjiekouSquare"):
    filename = f"{name}.movara.json"
    project = json.loads((Path("assets/maps") / filename).read_text(encoding="utf-8"))
    if name == "HarborAvenue":
        # This seed keeps the first vehicle on the network for over 100 s at 20 Hz.
        plan = {
            "name": "Harbor Avenue",
            "seed": 15,
            "model": "MovaraNative",
            "cars": 24,
            "urban_fleet": True,
            "flows": [],
            "timings": project["traffic"]["current"]["plans"][0]["timings"],
            "environment": {
                "sun_elevation_deg": 56,
                "sun_azimuth_deg": 35,
                "precipitation": "None",
                "fog_visibility_m": 2000,
                "cloud_cover": 0.15,
                "road_wetness": 0,
                "snow_cover": 0,
                "global_friction_scale": 1,
            },
        }
        # Reuse Conflict Lab's crossing experiment on the south approach of Harbor Avenue.
        lab = json.loads(Path("assets/maps/ConflictLab.movara.json").read_text(encoding="utf-8"))
        crossing = next(
            p for p in lab["traffic"]["current"]["plans"]
            if any(e["id"] == "walk-cross" for e in p.get("events", []))
        )
        crossing["population"]["vehicles"][0]["start"] = {
            "key": {"road_id": "2", "section_index": 0, "lane_id": -2},
            "x": -80.75,
            "y": -133,
        }
        # Both experiments continue straight to Harbor's north boundary.
        exit_lane = {"road_id": "2@3", "section_index": 0, "lane_id": -2}
        crossing["population"]["vehicles"][0]["exit"] = exit_lane
        # Same approach, two cars 20 m apart. The front car brakes at t = 1 s.
        rear = next(
            p for p in lab["traffic"]["current"]["plans"] if p["name"] == "前车急刹 · 反应 1.6 s"
        )
        for i, vehicle in enumerate(rear["population"]["vehicles"]):
            vehicle["start"] = {**crossing["population"]["vehicles"][0]["start"], "y": -133 + 20 * i}
            vehicle["exit"] = exit_lane
        project["traffic"] = {
            "current": {"active": 0, "plans": [plan, crossing, rear]}, "undo": [], "redo": []
        }
    elif name == "XinjiekouSquare":
        # Leave the first approach visible through the camera descent. Stay
        # downstream of the southern lights, on the same through movement.
        ego = project["traffic"]["current"]["plans"][0]["population"]["vehicles"][0]
        ego["start"]["key"]["road_id"] = "3@10"
        ego["start"]["y"] = -140.0
    elif name == "ConflictLab":
        current = project["traffic"]["current"]
        # Keep both cycling studies on the same mixed fleet. Scripted trials
        # use explicit placements and retain their original vehicle bodies.
        for plan in current["plans"]:
            if plan["cars"]:
                plan["urban_fleet"] = True
        current["active"] = next(
            i for i, plan in enumerate(current["plans"]) if plan["name"] == "高峰混行"
        )
    (output / filename).write_text(
        json.dumps(project, ensure_ascii=False, separators=(",", ":")), encoding="utf-8"
    )
