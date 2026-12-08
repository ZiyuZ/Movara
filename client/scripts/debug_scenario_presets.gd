extends RefCounted

const PRESETS := {
	"sudden_cross": ["Sudden Cross", "行人鬼探头"],
	"cut_in": ["Forced Cut-In", "邻车强行加塞"],
	"hard_brake": ["Lead Vehicle Hard Brake", "前车紧急制动"],
	"hazard": ["Debris Ahead", "前方投放抛洒物"],
	"fog": ["Sudden Fog", "突发团雾"],
	"all_red": ["Junction All Red", "路口信号全红"],
}
const RESOLUTIONS := ["ExistingOnly", "ExistingOrSpawn"]
const COOLDOWN_S := 1.5


static func nearest_junction(snapshot: Dictionary) -> int:
	var ego := Vector2.ZERO
	for entity: Dictionary in snapshot.get("entities", []):
		if entity.get("kind") == "EgoVehicle":
			var position: Dictionary = entity["pose"]["position"]
			ego = Vector2(position["x"], position["y"])
			break
	var closest := INF
	var id := 0
	for junction: Dictionary in snapshot.get("junction_signals", []):
		var distance := ego.distance_squared_to(Vector2(junction["x"], junction["y"]))
		if distance < closest:
			closest = distance
			id = int(junction["junction_id"])
	return id


static func spec(key: String, id: String, resolution: String, snapshot: Dictionary) -> Dictionary:
	var role: Variant = "WorldLocation"
	var action: Dictionary
	match key:
		"sudden_cross":
			role = "RoadsidePedestrianOrCyclist"
			action = {"SuddenCross": {"speed_mps": null, "allow_cyclist": true}}
		"cut_in":
			role = {"AdjacentVehicle": {"side": "Either"}}
			action = {"CutIn": {"side": "Either", "target_speed_mps": null, "post_brake_mps2": 2.5}}
		"hard_brake":
			role = "LeadVehicle"
			action = {"HardBrake": {"decel_mps2": 7.5, "target_speed_mps": 0.0, "hold_s": 3.5}}
		"hazard":
			action = {"SpawnHazard": {"kind": "Debris", "ahead_distance_m": 28.0, "pose": null}}
		"fog":
			var environment := {
				"sun_elevation_deg": 56.0, "sun_azimuth_deg": 35.0, "precipitation": "None",
				"cloud_cover": 0.65, "road_wetness": 0.0, "snow_cover": 0.0,
				"sand_cover": 0.0, "global_friction_scale": 1.0,
			}
			environment.merge(snapshot.get("environment", {}), true)
			environment["fog_visibility_m"] = 32.0
			environment["cloud_cover"] = maxf(environment["cloud_cover"], 0.65)
			action = {"WeatherTransition": {"target": environment, "transition_s": 2.0, "surface_patch": null}}
		"all_red":
			action = {"SignalOverride": {"junction_id": nearest_junction(snapshot), "override_mode": "HoldAllRed", "duration_s": 10.0}}
	return {
		"id": id, "trigger": "Manual", "max_fires": null, "cooldown_s": COOLDOWN_S,
		"target": {"role": role, "resolution": resolution}, "action": action,
	}
