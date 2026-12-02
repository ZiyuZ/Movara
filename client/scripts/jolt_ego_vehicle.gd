extends RigidBody3D
class_name JoltEgoVehicle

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
const MAX_STEER_RAD := 0.52
const STEER_TORQUE := 5200.0
const LATERAL_GRIP := 7500.0

var manual_enabled: bool = false
var locked_by_contact: bool = false
var driver_eye_mount: Node3D

var _rays: Array[RayCast3D] = []
var _prev_compressions: Array[float] = [0.0, 0.0, 0.0, 0.0]
var _steer_angle: float = 0.0
var _body_material: StandardMaterial3D
var _exterior_root: Node3D
var _cabin_exterior: MeshInstance3D
var _cockpit_interior: Node3D
var _steering_wheel: Node3D
var _hud_speed_label: Label3D
var _hud_mode_label: Label3D
var _hud_left_arrow: Label3D
var _hud_right_arrow: Label3D
var _vehicle_rig: Dictionary = {}
var _manual_brake_light: bool = false
var _manual_left_blinker: bool = false
var _manual_right_blinker: bool = false


func _ready() -> void:
	mass = 1450.0
	linear_damp = 0.15
	angular_damp = 1.6
	can_sleep = false
	_build_visual_and_collider()
	_build_cockpit_interior()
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

	_exterior_root = Node3D.new()
	_exterior_root.name = "ExteriorVisual"
	add_child(_exterior_root)

	var lib := VehicleAssetLibrary.new()
	if lib.has_asset(VehicleAssetLibrary.EGO_ASSET_ID):
		_vehicle_rig = lib.instantiate_vehicle(VehicleAssetLibrary.EGO_ASSET_ID, 4.7)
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


