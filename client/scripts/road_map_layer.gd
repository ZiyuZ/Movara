extends RefCounted
## Static world-space geometry. The camera only changes the draw transform.

const LaneGeometry := preload("res://scripts/map_lane_geometry.gd")
const ASPHALT := Color("#465568")
const SHOULDER := Color("#5c6c7e")
const CURB := Color("#96a7ba")
const WHITE := Color("#eff5fd")
const GUIDE := Color("#54f3d3c0")
const PAINT := {
	"standard": WHITE, "white": WHITE, "yellow": Color("#ffce50"),
	"blue": Color("#62b3ff"), "red": Color("#ff766a"),
	"green": Color("#61db93"), "orange": Color("#ff9846"), "black": Color("#17202c"),
}
enum Pass { INFILL, WALKWAY, EDGE, PAVEMENT, MID, DETAIL, GUIDES }


class Batch:
	var vertices := PackedVector2Array()
	var colors := PackedColorArray()
	var indices := PackedInt32Array()
	var mesh := ArrayMesh.new()
	var layer: int
	var elevation: float

	func quad(a: Vector2, b: Vector2, c: Vector2, d: Vector2, color: Color) -> void:
		var i := vertices.size()
		vertices.append(a)
		vertices.append(b)
		vertices.append(c)
		vertices.append(d)
		for j in 4:
			colors.append(color)
		indices.append_array(PackedInt32Array([i, i + 1, i + 2, i + 2, i + 3, i]))

	func bake() -> void:
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = vertices
		var heights := PackedVector2Array()
		heights.resize(vertices.size())
		heights.fill(Vector2(elevation, 2.0))
		arrays[Mesh.ARRAY_TEX_UV] = heights
		arrays[Mesh.ARRAY_COLOR] = colors
		arrays[Mesh.ARRAY_INDEX] = indices
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		vertices.clear()
		colors.clear()
		indices.clear()


var _batches: Dictionary[int, Batch] = {}


static func semantic_tier(pixels_per_meter: float) -> int:
	if pixels_per_meter < 1.8:
		return 0
	return 1 if pixels_per_meter < 3.6 else 2


func build(network: Dictionary) -> void:
	_batches.clear()
	_road_geometry(network)
	for run in LaneGeometry.continuous_runs(network.get("driving_lanes", [])):
		_guide(LaneGeometry.polyline(run))
	_bake()


# Shared road geometry. The semantic scene keeps elevation for each vertex.
func _road_geometry(network: Dictionary) -> void:
	var junctions := {}
	for surface in network.get("road_surfaces", []):
		_surface(surface)
		if surface.get("junction_id") == null or surface.kind not in ["driving", "curb", "bidirectional", "shoulder"]:
			continue
		if not junctions.has(surface.junction_id):
			junctions[surface.junction_id] = {}
		var samples: Dictionary = junctions[surface.junction_id]
		for p in surface.inner_boundary:
			samples[_xy(p)] = [p.z, surface.key.road_id]
		if surface.kind != "curb":
			for p in surface.outer_boundary:
				samples[_xy(p)] = [p.z, surface.key.road_id]
	for samples in junctions.values():
		_fill_seams(samples)
	for mark in network.get("road_markings", []):
		_marking(mark)
	for symbol in network.get("pavement_marks", []):
		_symbol(symbol)
	for crossing in network.get("crosswalks", []):
		_crosswalk(crossing)
	var lanes: Array = network.get("driving_lanes", [])
	for signal_data in network.get("signals", []):
		if signal_data.get("name") == "StopLine":
			_stop_line(signal_data, lanes)


