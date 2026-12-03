extends RigidBody3D
class_name JoltEgoVehicle

const CockpitCluster := preload("res://scripts/cockpit_cluster_ui.gd")
const SpatialFrame := preload("res://scripts/spatial_frame.gd")
const VehicleAssetLibrary := preload("res://scripts/vehicle_asset_library.gd")

## Jolt Physics 4-wheel raycast-suspension ego vehicle (keyboard-driven in Phase 0).
## Local frame matches CoordTransform Z-up -> Y-up convention:
##   +X = forward, +Y = up, -Z = left.

const WHEEL_OFFSETS: Array[Vector3] = [
	Vector3(1.35, 0.45, -0.82),  # Front-Left
	Vector3(1.35, 0.45, 0.82),   # Front-Right
	Vector3(-1.35, 0.45, -0.82), # Rear-Left
	Vector3(-1.35, 0.45, 0.82),  # Rear-Right
]

const REST_LENGTH := 0.55
const SPRING_STIFFNESS := 26000.0
const SPRING_DAMPING := 3200.0
const ENGINE_FORCE := 8500.0
const BRAKE_FORCE := 12000.0
const MAX_SPEED := 22.0
const REVERSE_SPEED_LIMIT := 6.0
const SHIFT_SPEED_LIMIT := 1.0
const GEARS: Array[String] = ["P", "R", "N", "D"]
const MAX_STEER_RAD := 0.52
const STEER_TORQUE := 5200.0
const LATERAL_GRIP := 7500.0
const MIRROR_SURFACE_LAYER := 1 << 19
const MIRROR_NATIVE_SIZES := [Vector2i(240, 110), Vector2i(240, 110), Vector2i(320, 96)]
const MIRROR_REFERENCE_HEIGHT := 152.0
const LEXUS_MIRROR_CENTER := Vector3(0.486, 1.410, 0.0)
const LEXUS_MIRROR_HOUSING := AABB(Vector3(0.483, 1.379, -0.117), Vector3(0.022, 0.062, 0.230))

# Positions are in source model coordinates. Screen dimensions are in meters.
const FAMILY_COCKPITS := {
	"corolla_e180": {
		"eye": Vector3(0.359, 1.135, 0.10), "wheel": Vector3(0.359, 0.843, 0.535), "wheel_parts": "corolla_e180_steering_wheel_*",
		"cluster": Vector3(0.36, 0.898, 0.796), "cluster_size": Vector2(0.28, 0.095),
		"mirror": Vector3(0, 1.24, 0.60), "glass": ["corolla_e180_windows_*"],
	},
	"mmc_small_suv": {
		"eye": Vector3(0.369, 0.49, -0.02), "wheel": Vector3(0.369, 0.216, 0.341), "wheel_parts": "steering-wheel_interior_*",
		"cluster": Vector3(0.37, 0.31, 0.55), "cluster_size": Vector2(0.27, 0.105),
		"mirror": Vector3(0, 0.619, 0.196), "glass": ["glass-windshield_*", "glass-*_Glass ext-tinted_*"],
	},
	"passat_b5": {
		"eye": Vector3(0.402, 0.435, 0.13), "wheel": Vector3(0.402, 0.115, 0.541), "wheel_parts": "SteeringWheel",
		"cluster": Vector3(0.40, 0.265, 0.742), "cluster_size": Vector2(0.255, 0.10),
		"mirror": Vector3(0, 0.569, 0.48), "glass": ["GlassWindow*_window_*"],
	},
	"honda_e": {
		"eye": Vector3(142.0, 127.0, 33.0), "wheel": Vector3(100.150, 98.453, 33.011), "wheel_parts": "*_SteeringWheel_*",
		"cluster": Vector3(78.0, 104.28, 32.0), "cluster_size": Vector2(0.27, 0.12),
		"mirror": Vector3(103.6, 132.9, 0.86), "glass": ["FrontWindshield_Cristal_*", "CristalLateral*_Cristal*", "CristalTrasero_CristalTintado_*"],
	},
}


var manual_enabled: bool = false
var locked_by_contact: bool = false
var driver_eye_mount: Node3D
var surface_friction_scale: float = 1.0
var gear := "D"
var ego_model := VehicleAssetLibrary.EGO_ASSET_ID
var headlight_mode := "Auto"
var _automatic_headlights := false

var _rays: Array[RayCast3D] = []
var _prev_compressions: Array[float] = [0.0, 0.0, 0.0, 0.0]
var _suspension_initialized := false
var _steer_angle: float = 0.0
var _body_material: StandardMaterial3D
var _exterior_root: Node3D
var _cabin_exterior: MeshInstance3D
var _cockpit_interior: Node3D
var _steering_wheel: Node3D
var _steering_wheel_hidden: bool = false
var _steering_axis := Vector3.RIGHT
var _steering_rest: Basis
var _lexus_cockpit: bool = false
var cluster_screen: MeshInstance3D
var _cluster_viewport: SubViewport
var _mirror_viewport: SubViewport
var _mirror_camera: Camera3D
var _mounted_rearview: MeshInstance3D
var _rearview_mount: Node3D
var _rearview_rest := Vector3.ZERO
var _default_eye_position: Vector3
var _headlights: Array[SpotLight3D] = []
var _side_viewports: Array[SubViewport] = []
var _side_cameras: Array[Camera3D] = []
var _mirror_angles: Array[Vector3] = [Vector3.ZERO, Vector3.ZERO, Vector3.ZERO]
var _mirror_base_fovs: Array[float] = [58.0, 58.0, 52.0]
var _mounted_side_mirrors: Array[MeshInstance3D] = []
var _virtual_mirrors_enabled: bool = false
var _cluster: CockpitCluster
var _vehicle_rig: Dictionary = {}
var _model_library := VehicleAssetLibrary.new()
var _driver_glass: Dictionary = {}
var _driver_glass_material: StandardMaterial3D
var _manual_brake_light: bool = false
var _manual_left_blinker: bool = false
var _manual_right_blinker: bool = false
var _manual_hazard_lights: bool = false
var _blinker_armed_cancel: bool = false
var _paused: bool = false
var _paused_linear_velocity: Vector3 = Vector3.ZERO
var _paused_angular_velocity: Vector3 = Vector3.ZERO


func _ready() -> void:
	mass = 1450.0
	linear_damp = 0.15
	angular_damp = 1.6
	can_sleep = false
	continuous_cd = true
	_build_visual_and_collider()
	_build_headlights()
	_build_cockpit_interior()
	_default_eye_position = driver_eye_mount.position
	_build_rearview_mirror()
	_build_side_mirrors()
	for index in MIRROR_NATIVE_SIZES.size():
		_update_mirror_projection(index, MIRROR_NATIVE_SIZES[index].y)
	_build_suspension_rays()
	set_cockpit_view(false)
	set_manual_enabled(false)