func _build_cockpit_interior() -> void:
	_cockpit_interior = Node3D.new()
	_cockpit_interior.name = "CockpitInterior"
	add_child(_cockpit_interior)

	# Driver eye position (left-hand drive: -Z is left, +X is forward)
	driver_eye_mount = Node3D.new()
	driver_eye_mount.position = Vector3(0.06, 1.29, -0.36)
	add_child(driver_eye_mount)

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

	var screen_mat := StandardMaterial3D.new()
	screen_mat.albedo_color = Color(0.03, 0.04, 0.06, 1.0)
	screen_mat.roughness = 0.12
	screen_mat.metallic = 0.15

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

	# Multi-tier sculpted dashboard body
	var dash_lower := MeshInstance3D.new()
	var dash_lower_mesh := BoxMesh.new()
	dash_lower_mesh.size = Vector3(0.56, 0.24, 1.60)
	dash_lower.mesh = dash_lower_mesh
	dash_lower.material_override = leather_mat
	dash_lower.position = Vector3(0.76, 0.92, 0.0)
	_cockpit_interior.add_child(dash_lower)

	var dash_upper := MeshInstance3D.new()
	var dash_upper_mesh := BoxMesh.new()
	dash_upper_mesh.size = Vector3(0.52, 0.05, 1.58)
	dash_upper.mesh = dash_upper_mesh
	dash_upper.material_override = upper_cowl_mat
	dash_upper.position = Vector3(0.79, 1.05, 0.0)
	_cockpit_interior.add_child(dash_upper)

	# Brushed aluminum horizontal trim strip & ambient light line
	var alu_strip := MeshInstance3D.new()
	var alu_mesh := BoxMesh.new()
	alu_mesh.size = Vector3(0.025, 0.022, 1.54)
	alu_strip.mesh = alu_mesh
	alu_strip.material_override = alu_mat
	alu_strip.position = Vector3(0.49, 0.985, 0.0)
	_cockpit_interior.add_child(alu_strip)

	var amb_line := MeshInstance3D.new()
	var amb_mesh := BoxMesh.new()
	amb_mesh.size = Vector3(0.014, 0.008, 1.52)
	amb_line.mesh = amb_mesh
	amb_line.material_override = accent_mat
	amb_line.position = Vector3(0.486, 0.968, 0.0)
	_cockpit_interior.add_child(amb_line)

	# Hooded digital instrument binnacle behind steering wheel
	var binnacle_hood := MeshInstance3D.new()
	var bh_mesh := BoxMesh.new()
	bh_mesh.size = Vector3(0.24, 0.035, 0.44)
	binnacle_hood.mesh = bh_mesh
	binnacle_hood.material_override = leather_mat
	binnacle_hood.position = Vector3(0.62, 1.135, -0.36)
	_cockpit_interior.add_child(binnacle_hood)

	var cluster_screen := MeshInstance3D.new()
	var cs_mesh := BoxMesh.new()
	cs_mesh.size = Vector3(0.02, 0.11, 0.40)
	cluster_screen.mesh = cs_mesh
	cluster_screen.material_override = screen_mat
	cluster_screen.position = Vector3(0.58, 1.068, -0.36)
	cluster_screen.rotation = Vector3(0.0, 0.0, 0.14)
	_cockpit_interior.add_child(cluster_screen)

	# Live OLED Instrument Cluster Labels (facing -X toward driver eye)
	_hud_speed_label = Label3D.new()
	_hud_speed_label.text = "0"
	_hud_speed_label.font_size = 44
	_hud_speed_label.pixel_size = 0.0012
	_hud_speed_label.modulate = Color(0.95, 0.98, 1.0, 1.0)
	_hud_speed_label.outline_size = 0
	_hud_speed_label.position = Vector3(0.565, 1.078, -0.36)
	_hud_speed_label.rotation = Vector3(0.0, -PI * 0.5, 0.0)
	_cockpit_interior.add_child(_hud_speed_label)

	var unit_label := Label3D.new()
	unit_label.text = "km/h"
	unit_label.font_size = 16
	unit_label.pixel_size = 0.0011
	unit_label.modulate = Color(0.58, 0.68, 0.78, 1.0)
	unit_label.outline_size = 0
	unit_label.position = Vector3(0.565, 1.042, -0.36)
	unit_label.rotation = Vector3(0.0, -PI * 0.5, 0.0)
	_cockpit_interior.add_child(unit_label)

	_hud_mode_label = Label3D.new()
	_hud_mode_label.text = "AUTO"
	_hud_mode_label.font_size = 18
	_hud_mode_label.pixel_size = 0.0011
	_hud_mode_label.modulate = Color(0.12, 0.86, 0.76, 1.0)
	_hud_mode_label.outline_size = 0
	_hud_mode_label.position = Vector3(0.565, 1.055, -0.23)
	_hud_mode_label.rotation = Vector3(0.0, -PI * 0.5, 0.0)
	_cockpit_interior.add_child(_hud_mode_label)

	_hud_left_arrow = Label3D.new()
	_hud_left_arrow.text = "◀"
	_hud_left_arrow.font_size = 24
	_hud_left_arrow.pixel_size = 0.0012
	_hud_left_arrow.modulate = Color(0.16, 0.92, 0.45, 1.0)
	_hud_left_arrow.outline_size = 0
	_hud_left_arrow.position = Vector3(0.565, 1.095, -0.49)
	_hud_left_arrow.rotation = Vector3(0.0, -PI * 0.5, 0.0)
	_hud_left_arrow.visible = false
	_cockpit_interior.add_child(_hud_left_arrow)

	_hud_right_arrow = Label3D.new()
	_hud_right_arrow.text = "▶"
	_hud_right_arrow.font_size = 24
	_hud_right_arrow.pixel_size = 0.0012
	_hud_right_arrow.modulate = Color(0.16, 0.92, 0.45, 1.0)
	_hud_right_arrow.outline_size = 0
	_hud_right_arrow.position = Vector3(0.565, 1.095, -0.23)
	_hud_right_arrow.rotation = Vector3(0.0, -PI * 0.5, 0.0)
	_hud_right_arrow.visible = false
	_cockpit_interior.add_child(_hud_right_arrow)

	# Floating center infotainment tablet
	var center_bezel := MeshInstance3D.new()
	var cb_mesh := BoxMesh.new()
	cb_mesh.size = Vector3(0.022, 0.165, 0.28)
	center_bezel.mesh = cb_mesh
	center_bezel.material_override = alu_mat
	center_bezel.position = Vector3(0.54, 1.095, 0.10)
	center_bezel.rotation = Vector3(0.0, 0.12, 0.10)
	_cockpit_interior.add_child(center_bezel)

	var center_disp := MeshInstance3D.new()
	var cd_mesh := BoxMesh.new()
	cd_mesh.size = Vector3(0.026, 0.15, 0.265)
	center_disp.mesh = cd_mesh
	center_disp.material_override = screen_mat
	center_disp.position = Vector3(0.538, 1.095, 0.10)
	center_disp.rotation = Vector3(0.0, 0.12, 0.10)
	_cockpit_interior.add_child(center_disp)

	# Center console & door sills
	var console := MeshInstance3D.new()
	var con_mesh := BoxMesh.new()
	con_mesh.size = Vector3(0.85, 0.28, 0.28)
	console.mesh = con_mesh
	console.material_override = leather_mat
	console.position = Vector3(0.28, 0.78, 0.04)
	_cockpit_interior.add_child(console)

	# Left & Right contoured A-pillars + upper roof headliner + rearview mirror
	for z_side in [-0.76, 0.76]:
		var pillar := MeshInstance3D.new()
		var pm := BoxMesh.new()
		pm.size = Vector3(0.075, 0.76, 0.07)
		pillar.mesh = pm
		pillar.material_override = upper_cowl_mat
		pillar.position = Vector3(0.68, 1.35, z_side)
		pillar.rotation = Vector3(0.0, 0.0, 0.44)
		_cockpit_interior.add_child(pillar)

	var headliner := MeshInstance3D.new()
	var hl_mesh := BoxMesh.new()
	hl_mesh.size = Vector3(0.32, 0.06, 1.56)
	headliner.mesh = hl_mesh
	headliner.material_override = upper_cowl_mat
	headliner.position = Vector3(0.42, 1.68, 0.0)
	_cockpit_interior.add_child(headliner)

	var mirror_stalk := MeshInstance3D.new()
	var ms_mesh := BoxMesh.new()
	ms_mesh.size = Vector3(0.03, 0.10, 0.03)
	mirror_stalk.mesh = ms_mesh
	mirror_stalk.material_override = leather_mat
	mirror_stalk.position = Vector3(0.54, 1.60, 0.0)
	_cockpit_interior.add_child(mirror_stalk)

	var mirror_body := MeshInstance3D.new()
	var mb_mesh := BoxMesh.new()
	mb_mesh.size = Vector3(0.03, 0.065, 0.22)
	mirror_body.mesh = mb_mesh
	mirror_body.material_override = screen_mat
	mirror_body.position = Vector3(0.53, 1.54, 0.0)
	_cockpit_interior.add_child(mirror_body)

	# Sculpted 3-spoke sport steering wheel assembly (rotates around local +X)
	_steering_wheel = Node3D.new()
	_steering_wheel.position = Vector3(0.42, 1.03, -0.36)
	_steering_wheel.rotation = Vector3(0.0, 0.0, 0.18)
	_cockpit_interior.add_child(_steering_wheel)

	var rim := MeshInstance3D.new()
	var torus := TorusMesh.new()
	torus.inner_radius = 0.146
	torus.outer_radius = 0.176
	torus.rings = 32
	torus.ring_segments = 16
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