# The built-in intersection has analytic dimensions, no source roadMark records.
# Use its arm and lane widths to draw edges, keeping the central junction open.
func build_ring(data: Dictionary) -> void:
	_batches.clear()
	var cfg: Dictionary = data.config
	var radius := float(data.ring_radius)
	var half := float(data.roadway_half_width)
	var curb := half + float(cfg.sidewalk_width)
	var crossing_end := half + float(cfg.crosswalk_setback) + float(cfg.crosswalk_width)
	var road := _batch(0, Pass.PAVEMENT)
	var walk := _batch(0, Pass.WALKWAY)
	var detail := _batch(0, Pass.DETAIL)
	var count := maxi(128, ceili(TAU * radius / 1.2))
	for i in count:
		var a := Vector2.from_angle(TAU * i / count)
		var b := Vector2.from_angle(TAU * (i + 1) / count)
		walk.quad(a * (radius - curb), b * (radius - curb), b * (radius + curb), a * (radius + curb), Color.WHITE)
		road.quad(a * (radius - half), b * (radius - half), b * (radius + half), a * (radius + half), ASPHALT)
		detail.quad(a * (radius + half - 0.28), b * (radius + half - 0.28), b * (radius + half - 0.1), a * (radius + half - 0.1), WHITE)
	for sw in data.sidewalks:
		var low := _xy(sw.bounds.min)
		var high := _xy(sw.bounds.max)
		walk.quad(low, Vector2(low.x, high.y), high, Vector2(high.x, low.y), Color.WHITE)
	for axis in [Vector2.RIGHT, Vector2.UP]:
		var along: Vector2 = axis * radius
		var across: Vector2 = axis.orthogonal() * half
		road.quad(-along - across, along - across, along + across, -along + across, ASPHALT)
	for i in 4:
		var angle := i * PI * 0.5
		var axis := Vector2.from_angle(angle)
		var edge := axis * (radius - half)
		_ring_mark(axis * (crossing_end + 0.5), edge, "solid solid", "yellow")
		for side in [-1, 1]:
			var lateral := axis.orthogonal() * float(side)
			var border := lateral * (half - 0.19)
			_ring_mark(axis * half + border, edge + border, "solid", "white")
			for j in range(1, int(cfg.lanes_per_direction)):
				var divider: Vector2 = lateral * j * float(cfg.lane_width)
				_ring_mark(axis * (crossing_end + 0.5) + divider, edge + divider, "broken", "white")
		var opening := asin(clampf(half / radius, 0, 1))
		var points := []
		var stations := []
		for j in 65:
			var arc := (PI * 0.5 - 2.0 * opening) * j / 64.0
			points.append(_point(Vector2.from_angle(angle + opening + arc) * radius))
			stations.append(arc * radius)
		_marking({"polyline": points, "stations": stations, "kind": "broken", "color": "white", "width": 0.16})
	if data.get("ring_stop") is Dictionary:
		var sign: Dictionary = data.ring_stop
		var center := _xy(sign.line)
		var direction := Vector2.from_angle(sign.heading)
		var across := direction.orthogonal() * (float(cfg.lane_width) * 0.5 - 0.1)
		var offset := direction * 0.2
		detail.quad(center - across - offset, center + across - offset, center + across + offset, center - across + offset, WHITE)
	for cw in data.crosswalks:
		var a := _xy(cw.end_a)
		var b := _xy(cw.end_b)
		_crosswalk({"heading": (b - a).angle(), "center": _point((a + b) * 0.5),
			"length": a.distance_to(b), "width": cfg.crosswalk_width})
	for lane in data.lanes:
		_guide([_point(_xy(lane.start)), _point(_xy(lane.end))])
		if lane.stop_line == null:
			continue
		var stop := _xy(lane.stop_line)
		var direction := Vector2.from_angle(lane.heading)
		var across := direction.orthogonal() * float(lane.width) * 0.5
		var offset := direction * 0.18
		detail.quad(stop - across - offset, stop + across - offset, stop + across + offset, stop - across + offset, WHITE)
	_bake()


static func _point(p: Vector2) -> Dictionary:
	return {"x": p.x, "y": p.y, "z": 0.0}


func _ring_mark(a: Vector2, b: Vector2, kind: String, color: String) -> void:
	_marking({"polyline": [_point(a), _point(b)], "stations": [0.0, a.distance_to(b)],
		"kind": kind, "color": color, "width": 0.16})


func _bake() -> void:
	_batches.sort()
	for batch: Batch in _batches.values():
		batch.bake()


func draw(canvas: Control, projection: Transform2D, tier: int, guides: bool) -> void:
	var sidewalk := canvas.get_theme_color("map_sidewalk", "Movara")
	for key in _batches:
		var batch := _batches[key]
		if batch.layer == Pass.MID and tier != 1:
			continue
		if batch.layer == Pass.DETAIL and tier != 2:
			continue
		if batch.layer == Pass.GUIDES and not guides:
			continue
		canvas.draw_mesh(batch.mesh, null, projection, sidewalk if batch.layer == Pass.WALKWAY else Color.WHITE)


func _batch(z: float, layer: int) -> Batch:
	# Half-metre bins with a small priority bias keep same-grade intersections
	# continuous while elevated pavement obscures the marks on lower roads.
	var key := (roundi(z * 2.0) + layer) * Pass.size() + layer
	if not _batches.has(key):
		var batch := Batch.new()
		batch.layer = layer
		batch.elevation = roundf(z * 2.0) * 0.5
		_batches[key] = batch
	return _batches[key]