func _build_visual_and_collider() -> void:
	var collider := CollisionShape3D.new()
	var box := BoxShape3D.new()
	box.size = Vector3(4.4, 1.15, 1.9)
	collider.shape = box
	collider.position = Vector3(0.0, 0.72, 0.0)
	add_child(collider)
	_vehicle_rig = _model_library.instantiate_vehicle(ego_model, 4.7)
	_build_exterior_visual()


func _build_exterior_visual() -> void:
	_exterior_root = Node3D.new()
	_exterior_root.name = "ExteriorVisual"
	add_child(_exterior_root)

	if not _vehicle_rig.is_empty():
		_exterior_root.add_child(_vehicle_rig["node"])
		return

	_body_material = StandardMaterial3D.new()
	_body_material.albedo_color = Color(0.078, 0.722, 0.651, 1.0)
	_body_material.roughness = 0.35
	_body_material.metallic = 0.25

	var chassis := MeshInstance3D.new()
	var chassis_mesh := BoxMesh.new()
	chassis_mesh.size = Vector3(4.4, 0.72, 1.9)
	chassis.mesh = chassis_mesh
	chassis.material_override = _body_material
	chassis.position = Vector3(0.0, 0.62, 0.0)
	_exterior_root.add_child(chassis)

	_cabin_exterior = MeshInstance3D.new()
	var cabin_mesh := BoxMesh.new()
	cabin_mesh.size = Vector3(2.25, 0.56, 1.64)
	var glass_mat := StandardMaterial3D.new()
	glass_mat.albedo_color = Color(0.11, 0.15, 0.21, 1.0)
	glass_mat.roughness = 0.15
	_cabin_exterior.mesh = cabin_mesh
	_cabin_exterior.material_override = glass_mat
	_cabin_exterior.position = Vector3(-0.25, 1.24, 0.0)
	_exterior_root.add_child(_cabin_exterior)

	# Headlights (+X front)
	var head_mat := StandardMaterial3D.new()
	head_mat.albedo_color = Color(0.95, 0.98, 1.0, 1.0)
	head_mat.emission_enabled = true
	head_mat.emission = Color(0.95, 0.98, 1.0, 1.0)
	head_mat.emission_energy_multiplier = 1.6
	for z_off in [-0.62, 0.62]:
		var lamp := MeshInstance3D.new()
		var lamp_mesh := BoxMesh.new()
		lamp_mesh.size = Vector3(0.12, 0.16, 0.34)
		lamp.mesh = lamp_mesh
		lamp.material_override = head_mat
		lamp.position = Vector3(2.18, 0.64, z_off)
		_exterior_root.add_child(lamp)

	# Wheel visuals
	var wheel_mat := StandardMaterial3D.new()
	wheel_mat.albedo_color = Color(0.10, 0.11, 0.13, 1.0)
	wheel_mat.roughness = 0.85
	for offset in WHEEL_OFFSETS:
		var wheel := MeshInstance3D.new()
		var cyl := CylinderMesh.new()
		cyl.top_radius = 0.34
		cyl.bottom_radius = 0.34
		cyl.height = 0.26
		wheel.mesh = cyl
		wheel.material_override = wheel_mat
		wheel.rotation = Vector3(PI * 0.5, 0.0, 0.0)
		wheel.position = Vector3(offset.x, 0.34, offset.z)
		_exterior_root.add_child(wheel)


func _build_headlights() -> void:
	for side in [-1.0, 1.0]:
		var beam := SpotLight3D.new()
		beam.position = Vector3(2.23, 0.72, side * 0.65)
		beam.basis = Basis.looking_at(Vector3(1.0, -0.11, side * 0.035))
		beam.light_color = Color("#fff2dc")
		beam.light_energy = 4.8
		beam.spot_range = 57.0
		beam.spot_angle = 24.0
		beam.spot_angle_attenuation = 1.2
		beam.spot_attenuation = 0.55
		beam.visible = false
		add_child(beam)
		_headlights.append(beam)


func set_headlights_enabled(enabled: bool) -> void:
	if _automatic_headlights == enabled:
		return
	_automatic_headlights = enabled
	_apply_headlights()


func set_headlight_mode(mode: String) -> void:
	headlight_mode = mode
	_apply_headlights()


func _apply_headlights() -> void:
	var high := headlight_mode == "High Beam"
	var lit := high or headlight_mode == "Low Beam" or (headlight_mode == "Auto" and _automatic_headlights)
	for index in _headlights.size():
		var beam := _headlights[index]
		var side := -1.0 if index == 0 else 1.0
		beam.visible = lit
		beam.basis = Basis.looking_at(Vector3(1.0, -0.035 if high else -0.11, side * 0.035))
		beam.spot_range = 105.0 if high else 57.0
		beam.light_energy = 8.0 if high else 4.8
	VehicleAssetLibrary.set_lamp_emission(_vehicle_rig.get("headlight_mats", []), Color("#fff2dc"), (4.0 if high else 2.4) if lit else 0.0)
	_cluster.headlight_level = 2 if high else (1 if lit else 0)
	_cluster.queue_redraw()


func shift_gear(direction: int) -> bool:
	if not manual_enabled or locked_by_contact:
		return false
	var next := GEARS[clampi(GEARS.find(gear) + direction, 0, GEARS.size() - 1)]
	if next == gear:
		return true
	var current_speed := (_paused_linear_velocity if _paused else linear_velocity).length()
	if next in ["P", "R"] and current_speed >= SHIFT_SPEED_LIMIT:
		return false
	var leaving_park := gear == "P"
	_set_gear(next)
	if next == "P":
		_paused_linear_velocity = Vector3.ZERO
		_paused_angular_velocity = Vector3.ZERO
		linear_velocity = Vector3.ZERO
		angular_velocity = Vector3.ZERO
		freeze = true
	elif leaving_park and not _paused:
		freeze = false
		sleeping = false
		_suspension_initialized = false
	return true


func _set_gear(value: String) -> void:
	gear = value
	_cluster.gear = gear
	VehicleAssetLibrary.set_lamp_emission(_vehicle_rig.get("reverse_mats", []), Color.WHITE, 4.0 if gear == "R" else 0.0)
	_cluster.queue_redraw()


