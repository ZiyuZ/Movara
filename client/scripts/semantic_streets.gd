extends RefCounted
## Decorative geometry is independent of the driveable surface and its collider.

const Asset := preload("res://scripts/scene_asset.gd")
const Details := preload("res://scripts/semantic_details.gd")
const STEEL := Color("#414c55")
const CONCRETE := Color("#ada99f")
const COPING := Color("#dcd6c8")
const WALK_HEIGHT := 0.12
const PIER_SPACING := 23.0
const MAX_SHIFT := 9
var _solid := SurfaceTool.new()
var _paving := SurfaceTool.new()
var _lamp := BoxMesh.new()
var _roads: Array
var _obstacles: Array[Obstacle] = []
var _collect_ground := false


class Obstacle:
	var outline: PackedVector2Array
	var bounds: Rect2
	var bottom: float
	var top: float

	func _init(points: PackedVector2Array, low: float, high: float) -> void:
		outline = points
		bounds = Rect2(points[0], Vector2.ZERO)
		for point in points:
			bounds = bounds.expand(point)
		bottom = low
		top = high


static func _map(p: Vector3) -> Vector2:
	return Vector2(p.x, -p.z)


static func _quad(a: Vector3, b: Vector3, c: Vector3, d: Vector3, height: float) -> Obstacle:
	return Obstacle.new(PackedVector2Array([_map(a), _map(b), _map(c), _map(d)]),
		min(a.y, b.y, c.y, d.y) - height, max(a.y, b.y, c.y, d.y))


func _reserve_square(center: Vector2, radius: float, low: float, high: float) -> void:
	var x := Vector2.RIGHT * radius
	var y := Vector2.UP * radius
	_obstacles.append(Obstacle.new(PackedVector2Array([
		center - x - y, center + x - y, center + x + y, center - x + y]), low, high))


func _reserve_ground(network: Dictionary, config: Dictionary) -> void:
	for surface in _roads:
		var edge: Array = surface.outer_boundary
		var inner: Array = surface.inner_boundary
		for i in range(1, edge.size()):
			_obstacles.append(_quad(_world(edge[i - 1]), _world(edge[i]),
				_world(inner[i]), _world(inner[i - 1]), 0.0))
	for item in config.buildings + config.plazas:
		_obstacles.append(Obstacle.new(Details._polygon(item.footprint), item.elevation,
			item.elevation + item.get("height", WALK_HEIGHT)))
	for tree in config.trees:
		var p: Array = tree.position
		_reserve_square(Vector2(p[0], p[1]), tree.crown_diameter * 0.5, p[2], p[2] + tree.height)
	for marker in network.get("signals", []):
		var p := _world(marker.position)
		var offset := float(marker.get("z_offset", 0.0))
		_reserve_square(_map(p), 0.5, p.y - offset, p.y - offset + maxf(offset, 4.5) + 0.65)


static func _world(p: Dictionary) -> Vector3:
	return Vector3(p.x, p.z, -p.y)


func build(root: Node3D, network: Dictionary, config: Dictionary, ground: float) -> void:
	var streets: bool = config.get("streetscape", false)
	var bridges: bool = config.get("bridges", false)
	var plazas: Array = config.get("plazas", [])
	if not streets and not bridges and plazas.is_empty():
		return
	_solid.begin(Mesh.PRIMITIVE_TRIANGLES)
	_paving.begin(Mesh.PRIMITIVE_TRIANGLES)
	var metal := StandardMaterial3D.new()
	metal.albedo_color = STEEL
	_lamp.size = Vector3(0.78, 0.14, 0.34)
	_lamp.material = metal
	# Lane samples share stations across a section. Only use its two outer edges.
	var sections := {}
	_roads = network.get("road_surfaces", [])
	for surface in _roads:
		if surface.is_junction_lane or surface.outer_boundary.size() < 2:
			continue
		var id := [surface.key.road_id, surface.key.section_index]
		var edges: Dictionary = sections.get_or_add(id, {})
		var lane := int(surface.key.lane_id)
		var side := signi(lane)
		if not edges.has(side) or absi(lane) > absi(edges[side].key.lane_id):
			edges[side] = surface
	var spans := []
	_collect_ground = bridges
	var frontages := []
	for edges: Dictionary in sections.values():
		if not edges.has_all([-1, 1]):
			continue
		var left: Array = edges[1].outer_boundary
		var right: Array = edges[-1].outer_boundary
		if bridges and left.any(func(sample: Dictionary) -> bool: return sample.z >= 5.0):
			spans.append([left, right])
		elif streets:
			for side: int in [-1, 1]:
				if edges[side].kind == "driving":
					_walk(root, edges[side].outer_boundary, edges[-side].outer_boundary, frontages)
	for plaza in plazas:
		var polygon := Details._polygon(plaza.footprint)
		var triangles := Geometry2D.triangulate_polygon(polygon)
		triangles.reverse()
		for i in triangles:
			var p := polygon[i]
			_tile(Vector3(p.x, plaza.elevation + WALK_HEIGHT, -p.y), Color("#c6b499"))
	if streets:
		for building in config.buildings:
			_front(building, frontages)
	_collect_ground = false
	if not spans.is_empty():
		_reserve_ground(network, config)
		for span in spans:
			_bridge(span[0], span[1], ground)
	_finish(root, "StreetDetails", _solid, false)
	_finish(root, "Paving", _paving, true)