static func _xy(point: Dictionary) -> Vector2:
	return Vector2(point.x, point.y)


# Turning lanes and curb arcs are sampled independently. Fill only local gaps
# no wider than a lane, behind actual sidewalks, medians and other surfaces.
func _fill_seams(samples: Dictionary) -> void:
	var points := PackedVector2Array(samples.keys())
	var indices := Geometry2D.triangulate_delaunay(points)
	for i in range(0, indices.size(), 3):
		var a := points[indices[i]]
		var b := points[indices[i + 1]]
		var c := points[indices[i + 2]]
		# A 3.8 m lane and a 2.5 m sample interval give a 4.55 m diagonal.
		if maxf(a.distance_to(b), maxf(b.distance_to(c), c.distance_to(a))) > 4.6:
			continue
		if samples[a][1] == samples[b][1] and samples[b][1] == samples[c][1]:
			continue
		var low := minf(samples[a][0], minf(samples[b][0], samples[c][0]))
		var high := maxf(samples[a][0], maxf(samples[b][0], samples[c][0]))
		if high - low < 0.6:
			_seam(a, b, c, samples[a][0], samples[b][0], samples[c][0])


func _seam(a: Vector2, b: Vector2, c: Vector2, za: float, zb: float, zc: float) -> void:
	_batch(minf(za, minf(zb, zc)), Pass.INFILL).quad(a, b, c, a, ASPHALT)


func _surface(surface: Dictionary) -> void:
	var color := ASPHALT
	var layer := Pass.PAVEMENT
	match surface.kind:
		"sidewalk", "median", "island":
			color = Color.WHITE
			layer = Pass.WALKWAY
		"curb", "border":
			color = CURB
			layer = Pass.EDGE
		"shoulder", "parking", "stop":
			color = ASPHALT if surface.get("is_junction_lane", false) else SHOULDER
			layer = Pass.EDGE
		"none", "grass":
			return
	var inner: Array = surface.inner_boundary
	var outer: Array = surface.outer_boundary
	for i in range(1, inner.size()):
		_batch((inner[i - 1].z + inner[i].z) * 0.5, layer).quad(
			_xy(inner[i - 1]), _xy(inner[i]), _xy(outer[i]), _xy(outer[i - 1]), color)


# Positive t is left of the increasing road station, including on reverse lanes.
static func _normal(points: Array, i: int) -> Vector2:
	var a := maxi(0, i - 1)
	var b := mini(i + 1, points.size() - 1)
	# Distinct source stations can quantize to the same Vector2.
	if _xy(points[a]).distance_squared_to(_xy(points[b])) < 0.000001:
		while a > 0 and _xy(points[a]).distance_squared_to(_xy(points[b])) < 0.000001:
			a -= 1
		while b + 1 < points.size() and _xy(points[a]).distance_squared_to(_xy(points[b])) < 0.000001:
			b += 1
	return (_xy(points[a]) - _xy(points[b])).normalized().orthogonal()


func _marking(mark: Dictionary) -> void:
	if mark.kind in ["none", "curb"] or mark.polyline.size() < 2:
		return
	var color: Color = PAINT.get(mark.color, WHITE)
	var width := float(mark.width) if mark.width > 0 else 0.125
	var lines: Array = mark.get("lines", [])
	if not lines.is_empty():
		for line in lines:
			var line_width := float(line.width) if line.width > 0 else width
			_stroke(mark, PAINT.get(line.color, color), line_width, line.t_offset,
				line.s_offset, line.length, line.space, line.explicit, Pass.DETAIL)
			_stroke(mark, PAINT.get(line.color, color), maxf(0.34, line_width), line.t_offset,
				line.s_offset, line.length, line.space, line.explicit, Pass.MID)
		return
	var styles := String(mark.kind).split(" ", false)
	if styles.is_empty() or styles[0] not in ["solid", "broken", "botts"]:
		return
	# Display cadence for simple roadMark records without detailed line patterns.
	var double := styles.size() == 2 and styles[0] != "botts"
	for i in (2 if double else 1):
		var offset := (0.5 - i) * maxf(width + 0.18, 0.38) if double else 0.0
		var broken := styles[i] == "broken"
		var length := 0.22 if styles[i] == "botts" else 3.0
		var gap := 1.0 if styles[i] == "botts" else (4.0 if broken else 0.0)
		_stroke(mark, color, maxf(0.18, width), offset, 0, length, gap, false, Pass.DETAIL)
	var mid_gap := 4.0 if styles[0] == "broken" and styles[-1] == "broken" else 0.0
	_stroke(mark, color, maxf(0.42 if double else 0.32, width), 0, 0, 3.0, mid_gap, false, Pass.MID)