func _build_cockpit_interior() -> void:
	_cockpit_interior = Node3D.new()
	_cockpit_interior.name = "CockpitInterior"
	add_child(_cockpit_interior)

	# Driver eye position (left-hand drive: -Z is left, +X is forward)
	driver_eye_mount = Node3D.new()
	driver_eye_mount.position = Vector3(-0.22, 1.48, -0.36)
	add_child(driver_eye_mount)

	if not _vehicle_rig.is_empty():
		if ego_model == VehicleAssetLibrary.EGO_ASSET_ID:
			_build_lexus_cockpit()
		elif FAMILY_COCKPITS.has(ego_model):
			_build_family_cockpit()
		else:
			_build_alternate_cockpit()
		return

	# Modern PBR interior materials (soft-touch leather, brushed aluminum, piano black, OLED screen)
	var leather_mat := StandardMaterial3D.new()
	leather_mat.albedo_color = Color(0.09, 0.10, 0.12, 1.0)
	leather_mat.roughness = 0.72
	leather_mat.metallic = 0.05

	var upper_cowl_mat := StandardMaterial3D.new()
	upper_cowl_mat.albedo_color = Color(0.13, 0.145, 0.17, 1.0)
	upper_cowl_mat.roughness = 0.62
	upper_cowl_mat.metallic = 0.08

	var alu_mat := StandardMaterial3D.new()
	alu_mat.albedo_color = Color(0.62, 0.66, 0.72, 1.0)
	alu_mat.roughness = 0.28
	alu_mat.metallic = 0.85
	alu_mat.anisotropy_enabled = true
	alu_mat.anisotropy = 0.65

	var accent_mat := StandardMaterial3D.new()
	accent_mat.albedo_color = Color(0.08, 0.78, 0.70, 1.0)
	accent_mat.emission_enabled = true
	accent_mat.emission = Color(0.08, 0.78, 0.70, 1.0)
	accent_mat.emission_energy_multiplier = 1.4

	var hood_mat := StandardMaterial3D.new()
	hood_mat.albedo_color = Color(0.90, 0.93, 0.96, 1.0)
	hood_mat.roughness = 0.22
	hood_mat.metallic = 0.35

	# Sculpted exterior hood visible through windshield
	var hood := MeshInstance3D.new()
	var hood_mesh := BoxMesh.new()
	hood_mesh.size = Vector3(1.15, 0.06, 1.54)
	hood.mesh = hood_mesh
	hood.material_override = hood_mat
	hood.position = Vector3(1.52, 0.94, 0.0)
	hood.rotation = Vector3(0.0, 0.0, -0.05)
	_cockpit_interior.add_child(hood)

	# Rounded dash, integrated console, and instrument hood.
	_add_cockpit_shell(Vector3(0.93, 0.80, 0.0), Vector3(1.05, 0.54, 1.86), leather_mat)
	_add_cockpit_shell(Vector3(0.42, 0.78, 0.04), Vector3(0.92, 0.36, 0.32), leather_mat)
	_add_cockpit_shell(Vector3(0.89, 1.12, -0.36), Vector3(0.43, 0.35, 0.63), upper_cowl_mat)
	_build_cluster_screen(Vector3(0.58, 1.18, -0.36), Vector2(0.53, 0.228), -0.24, upper_cowl_mat)

	# Sculpted 3-spoke sport steering wheel assembly (rotates around local +X)
	_steering_wheel = Node3D.new()
	_steering_wheel.position = Vector3(0.29, 0.94, -0.36)
	_steering_wheel.rotation = Vector3(0.0, 0.0, 0.18)
	_steering_rest = _steering_wheel.basis
	_steering_axis = _steering_rest.x
	_cockpit_interior.add_child(_steering_wheel)

	var rim := MeshInstance3D.new()
	var torus := TorusMesh.new()
	torus.inner_radius = 0.146
	torus.outer_radius = 0.176
	torus.rings = 48
	torus.ring_segments = 24
	rim.mesh = torus
	rim.material_override = leather_mat
	rim.rotation = Vector3(0.0, 0.0, PI * 0.5)
	_steering_wheel.add_child(rim)

	var hub := MeshInstance3D.new()
	var hub_mesh := CylinderMesh.new()
	hub_mesh.top_radius = 0.058
	hub_mesh.bottom_radius = 0.062
	hub_mesh.height = 0.045
	hub.mesh = hub_mesh
	hub.material_override = leather_mat
	hub.rotation = Vector3(0.0, 0.0, PI * 0.5)
	_steering_wheel.add_child(hub)

	var hub_ring := MeshInstance3D.new()
	var hr_mesh := TorusMesh.new()
	hr_mesh.inner_radius = 0.042
	hr_mesh.outer_radius = 0.049
	hub_ring.mesh = hr_mesh
	hub_ring.material_override = alu_mat
	hub_ring.rotation = Vector3(0.0, 0.0, PI * 0.5)
	hub_ring.position = Vector3(-0.022, 0.0, 0.0)
	_steering_wheel.add_child(hub_ring)

	# Horizontal metallic spokes + bottom spoke
	var h_spoke := MeshInstance3D.new()
	var hs_mesh := BoxMesh.new()
	hs_mesh.size = Vector3(0.022, 0.032, 0.30)
	h_spoke.mesh = hs_mesh
	h_spoke.material_override = alu_mat
	_steering_wheel.add_child(h_spoke)

	var b_spoke := MeshInstance3D.new()
	var bs_mesh := BoxMesh.new()
	bs_mesh.size = Vector3(0.022, 0.14, 0.038)
	b_spoke.mesh = bs_mesh
	b_spoke.material_override = alu_mat
	b_spoke.position = Vector3(0.0, -0.085, 0.0)
	_steering_wheel.add_child(b_spoke)

	# 12-o'clock teal alignment stripe
	var marker := MeshInstance3D.new()
	var mm := BoxMesh.new()
	mm.size = Vector3(0.034, 0.034, 0.022)
	marker.mesh = mm
	marker.material_override = accent_mat
	marker.position = Vector3(0.0, 0.161, 0.0)
	_steering_wheel.add_child(marker)


