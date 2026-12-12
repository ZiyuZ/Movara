extends RefCounted
## Read-only index in core metres. The hit quads are the ones used by RoadMapLayer.
const Geometry := preload("res://scripts/map_lane_geometry.gd")
const CELL_M := 32.0
const SAME_LEVEL_M := 1.5

var lanes := {}
var runs := {}
var surfaces := {}
var _cells := {}
var _marks := {}
var _meshes := {}


func build(network: Dictionary) -> void:
	for lane in network.get("driving_lanes", []):
		lanes[int(lane.index)] = lane
	for mark in network.get("road_markings", []):
		if mark.has("key"):
			if not _marks.has(mark.key):
				_marks[mark.key] = []
			_marks[mark.key].append(mark)
	for surface in network.get("road_surfaces", []):
		if surface.has("key"):
			surfaces[surface.key] = surface
	for run in Geometry.continuous_runs(lanes.values()):
		for lane in run:
			if not surfaces.has(lane.key):
				continue
			runs[int(lane.index)] = run
			var surface: Dictionary = surfaces[lane.key]
			var a := PackedVector2Array()
			var b := PackedVector2Array()
			for p in surface.inner_boundary:
				a.append(Vector2(p.x, p.y))
			for p in surface.outer_boundary:
				b.append(Vector2(p.x, p.y))
			for i in range(1, a.size()):
				var bounds := Rect2(a[i], Vector2.ZERO).expand(a[i-1]).expand(b[i-1]).expand(b[i])
				var lo := _cell(bounds.position)
				var hi := _cell(bounds.end)
				var quad := {"index": int(lane.index), "i": i, "a": a, "b": b}
				for x in range(lo.x, hi.x + 1):
					for y in range(lo.y, hi.y + 1):
						var cell := Vector2i(x, y)
						if not _cells.has(cell):
							_cells[cell] = []
						_cells[cell].append(quad)


static func _cell(p: Vector2) -> Vector2i:
	return Vector2i((p / CELL_M).floor())


static func _height(p: Vector2, a: Vector2, b: Vector2, c: Vector2, za: float, zb: float, zc: float) -> float:
	var area := (b - a).cross(c - a)
	if absf(area) < 0.000001:
		return INF
	var u := (p - a).cross(c - a) / area
	var v := (b - a).cross(p - a) / area
	if minf(u, v) < -0.00001 or u + v > 1.00001:
		return INF
	return za + u * (zb - za) + v * (zc - za)


func hits(p: Vector2) -> Array:
	var result := []
	var seen := {}
	for q in _cells.get(_cell(p), []):
		if seen.has(q.index):
			continue
		var i: int = q.i
		var a: Vector2 = q.a[i-1]
		var b: Vector2 = q.a[i]
		var c: Vector2 = q.b[i]
		var d: Vector2 = q.b[i-1]
		var lane: Dictionary = lanes[q.index]
		var s: Dictionary = surfaces[lane.key]
		var inner: Array = s.inner_boundary
		var outer: Array = s.outer_boundary
		var z := _height(p, a, b, c, inner[i-1].z, inner[i].z, outer[i].z)
		if not is_finite(z):
			z = _height(p, c, d, a, outer[i].z, outer[i-1].z, inner[i-1].z)
		if not is_finite(z):
			continue
		var start := (a + d) * 0.5
		var end := (b + c) * 0.5
		var center := Geometry2D.get_closest_point_to_segment(p, start, end)
		var direction := (end - start).normalized() * float(lane.road_s_direction)
		result.append({"index": q.index, "lane": lane, "p": p, "z": z, "direction": direction,
			"offset": center.distance_to(p)})
		seen[q.index] = true
	result.sort_custom(func(a, b): return a.z > b.z if a.z != b.z else a.index < b.index)
	return result


func levels(p: Vector2) -> Array:
	var result := []
	for hit in hits(p):
		if result.is_empty() or result[-1][0].z - hit.z > SAME_LEVEL_M:
			result.append([])
		result[-1].append(hit)
	for group in result:
		group.sort_custom(func(a, b): return a.offset < b.offset if a.offset != b.offset else a.index < b.index)
	return result


func vehicle(p: Vector2, z: float, yaw: float) -> Dictionary:
	var best := {}
	var score := INF
	for hit in hits(p):
		var dz := absf(z - hit.z)
		if dz > SAME_LEVEL_M:
			continue
		var cost := dz + float(hit.offset) + 2.0 * (1.0 - Vector2.from_angle(yaw).dot(hit.direction))
		if cost < score:
			score = cost
			best = hit
	return best


func mesh(index: int) -> ArrayMesh:
	var run: Array = runs[index]
	var first := int(run[0].index)
	if not _meshes.has(first):
		_meshes[first] = Geometry.highlight_mesh(run, surfaces)
	return _meshes[first]


# Trace every branch through the next junction, stopping at the first exit.
# Each branch owns its visited path so joining routes remain distinguishable.
func paths_from(index: int, upstream := false) -> Array:
	var entrance: Dictionary = runs[index][0 if upstream else -1]
	var paths := []
	var pending := [[int(entrance.index)]]
	while not pending.is_empty():
		var path: Array = pending.pop_back()
		var lane: Dictionary = lanes[path[-1]]
		for next in (lane.predecessors if upstream else lane.successors):
			var id := int(next)
			if not lanes.has(id) or id in path:
				continue
			if lanes[id].is_junction_lane:
				if lane.is_junction_lane and lane.junction_id != lanes[id].junction_id:
					continue
				pending.append(path + [id])
			else:
				var route: Array = path + [id]
				if upstream:
					route.reverse()
				paths.append(route)
	return paths


func boundary_marks(hit: Dictionary) -> Array:
	var key: Dictionary = hit.lane.key
	var adjacent := key.duplicate()
	adjacent.lane_id -= signi(int(key.lane_id))
	var result := []
	for k in [adjacent, key]:
		var nearest := INF
		var kind := ""
		for mark in _marks.get(k, []):
			var line: Array = mark.polyline
			for i in range(1, line.size()):
				var a := Vector2(line[i-1].x, line[i-1].y)
				var b := Vector2(line[i].x, line[i].y)
				var d: float = hit.p.distance_squared_to(Geometry2D.get_closest_point_to_segment(hit.p, a, b))
				if d < nearest:
					nearest = d
					kind = mark.kind
		result.append(kind)
	if key.lane_id * hit.lane.road_s_direction > 0:
		result.reverse()
	return result
