"""Prepare the three browser examples without changing local research defaults."""

import json
import sys
from pathlib import Path

output = Path(sys.argv[1])
for name in ("HarborAvenue", "RoadLab", "ConflictLab"):
    filename = f"{name}.movara.json"
    project = json.loads((Path("assets/maps") / filename).read_text(encoding="utf-8"))
    if name == "HarborAvenue":
        # This seed keeps the first vehicle on the network for over 100 s at 20 Hz.
        plan = {
            "name": "Harbor Avenue",
            "seed": 15,
            "model": "MovaraNative",
            "cars": 18,
            "flows": [],
            "timings": {},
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
        project["traffic"] = {"current": {"active": 0, "plans": [plan]}, "undo": [], "redo": []}
    elif name == "ConflictLab":
        current = project["traffic"]["current"]
        current["active"] = next(
            i for i, plan in enumerate(current["plans"]) if plan["name"] == "高峰混行"
        )
    (output / filename).write_text(
        json.dumps(project, ensure_ascii=False, separators=(",", ":")), encoding="utf-8"
    )
