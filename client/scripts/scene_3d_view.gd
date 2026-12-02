extends Node3D
class_name Scene3DView

const ROAD_MAT_COLOR := Color(0.145, 0.165, 0.195, 1.0)
const SIDEWALK_MAT_COLOR := Color(0.24, 0.27, 0.31, 1.0)
const CROSSWALK_MAT_COLOR := Color(0.86, 0.89, 0.93, 1.0)
const NPC_COLOR := Color(0.376, 0.647, 0.980, 1.0)
const PED_WALK_COLOR := Color(0.204, 0.827, 0.600, 1.0)
const PED_WAIT_COLOR := Color(0.984, 0.749, 0.141, 1.0)
const PED_JAYWALK_COLOR := Color(0.957, 0.247, 0.369, 1.0)
const STOPPED_COLOR := Color(0.937, 0.267, 0.267, 1.0)

var ego_vehicle: JoltEgoVehicle
var camera: Camera3D

var _world_root: Node3D
var _entity_nodes: Dictionary = {} # entity_id -> Node3D
var _signal_lamps: Array[Dictionary] = [] # { group: String, mat: StandardMaterial3D }
var _ped_phase: float = 0.0


func _ready() -> void:
	_setup_environment()
	_world_root = Node3D.new()
	_world_root.name = "WorldRoot"
	add_child(_world_root)

	ego_vehicle = JoltEgoVehicle.new()
	ego_vehicle.name = "JoltEgoVehicle"
	add_child(ego_vehicle)

	camera = Camera3D.new()
	camera.fov = 62.0
	camera.far = 350.0
	camera.position = Vector3(0.0, 22.0, 32.0)
	add_child(camera)


func _setup_environment() -> void:
	var env := Environment.new()
	env.background_mode = Environment.BG_COLOR
	env.background_color = Color(0.075, 0.102, 0.145, 1.0)
	env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	env.ambient_light_color = Color(0.55, 0.62, 0.72, 1.0)
	env.ambient_light_energy = 0.75
	env.tonemap_mode = Environment.TONE_MAPPER_ACES

	var world_env := WorldEnvironment.new()
	world_env.environment = env
	add_child(world_env)

	var sun := DirectionalLight3D.new()
	sun.light_color = Color(1.0, 0.97, 0.92, 1.0)
	sun.light_energy = 1.35
	sun.shadow_enabled = true
	sun.rotation_degrees = Vector3(-48.0, 32.0, 0.0)
	add_child(sun)