func _build_lexus_cockpit() -> void:
	_lexus_cockpit = true
	var wheel: MeshInstance3D = _vehicle_rig["steering_wheel"]
	if wheel == null:
		push_error("Lexus asset is missing the SteeringWheel mesh")
		_build_cluster_screen(Vector3(0.66, 1.16, -0.48), Vector2(0.25, 0.107), -0.24)
		return

	var ego_from_world := global_transform.affine_inverse()
	var parent_in_ego := ego_from_world * wheel.get_parent_node_3d().global_transform
	var wheel_center := SpatialFrame.compute_world_aabb(wheel, parent_in_ego).get_center()
	var wheel_rest := ego_from_world * wheel.global_transform
	# This FBX's wheel lies in its local XZ plane. Its authored +Y axis is the column.
	_steering_axis = wheel_rest.basis.y.normalized()
	# Move the pivot along the authored column to the center depth of the rim.
	var pivot_in_ego := wheel_rest.origin + _steering_axis * (wheel_center - wheel_rest.origin).dot(_steering_axis)
	_steering_wheel = Node3D.new()
	_steering_wheel.name = "LexusSteeringPivot"
	_steering_wheel.position = pivot_in_ego
	_exterior_root.add_child(_steering_wheel)
	wheel.reparent(_steering_wheel, true)
	wheel.position *= 0.78
	wheel.scale *= 0.78
	_steering_rest = _steering_wheel.basis

	# Move the eye forward and down from the headliner and keep it above the wheel rim.
	driver_eye_mount.position = wheel_center + Vector3(-0.29, 0.38, 0.0)
	_build_cluster_screen(wheel_center + Vector3(0.267, 0.059, 0.0), Vector2(0.37, 0.159), -0.32)


func cockpit_models() -> Dictionary:
	return _model_library.cockpit_models()


func prepare_ego_model(id: String) -> bool:
	return await _model_library.prepare_cockpit(id, get_tree())


func set_ego_model(id: String) -> bool:
	if id == ego_model:
		return true
	if not cockpit_models().has(id):
		return false
	var rig := _model_library.instantiate_vehicle(id, 4.7)
	if rig.is_empty():
		return false
	var in_cockpit := _cockpit_interior.visible
	for node: Node3D in [_exterior_root, _cockpit_interior, driver_eye_mount]:
		remove_child(node)
		node.queue_free()
	_vehicle_rig = rig
	ego_model = id
	_lexus_cockpit = false
	_cabin_exterior = null
	_steering_wheel = null
	_mounted_rearview = null
	_rearview_mount = null
	_mounted_side_mirrors.clear()
	_driver_glass.clear()
	_build_exterior_visual()
	_build_cockpit_interior()
	_default_eye_position = driver_eye_mount.position
	if _lexus_cockpit:
		_build_lexus_rearview_glass()
		_build_lexus_side_mirror_glass()
	elif FAMILY_COCKPITS.has(ego_model):
		_build_family_mirrors()
	set_visual_steering(_steer_angle)
	_set_gear(gear)
	_apply_headlights()
	set_cockpit_view(in_cockpit)
	return true


func _build_family_cockpit() -> void:
	var config: Dictionary = FAMILY_COCKPITS[ego_model]
	var frame: Transform3D = _vehicle_rig["source_frame"]
	driver_eye_mount.position = frame * (config["eye"] as Vector3)
	var parts := _exterior_root.find_children(config["wheel_parts"], "Node3D", true, false)
	if ego_model == "honda_e":
		parts = parts.filter(func(part: Node) -> bool:
			return not String(part.name).begins_with("Intermitentes") and not String(part.name).begins_with("BolaIntermitentes"))
		parts.append_array(_exterior_root.find_children("HondaLogoVolante_*", "MeshInstance3D", true, false))
		parts.append_array(_exterior_root.find_children("BlackVolante_*", "MeshInstance3D", true, false))
	if not parts.is_empty():
		_steering_wheel = Node3D.new()
		_steering_wheel.position = frame * (config["wheel"] as Vector3)
		_exterior_root.add_child(_steering_wheel)
		for part in parts:
			if ego_model == "mmc_small_suv":
				_separate_mmc_wheel_bracket(part as MeshInstance3D)
			part.reparent(_steering_wheel, true)
		_steering_axis = Vector3(1.0, -0.26, 0.0).normalized()
		_steering_rest = _steering_wheel.basis
	_build_cluster_screen(frame * (config["cluster"] as Vector3), config["cluster_size"], 0.0)
	_ensure_driver_glass_material()
	for pattern: String in config["glass"]:
		for glass: MeshInstance3D in _exterior_root.find_children(pattern, "MeshInstance3D", true, false):
			_driver_glass[glass] = glass.material_override


func _separate_mmc_wheel_bracket(wheel: MeshInstance3D) -> void:
	var arrays := wheel.mesh.surface_get_arrays(0)
	var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var source_indices: PackedInt32Array = arrays[Mesh.ARRAY_INDEX]
	var wheel_indices := PackedInt32Array()
	var bracket_indices := PackedInt32Array()
	var in_ego := global_transform.affine_inverse() * wheel.global_transform
	for i in range(0, source_indices.size(), 3):
		var a := source_indices[i]
		var b := source_indices[i + 1]
		var c := source_indices[i + 2]
		var center := in_ego * ((points[a] + points[b] + points[c]) / 3.0)
		if center.x - _steering_wheel.position.x > 0.42:
			bracket_indices.append_array([a, b, c])
		else:
			wheel_indices.append_array([a, b, c])
	if bracket_indices.is_empty() or wheel_indices.is_empty():
		return
	var material := wheel.get_active_material(0)
	var bracket := MeshInstance3D.new()
	var bracket_mesh := ArrayMesh.new()
	arrays[Mesh.ARRAY_INDEX] = bracket_indices
	bracket_mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	bracket.mesh = bracket_mesh
	bracket.material_override = material
	bracket.transform = wheel.transform
	wheel.get_parent().add_child(bracket)
	var wheel_mesh := ArrayMesh.new()
	arrays[Mesh.ARRAY_INDEX] = wheel_indices
	wheel_mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	wheel.mesh = wheel_mesh
	wheel.material_override = material


func _build_family_mirrors() -> void:
	var frame: Transform3D = _vehicle_rig["source_frame"]
	var config: Dictionary = FAMILY_COCKPITS[ego_model]
	_build_rearview_surface(frame * (config["mirror"] as Vector3), Vector2(0.18, 0.05))
	if ego_model != "honda_e":
		return
	var source := _exterior_root.find_child("PantallasRetrovisores_RetroScreens_*", true, false) as MeshInstance3D
	if source == null:
		return
	_mount_side_mirror_surfaces(source, 0, true)


