extends RefCounted
## The author supplies surveyed footprints and tree roots in map coordinates.

const Asset := preload("res://scripts/scene_asset.gd")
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
	var defaults := {"seed": 0, "asphalt": true, "streetscape": false, "bridges": false,
		"buildings": [], "trees": [], "plazas": []}
	for key in config:
		if not defaults.has(key):
			return "Unknown scene option " + key
	config.merge(defaults)
	if not _number(config.seed) or config.seed != int(config.seed) or not config.asphalt is bool:
		return "Expected an integer seed and a boolean asphalt flag"
	config.seed = int(config.seed)
	for option in ["streetscape", "bridges"]:
		if not config[option] is bool:
			return "Expected a boolean " + option + " flag"
	var ids := {}
	for kind in ["buildings", "trees", "plazas"]:
		if not config[kind] is Array:
			return "Expected an array of " + kind
		for item in config[kind]:
			if not item is Dictionary or not item.get("id") is String or item.id.strip_edges().is_empty():
				return "Missing ID in " + kind
			if ids.has(item.id):
				return "Duplicate object ID " + item.id
			ids[item.id] = true
			if kind != "plazas" and (not _number(item.get("height")) or item.height <= 0):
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


static func _facade(tint: Color) -> StandardMaterial3D:
	# Four bays by four storeys. The roughness mask separates reflective glazing
	# from painted walls without adding a surface per window.
	var tile := Image.create(512, 512, false, Image.FORMAT_RGB8)
	var rough := Image.create(512, 512, false, Image.FORMAT_L8)
	rough.fill(Color("#eeeeee"))
	tile.fill(tint)
	for row in 4:
		for col in 4:
			var x := col * 128
			var y := row * 128
			var shade := (row * 7 + col * 11) % 5
			tile.fill_rect(Rect2i(x, y, 128, 2), tint.darkened(0.18))
			tile.fill_rect(Rect2i(x, y + 2, 128, 3), tint.lightened(0.16))
			tile.fill_rect(Rect2i(x + 15, y + 19, 98, 83), tint.darkened(0.38))
			tile.fill_rect(Rect2i(x + 18, y + 24, 92, 76), Color("#26353e"))
			for pane in 2:
				var glass := Rect2i(x + 21 + pane * 45, y + 27, 41, 70)
				tile.fill_rect(glass, Color("#557081").darkened(shade * 0.08))
				rough.fill_rect(glass, Color("#303030"))
				if shade > 2:
					tile.fill_rect(Rect2i(glass.position, Vector2i(41, (shade - 2) * 14)), Color("#9b9d95"))
			tile.fill_rect(Rect2i(x + 13, y + 102, 102, 4), tint.lightened(0.24))
			tile.fill_rect(Rect2i(x + 13, y + 106, 102, 3), tint.darkened(0.28))
	tile.generate_mipmaps()
	rough.generate_mipmaps()
	var material := StandardMaterial3D.new()
	material.albedo_texture = ImageTexture.create_from_image(tile)
	material.roughness_texture = ImageTexture.create_from_image(rough)
	material.texture_filter = BaseMaterial3D.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS_ANISOTROPIC
	return material


static func _add_obstacle(parent: Node3D, faces: PackedVector3Array) -> void:
	var body := StaticBody3D.new()
	body.collision_layer = Asset.OBSTACLE_LAYER
	body.collision_mask = 0
	var collider := CollisionShape3D.new()
	var shape := ConcavePolygonShape3D.new()
	shape.set_faces(faces)
	collider.shape = shape
	body.add_child(collider)
	parent.add_child(body)


static func add_buildings(root: Node3D, buildings: Array) -> void:
	if buildings.is_empty():
		return
	var palette := [Color("#ded9ce"), Color("#b5896f"), Color("#919fa7"), Color("#cabba2")]
	var facades := {}
	var roof := StandardMaterial3D.new()
	roof.albedo_color = Color("#736f69")
	for item in buildings:
		var polygon := _polygon(item.footprint)
		var up := Vector3.UP * float(item.height)
		var floors := maxi(1, roundi(item.height / 3.3))
		var walls := SurfaceTool.new()
		walls.begin(Mesh.PRIMITIVE_TRIANGLES)
		var style := int(hash(item.id)) % palette.size()
		if not facades.has(style):
			facades[style] = _facade(palette[style])
		walls.set_material(facades[style])
		for i in polygon.size():
			var a := Vector3(polygon[i - 1].x, 0, -polygon[i - 1].y)
			var b := Vector3(polygon[i].x, 0, -polygon[i].y)
			var bays := maxi(1, roundi(a.distance_to(b) / 3.0))
			walls.set_normal((b - a).cross(Vector3.UP).normalized())
			for uv: Vector2 in [Vector2.ZERO, Vector2.ONE, Vector2.DOWN, Vector2.ZERO, Vector2.RIGHT, Vector2.ONE]:
				walls.set_uv(uv * Vector2(bays, floors) * 0.25)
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
		Asset.set_role(node, Asset.Role.BUILDING)
		node.set_meta("building_id", item.id)
		node.position.y = item.elevation
		node.mesh = mesh
		_add_obstacle(node, mesh.get_faces())
		root.add_child(node)