func build_from_map(bridge: MovaraBridge, map_data: Dictionary) -> void:
	for child in _world_root.get_children():
		child.queue_free()
	_signal_lamps.clear()

	if map_data.is_empty():
		return

	var cfg: Dictionary = map_data["config"]
	var arm_len := float(cfg["arm_length"])
	var half := float(map_data["roadway_half_width"])

	# Ground plane with Jolt static collider
	var ground_body := StaticBody3D.new()
	ground_body.collision_layer = 1
	var ground_col := CollisionShape3D.new()
	var ground_shape := BoxShape3D.new()
	ground_shape.size = Vector3(arm_len * 2.4, 1.0, arm_len * 2.4)
	ground_col.shape = ground_shape
	ground_col.position = Vector3(0.0, -0.5, 0.0)
	ground_body.add_child(ground_col)

	var ground_mesh := MeshInstance3D.new()
	var plane := PlaneMesh.new()
	plane.size = Vector2(arm_len * 2.4, arm_len * 2.4)
	var ground_mat := StandardMaterial3D.new()
	ground_mat.albedo_color = Color(0.09, 0.115, 0.145, 1.0)
	ground_mat.roughness = 0.95
	ground_mesh.mesh = plane
	ground_mesh.material_override = ground_mat
	ground_mesh.position = Vector3(0.0, -0.02, 0.0)
	ground_body.add_child(ground_mesh)
	_world_root.add_child(ground_body)

	# Roadway strips
	var road_mat := StandardMaterial3D.new()
	road_mat.albedo_color = ROAD_MAT_COLOR
	road_mat.roughness = 0.88
	_add_core_box(bridge, Vector2(-half, -arm_len), Vector2(half, arm_len), 0.02, 0.0, road_mat)
	_add_core_box(bridge, Vector2(-arm_len, -half), Vector2(arm_len, half), 0.02, 0.0, road_mat)

	# Raised sidewalks
	var sw_mat := StandardMaterial3D.new()
	sw_mat.albedo_color = SIDEWALK_MAT_COLOR
	sw_mat.roughness = 0.9
	for sw in map_data.get("sidewalks", []):
		var b: Dictionary = sw["bounds"]
		_add_core_box(
			bridge,
			Vector2(float(b["min"]["x"]), float(b["min"]["y"])),
			Vector2(float(b["max"]["x"]), float(b["max"]["y"])),
			0.14,
			0.07,
			sw_mat
		)

	# Crosswalk stripes
	var cw_mat := StandardMaterial3D.new()
	cw_mat.albedo_color = CROSSWALK_MAT_COLOR
	cw_mat.roughness = 0.7
	for cw in map_data.get("crosswalks", []):
		var b: Dictionary = cw["bounds"]
		var mn := Vector2(float(b["min"]["x"]), float(b["min"]["y"]))
		var mx := Vector2(float(b["max"]["x"]), float(b["max"]["y"]))
		var arm: String = cw["arm"]
		var stripes := 6
		if arm == "North" or arm == "South":
			var w := (mx.x - mn.x) / float(stripes * 2 - 1)
			for i in range(stripes):
				var sx := mn.x + float(i * 2) * w
				_add_core_box(bridge, Vector2(sx, mn.y + 0.35), Vector2(sx + w, mx.y - 0.35), 0.02, 0.02, cw_mat)
		else:
			var h := (mx.y - mn.y) / float(stripes * 2 - 1)
			for i in range(stripes):
				var sy := mn.y + float(i * 2) * h
				_add_core_box(bridge, Vector2(mn.x + 0.35, sy), Vector2(mx.x - 0.35, sy + h), 0.02, 0.02, cw_mat)

	# Signal poles
	var pole_mat := StandardMaterial3D.new()
	pole_mat.albedo_color = Color(0.22, 0.26, 0.32, 1.0)
	pole_mat.metallic = 0.5
	for sig in map_data.get("signals", []):
		var pos := bridge.core_pos_to_godot(float(sig["position"]["x"]), float(sig["position"]["y"]), 0.0)
		var pole := MeshInstance3D.new()
		var cyl := CylinderMesh.new()
		cyl.top_radius = 0.12
		cyl.bottom_radius = 0.15
		cyl.height = 4.6
		pole.mesh = cyl
		pole.material_override = pole_mat
		pole.position = pos + Vector3(0.0, 2.3, 0.0)
		_world_root.add_child(pole)

		var lamp := MeshInstance3D.new()
		var sphere := SphereMesh.new()
		sphere.radius = 0.38
		var lamp_mat := StandardMaterial3D.new()
		lamp_mat.emission_enabled = true
		lamp_mat.emission_energy_multiplier = 2.2
		lamp.mesh = sphere
		lamp.material_override = lamp_mat
		lamp.position = pos + Vector3(0.0, 4.75, 0.0)
		_world_root.add_child(lamp)
		_signal_lamps.append({
			"group": String(sig["group"]),
			"mat": lamp_mat,
		})


func _add_core_box(
	bridge: MovaraBridge,
	min_pt: Vector2,
	max_pt: Vector2,
	height: float,
	center_y: float,
	mat: StandardMaterial3D
) -> void:
	var c := (min_pt + max_pt) * 0.5
	var g_center := bridge.core_pos_to_godot(c.x, c.y, 0.0)
	var mesh_inst := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = Vector3(absf(max_pt.x - min_pt.x), height, absf(max_pt.y - min_pt.y))
	mesh_inst.mesh = box
	mesh_inst.material_override = mat
	mesh_inst.position = Vector3(g_center.x, center_y, g_center.z)
	_world_root.add_child(mesh_inst)


func _signal_color(name_str: String) -> Color:
	match name_str:
		"Green":
			return Color(0.133, 0.773, 0.369, 1.0)
		"Yellow":
			return Color(0.980, 0.800, 0.082, 1.0)
		_:
			return Color(0.937, 0.267, 0.267, 1.0)