func _build_alternate_cockpit() -> void:
	var concept := ego_model == "car_concept"
	var parts: Array[Node] = []
	if concept:
		parts = _exterior_root.find_children("InteriorSteeringWheel*", "MeshInstance3D", true, false)
	else:
		var ferrari_wheel := _exterior_root.find_child("steering_wheel", true, false)
		if ferrari_wheel != null:
			parts.append(ferrari_wheel)
	var wheel_center := Vector3(0.75, 0.87, 0.0) if concept else Vector3(0.40, 0.83, -0.36)
	if not parts.is_empty():
		var first := parts[0] as Node3D
		var parent_in_ego := global_transform.affine_inverse() * first.get_parent_node_3d().global_transform
		wheel_center = SpatialFrame.compute_world_aabb(first, parent_in_ego).get_center()
		_steering_wheel = Node3D.new()
		_steering_wheel.position = wheel_center
		_exterior_root.add_child(_steering_wheel)
		for part in parts:
			part.reparent(_steering_wheel, true)
		_steering_axis = Vector3.RIGHT
		_steering_rest = _steering_wheel.basis
	driver_eye_mount.position = wheel_center + Vector3(-0.36, 0.29, 0.0)
	_build_cluster_screen(wheel_center + Vector3(0.24, 0.15, 0.0), Vector2(0.31, 0.133), -0.20)
	_ensure_driver_glass_material()
	var glass_names := ["BodyWindshield", "BodyDoorLWindow", "BodyDoorRWindow"] if concept else ["glass"]
	for name_key: String in glass_names:
		var glass := _exterior_root.find_child(name_key, true, false) as MeshInstance3D
		if glass != null:
			_driver_glass[glass] = glass.material_override


func _ensure_driver_glass_material() -> void:
	if _driver_glass_material == null:
		_driver_glass_material = StandardMaterial3D.new()
		_driver_glass_material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		_driver_glass_material.cull_mode = BaseMaterial3D.CULL_DISABLED
		_driver_glass_material.albedo_color = Color(0.62, 0.77, 0.85, 0.10)
		_driver_glass_material.roughness = 0.18


func _build_rearview_mirror() -> void:
	_mirror_viewport = SubViewport.new()
	_mirror_viewport.name = "RearviewViewport"
	_mirror_viewport.size = MIRROR_NATIVE_SIZES[2]
	_mirror_viewport.world_3d = get_world_3d()
	_mirror_viewport.gui_disable_input = true
	_mirror_viewport.render_target_update_mode = SubViewport.UPDATE_DISABLED
	add_child(_mirror_viewport)

	_mirror_camera = Camera3D.new()
	_mirror_camera.name = "RearviewCamera"
	_mirror_camera.keep_aspect = Camera3D.KEEP_HEIGHT
	_mirror_camera.fov = 52.0
	_mirror_camera.far = 220.0
	_mirror_camera.cull_mask &= ~MIRROR_SURFACE_LAYER
	_mirror_camera.current = true
	_mirror_viewport.add_child(_mirror_camera)

	if _lexus_cockpit:
		_build_lexus_rearview_glass()


func _build_lexus_rearview_glass() -> void:
	_build_rearview_surface(LEXUS_MIRROR_CENTER, Vector2(0.178, 0.044))
	var body := _exterior_root.find_child("BodyCar", true, false) as MeshInstance3D
	if body != null:
		_move_lexus_mirror_housing(body)
	_rearview_rest += Vector3(0.0, 0.0, -0.08)


func _build_rearview_surface(center: Vector3, dimensions: Vector2) -> void:
	_rearview_rest = center
	_rearview_mount = Node3D.new()
	_rearview_mount.name = "RearviewMirrorMount"
	_rearview_mount.position = center
	_exterior_root.add_child(_rearview_mount)
	var glass := MeshInstance3D.new()
	glass.name = "WindshieldRearviewMirror"
	var quad := QuadMesh.new()
	quad.size = dimensions
	glass.mesh = quad
	glass.position.x = -0.006
	glass.rotation.y = -PI * 0.5
	glass.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	glass.layers = MIRROR_SURFACE_LAYER
	glass.material_override = _mirror_material(_mirror_viewport.get_texture())
	_rearview_mount.add_child(glass)
	_mounted_rearview = glass


func _move_lexus_mirror_housing(body: MeshInstance3D) -> void:
	var source := body.mesh as ArrayMesh
	var body_in_ego := global_transform.affine_inverse() * body.global_transform
	var body_mesh := ArrayMesh.new()
	var overrides: Array[Material] = []
	for surface in source.get_surface_count():
		var arrays := source.surface_get_arrays(surface)
		var material := source.surface_get_material(surface)
		var override := body.get_surface_override_material(surface)
		overrides.append(override)
		if material != null and material.resource_name == "Interior":
			var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
			var indices: PackedInt32Array = arrays[Mesh.ARRAY_INDEX]
			var housing_indices := PackedInt32Array()
			var body_indices := PackedInt32Array()
			for index in range(0, indices.size(), 3):
				var a := indices[index]
				var b := indices[index + 1]
				var c := indices[index + 2]
				if LEXUS_MIRROR_HOUSING.has_point(body_in_ego * points[a]) and LEXUS_MIRROR_HOUSING.has_point(body_in_ego * points[b]) and LEXUS_MIRROR_HOUSING.has_point(body_in_ego * points[c]):
					housing_indices.append_array([a, b, c])
				else:
					body_indices.append_array([a, b, c])
			if not housing_indices.is_empty():
				arrays[Mesh.ARRAY_INDEX] = housing_indices
				var housing_mesh := ArrayMesh.new()
				housing_mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
				var housing := MeshInstance3D.new()
				housing.mesh = housing_mesh
				housing.material_override = override if override != null else material
				housing.transform = Transform3D(body_in_ego.basis, body_in_ego.origin - LEXUS_MIRROR_CENTER)
				_rearview_mount.add_child(housing)
				arrays[Mesh.ARRAY_INDEX] = body_indices
		body_mesh.add_surface_from_arrays(source.surface_get_primitive_type(surface), arrays)
		body_mesh.surface_set_material(surface, material)
	body.mesh = body_mesh
	for surface in overrides.size():
		body.set_surface_override_material(surface, overrides[surface])


func _build_side_mirrors() -> void:
	for index in 2:
		var viewport := SubViewport.new()
		viewport.name = "LeftMirrorViewport" if index == 0 else "RightMirrorViewport"
		viewport.size = MIRROR_NATIVE_SIZES[index]
		viewport.world_3d = get_world_3d()
		viewport.gui_disable_input = true
		viewport.render_target_update_mode = SubViewport.UPDATE_DISABLED
		add_child(viewport)
		var mirror_camera := Camera3D.new()
		mirror_camera.keep_aspect = Camera3D.KEEP_HEIGHT
		mirror_camera.fov = 58.0
		mirror_camera.far = 170.0
		mirror_camera.cull_mask &= ~MIRROR_SURFACE_LAYER
		viewport.add_child(mirror_camera)
		_side_viewports.append(viewport)
		_side_cameras.append(mirror_camera)
	if _lexus_cockpit:
		_build_lexus_side_mirror_glass()


