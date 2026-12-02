extends RigidBody3D
class_name JoltEgoVehicle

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
var _rays: Array[RayCast3D] = []
var _prev_compressions: Array[float] = [0.0, 0.0, 0.0, 0.0]
var _steer_angle: float = 0.0
var _body_material: StandardMaterial3D


func _ready() -> void:
	mass = 1450.0
	linear_damp = 0.15
	angular_damp = 1.6
	can_sleep = false
	_build_visual_and_collider()
	_build_suspension_rays()
	set_manual_enabled(false)


func _build_visual_and_collider() -> void:
	var collider := CollisionShape3D.new()
	var box := BoxShape3D.new()
	box.size = Vector3(4.4, 1.15, 1.9)
	collider.shape = box
	collider.position = Vector3(0.0, 0.72, 0.0)
	add_child(collider)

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
	add_child(chassis)

	var cabin := MeshInstance3D.new()
	var cabin_mesh := BoxMesh.new()
	cabin_mesh.size = Vector3(2.25, 0.56, 1.64)
	var glass_mat := StandardMaterial3D.new()
	glass_mat.albedo_color = Color(0.11, 0.15, 0.21, 1.0)
	glass_mat.roughness = 0.15
	cabin.mesh = cabin_mesh
	cabin.material_override = glass_mat
	cabin.position = Vector3(-0.25, 1.24, 0.0)
	add_child(cabin)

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
		add_child(lamp)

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
		add_child(wheel)


func _build_suspension_rays() -> void:
	for offset in WHEEL_OFFSETS:
		var ray := RayCast3D.new()
		ray.position = offset
		ray.target_position = Vector3(0.0, -REST_LENGTH - 0.15, 0.0)
		ray.enabled = true
		ray.collision_mask = 1
		add_child(ray)
		_rays.append(ray)


func set_manual_enabled(enabled: bool) -> void:
	manual_enabled = enabled
	if enabled:
		collision_layer = 2
		collision_mask = 1
		freeze = false
		sleeping = false
	else:
		# Zero physics overhead when driven by movara-core rule cruise
		linear_velocity = Vector3.ZERO
		angular_velocity = Vector3.ZERO
		freeze = true
		collision_layer = 0
		collision_mask = 0


func set_stopped_visual(stopped: bool) -> void:
	locked_by_contact = stopped
	if _body_material != null:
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

	if handbrake:
		apply_central_force(-fwd * clampf(fwd_speed, -1.0, 1.0) * BRAKE_FORCE)
	elif throttle > 0.0 and fwd_speed < MAX_SPEED:
		apply_central_force(fwd * throttle * ENGINE_FORCE)
	elif throttle < 0.0:
		if fwd_speed > 0.4:
			apply_central_force(-fwd * BRAKE_FORCE)
		elif fwd_speed > -6.0:
			apply_central_force(fwd * throttle * (ENGINE_FORCE * 0.55))

	# Lateral tire grip
	apply_central_force(-right * lat_speed * LATERAL_GRIP)

	# Ackermann-like yaw torque proportional to speed
	var speed_factor := clampf(absf(fwd_speed) / 4.5, 0.0, 1.0)
	var dir_sign := 1.0 if fwd_speed >= -0.05 else -1.0
	apply_torque(up * (_steer_angle * dir_sign * speed_factor * STEER_TORQUE))