func sync_snapshot(bridge: MovaraBridge, snapshot: Dictionary, delta: float) -> void:
	if snapshot.is_empty():
		return
	_ped_phase += delta * 7.5

	var sigs: Dictionary = snapshot.get("signals", {})
	var ns_col := _signal_color(String(sigs.get("north_south", "Red")))
	var ew_col := _signal_color(String(sigs.get("east_west", "Red")))
	for lamp_info in _signal_lamps:
		var mat: StandardMaterial3D = lamp_info["mat"]
		var col := ns_col if lamp_info["group"] == "NorthSouth" else ew_col
		mat.albedo_color = col
		mat.emission = col

	var seen: Dictionary = {}
	for e in snapshot.get("entities", []):
		var id := int(e["id"])
		seen[id] = true
		var kind: String = e["kind"]
		var stopped := typeof(e["motion_status"]) == TYPE_DICTIONARY
		var p: Dictionary = e["pose"]["position"]
		var g_pos := bridge.core_pos_to_godot(float(p["x"]), float(p["y"]), float(p["z"]))
		var g_rot := bridge.core_quat_to_godot(
			float(e["pose"]["yaw"]),
			float(e["pose"]["pitch"]),
			float(e["pose"]["roll"])
		)

		if kind == "EgoVehicle":
			ego_vehicle.set_stopped_visual(stopped)
			if not ego_vehicle.manual_enabled:
				ego_vehicle.apply_kinematic_pose(g_pos, g_rot)
			elif stopped:
				ego_vehicle.apply_kinematic_pose(g_pos, g_rot)
			_update_chase_camera(delta)
			continue

		var node: Node3D = _entity_nodes.get(id)
		if node == null:
			node = _create_npc_node(kind, e)
			_entity_nodes[id] = node
			add_child(node)

		node.global_position = g_pos
		node.quaternion = g_rot

		var mat: StandardMaterial3D = node.get_meta("body_mat")
		if kind == "BackgroundVehicle":
			mat.albedo_color = STOPPED_COLOR if stopped else NPC_COLOR
		else:
			var col := PED_WALK_COLOR
			if stopped:
				col = STOPPED_COLOR
			else:
				var beh = e.get("pedestrian_behavior")
				if typeof(beh) == TYPE_DICTIONARY:
					if beh.has("Jaywalking"):
						col = PED_JAYWALK_COLOR
					elif beh.has("WaitingAtCrosswalk"):
						col = PED_WAIT_COLOR
			mat.albedo_color = col
			var speed := float(e.get("speed", 0.0))
			var left_leg: Node3D = node.get_meta("left_leg")
			var right_leg: Node3D = node.get_meta("right_leg")
			var swing := sin(_ped_phase + float(id)) * clampf(speed * 0.35, 0.0, 0.6)
			left_leg.rotation.z = swing
			right_leg.rotation.z = -swing

	for existing_id in _entity_nodes.keys():
		if not seen.has(existing_id):
			var orphan: Node3D = _entity_nodes[existing_id]
			orphan.queue_free()
			_entity_nodes.erase(existing_id)


func _create_npc_node(kind: String, entity: Dictionary) -> Node3D:
	var root := Node3D.new()
	var mat := StandardMaterial3D.new()
	mat.roughness = 0.45
	root.set_meta("body_mat", mat)

	if kind == "BackgroundVehicle":
		var rect: Dictionary = entity["footprint"]["Rectangle"]
		var l := float(rect["length"])
		var w := float(rect["width"])
		var body := MeshInstance3D.new()
		var bm := BoxMesh.new()
		bm.size = Vector3(l, 0.72, w)
		body.mesh = bm
		body.material_override = mat
		body.position = Vector3(0.0, 0.62, 0.0)
		root.add_child(body)

		var cabin := MeshInstance3D.new()
		var cm := BoxMesh.new()
		cm.size = Vector3(l * 0.52, 0.54, w * 0.86)
		var glass := StandardMaterial3D.new()
		glass.albedo_color = Color(0.11, 0.15, 0.21, 1.0)
		cabin.mesh = cm
		cabin.material_override = glass
		cabin.position = Vector3(-l * 0.06, 1.24, 0.0)
		root.add_child(cabin)
	else:
		# Articulated pedestrian proxy (torso + head + animated legs)
		var torso := MeshInstance3D.new()
		var tm := CapsuleMesh.new()
		tm.radius = 0.22
		tm.height = 0.85
		torso.mesh = tm
		torso.material_override = mat
		torso.position = Vector3(0.0, 1.05, 0.0)
		root.add_child(torso)

		var head := MeshInstance3D.new()
		var hm := SphereMesh.new()
		hm.radius = 0.16
		var head_mat := StandardMaterial3D.new()
		head_mat.albedo_color = Color(0.88, 0.90, 0.94, 1.0)
		head.mesh = hm
		head.material_override = head_mat
		head.position = Vector3(0.0, 1.62, 0.0)
		root.add_child(head)

		var leg_mat := StandardMaterial3D.new()
		leg_mat.albedo_color = Color(0.16, 0.20, 0.26, 1.0)
		for side in [-1.0, 1.0]:
			var pivot := Node3D.new()
			pivot.position = Vector3(0.0, 0.65, side * 0.12)
			var leg := MeshInstance3D.new()
			var lm := BoxMesh.new()
			lm.size = Vector3(0.14, 0.62, 0.14)
			leg.mesh = lm
			leg.material_override = leg_mat
			leg.position = Vector3(0.0, -0.31, 0.0)
			pivot.add_child(leg)
			root.add_child(pivot)
			if side < 0.0:
				root.set_meta("left_leg", pivot)
			else:
				root.set_meta("right_leg", pivot)
	return root


func _update_chase_camera(delta: float) -> void:
	if camera == null or ego_vehicle == null:
		return
	var fwd := ego_vehicle.global_transform.basis.x.normalized()
	var target_pos := ego_vehicle.global_position - fwd * 11.5 + Vector3(0.0, 6.0, 0.0)
	camera.global_position = camera.global_position.lerp(target_pos, clampf(delta * 8.0, 0.0, 1.0))
	camera.look_at(ego_vehicle.global_position + fwd * 4.0 + Vector3(0.0, 1.2, 0.0), Vector3.UP)
