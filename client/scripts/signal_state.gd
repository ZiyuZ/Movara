extends RefCounted
## Junction assignment and lamp phases shared by both 3D views.

const LeftTurnSignals := preload("res://scripts/left_turn_signals.gd")
const SignalLanes := preload("res://scripts/signal_lanes.gd")
var turns: Dictionary = {}
var _signal_centers: Dictionary = {}
var _junction_light_states: Dictionary = {}
var _initialized := false
var north_south := "Red"
var east_west := "Red"


static func material_for(aspect: String) -> StandardMaterial3D:
	var color := color_for(aspect)
	var material := StandardMaterial3D.new()
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	material.albedo_color = color
	material.emission_enabled = true
	material.emission = color
	return material


static func color_for(name_str: String) -> Color:
	match name_str:
		"Green":
			return Color(0.133, 0.773, 0.369, 1.0)
		"Yellow":
			return Color(0.980, 0.800, 0.082, 1.0)
		_:
			return Color(0.937, 0.267, 0.267, 1.0)


func target(bulb: Dictionary) -> String:
	var is_ew: bool = bulb["group"] == "EastWest"
	var target := east_west if is_ew else north_south
	if _junction_light_states.has(bulb["junction_id"]):
		target = _junction_light_states[bulb["junction_id"]][int(is_ew)]
	if bulb.has("turn"):
		var phases: Dictionary = turns.get(bulb.junction_id, {})
		if bulb.turn == "left" and phases.has(bulb.group):
			target = phases[bulb.group]
		elif phases.has(bulb.approach):
			target = phases[bulb.approach]
	return target


func sync(bridge: MovaraBridge, snapshot: Dictionary, bulbs: Array[Dictionary],
		lanes: SignalLanes, lamps: Array[Dictionary] = []) -> bool:
	var centers := {}
	var states := {}
	var left_states := {}
	for junction: Dictionary in snapshot.get("junction_signals", []):
		var id := int(junction["junction_id"])
		centers[id] = Vector3(float(junction["x"]), float(junction["y"]), float(junction.get("z", 0.0)))
		states[id] = [junction["north_south"], junction["east_west"]]
		left_states[id] = LeftTurnSignals.colors(junction)
	var changed := centers != _signal_centers or states != _junction_light_states or left_states != turns
	if centers != _signal_centers:
		var world_centers := {}
		for id in centers:
			var point: Vector3 = centers[id]
			world_centers[id] = bridge.core_pos_to_godot(point.x, point.y, point.z)
		for head: Dictionary in bulbs + lamps:
			var closest := -1
			var distance := INF
			var pos: Vector3 = head["position"]
			for id in world_centers:
				var c3: Vector3 = world_centers[id]
				var d := pos.distance_squared_to(c3)
				if d < distance:
					distance = d
					closest = id
			head["junction_id"] = closest
			if closest != -1:
				var c3: Vector3 = world_centers[closest]
				var offset := Vector2(c3.x - pos.x, c3.z - pos.z)
				if head["group"] == "EastWest":
					head["facing"] = Vector3.RIGHT if offset.x >= 0.0 else Vector3.LEFT
					head["approach"] = "East" if offset.x >= 0.0 else "West"
				else:
					head["facing"] = Vector3.BACK if offset.y >= 0.0 else Vector3.FORWARD
					head["approach"] = "South" if offset.y >= 0.0 else "North"
				var arrow: MeshInstance3D = head.get("arrow")
				if arrow != null:
					arrow.queue_free()
					head.erase("arrow")
		lanes.bind_heads(bulbs)
		_signal_centers = centers
	_junction_light_states = states
	turns = left_states
	var representative: Dictionary = snapshot.get("signals", {})
	var ns := String(representative.get("north_south", "Red"))
	var ew := String(representative.get("east_west", "Red"))
	if not _initialized or changed or ns != north_south or ew != east_west:
		_initialized = true
		north_south = ns
		east_west = ew
		return true
	return false