func _stroke(mark: Dictionary, color: Color, width: float, offset: float, start: float,
		length: float, space: float, explicit: bool, layer: int) -> void:
	var points: Array = mark.polyline
	var stations: Array = mark.stations
	var end := float(stations[-1])
	start += float(stations[0])
	if explicit:
		end = minf(end, start + length)
	var period := length + space
	var dashed := not explicit and space > 0.0 and period >= 0.01
	var n0 := _normal(points, 0)
	for i in range(1, points.size()):
		var n1 := _normal(points, i)
		var s0 := float(stations[i - 1])
		var s1 := float(stations[i])
		var a := _xy(points[i - 1])
		var b := _xy(points[i])
		var first := maxi(0, floori((s0 - start) / period)) if dashed else 0
		var last := ceili((s1 - start) / period) if dashed else 1
		for dash in range(first, last):
			var origin := start + dash * period
			var cursor := maxf(origin, s0)
			var finish := minf(s1, origin + length if dashed else end)
			if finish > cursor:
				var u := (cursor - s0) / (s1 - s0)
				var v := (finish - s0) / (s1 - s0)
				var left := offset + width * 0.5
				var right := offset - width * 0.5
				var z0 := float(points[i - 1].z)
				var z1 := float(points[i].z)
				_paint(layer, lerpf(z0, z1, u), lerpf(z0, z1, v),
					a.lerp(b, u) + n0.lerp(n1, u) * left, a.lerp(b, v) + n0.lerp(n1, v) * left,
					a.lerp(b, v) + n0.lerp(n1, v) * right, a.lerp(b, u) + n0.lerp(n1, u) * right, color)
		n0 = n1


# Stencil coordinates run from the driver's left to right and away from the driver.
# A zero-width StopLine object describes its centre segment, not a filled rectangle.
func _symbol(mark: Dictionary) -> void:
	var forward := Vector2.from_angle(mark.heading)
	var right := forward.orthogonal()
	var center := _xy(mark.center)
	var z := float(mark.center.z)
	if mark.name == "StopLine":
		var across := forward * float(mark.length) * 0.5
		var along := right * (float(mark.width) * 0.5 if mark.width > 0.01 else 0.2)
		if across.length_squared() > 0:
			for layer in [Pass.DETAIL, Pass.MID]:
				_paint(layer, z, z, center - across - along, center + across - along,
					center + across + along, center - across + along, WHITE)
		return
	var span := maxf(mark.length, mark.width)
	var short := minf(mark.length, mark.width)
	if short < 0.1:
		return
	if mark.name in ["Stencil_ArrowType4L", "Stencil_ArrowType4R"]:
		var turn := right if mark.name.ends_with("R") else -right
		var origin := center - turn * short * 0.32
		var bend := origin + forward * span * 0.21
		var w := 0.07 * short
		_segment(origin - forward * span * 0.5, bend + forward * w, w, z)
		_segment(bend, bend + turn * short * 0.48, w, z)
		var base := bend + turn * short * 0.47
		var tip := bend + turn * short * 0.82
		_paint(Pass.DETAIL, z, z, base - forward * span * 0.2, tip, tip, base + forward * span * 0.2, WHITE)
	elif mark.name == "Stencil_STOP":
		span *= 0.84
		var letters := [
			[Vector2(1,1), Vector2(0,1), Vector2(0,0.5), Vector2(1,0.5), Vector2(1,0), Vector2(0,0)],
			[Vector2(0,1), Vector2(1,1), Vector2(0.5,1), Vector2(0.5,0)],
			[Vector2(0,0), Vector2(0,1), Vector2(1,1), Vector2(1,0), Vector2(0,0)],
			[Vector2(0,0), Vector2(0,1), Vector2(1,1), Vector2(1,0.5), Vector2(0,0.5)]]
		for i in letters.size():
			var prev := Vector2.INF
			for p: Vector2 in letters[i]:
				var point := center + right * span * ((i + 0.5) * 0.25 - 0.5 + (p.x - 0.5) * 0.16) + forward * short * (p.y - 0.5) * 0.9
				if prev.is_finite():
					_segment(prev, point, span * 0.03, z)
				prev = point


func _segment(a: Vector2, b: Vector2, half: float, z: float) -> void:
	var dir := (b - a).normalized() * half
	var side := dir.orthogonal()
	_paint(Pass.DETAIL, z, z, a - dir - side, b + dir - side, b + dir + side, a - dir + side, WHITE)


