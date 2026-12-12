extends RefCounted

# The marker is at the mounting point. Its heading follows traffic, opposite the lens.
const MAX_MOUNT_OFFSET := 0.85
const MIN_DIRECTION_DOT := 0.966 # 15 degrees
var _markers: Array[Dictionary] = []
var _entrances := {}


func load_network(bridge: MovaraBridge, network: Dictionary) -> void:
	for signal_data: Dictionary in network.get("signals", []):
		if not signal_data.dynamic or signal_data.get("sign") != null:
			continue
		var p: Dictionary = signal_data.position
		_markers.append({
			"position": bridge.core_pos_to_godot(p.x, p.y, p.z),
			"direction": bridge.core_quat_to_godot(signal_data.heading, 0.0, 0.0) * Vector3.RIGHT,
			"indices": signal_data.get("lane_indices", []),
		})
	for lane: Dictionary in network.get("driving_lanes", []):
		if lane.get("signal_junction_id") == null or lane.get("approach_direction") == null or lane.get("bicycle_only", false):
			continue
		if lane.polyline.size() < 2 or lane.widths.is_empty():
			continue
		var end: Dictionary = lane.polyline[-1]
		var prev: Dictionary = lane.polyline[-2]
		var point := bridge.core_pos_to_godot(end.x, end.y, end.z)
		var direction := point - bridge.core_pos_to_godot(prev.x, prev.y, prev.z)
		direction.y = 0.0
		_entrances.get_or_add(int(lane.signal_junction_id), []).append({
			"position": point, "direction": direction.normalized(), "width": lane.widths[-1],
			"index": lane.index, "approach": lane.approach_direction, "group": lane.signal_group,
			"turn": "left" if lane.left_turn_only else ("right" if lane.right_turn_only else "through"),
		})


func _marker(position: Vector3) -> Dictionary:
	var match_data := {}
	for marker in _markers:
		var delta: Vector3 = position - marker.position
		if absf(delta.y) > 1.5 or Vector2(delta.x, delta.z).length() > MAX_MOUNT_OFFSET:
			continue
		if not match_data.is_empty():
			return {}
		match_data = marker
	return match_data


func bind_heads(bulbs: Array[Dictionary]) -> void:
	var rows := {}
	for bulb in bulbs:
		bulb.erase("turn")
		var marker := _marker(bulb.position)
		if marker.is_empty():
			continue
		var row: Dictionary = rows.get_or_add(bulb.junction_id, {})
		row.get_or_add(marker.position, {"marker": marker, "bulbs": []}).bulbs.append(bulb)
	for id in rows:
		var heads: Array = rows[id].values()
		while not heads.is_empty():
			var first: Dictionary = heads.pop_back()
			var row := [first]
			var direction: Vector3 = first.marker.direction
			for i in range(heads.size() - 1, -1, -1):
				var other: Dictionary = heads[i].marker
				var offset: Vector3 = other.position - first.marker.position
				if direction.dot(other.direction) > 0.99 and absf(offset.dot(direction)) < 1.5 and absf(offset.y) < 2.0:
					row.append(heads.pop_at(i))
			_bind_row(row, _entrances.get(id, []), direction)


static func _bind_row(row: Array, entrances: Array, direction: Vector3) -> void:
	var lanes := []
	var right := direction.cross(Vector3.UP)
	for lane: Dictionary in entrances:
		var delta: Vector3 = row[0].marker.position - lane.position
		if direction.dot(lane.direction) < MIN_DIRECTION_DOT or delta.y < 0.0 or delta.y > 8.0:
			continue
		if delta.dot(direction) < -10.0 or delta.dot(direction) > 80.0:
			continue
		lanes.append(lane)
	# A full row may be shifted sideways by its support. Match its order as a unit.
	var aligned := lanes.size() == row.size()
	if aligned:
		row.sort_custom(func(a, b): return right.dot(a.marker.position) < right.dot(b.marker.position))
		lanes.sort_custom(func(a, b): return right.dot(a.position) < right.dot(b.position))
		for i in row.size():
			var marker: Dictionary = row[i].marker
			var lane: Dictionary = lanes[i]
			var offset: Vector3 = marker.position - lane.position
			if absf(right.dot(offset)) > lane.width or (not marker.indices.is_empty() and not marker.indices.has(lane.index)):
				aligned = false
			if i > 0 and right.dot(marker.position - row[i - 1].marker.position) < lane.width * 0.5:
				aligned = false
	for i in row.size():
		var head: Dictionary = row[i]
		var lane := {}
		if aligned:
			lane = lanes[i]
		elif head.marker.indices.size() == 1:
			for candidate: Dictionary in lanes:
				if head.marker.indices.has(candidate.index):
					lane = candidate
		if lane.is_empty():
			continue
		for bulb: Dictionary in head.bulbs:
			bulb.turn = lane.turn
			bulb.approach = lane.approach
			bulb.group = lane.group
			bulb.facing = -head.marker.direction
