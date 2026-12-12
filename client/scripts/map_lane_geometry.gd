extends RefCounted
## Display geometry only. Each original lane remains independently selectable.

const JOIN_TOLERANCE_M := 0.05
const END_FADE_M := 6.0
const WIDTH_FRACTIONS := [0.0, 0.08, 0.20, 0.50, 0.80, 0.92, 1.0]
const OPACITY := [0.0, 0.10, 0.24, 0.32, 0.24, 0.10, 0.0]


## One continuous guide across lane sections. A lane can be renumbered when a
## new lane opens. Follow reciprocal links, never a matching lane number alone.
static func continuous_runs(lanes: Array) -> Array[Array]:
	var indexed := {}
	var next := {}
	var incoming := {}
	for lane in lanes:
		indexed[int(lane.index)] = lane
	for lane in lanes:
		if lane.successors.size() != 1:
			continue
		var id := int(lane.index)
		var successor := int(lane.successors[0])
		var other: Dictionary = indexed.get(successor, {})
		if other.is_empty() or other.predecessors.size() != 1 or int(other.predecessors[0]) != id:
			continue
		if lane.key.road_id != other.key.road_id or lane.road_s_direction != other.road_s_direction:
			continue
		if other.key.section_index - lane.key.section_index != lane.road_s_direction:
			continue
		var a: Dictionary = lane.polyline[-1]
		var b: Dictionary = other.polyline[0]
		if Vector3(a.x, a.y, a.z).distance_to(Vector3(b.x, b.y, b.z)) > JOIN_TOLERANCE_M:
			continue
		next[id] = successor
		incoming[successor] = true
	var runs: Array[Array] = []
	for id in indexed:
		if incoming.has(id):
			continue
		var run := []
		var cursor: int = id
		while true:
			run.append(indexed[cursor])
			if not next.has(cursor):
				break
			cursor = next[cursor]
		runs.append(run)
	return runs


static func polyline(run: Array) -> Array:
	if run.size() == 1:
		return run[0].polyline
	var points: Array = run[0].polyline.duplicate()
	for i in range(1, run.size()):
		points.append_array(run[i].polyline.slice(1))
	return points


## Build a single strip from matched, variable-width boundaries. The caller
## indexes road surfaces by their original lane key. Boundaries follow road s,
## while the lane run follows traffic, so reverse both edges together if needed.
static func highlight_mesh(run: Array, surfaces: Dictionary) -> ArrayMesh:
	var inner := PackedVector2Array()
	var outer := PackedVector2Array()
	var stations := PackedFloat64Array()
	var previous := Vector2.ZERO
	var length := 0.0
	for lane in run:
		var surface: Dictionary = surfaces[lane.key]
		var count: int = surface.inner_boundary.size()
		for offset in count:
			var i := offset if lane.road_s_direction > 0 else count - 1 - offset
			var a: Dictionary = surface.inner_boundary[i]
			var b: Dictionary = surface.outer_boundary[i]
			var inside := Vector2(a.x, a.y)
			var outside := Vector2(b.x, b.y)
			var center := (inside + outside) * 0.5
			if not stations.is_empty():
				var distance := center.distance_to(previous)
				if distance < 0.001:
					continue
				length += distance
			previous = center
			inner.append(inside)
			outer.append(outside)
			stations.append(length)

	var mesh := ArrayMesh.new()
	if length == 0.0:
		return mesh
	# Insert the full-opacity samples even when a short lane has only two
	# sections. Otherwise both end rows would be completely transparent.
	var fade := minf(END_FADE_M, length * 0.35)
	for station: float in [fade, length - fade]:
		var i := stations.bsearch(station)
		if is_equal_approx(stations[i], station):
			continue
		var t := inverse_lerp(stations[i - 1], stations[i], station)
		inner.insert(i, inner[i - 1].lerp(inner[i], t))
		outer.insert(i, outer[i - 1].lerp(outer[i], t))
		stations.insert(i, station)

	var vertices := PackedVector2Array()
	var colors := PackedColorArray()
	var indices := PackedInt32Array()
	var stride := WIDTH_FRACTIONS.size()
	for i in stations.size():
		var end_alpha := smoothstep(0.0, fade, minf(stations[i], length - stations[i]))
		for j in stride:
			var index := vertices.size()
			vertices.append(inner[i].lerp(outer[i], WIDTH_FRACTIONS[j]))
			colors.append(Color(0.025, 0.93, 0.77, end_alpha * OPACITY[j]))
			if i > 0 and j > 0:
				var above := index - stride
				indices.append_array(PackedInt32Array([above - 1, above, index, above - 1, index, index - 1]))
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_COLOR] = colors
	arrays[Mesh.ARRAY_INDEX] = indices
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh
