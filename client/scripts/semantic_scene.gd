extends "res://scripts/road_map_layer.gd"
## Render an OpenDRIVE-only map using the same strips and paint as the digital map.

const VERSION := 10
const Streets := preload("res://scripts/semantic_streets.gd")
const Asset := preload("res://scripts/scene_asset.gd")
const Role := Asset.Role
const Details := preload("res://scripts/semantic_details.gd")
const ASPHALT_3D := Color("#555961")
const CONCRETE := Color("#b4afa3")
const STEEL := Color("#505762")
var _triangles := {}
var _materials := {}


static func cache_key(network: String, config: Dictionary) -> String:
	return JSON.stringify([VERSION, Engine.get_version_info().hex, network, config], "", true, true).sha256_text()


static func _world(p: Dictionary) -> Vector3:
	return Vector3(p.x, p.z, -p.y)


static func _at(p: Vector2, height: float) -> Vector3:
	return Vector3(p.x, height, -p.y)


func _material(color: Color) -> StandardMaterial3D:
	if not _materials.has(color):
		var mat := StandardMaterial3D.new()
		mat.albedo_color = color
		mat.roughness = 0.88
		if color in [Color.WHITE, Color("#cb2029")]:
			mat.emission_enabled = true
			mat.emission = color
			mat.emission_energy_multiplier = 0.65
		_materials[color] = mat
	return _materials[color]


func _triangle(kind: int, color: Color, a: Vector3, b: Vector3, c: Vector3) -> void:
	var normal := (c - a).cross(b - a)
	if absf(normal.y) < 0.000001:
		return
	var key := [kind, color]
	if not _triangles.has(key):
		var builder := SurfaceTool.new()
		builder.begin(Mesh.PRIMITIVE_TRIANGLES)
		builder.set_material(_material(color))
		_triangles[key] = builder
	var mesh: SurfaceTool = _triangles[key]
	# Lanes on opposite sides of the reference line have opposite winding.
	mesh.set_normal(normal.normalized() if normal.y > 0 else -normal.normalized())
	for p: Vector3 in [a, b if normal.y > 0 else c, c if normal.y > 0 else b]:
		if kind == Role.ROAD:
			mesh.set_uv(Vector2(p.x, -p.z) / 8.0)
		mesh.add_vertex(p)


func _quad(kind: int, color: Color, a: Vector3, b: Vector3, c: Vector3, d: Vector3) -> void:
	_triangle(kind, color, a, b, c)
	_triangle(kind, color, a, c, d)


func _surface(surface: Dictionary) -> void:
	var kind := Role.ROAD
	var color := ASPHALT_3D
	match surface.kind:
		"none":
			return
		"sidewalk", "curb", "border", "island":
			kind = Role.CURB if surface.kind == "curb" else Role.SIDEWALK
			color = CONCRETE
		"median", "grass":
			kind = Role.GROUND
			color = Color("#86986b")
		"shoulder", "parking", "stop":
			color = ASPHALT_3D if surface.is_junction_lane else Color("#67696b")
	var inner: Array = surface.inner_boundary
	var outer: Array = surface.outer_boundary
	for i in range(1, inner.size()):
		_quad(kind, color, _world(inner[i - 1]), _world(inner[i]), _world(outer[i]), _world(outer[i - 1]))


func _seam(a: Vector2, b: Vector2, c: Vector2, za: float, zb: float, zc: float) -> void:
	_triangle(Role.ROAD, ASPHALT_3D, _at(a, za), _at(b, zb), _at(c, zc))


func _paint(layer: int, z0: float, z1: float, a: Vector2, b: Vector2, c: Vector2, d: Vector2, color: Color) -> void:
	if layer == Pass.DETAIL:
		_quad(Role.MARKING, color, _at(a, z0 + 0.02), _at(b, z1 + 0.02),
			_at(c, z1 + 0.02), _at(d, z0 + 0.02))


func _mesh(parent: Node3D, key: String, mesh: Mesh, pos := Vector3.ZERO) -> MeshInstance3D:
	var node := MeshInstance3D.new()
	node.name = key
	node.mesh = mesh
	node.position = pos
	parent.add_child(node)
	return node


func _disc(parent: Node3D, key: String, radius: float, sides: int, color: Color, pos: Vector3) -> MeshInstance3D:
	var disc := CylinderMesh.new()
	disc.radial_segments = sides
	disc.top_radius = radius
	disc.bottom_radius = radius
	disc.height = 0.025
	disc.material = _material(color)
	var node := _mesh(parent, key, disc, pos)
	node.rotation.x = PI * 0.5
	if sides == 8:
		node.rotate_object_local(Vector3.UP, PI / sides)
	return node