func set_cockpit_view(enabled: bool) -> void:
	if _exterior_root != null:
		_exterior_root.visible = not enabled
	if _cabin_exterior != null:
		_cabin_exterior.visible = not enabled
	if _cockpit_interior != null:
		_cockpit_interior.visible = enabled


func set_light_signals(brake_on: bool, left_on: bool, right_on: bool, blink_phase_on: bool) -> void:
	var b := _manual_brake_light if manual_enabled else brake_on
	var l := _manual_left_blinker if manual_enabled else left_on
	var r := _manual_right_blinker if manual_enabled else right_on
	VehicleAssetLibrary.apply_light_signals(_vehicle_rig, b, l, r, blink_phase_on)
	if _hud_left_arrow != null:
		_hud_left_arrow.visible = l and blink_phase_on
	if _hud_right_arrow != null:
		_hud_right_arrow.visible = r and blink_phase_on


func update_cockpit_hud(speed_mps: float) -> void:
	var spd := linear_velocity.length() if manual_enabled else absf(speed_mps)
	if _hud_speed_label != null:
		_hud_speed_label.text = "%d" % roundi(spd * 3.6)
	if _hud_mode_label != null:
		if locked_by_contact:
			_hud_mode_label.text = "LOCK"
			_hud_mode_label.modulate = Color(0.98, 0.28, 0.28, 1.0)
		elif manual_enabled:
			_hud_mode_label.text = "JOLT"
			_hud_mode_label.modulate = Color(0.98, 0.72, 0.14, 1.0)
		else:
			_hud_mode_label.text = "AUTO"
			_hud_mode_label.modulate = Color(0.12, 0.86, 0.76, 1.0)