static func _leaf_material() -> StandardMaterial3D:
	# Cutout leaf sprays cast broken shadows without transparent draw ordering.
	var mask := Image.create(128, 128, false, Image.FORMAT_RGBA8)
	var rng := RandomNumberGenerator.new()
	rng.seed = 296
	for i in 160:
		var angle := rng.randf_range(0, TAU)
		var center := Vector2(64, 64) + Vector2.from_angle(angle) * sqrt(rng.randf()) * 54
		var tint := Color("#87a354").darkened(rng.randf_range(0.0, 0.46))
		var axis := Vector2.from_angle(angle + rng.randf_range(-0.8, 0.8))
		for u in range(-7, 8):
			var half := roundi(3.5 * (1.0 - absf(u) / 8.0))
			for v in range(-half, half + 1):
				mask.set_pixelv(Vector2i(center + axis * u + axis.orthogonal() * v), tint)
	mask.fix_alpha_edges()
	mask.generate_mipmaps()
	var leaves := StandardMaterial3D.new()
	leaves.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
	leaves.alpha_scissor_threshold = 0.38
	leaves.cull_mode = BaseMaterial3D.CULL_DISABLED
	leaves.albedo_texture = ImageTexture.create_from_image(mask)
	leaves.vertex_color_use_as_albedo = true
	leaves.roughness = 0.94
	return leaves


static func _tree(trunk_faces: PackedVector3Array) -> Mesh:
	var rng := RandomNumberGenerator.new()
	rng.seed = 841
	var trunk := CylinderMesh.new()
	trunk.top_radius = 0.008
	trunk.bottom_radius = 0.033
	trunk.height = 0.79
	trunk.radial_segments = 9
	trunk.rings = 0
	var bark := StandardMaterial3D.new()
	bark.albedo_color = Color("#645342")
	var wood := SurfaceTool.new()
	var offset := Transform3D(Basis.IDENTITY, Vector3.UP * trunk.height * 0.5)
	wood.append_from(trunk, 0, offset)
	trunk_faces.append_array(offset * trunk.get_faces())
	wood.set_material(bark)
	var crown := SurfaceTool.new()
	crown.begin(Mesh.PRIMITIVE_TRIANGLES)
	crown.set_material(_leaf_material())
	var limb := CylinderMesh.new()
	limb.radial_segments = 5
	limb.rings = 0
	limb.top_radius = 0.003
	limb.bottom_radius = 0.016
	for i in 26:
		var t := i / 25.0
		var base := Vector3.UP * (0.29 + 0.46 * t)
		var radius := (0.22 + 0.08 * sin(t * PI)) * (1 - pow(t, 4.0))
		var tip := Vector3(radius, 0.49 + 0.39 * t, 0).rotated(Vector3.UP, i * 2.4)
		limb.height = base.distance_to(tip)
		var rotation := Basis(Quaternion(Vector3.UP, (tip - base).normalized()))
		wood.append_from(limb, 0, Transform3D(rotation, (base + tip) * 0.5))
		for j in 32:
			var n := Vector3(rng.randfn(), rng.randfn(), rng.randfn()).normalized()
			var center := tip + n * Vector3(0.13, 0.069, 0.13) * rng.randf_range(0.3, 1.0)
			var axis := Vector3.UP.cross(n).normalized()
			var radius_m := rng.randf_range(0.05, 0.09)
			crown.set_color(Color.WHITE.darkened(rng.randf_range(0.0, 0.35)))
			crown.set_normal(n)
			for uv: Vector2 in [Vector2.ZERO, Vector2.ONE, Vector2.RIGHT, Vector2.ZERO, Vector2.DOWN, Vector2.ONE]:
				var spread := axis * (uv.x - 0.5) + n.cross(axis) * (uv.y - 0.5)
				var p := center + spread * radius_m * 2.0
				var horizontal := Vector2(p.x, p.z).limit_length(0.5)
				crown.set_uv(uv)
				crown.add_vertex(Vector3(horizontal.x, minf(1.0, p.y), horizontal.y))
	var mesh := wood.commit()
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
	var trunk_faces := PackedVector3Array()
	var mesh := _tree(trunk_faces)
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
		# Keep one static body per cell and leave the branches and leaves permeable.
		var faces := PackedVector3Array()
		for placement in transforms:
			faces.append_array(placement * trunk_faces)
		_add_obstacle(batch, faces)
		batch.set_meta("instance_ids", ids)
		batch.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_ON
