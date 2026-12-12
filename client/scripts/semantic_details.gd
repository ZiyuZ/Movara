extends RefCounted
## Appearance only. The author supplies surveyed footprints and tree roots in map coordinates.

const Vegetation := preload("res://scripts/scene_vegetation.gd")


static func read_config(path: String) -> Dictionary:
	var config: Variant = {}
	if not path.is_empty() and FileAccess.file_exists(path):
		var json := JSON.new()
		if json.parse(FileAccess.get_file_as_string(path)) != OK:
			return {"ok": false, "error": "%s:%d %s" % [path, json.get_error_line(), json.get_error_message()]}
		config = json.data
	if not config is Dictionary:
		return {"ok": false, "error": "Expected a scene object in " + path}
	var error := _validate(config)
	if not error.is_empty():
		return {"ok": false, "error": path + ": " + error}
	return {"ok": true, "config": config}


static func _number(value: Variant) -> bool:
	return (value is float or value is int) and is_finite(value) and absf(value) <= 1.0e8


static func _point(value: Variant, dimensions: int) -> bool:
	return value is Array and value.size() == dimensions and value.all(_number)


static func _validate(config: Dictionary) -> String:
	var defaults := {"seed": 0, "asphalt": true, "buildings": [], "trees": []}
	for key in config:
		if not defaults.has(key):
			return "Unknown scene option " + key
	config.merge(defaults)
	if not _number(config.seed) or config.seed != int(config.seed) or not config.asphalt is bool:
		return "Expected an integer seed and a boolean asphalt flag"
	config.seed = int(config.seed)
	var ids := {}
	for kind in ["buildings", "trees"]:
		if not config[kind] is Array:
			return "Expected an array of " + kind
		for item in config[kind]:
			if not item is Dictionary or not item.get("id") is String or item.id.strip_edges().is_empty():
				return "Missing ID in " + kind
			if ids.has(item.id):
				return "Duplicate object ID " + item.id
			ids[item.id] = true
			if not _number(item.get("height")) or item.height <= 0:
				return "Invalid height for " + item.id
			if kind == "trees":
				if not _point(item.get("position"), 3) or not _number(item.get("crown_diameter")) or item.crown_diameter <= 0:
					return "Invalid position or crown_diameter for " + item.id
			elif not _number(item.get("elevation")) or not _valid_polygon(item.get("footprint")):
				return "Invalid elevation or footprint for " + item.id
		config[kind].sort_custom(func(a, b): return a.id < b.id)
	return ""


static func _polygon(points: Array) -> PackedVector2Array:
	var polygon := PackedVector2Array()
	for p in points:
		polygon.append(Vector2(p[0], p[1]))
	if Geometry2D.is_polygon_clockwise(polygon):
		polygon.reverse()
	return polygon


static func _valid_polygon(value: Variant) -> bool:
	if not value is Array or value.size() < 3:
		return false
	for p in value:
		if not _point(p, 2):
			return false
	if value.front() == value.back():
		value.pop_back()
	var polygon := _polygon(value)
	var count := polygon.size()
	if count < 3 or Geometry2D.triangulate_polygon(polygon).size() != 3 * (count - 2):
		return false
	for i in count:
		var a := polygon[i]
		var b := polygon[(i + 1) % count]
		if a == b:
			return false
		for j in range(i + 2, count):
			if i == 0 and j == count - 1:
				continue
			var c := polygon[j]
			var d := polygon[(j + 1) % count]
			if Geometry2D.segment_intersects_segment(a, b, c, d) != null:
				return false
			if Geometry2D.get_closest_point_to_segment(c, a, b) == c or Geometry2D.get_closest_point_to_segment(a, c, d) == a:
				return false
	return true


static func texture_asphalt(material: StandardMaterial3D, seed_value: int) -> void:
	var noise := FastNoiseLite.new()
	noise.seed = seed_value
	noise.frequency = 0.012
	var tile := noise.get_seamless_image(512, 512)
	var rng := RandomNumberGenerator.new()
	rng.seed = seed_value
	var pixels := tile.get_data()
	for i in pixels.size():
		pixels[i] = clampi(180 + int(pixels[i] * 0.18) + rng.randi_range(-32, 32), 0, 255)
	tile.set_data(512, 512, false, Image.FORMAT_L8, pixels)
	tile.generate_mipmaps()
	material.albedo_color = Color("#6b707a")
	material.albedo_texture = ImageTexture.create_from_image(tile)
	material.roughness_texture = material.albedo_texture
	material.roughness = 1.0
	material.texture_filter = BaseMaterial3D.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS_ANISOTROPIC