func set_visual_steering(steering_rad: float) -> void:
	if _steering_wheel != null:
		# Visual wheel turns ~5x front wheel angle; left turn (+steer) rotates CCW looking toward +X
		_steering_wheel.rotation.x = clampf(steering_rad * 5.0, -2.8, 2.8)


func _build_suspension_rays() -> void:
	for offset in WHEEL_OFFSETS:
		var ray := RayCast3D.new()
		ray.position = offset
		ray.target_position = Vector3(0.0, -REST_LENGTH - 0.15, 0.0)
		ray.enabled = true
		ray.collision_mask = 1
		add_child(ray)
		_rays.append(ray)


func set_manual_enabled(enabled: bool, initial_velocity: Vector3 = Vector3.ZERO) -> void:
	manual_enabled = enabled
	if enabled:
		collision_layer = 2
		collision_mask = 1
		freeze = false
		sleeping = false
		linear_velocity = initial_velocity
		angular_velocity = Vector3.ZERO
	else:
		linear_velocity = Vector3.ZERO
		angular_velocity = Vector3.ZERO
		freeze = true
		collision_layer = 0
		collision_mask = 0


func set_stopped_visual(stopped: bool) -> void:
	locked_by_contact = stopped
	if not _vehicle_rig.is_empty():
		VehicleAssetLibrary.apply_contact_tint(_vehicle_rig, stopped)
	elif _body_material != null:
		_body_material.albedo_color = (
			Color(0.937, 0.267, 0.267, 1.0) if stopped else Color(0.078, 0.722, 0.651, 1.0)
		)
	if stopped and manual_enabled:
		linear_velocity = Vector3.ZERO
		angular_velocity = Vector3.ZERO


func apply_kinematic_pose(pos: Vector3, rot: Quaternion) -> void:
	global_position = pos
	quaternion = rot


func step_keyboard_physics(delta: float) -> void:
	if not manual_enabled or freeze:
		return
	if locked_by_contact:
		linear_velocity = Vector3.ZERO
		angular_velocity = Vector3.ZERO
		return

	var throttle := 0.0
	if Input.is_key_pressed(KEY_W) or Input.is_key_pressed(KEY_UP):
		throttle += 1.0
	if Input.is_key_pressed(KEY_S) or Input.is_key_pressed(KEY_DOWN):
		throttle -= 1.0

	var steer_input := 0.0
	if Input.is_key_pressed(KEY_A) or Input.is_key_pressed(KEY_LEFT):
		steer_input += 1.0
	if Input.is_key_pressed(KEY_D) or Input.is_key_pressed(KEY_RIGHT):
		steer_input -= 1.0
	var handbrake := Input.is_key_pressed(KEY_SHIFT)

	_steer_angle = move_toward(_steer_angle, steer_input * MAX_STEER_RAD, delta * 2.8)
	set_visual_steering(_steer_angle)
	_manual_left_blinker = _steer_angle > 0.22
	_manual_right_blinker = _steer_angle < -0.22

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
			var vel_comp := (compression - _prev_compressions[i]) / maxf(delta, 0.001)
			_prev_compressions[i] = compression
			var spring_force := maxf(0.0, compression * SPRING_STIFFNESS + vel_comp * SPRING_DAMPING)
			var force_pos := ray.global_position - global_position
			apply_force(up * spring_force, force_pos)
		else:
			_prev_compressions[i] = 0.0

	if grounded_wheels == 0:
		return

	var fwd_speed := linear_velocity.dot(fwd)
	var lat_speed := linear_velocity.dot(right)
	_manual_brake_light = handbrake or (throttle < 0.0 and fwd_speed > 0.2) or absf(fwd_speed) < 0.15

	if handbrake:
		apply_central_force(-fwd * clampf(fwd_speed, -1.0, 1.0) * BRAKE_FORCE)
	elif throttle > 0.0 and fwd_speed < MAX_SPEED:
		apply_central_force(fwd * throttle * ENGINE_FORCE)
	elif throttle < 0.0:
		if fwd_speed > 0.4:
			apply_central_force(-fwd * BRAKE_FORCE)
		elif fwd_speed > -6.0:
			apply_central_force(fwd * throttle * (ENGINE_FORCE * 0.55))

	apply_central_force(-right * lat_speed * LATERAL_GRIP)

	var speed_factor := clampf(absf(fwd_speed) / 4.5, 0.0, 1.0)
	var dir_sign := 1.0 if fwd_speed >= -0.05 else -1.0
	apply_torque(up * (_steer_angle * dir_sign * speed_factor * STEER_TORQUE))