func _build_lexus_side_mirror_glass() -> void:
	var body := _exterior_root.find_child("BodyCar", true, false) as MeshInstance3D
	if body == null:
		return
	for surface in body.mesh.get_surface_count():
		var material := body.get_active_material(surface)
		if material != null and material.resource_name == "Mirror":
			_mount_side_mirror_surfaces(body, surface, false)
			return


func _mount_side_mirror_surfaces(source: MeshInstance3D, surface: int, digital: bool) -> void:
	var in_ego := global_transform.affine_inverse() * source.global_transform
	var arrays := source.mesh.surface_get_arrays(surface)
	var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var indices: PackedInt32Array = arrays[Mesh.ARRAY_INDEX]
	for side in 2:
		var vertices := PackedVector3Array()
		var bounds := AABB()
		for index in range(0, indices.size(), 3):
			var a := in_ego * points[indices[index]]
			if (a.z < 0.0) != (side == 0):
				continue
			for corner in 3:
				var point := in_ego * points[indices[index + corner]] + Vector3.LEFT * 0.002
				if vertices.is_empty():
					bounds.position = point
				bounds = bounds.expand(point)
				vertices.append(point)
		if vertices.is_empty():
			continue
		var uv := PackedVector2Array()
		for point in vertices:
			uv.append(Vector2(inverse_lerp(bounds.position.z, bounds.end.z, point.z), inverse_lerp(bounds.end.y, bounds.position.y, point.y)))
		var mesh_arrays := []
		mesh_arrays.resize(Mesh.ARRAY_MAX)
		mesh_arrays[Mesh.ARRAY_VERTEX] = vertices
		mesh_arrays[Mesh.ARRAY_TEX_UV] = uv
		var mesh := ArrayMesh.new()
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, mesh_arrays)
		var glass := MeshInstance3D.new()
		glass.name = ("Left" if side == 0 else "Right") + ("CameraScreen" if digital else "ExteriorMirrorGlass")
		glass.mesh = mesh
		glass.layers = MIRROR_SURFACE_LAYER
		glass.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		var reflection := _mirror_material(_side_viewports[side].get_texture())
		if digital:
			reflection.cull_mode = BaseMaterial3D.CULL_DISABLED
		glass.material_override = reflection
		_exterior_root.add_child(glass)
		_mounted_side_mirrors.append(glass)


func _mirror_material(texture: Texture2D) -> StandardMaterial3D:
	var reflection := StandardMaterial3D.new()
	reflection.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	reflection.albedo_texture = texture
	reflection.uv1_scale = Vector3(-1.0, 1.0, 1.0)
	reflection.uv1_offset = Vector3(1.0, 0.0, 0.0)
	return reflection


func set_cockpit_calibration(seat_offset: Vector3, mirror_offset: Vector3, mirror_scale: float) -> void:
	driver_eye_mount.position = _default_eye_position + seat_offset
	if _rearview_mount != null:
		_rearview_mount.position = _rearview_rest + mirror_offset
		_rearview_mount.rotation.y = -deg_to_rad(3.0)
		_rearview_mount.scale = Vector3.ONE * mirror_scale


func mirror_texture(index: int) -> ViewportTexture:
	return (_side_viewports[index] if index < _side_viewports.size() else _mirror_viewport).get_texture()


func physical_mirror_nodes() -> Array[MeshInstance3D]:
	if _mounted_side_mirrors.size() == 2:
		return [_mounted_side_mirrors[0], _mounted_side_mirrors[1], _mounted_rearview]
	if _mounted_rearview != null:
		return [null, null, _mounted_rearview]
	return []


func set_virtual_mirror_size(index: int, dimensions: Vector2) -> void:
	var viewport := _side_viewports[index] if index < _side_viewports.size() else _mirror_viewport
	var new_size := Vector2i(maxi(32, roundi(dimensions.x)), maxi(32, roundi(dimensions.y)))
	if viewport.size != new_size:
		viewport.size = new_size
		_update_mirror_projection(index, new_size.y)


func set_mirror_camera_params(index: int, yaw_deg: float, pitch_deg: float, fov_deg: float, roll_deg: float = 0.0) -> void:
	_mirror_angles[index] = Vector3(deg_to_rad(yaw_deg), deg_to_rad(pitch_deg), deg_to_rad(roll_deg))
	_mirror_base_fovs[index] = fov_deg
	var viewport := _side_viewports[index] if index < _side_viewports.size() else _mirror_viewport
	_update_mirror_projection(index, viewport.size.y)
	update_rearview_camera()


func _update_mirror_projection(index: int, height: int) -> void:
	var mirror_camera := _side_cameras[index] if index < _side_cameras.size() else _mirror_camera
	var focal_px := MIRROR_REFERENCE_HEIGHT * 0.5 / tan(deg_to_rad(_mirror_base_fovs[index]) * 0.5)
	mirror_camera.keep_aspect = Camera3D.KEEP_HEIGHT
	mirror_camera.fov = clampf(rad_to_deg(2.0 * atan(float(height) * 0.5 / focal_px)), 12.0, 135.0)


func _mirror_basis(direction: Vector3, index: int) -> Basis:
	var angles := _mirror_angles[index]
	var heading := direction.rotated(Vector3.UP, angles.x).normalized()
	var pitch_axis := heading.cross(Vector3.UP).normalized()
	var orientation := Basis.looking_at(heading.rotated(pitch_axis, angles.y))
	return orientation.rotated(-orientation.z, angles.z)


func set_virtual_mirrors_enabled(enabled: bool) -> void:
	_virtual_mirrors_enabled = enabled
	if not enabled:
		for index in MIRROR_NATIVE_SIZES.size():
			set_virtual_mirror_size(index, MIRROR_NATIVE_SIZES[index])
	var cockpit_visible := _cockpit_interior.visible
	if _mounted_rearview != null:
		_mounted_rearview.visible = cockpit_visible and not enabled
	var rearview_visible := cockpit_visible and enabled
	_mirror_viewport.render_target_update_mode = SubViewport.UPDATE_WHEN_VISIBLE if rearview_visible else SubViewport.UPDATE_DISABLED
	var physical_sides := cockpit_visible and not enabled and not _mounted_side_mirrors.is_empty()
	for glass in _mounted_side_mirrors:
		glass.visible = physical_sides
	for viewport in _side_viewports:
		viewport.render_target_update_mode = SubViewport.UPDATE_WHEN_VISIBLE if cockpit_visible and enabled else SubViewport.UPDATE_DISABLED
	update_rearview_camera()