func _finish(root: Node3D, label: String, builder: SurfaceTool, paved: bool) -> void:
	var material := StandardMaterial3D.new()
	material.vertex_color_use_as_albedo = true
	if paved:
		var tile := Image.create(128, 128, false, Image.FORMAT_RGB8)
		tile.fill(Color("#adaaa6"))
		for i in 4:
			for j in 4:
				tile.fill_rect(Rect2i(i * 32, j * 32, 31, 31), Color.WHITE.darkened(((i + 3 * j) % 5) * 0.016))
		tile.generate_mipmaps()
		material.albedo_texture = ImageTexture.create_from_image(tile)
		material.texture_filter = BaseMaterial3D.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS_ANISOTROPIC
	builder.set_material(material)
	builder.index()
	var mesh := builder.commit()
	if mesh.get_surface_count() == 0:
		return
	var node := MeshInstance3D.new()
	node.name = label
	node.mesh = mesh
	root.add_child(node)


func _tile(p: Vector3, color: Color) -> void:
	_paving.set_normal(Vector3.UP)
	_paving.set_color(color)
	_paving.set_uv(Vector2(p.x, p.z) / 2.0)
	_paving.add_vertex(p)


func _face(a: Vector3, b: Vector3, c: Vector3, d: Vector3, color: Color) -> void:
	_solid.set_color(color)
	_solid.set_normal((c - a).cross(b - a).normalized())
	for p in [a, b, c, a, c, d]:
		_solid.add_vertex(p)


# Front and rear cross-sections allow consecutive bridge spans to share exact ends.
func _prism(a: Vector3, b: Vector3, c: Vector3, d: Vector3, height: float, color: Color) -> void:
	if _collect_ground:
		_obstacles.append(_quad(a, b, c, d, height))
	if (c - a).cross(b - a).y < 0:
		var swap := b
		b = d
		d = swap
	var h := Vector3.DOWN * height
	_face(a, b, c, d, color)
	_face(d + h, c + h, b + h, a + h, color)
	_face(a, a + h, b + h, b, color)
	_face(b, b + h, c + h, c, color)
	_face(c, c + h, d + h, d, color)
	_face(d, d + h, a + h, a, color)


func _box(center: Vector3, axis: Vector3, size: Vector3, color: Color) -> void:
	var x := axis * size.x * 0.5
	var z := axis.cross(Vector3.UP) * size.z * 0.5
	var top := center + Vector3.UP * size.y * 0.5
	_prism(top - x - z, top + x - z, top + x + z, top - x + z, size.y, color)