func add_fixture(root: Node3D, marker: Dictionary, streetscape := false) -> void:
	var light: bool = marker.signal_group != null
	var kind: String = marker.sign.kind if marker.sign is Dictionary else ""
	if not light and kind not in ["stop", "yield", "speed_limit"]:
		return
	var head := Node3D.new()
	head.name = "Signal_" + str(marker.id).validate_node_name()
	root.add_child(head)
	head.position = _world(marker.position)
	head.rotation.y = float(marker.heading) - PI * 0.5
	# The source point may be at the pole foot or already at sign height.
	var offset := float(marker.get("z_offset", 0.0))
	var height := maxf(offset, 4.5 if light else 2.2)
	head.position.y += height - offset
	var pole := CylinderMesh.new()
	pole.top_radius = 0.048
	pole.bottom_radius = 0.065
	pole.height = height
	pole.material = _material(STEEL)
	var post := _mesh(head, "Post", pole, Vector3.DOWN * height * 0.5 + Vector3.FORWARD * 0.075)
	Asset.set_role(post, Role.SIGNAL_POST)
	if light:
		if streetscape:
			var rim := BoxMesh.new()
			rim.size = Vector3(0.54, 1.30, 0.045)
			rim.material = _material(Color("#e2b557"))
			_mesh(head, "Backplate", rim, Vector3.FORWARD * 0.075)
		var box := BoxMesh.new()
		box.size = Vector3(0.44, 1.2, 0.24)
		box.material = _material(Color("#252a30"))
		_mesh(head, "Housing", box)
		for i in 3:
			var color: String = ["Red", "Yellow", "Green"][i]
			var center := Vector3(0, (1 - i) * 0.37, 0.135)
			var tint := Color.WHITE
			if streetscape:
				_disc(head, color + "Socket", 0.17, 20, Color("#10151b"), center)
				center.z += 0.028
				# The live simulation overrides the lens material and visibility.
				tint = [Color("#cb2029"), Color("#534325"), Color("#183d37")][i]
			var lens := _disc(head, color, 0.15, 16, tint, center)
			Asset.set_signal(lens, color, marker.signal_group)
		return
	var stop := kind == "stop"
	var speed := kind == "speed_limit"
	var sides := 8 if stop else (32 if speed else 3)
	var red := Color("#cb2029")
	_disc(head, "Border", 0.47, sides, Color.WHITE if stop else red, Vector3.ZERO)
	_disc(head, "Face", 0.43 if stop else 0.34, sides, red if stop else Color.WHITE, Vector3.BACK * 0.028)
	if stop or speed:
		var text := TextMesh.new()
		text.text = "STOP" if stop else str(roundi(marker.sign.mps * 3.6))
		text.font_size = 48
		text.pixel_size = 0.005
		text.depth = 0.002
		text.material = _material(Color.WHITE if stop else Color.BLACK)
		_mesh(head, "Legend", text, Vector3.BACK * 0.05)


func generate(network: Dictionary, config: Dictionary, ground_margin := 120.0) -> Node3D:
	var root := Node3D.new()
	root.name = "SemanticRoads"
	if config.asphalt:
		Details.texture_asphalt(_material(ASPHALT_3D), config.seed)
	_road_geometry(network)
	var low := _world(network.bounds_min)
	if config.get("bridges", false):
		low.y = minf(low.y, 0.0)
	var high := _world(network.bounds_max)
	var base := PlaneMesh.new()
	base.size = Vector2(high.x - low.x, low.z - high.z) + Vector2.ONE * ground_margin
	base.material = _material(Color("#81906a"))
	_mesh(root, "Landscape", base, Vector3((low.x + high.x) * 0.5, low.y - 0.12, (low.z + high.z) * 0.5))
	for key: Array in _triangles:
		var mesh: SurfaceTool = _triangles[key]
		mesh.index()
		var label := "%s_%s" % [Role.keys()[key[0]], key[1].to_html(false)]
		Asset.set_role(_mesh(root, label, mesh.commit()), key[0])
	for marker in network.get("signals", []):
		add_fixture(root, marker, config.get("streetscape", false))
	Details.add_buildings(root, config.buildings)
	Streets.new().build(root, network, config, low.y - 0.12)
	return root