func set_physical_mirror_visible(index: int, visible_in_camera: bool) -> void:
	if _virtual_mirrors_enabled:
		return
	var viewport := _side_viewports[index] if index < _side_viewports.size() else _mirror_viewport
	var mode := SubViewport.UPDATE_ALWAYS if visible_in_camera else SubViewport.UPDATE_DISABLED
	if viewport.render_target_update_mode != mode:
		viewport.render_target_update_mode = mode


func apply_cluster_settings(settings: Dictionary) -> void:
	_cluster.settings = settings
	var brightness: float = settings["brightness"]
	_cluster.modulate = Color(brightness, brightness, brightness)
	_cluster.queue_redraw()


func update_rearview_camera() -> void:
	if not _cockpit_interior.visible:
		return
	if _virtual_mirrors_enabled or _mounted_rearview != null:
		# The bumper-mounted eye clears the cabin while looking along the vehicle's -X axis.
		var rear_view := Transform3D(_mirror_basis(Vector3.LEFT, 2), Vector3(-2.4, 1.34, 0.0))
		_mirror_camera.global_transform = global_transform * rear_view
	if not _virtual_mirrors_enabled and _mounted_side_mirrors.is_empty():
		return
	for index in _side_cameras.size():
		var side := -1.0 if index == 0 else 1.0
		var outward := Vector3(-1.0, -0.04, side * 0.15)
		var position := Vector3(0.50, 1.22, side * 1.09)
		if ego_model == "honda_e":
			var frame: Transform3D = _vehicle_rig["source_frame"]
			position = frame * Vector3(69.0, 94.0, -side * 88.0)
		var mount := Transform3D(_mirror_basis(outward, index), position)
		_side_cameras[index].global_transform = global_transform * mount


func _add_cockpit_shell(center: Vector3, dimensions: Vector3, material: StandardMaterial3D) -> void:
	var shell := MeshInstance3D.new()
	var mesh := SphereMesh.new()
	mesh.radius = 0.5
	mesh.height = 1.0
	shell.mesh = mesh
	shell.material_override = material
	shell.position = center
	shell.scale = dimensions
	_cockpit_interior.add_child(shell)


func _build_cluster_screen(
	center: Vector3,
	dimensions: Vector2,
	tilt: float,
	bezel_material: StandardMaterial3D = null
) -> void:
	if _cluster_viewport == null:
		_cluster_viewport = SubViewport.new()
		_cluster_viewport.size = Vector2i(768, 330)
		_cluster_viewport.disable_3d = true
		_cluster_viewport.gui_disable_input = true
		add_child(_cluster_viewport)
		_cluster = CockpitCluster.new()
		_cluster_viewport.add_child(_cluster)

	var screen := MeshInstance3D.new()
	cluster_screen = screen
	screen.name = "DigitalClusterScreen"
	var panel := QuadMesh.new()
	panel.size = dimensions
	screen.mesh = panel
	screen.position = center
	screen.rotation.y = -PI * 0.5
	screen.rotate_z(tilt)
	var material := StandardMaterial3D.new()
	material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	material.albedo_texture = _cluster_viewport.get_texture()
	material.emission_enabled = true
	material.emission_texture = material.albedo_texture
	screen.material_override = material
	if bezel_material != null:
		var bezel := MeshInstance3D.new()
		var backing := BoxMesh.new()
		backing.size = Vector3(dimensions.x + 0.022, dimensions.y + 0.022, 0.052)
		bezel.mesh = backing
		bezel.material_override = bezel_material
		bezel.position.z = -0.028
		screen.add_child(bezel)
	_cockpit_interior.add_child(screen)


func set_cockpit_view(enabled: bool) -> void:
	if _exterior_root != null:
		_exterior_root.visible = not _vehicle_rig.is_empty() or not enabled
	if _cabin_exterior != null:
		_cabin_exterior.visible = not enabled
	if _cockpit_interior != null:
		_cockpit_interior.visible = enabled
	for glass: MeshInstance3D in _driver_glass:
		glass.material_override = _driver_glass_material if enabled else _driver_glass[glass]
	set_steering_wheel_hidden(_steering_wheel_hidden)
	set_virtual_mirrors_enabled(_virtual_mirrors_enabled)
	_cluster_viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS if enabled else SubViewport.UPDATE_DISABLED


func toggle_manual_left_blinker() -> void:
	_manual_hazard_lights = false
	_manual_left_blinker = not _manual_left_blinker
	if _manual_left_blinker:
		_manual_right_blinker = false
	_blinker_armed_cancel = false


func toggle_manual_right_blinker() -> void:
	_manual_hazard_lights = false
	_manual_right_blinker = not _manual_right_blinker
	if _manual_right_blinker:
		_manual_left_blinker = false
	_blinker_armed_cancel = false


func toggle_manual_hazard_lights() -> void:
	_manual_hazard_lights = not _manual_hazard_lights
	_manual_left_blinker = _manual_hazard_lights
	_manual_right_blinker = _manual_hazard_lights
	_blinker_armed_cancel = false


func set_light_signals(brake_on: bool, left_on: bool, right_on: bool, blink_phase_on: bool) -> void:
	var b := _manual_brake_light if manual_enabled else brake_on
	var l := (_manual_left_blinker or _manual_hazard_lights) if manual_enabled else left_on
	var r := (_manual_right_blinker or _manual_hazard_lights) if manual_enabled else right_on
	VehicleAssetLibrary.apply_light_signals(_vehicle_rig, b, l, r, blink_phase_on)
	_cluster.left_on = l and blink_phase_on
	_cluster.right_on = r and blink_phase_on


func update_cockpit_hud(speed_mps: float) -> void:
	_cluster.speed_kmh = absf(speed_mps) * 3.6
	if manual_enabled:
		_cluster.speed_kmh = Vector2(linear_velocity.x, linear_velocity.z).length() * 3.6
	_cluster.drive_mode = "LOCK" if locked_by_contact else ("JOLT" if manual_enabled else "AUTO")
	if _cockpit_interior.visible:
		_cluster.queue_redraw()


func set_steering_wheel_hidden(hidden: bool) -> void:
	_steering_wheel_hidden = hidden
	if _steering_wheel != null:
		_steering_wheel.visible = not (hidden and _cockpit_interior.visible)


