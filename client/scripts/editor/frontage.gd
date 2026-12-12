extends RefCounted
## Add visual details to free sites along ground-level straight roads.


class Lot:
	var center: Vector2
	var along: Vector2
	var across: Vector2
	var bounds: Rect2

	func _init(origin: Vector2, half_length: Vector2, half_depth: Vector2) -> void:
		center = origin
		along = half_length
		across = half_depth
		var radius := along.abs() + across.abs()
		bounds = Rect2(center - radius, radius * 2.0)

	# Separating axes of the two rectangles, including edge contact.
	func overlaps(other: Lot) -> bool:
		if not bounds.intersects(other.bounds, true):
			return false
		var delta := center - other.center
		for axis: Vector2 in [along, across, other.along, other.across]:
			var reach := absf(along.dot(axis)) + absf(across.dot(axis))
			reach += absf(other.along.dot(axis)) + absf(other.across.dot(axis))
			if absf(delta.dot(axis)) > reach:
				return false
		return true

	func footprint() -> Array:
		var points := []
		for corner: Vector2 in [center - along - across, center + along - across,
				center + along + across, center - along + across]:
			points.append([corner.x, corner.y])
		return points


class Occupancy:
	# Keep long roads out of the small-site index. A 5 km diagonal
	# otherwise fills thousands of cells with the same reference.
	const SIZE := 40.0
	var large: Array[Lot] = []
	var cells := {}

	func add(lot: Lot) -> void:
		var low := Vector2i((lot.bounds.position / SIZE).floor())
		var high := Vector2i((lot.bounds.end / SIZE).floor())
		if high.x - low.x > 3 or high.y - low.y > 3:
			large.append(lot)
			return
		for x in range(low.x, high.x + 1):
			for y in range(low.y, high.y + 1):
				cells.get_or_add(Vector2i(x, y), []).append(lot)

	func blocked(lot: Lot) -> bool:
		if large.any(lot.overlaps):
			return true
		var low := Vector2i((lot.bounds.position / SIZE).floor())
		var high := Vector2i((lot.bounds.end / SIZE).floor())
		for x in range(low.x, high.x + 1):
			for y in range(low.y, high.y + 1):
				var key := Vector2i(x, y)
				if cells.has(key) and cells[key].any(lot.overlaps):
					return true
		return false


static func _point(pair: Array) -> Vector2:
	return Vector2(pair[0], pair[1])


static func _reserve(item: Dictionary) -> Lot:
	if item.has("position"):
		var radius: float = item.crown_diameter * 0.5
		return Lot.new(_point(item.position), Vector2.RIGHT * radius, Vector2.UP * radius)
	# A conservative box also covers concave hand-drawn footprints.
	var bounds := Rect2(_point(item.footprint[0]), Vector2.ZERO)
	for vertex: Array in item.footprint:
		bounds = bounds.expand(_point(vertex))
	return Lot.new(bounds.get_center(), Vector2.RIGHT * bounds.size.x * 0.5, Vector2.UP * bounds.size.y * 0.5)


static func _width(road: Dictionary) -> float:
	return 3.5 * maxi(road.forward, road.reverse)


static func fill(roads: Array, config: Dictionary) -> Dictionary:
	var result := config.duplicate(true)
	result.merge({"seed": 0, "asphalt": true, "bridges": false, "plazas": [], "buildings": [], "trees": []})
	result.streetscape = true
	var occupied := Occupancy.new()
	var ids := {}
	for kind in ["plazas", "buildings", "trees"]:
		for item: Dictionary in result[kind]:
			occupied.add(_reserve(item))
			ids[item.id] = true

	var ordered := roads.duplicate()
	ordered.sort_custom(func(a, b): return a.id < b.id)
	# Reserve every road before placing any objects. The 6 m margin covers
	# junction approaches and sidewalks. The sagitta covers curved decks.
	for road: Dictionary in ordered:
		var a := _point(road.start)
		var b := _point(road.end)
		var axis := (b - a).normalized()
		var pad := _width(road) + 6.0
		occupied.add(Lot.new((a + b) * 0.5, (b - a) * 0.5 + axis * pad,
				axis.orthogonal() * (pad + absf(road.get("bend", 0.0)))))

	for road: Dictionary in ordered:
		if road.get("bend", 0.0) != 0.0 or road.get("elevation", 0.0) != 0.0:
			continue
		var start := _point(road.start)
		var span := _point(road.end) - start
		var axis := span.normalized()
		for side in [-1, 1]:
			var normal := axis.orthogonal() * float(side)
			for kind: String in ["buildings", "trees"]:
				var tree := kind == "trees"
				var count := floori(span.length() / (14.0 if tree else 24.0))
				for i in count:
					var id := "front-%d-%d-%s-%d" % [road.id, side, kind, i]
					if ids.has(id):
						continue
					var rng := RandomNumberGenerator.new()
					rng.seed = hash([int(result.seed), id])
					var site := start + span * ((i + 0.5) / count) + normal * _width(road)
					var lot: Lot
					if tree:
						var radius := rng.randf_range(1.8, 2.5)
						lot = Lot.new(site + normal * 10.0, Vector2.RIGHT * radius, Vector2.UP * radius)
					else:
						var depth := rng.randf_range(6.0, 9.0)
						lot = Lot.new(site + normal * (15.0 + depth),
								axis * rng.randf_range(8.0, 10.5), normal * depth)
					if occupied.blocked(lot):
						continue
					occupied.add(lot)
					ids[id] = true
					if tree:
						result.trees.append({"id": id, "position": [lot.center.x, lot.center.y, 0.0],
								"height": rng.randi_range(6, 10), "crown_diameter": lot.along.x * 2.0})
					else:
						result.buildings.append({"id": id, "footprint": lot.footprint(),
								"height": rng.randi_range(2, 6) * 3.3, "elevation": 0.0})
	return result