static func _facade() -> StandardMaterial3D:
	var tile := Image.create(128, 128, false, Image.FORMAT_RGB8)
	tile.fill(Color("#d3c9b7"))
	tile.fill_rect(Rect2i(0, 0, 128, 5), Color("#a99e8d"))
	tile.fill_rect(Rect2i(18, 24, 92, 73), Color("#746f66"))
	tile.fill_rect(Rect2i(22, 30, 84, 62), Color("#4d6473"))
	tile.fill_rect(Rect2i(22, 30, 84, 15), Color("#78929f"))
	tile.fill_rect(Rect2i(62, 30, 4, 62), Color("#d7d4c9"))
	tile.fill_rect(Rect2i(15, 96, 98, 5), Color("#eee8dd"))
	tile.generate_mipmaps()
	var material := StandardMaterial3D.new()
	material.albedo_texture = ImageTexture.create_from_image(tile)
	return material


static func add_buildings(root: Node3D, buildings: Array) -> void:
	if buildings.is_empty():
		return
	var facade := _facade()
	var roof := StandardMaterial3D.new()
	roof.albedo_color = Color("#736f69")
	for item in buildings:
		var polygon := _polygon(item.footprint)
		var up := Vector3.UP * float(item.height)
		var floors := maxi(1, roundi(item.height / 3.3))
		var walls := SurfaceTool.new()
		walls.begin(Mesh.PRIMITIVE_TRIANGLES)
		walls.set_material(facade)
		for i in polygon.size():
			var a := Vector3(polygon[i - 1].x, 0, -polygon[i - 1].y)
			var b := Vector3(polygon[i].x, 0, -polygon[i].y)
			var bays := maxi(1, roundi(a.distance_to(b) / 3.0))
			walls.set_normal((b - a).cross(Vector3.UP).normalized())
			for uv: Vector2 in [Vector2.ZERO, Vector2.ONE, Vector2.DOWN, Vector2.ZERO, Vector2.RIGHT, Vector2.ONE]:
				walls.set_uv(uv * Vector2(bays, floors))
				walls.add_vertex(a.lerp(b, uv.x) + up * (1.0 - uv.y))
		var mesh := walls.commit()
		var top := SurfaceTool.new()
		top.begin(Mesh.PRIMITIVE_TRIANGLES)
		top.set_material(roof)
		top.set_normal(Vector3.UP)
		var indices := Geometry2D.triangulate_polygon(polygon)
		indices.reverse()
		for index in indices:
			var p := polygon[index]
			top.add_vertex(Vector3(p.x, up.y, -p.y))
		top.commit(mesh)
		var node := MeshInstance3D.new()
		node.name = "Building_%d" % root.get_child_count()
		node.set_meta("building_id", item.id)
		node.position.y = item.elevation
		node.mesh = mesh
		root.add_child(node)


static func _tree() -> Mesh:
	var trunk := CylinderMesh.new()
	trunk.top_radius = 0.012
	trunk.bottom_radius = 0.036
	trunk.height = 0.65
	trunk.radial_segments = 8
	trunk.rings = 0
	var bark := StandardMaterial3D.new()
	bark.albedo_color = Color("#644d3b")
	var wood := SurfaceTool.new()
	wood.append_from(trunk, 0, Transform3D(Basis.IDENTITY, Vector3.UP * 0.325))
	wood.set_material(bark)
	var mesh := wood.commit()
	var cluster := SphereMesh.new()
	cluster.radius = 0.5
	cluster.height = 1.0
	cluster.radial_segments = 10
	cluster.rings = 5
	var crown := SurfaceTool.new()
	crown.append_from(cluster, 0, Transform3D(Basis.from_scale(Vector3(0.68, 0.56, 0.68)), Vector3.UP * 0.72))
	for i in 8:
		var center := Vector3(0.22, 0.58 + 0.06 * sin(i * 2.4), 0).rotated(Vector3.UP, i * TAU / 8)
		crown.append_from(cluster, 0, Transform3D(Basis.from_scale(Vector3(0.56, 0.42, 0.56)), center))
	var leaves := StandardMaterial3D.new()
	leaves.albedo_color = Color("#50723b")
	crown.set_material(leaves)
	crown.commit(mesh)
	return mesh


static func add_trees(root: Node3D, config: Dictionary, data: Dictionary) -> void:
	if config.trees.is_empty():
		return
	var cells := {}
	for tree in config.trees:
		var p: Array = tree.position
		var key := Vector2i(floori(p[0] / Vegetation.CELL_SIZE), floori(p[1] / Vegetation.CELL_SIZE))
		cells.get_or_add(key, []).append(tree)
	var mesh := _tree()
	for cell: Array in cells.values():
		var transforms: Array[Transform3D] = []
		var ids := PackedStringArray()
		for tree in cell:
			var p: Array = tree.position
			var angle := hash([config.seed, tree.id]) * TAU / 4294967296.0
			var scale := Vector3(tree.crown_diameter, tree.height, tree.crown_diameter)
			var basis := Basis(Vector3.UP, angle).scaled(scale)
			transforms.append(Transform3D(basis, Vector3(p[0], p[2], -p[1])))
			ids.append(tree.id)
		var batch := Vegetation.add_batch(root, mesh, 1, transforms, [], data)
		batch.set_meta("instance_ids", ids)
		batch.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_ON
