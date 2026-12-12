extends RefCounted
## A candidate only becomes active after its map and first world frame are valid.
## Map kind and transport are independent. Remote OpenDRIVE cannot accept Jolt poses.

var bridge := MovaraBridge.new()
var address := ""
var map: Dictionary = {}
var network_digest := ""
var snapshot: Dictionary = {}
var previous: Dictionary = {}
var previous_by_id: Dictionary = {}
var physics_ready := false


func open_remote(addr: String) -> String:
	if not bridge.connect_remote(addr, "godot-client", "Controller") or bridge.is_halted():
		return reason("Server unavailable")
	return prepare(addr)


func prepare(remote_address := "") -> String:
	address = remote_address
	var raw := bridge.get_opendrive_network_json() if bridge.is_opendrive_mode() else bridge.get_map_json()
	var data: Variant = JSON.parse_string(raw) if not raw.is_empty() else null
	if not data is Dictionary or not _valid_map(data):
		return reason("Missing or invalid road network")
	if data.has("driving_lanes") and (not data.get("road_surfaces") is Array or data.road_surfaces.is_empty()):
		return "Missing road surfaces. Reimport the original OpenDRIVE map."
	var frame := bridge.get_snapshot_json()
	var first: Variant = JSON.parse_string(frame) if not frame.is_empty() else null
	if not first is Dictionary or not first.get("entities") is Array or not first.has("tick") or not first.has("sim_time"):
		return reason("Missing or invalid initial snapshot")
	for entity in first.entities:
		if not entity is Dictionary or not entity.has_all(["id", "kind", "pose"]) or not entity.pose is Dictionary:
			return "Invalid entity in initial snapshot"
	network_digest = raw.sha256_text() if bridge.is_remote() and data.has("driving_lanes") else ""
	map = data
	snapshot = first
	remember()
	return ""


func _valid_map(data: Dictionary) -> bool:
	if data.has("driving_lanes"):
		return data.driving_lanes is Array and not data.driving_lanes.is_empty() and _valid_point(data.get("bounds_min")) and _valid_point(data.get("bounds_max"))
	return data.get("config") is Dictionary and data.has_all(["roadway_half_width", "ring_radius", "lanes", "crosswalks", "sidewalks"]) and data.config.has_all([
		"lanes_per_direction", "lane_width", "arm_length", "sidewalk_width", "crosswalk_width", "crosswalk_setback"])


func _valid_point(point: Variant) -> bool:
	return point is Dictionary and point.has_all(["x", "y", "z"])


func reason(fallback: String) -> String:
	var error := bridge.last_error()
	return error if not error.is_empty() else fallback


func supports_external_physics() -> bool:
	return not (bridge.is_remote() and map.has("driving_lanes"))


func remember() -> void:
	# Both projections consume the same previous frame. A paused edit can
	# publish a different snapshot at the same tick.
	if is_same(previous, snapshot):
		return
	previous = snapshot
	previous_by_id = {}
	for entity: Dictionary in previous.get("entities", []):
		previous_by_id[int(entity.id)] = entity