func _walk(root: Node3D, edge: Array, opposite: Array, frontages: Array) -> void:
	var length := 0.0
	for i in range(1, edge.size()):
		length += _world(edge[i - 1]).distance_to(_world(edge[i]))
	var spacing := length / maxf(1, roundf(length / 28.0))
	var next := spacing * 0.5
	var start := _world(edge[0])
	var outer := (_world(edge[0]) - _world(opposite[0])).normalized()
	for i in range(1, edge.size()):
		var end := _world(edge[i])
		var outward := (end - _world(opposite[i])).normalized()
		var a := start + Vector3.UP * WALK_HEIGHT
		var b := end + Vector3.UP * WALK_HEIGHT
		var c := b + outward * 3.0
		var d := a + outer * 3.0
		_prism(a, b, c, d, 0.25, CONCRETE)
		_prism(a + Vector3.UP * 0.015, b + Vector3.UP * 0.015,
			b + outward * 0.2 + Vector3.UP * 0.015, a + outer * 0.2 + Vector3.UP * 0.015, 0.16, COPING)
		var points := [a, b, c, a, c, d]
		if (c - a).cross(b - a).y < 0:
			points.reverse()
		for p: Vector3 in points:
			_tile(p + Vector3.UP * 0.005, Color("#c6c2ba"))
		frontages.append([d, c])
		var step := start.distance_to(end)
		while next < step and length >= 14.0:
			_light(root, a.lerp(b, next / step), outer.lerp(outward, next / step).normalized())
			next += spacing
		next -= step
		start = end
		outer = outward


func _light(root: Node3D, edge: Vector3, outwards: Vector3) -> void:
	var base := edge + outwards * 0.55
	if not _lamp_clear(base):
		return
	_box(base + Vector3.UP * 0.28, outwards, Vector3(0.27, 0.56, 0.27), STEEL)
	_box(base + Vector3.UP * 3.8, outwards, Vector3(0.13, 7.6, 0.13), STEEL)
	_box(base + Vector3.UP * 7.54 - outwards * 0.85, outwards, Vector3(1.7, 0.095, 0.095), STEEL)
	var head := MeshInstance3D.new()
	head.mesh = _lamp
	head.position = base + Vector3.UP * 7.54 - outwards * 1.96
	head.rotation.y = atan2(-outwards.z, outwards.x)
	if _collect_ground:
		_reserve_square(_map(head.position), 0.43, head.position.y - 0.07, head.position.y + 0.07)
	Asset.set_role(head, Asset.Role.STREETLIGHT)
	root.add_child(head)


func _front(building: Dictionary, frontages: Array) -> void:
	var outline := Details._polygon(building.footprint)
	var base := float(building.elevation)
	var height := float(building.height)
	var nearest := INF
	var door := Vector3.ZERO
	var sidewalk := Vector3.ZERO
	var along := Vector3.ZERO
	for i in outline.size():
		var a := Vector3(outline[i - 1].x, base, -outline[i - 1].y)
		var b := Vector3(outline[i].x, base, -outline[i].y)
		var axis := a.direction_to(b)
		var center := (a + b) * 0.5
		var width := a.distance_to(b)
		_box(center + Vector3.UP * height, axis, Vector3(width + 0.12, 0.28, 0.25), COPING)
		_box(center + Vector3.UP * 0.16, axis, Vector3(width, 0.45, 0.19), STEEL)
		if width < 4 or height < 3.4:
			continue
		for segment in frontages:
			var p := Geometry3D.get_closest_point_to_segment(center, segment[0], segment[1])
			if (p - center).dot(axis.cross(Vector3.UP)) <= 0:
				continue
			var distance := center.distance_squared_to(p)
			if distance < nearest:
				nearest = distance
				door = center
				along = axis
				sidewalk = p
	if nearest == INF:
		return
	var normal := along.cross(Vector3.UP)
	var accent := Color("#a65238") if hash(building.id) % 2 else Color("#2f716e")
	_box(door + normal * 0.12 + Vector3.UP * 1.5, along, Vector3(3.2, 3, 0.24), STEEL)
	_box(door + normal * 0.72 + Vector3.UP * 3, along, Vector3(3.8, 0.24, 1.44), accent)
	for side: int in [-1, 1]:
		_box(door + normal * 0.24 + Vector3.UP * 1.46 + along * side * 0.63, along, Vector3(1.16, 2.42, 0.06), Color("#457185"))
		_box(door + normal * 0.3 + Vector3.UP * 1.2 + along * side * 0.15, along, Vector3(0.05, 0.62, 0.07), COPING)
	_box(door + normal * 0.68 + Vector3.UP * 0.04, along, Vector3(3.6, 0.22, 1.36), CONCRETE)
	var run := (sidewalk - door).dot(normal)
	if run > 1.4 and run < 18 and absf((sidewalk - door).dot(along)) < 1:
		_box(door + normal * run * 0.5, along, Vector3(2.1, 0.23, run), CONCRETE)