func set_visual_steering(steering_rad: float) -> void:
	if _steering_wheel != null:
		var angle := clampf(steering_rad * 5.0, -2.8, 2.8)
		_steering_wheel.basis = Basis(_steering_axis, angle) * _steering_rest


func _build_suspension_rays() -> void:
	for offset in WHEEL_OFFSETS:
		var ray := RayCast3D.new()
		ray.position = offset
		ray.target_position = Vector3(0.0, -REST_LENGTH - 0.15, 0.0)
		ray.enabled = true
		ray.collision_mask = 1
		add_child(ray)
		_rays.append(ray)


func set_simulation_paused(paused: bool) -> void:
	if paused == _paused:
		return
	_paused = paused
	if not manual_enabled:
		return
	if paused:
		if not freeze:
			_paused_linear_velocity = linear_velocity
			_paused_angular_velocity = angular_velocity
		linear_velocity = Vector3.ZERO
		angular_velocity = Vector3.ZERO
		freeze = true
	elif gear != "P":
		freeze = false
		sleeping = false
		linear_velocity = _paused_linear_velocity
		angular_velocity = _paused_angular_velocity
		_suspension_initialized = false


func set_manual_enabled(enabled: bool, initial_velocity: Vector3 = Vector3.ZERO) -> void:
	manual_enabled = enabled
	_set_gear("D")
	_suspension_initialized = false
	if enabled:
		collision_layer = 2
		collision_mask = 1 | 4
		_paused_linear_velocity = initial_velocity
		_paused_angular_velocity = Vector3.ZERO
		if _paused:
			linear_velocity = Vector3.ZERO
			angular_velocity = Vector3.ZERO
			freeze = true
		else:
			freeze = false
			sleeping = false
			linear_velocity = initial_velocity
			angular_velocity = Vector3.ZERO
	else:
		_paused_linear_velocity = Vector3.ZERO
		_paused_angular_velocity = Vector3.ZERO
		linear_velocity = Vector3.ZERO
		angular_velocity = Vector3.ZERO
		freeze = true
		collision_layer = 0
		collision_mask = 0


func set_stopped_visual(stopped: bool) -> void:
	locked_by_contact = stopped
	# Keep 3D vehicle exterior paint realistic; contact state is shown on viewport border & cockpit HUD.
	if stopped and manual_enabled:
		linear_velocity = Vector3.ZERO
		angular_velocity = Vector3.ZERO


func apply_kinematic_pose(pos: Vector3, rot: Quaternion) -> void:
	global_position = pos
	quaternion = rot


func step_keyboard_physics(delta: float, accept_controls: bool = true) -> void:
	if not manual_enabled or freeze:
		return
	if locked_by_contact:
		linear_velocity = Vector3.ZERO
		angular_velocity = Vector3.ZERO
		return

	var throttle := accept_controls and (Input.is_key_pressed(KEY_W) or Input.is_key_pressed(KEY_UP))
	var braking := accept_controls and (Input.is_key_pressed(KEY_S) or Input.is_key_pressed(KEY_DOWN))

	var steer_input := 0.0
	if accept_controls and (Input.is_key_pressed(KEY_A) or Input.is_key_pressed(KEY_LEFT)):
		steer_input += 1.0
	if accept_controls and (Input.is_key_pressed(KEY_D) or Input.is_key_pressed(KEY_RIGHT)):
		steer_input -= 1.0
	var handbrake := accept_controls and Input.is_key_pressed(KEY_SHIFT)

	_steer_angle = move_toward(_steer_angle, steer_input * MAX_STEER_RAD, delta * 2.8)
	set_visual_steering(_steer_angle)
	# Auto-cancel single-side manual blinker after completing a turn and returning wheel straight.
	if not _manual_hazard_lights:
		if _manual_left_blinker:
			if _steer_angle > 0.28:
				_blinker_armed_cancel = true
			elif _blinker_armed_cancel and _steer_angle < 0.08:
				_manual_left_blinker = false
				_blinker_armed_cancel = false
		elif _manual_right_blinker:
			if _steer_angle < -0.28:
				_blinker_armed_cancel = true
			elif _blinker_armed_cancel and _steer_angle > -0.08:
				_manual_right_blinker = false
				_blinker_armed_cancel = false

	var fwd := global_transform.basis.x.normalized()
	var up := global_transform.basis.y.normalized()
	var right := global_transform.basis.z.normalized()

	var grounded_wheels := 0
	for i in range(_rays.size()):
		var ray := _rays[i]
		ray.force_raycast_update()
		if ray.is_colliding():
			grounded_wheels += 1
			var hit_pt := ray.get_collision_point()
			var dist := ray.global_position.distance_to(hit_pt)
			var compression := clampf(REST_LENGTH - dist, 0.0, REST_LENGTH)
			var vel_comp := (compression - _prev_compressions[i]) / maxf(delta, 0.001) if _suspension_initialized else 0.0
			_prev_compressions[i] = compression
			var spring_force := maxf(0.0, compression * SPRING_STIFFNESS + vel_comp * SPRING_DAMPING)
			var force_pos := ray.global_position - global_position
			apply_force(up * spring_force, force_pos)
		else:
			_prev_compressions[i] = 0.0
	_suspension_initialized = true

	if grounded_wheels == 0:
		return

	var fwd_speed := linear_velocity.dot(fwd)
	var lat_speed := linear_velocity.dot(right)
	_manual_brake_light = handbrake or braking
	apply_central_force(fwd * _longitudinal_force(fwd_speed, delta, throttle, braking or handbrake))

	apply_central_force(-right * lat_speed * LATERAL_GRIP * surface_friction_scale)

	var speed_factor := clampf(absf(fwd_speed) / 4.5, 0.0, 1.0)
	var dir_sign := 1.0 if fwd_speed >= -0.05 else -1.0
	apply_torque(up * (_steer_angle * dir_sign * speed_factor * STEER_TORQUE))


func _longitudinal_force(speed: float, delta: float, throttle: bool, braking: bool) -> float:
	if braking:
		# Clamp the impulse to the remaining momentum so the service brake cannot reverse direction.
		var limit := BRAKE_FORCE * surface_friction_scale
		return clampf(-speed * mass / maxf(delta, 0.001), -limit, limit)
	if throttle and gear == "D" and speed < MAX_SPEED:
		return ENGINE_FORCE * surface_friction_scale
	if throttle and gear == "R" and speed > -REVERSE_SPEED_LIMIT:
		return -ENGINE_FORCE * 0.55 * surface_friction_scale
	return 0.0