func _crosswalk(crossing: Dictionary) -> void:
	var axis := Vector2.from_angle(crossing.heading)
	var center := _xy(crossing.center)
	var span := float(crossing.length)
	var width := float(crossing.width)
	if width > span:
		axis = axis.orthogonal()
		span = float(crossing.width)
		width = float(crossing.length)
	var count := maxi(1, roundi(span / 1.02))
	var pitch := span / count
	var side := axis.orthogonal() * width * 0.47
	for layer in [Pass.MID, Pass.DETAIL]:
		for i in count:
			var p := center + axis * ((i + 0.5) * pitch - span * 0.5)
			var half := axis * (pitch * 0.25)
			_paint(layer, crossing.center.z, crossing.center.z, p - half - side, p + half - side, p + half + side, p - half + side, WHITE)


func _stop_line(marker: Dictionary, lanes: Array) -> void:
	var axis := Vector2.from_angle(marker.heading)
	var center := _xy(marker.position)
	# Some maps attach the stop marker to just one turn connector, or
	# provide no lane binding. Restrict it to the contiguous inbound lanes.
	var spans := []
	var anchor := Vector2.INF
	var direction := 0.0
	var entry_id := ""
	var nearest := INF
	for lane in lanes:
		if lane.bicycle_only:
			continue
		var span := _cross_section(lane, center, axis, marker.position.z)
		if not span.is_finite():
			continue
		var entry: Dictionary = lanes[lane.predecessors[0]] if lane.is_junction_lane and lane.predecessors.size() == 1 else lane
		spans.append([span, entry.key.road_id])
		var distance := absf(span.x)
		if not marker.lane_indices.is_empty():
			if lane.index not in marker.lane_indices:
				continue
		elif distance > span.y + 0.15:
			continue
		if distance < nearest:
			nearest = distance
			anchor = Vector2(span.x - span.y, span.x + span.y)
			direction = span.z
			entry_id = entry.key.road_id
	if not anchor.is_finite():
		return
	var midpoint := (anchor.x + anchor.y) * 0.5
	spans.sort_custom(func(a: Array, b: Array) -> bool: return absf(a[0].x - midpoint) < absf(b[0].x - midpoint))
	for item in spans:
		var span: Vector3 = item[0]
		if span.z != direction or item[1] != entry_id:
			continue
		if span.x - span.y > anchor.y + 0.2 or span.x + span.y < anchor.x - 0.2:
			continue
		anchor.x = minf(anchor.x, span.x - span.y)
		anchor.y = maxf(anchor.y, span.x + span.y)
	var side := axis.orthogonal() * 0.18
	var a := center + axis * anchor.x
	var b := center + axis * anchor.y
	_paint(Pass.DETAIL, marker.position.z, marker.position.z, a - side, b - side, b + side, a + side, WHITE)


func _paint(layer: int, z0: float, z1: float, a: Vector2, b: Vector2, c: Vector2, d: Vector2, color: Color) -> void:
	_batch((z0 + z1) * 0.5, layer).quad(a, b, c, d, color)


# Lateral offset, half-width and travel direction at the painted cross-section.
static func _cross_section(lane: Dictionary, center: Vector2, axis: Vector2, z: float) -> Vector3:
	var normal := axis.orthogonal()
	var points: Array = lane.polyline
	if _xy(points[0]).distance_to(center) > lane.length + 25.0:
		return Vector3.INF
	for i in range(1, points.size()):
		var a := _xy(points[i - 1])
		var b := _xy(points[i])
		var projection := normal.dot(b - a)
		if absf(projection) < 0.9 * a.distance_to(b) or is_zero_approx(projection):
			continue
		var u := normal.dot(center - a) / projection
		if u < -0.001 or u > 1.001 or absf(lerpf(points[i - 1].z, points[i].z, u) - z) > 0.8:
			continue
		var t := axis.dot(a.lerp(b, u) - center)
		var half := lerpf(lane.widths[i - 1], lane.widths[i], u) * 0.5
		return Vector3(t, half, signf(projection))
	return Vector3.INF


func _guide(points: Array) -> void:
	var stations := [0.0]
	for i in range(1, points.size()):
		stations.append(stations[-1] + _xy(points[i - 1]).distance_to(_xy(points[i])))
	_stroke({"polyline": points, "stations": stations}, GUIDE, 0.22, 0, 0, 1.1, 0.65, false, Pass.GUIDES)