func _bridge(left: Array, right: Array, ground: float) -> void:
	var a := _world(left[0])
	var b := _world(right[0])
	var stations := PackedFloat64Array([0.0])
	const depth := 0.85
	for i in range(1, left.size()):
		var c := _world(right[i])
		var d := _world(left[i])
		var gap := Vector3.DOWN * 0.015
		_prism(a + gap, b + gap, c + gap, d + gap, depth - 0.015, CONCRETE)
		for side: int in [-1, 1]:
			var p := a if side == 1 else b
			var q := d if side == 1 else c
			var u := (a - b).normalized() * side
			var v := (d - c).normalized() * side
			_prism(p, q, q + v * 0.4, p + u * 0.4, depth, STEEL)
			for level: float in [0.65, 1.05]:
				var h := Vector3.UP * level
				_prism(p + h + u * 0.06, q + h + v * 0.06, q + h + v * 0.34, p + h + u * 0.34,
					0.65 if level < 1 else 0.12, COPING)
			_box(p + u * 0.2 + Vector3.UP * 0.82, u, Vector3(0.12, 0.4, 0.12), STEEL)
		var start := (a + b) * 0.5
		var end := (c + d) * 0.5
		stations.append(stations[-1] + start.distance_to(end))
		a = d
		b = c
	# Try nearby stations on both sides, keeping adjacent supports separated.
	var nominal := 7.0
	var previous := -INF
	while nominal < stations[-1]:
		for attempt in range(2 * MAX_SHIFT + 1):
			var shift := ceilf(attempt * 0.5) * (1 if attempt % 2 else -1)
			var station := nominal + shift
			if station < 1 or station > stations[-1] - 1 or station - previous < PIER_SPACING - MAX_SHIFT:
				continue
			var i := stations.bsearch(station)
			var t := inverse_lerp(stations[i - 1], stations[i], station)
			var l := _world(left[i - 1]).lerp(_world(left[i]), t)
			var r := _world(right[i - 1]).lerp(_world(right[i]), t)
			if _pier(l, r, ground, depth):
				previous = station
				break
		nominal += PIER_SPACING


func _pier(left: Vector3, right: Vector3, ground: float, depth: float) -> bool:
	var top := (left + right) * 0.5 - Vector3.UP * depth
	var height := top.y - ground
	if height <= 1.0:
		return false
	var across := (right - left).slide(Vector3.UP).normalized()
	var shaft := Vector3(2.1, height, 1.45)
	var cap := Vector3(left.distance_to(right) * 0.8, 0.76, 1.6)
	# Reserve the full projection of both boxes with a small clearance.
	var x := across * (maxf(shaft.x, cap.x) * 0.5 + 0.15)
	var z := across.cross(Vector3.UP) * (maxf(shaft.z, cap.z) * 0.5 + 0.15)
	var pier := _quad(top - x - z, top + x - z, top + x + z, top - x + z, height)
	for obstacle in _obstacles:
		if obstacle.bottom > top.y or obstacle.top < ground or not obstacle.bounds.intersects(pier.bounds):
			continue
		if not Geometry2D.intersect_polygons(obstacle.outline, pier.outline).is_empty():
			return false
	_obstacles.append(pier)
	_box(top - Vector3.UP * height * 0.5, across, shaft, CONCRETE)
	_box(top - Vector3.UP * cap.y * 0.5, across, cap, COPING)
	return true


func _lamp_clear(point: Vector3) -> bool:
	for surface in _roads:
		var edge: Array = surface.outer_boundary
		if edge.size() < 2:
			continue
		var inner: Array = surface.inner_boundary
		var a := (_world(edge[0]) + _world(inner[0])) * 0.5
		for i in range(1, edge.size()):
			var b := (_world(edge[i]) + _world(inner[i])) * 0.5
			var radius := b.distance_to(_world(edge[i])) + 2.8
			# Sample height at the closest station. A ramp can start at ground level.
			var delta := Vector2(b.x - a.x, b.z - a.z)
			var offset := Vector2(point.x - a.x, point.z - a.z)
			var t := clampf(offset.dot(delta) / maxf(delta.length_squared(), 0.000001), 0, 1)
			if (offset - delta * t).length_squared() < radius * radius:
				var dz := lerpf(a.y, b.y, t) - point.y
				if dz > 0.1 and dz <= 8.6:
					return false
			a = b
	return true
