extends RefCounted
## Owns transitions between core cruise and the synchronized Jolt vehicle.
const Session := preload("res://scripts/client_session.gd")
const TAKEOVER_HOLD := 0.15

var _brake_hold := 0.0
var _steering_hold := 0.0


func reset(vehicle: JoltEgoVehicle) -> void:
	update_intent(0.0, false, false)
	vehicle.set_manual_enabled(false)


func update_intent(delta: float, brake_pressed: bool, steering_pressed: bool) -> bool:
	var previous := maxf(_brake_hold, _steering_hold)
	_brake_hold = _brake_hold + delta if brake_pressed else 0.0
	_steering_hold = _steering_hold + delta if steering_pressed else 0.0
	return previous < TAKEOVER_HOLD and maxf(_brake_hold, _steering_hold) >= TAKEOVER_HOLD


func can_switch(session: Session, vehicle: JoltEgoVehicle, ego_id: int, digital: bool) -> bool:
	if ego_id < 0 or not session.supports_external_physics():
		return false
	return vehicle.manual_enabled or (not digital and session.physics_ready and not vehicle.locked_by_contact)


func toggle(session: Session, scene: Scene3DView, ego_id: int, paused: bool) -> String:
	var vehicle := scene.ego_vehicle
	var manual := not vehicle.manual_enabled
	var bridge := session.bridge
	var initial_velocity := Vector3.ZERO
	var position := Vector3.ZERO
	var rotation := Quaternion.IDENTITY
	if manual:
		# Use the latest fixed step, never a render-interpolated or previously
		# unloaded pose. The backend must accept the handoff before Jolt moves.
		var ego := {}
		for entity: Dictionary in session.snapshot.entities:
			if int(entity.id) == ego_id:
				ego = entity
				break
		if ego.is_empty() or ego.motion_status is Dictionary:
			return "Ego vehicle is unavailable for takeover"
		var pose: Dictionary = ego.pose
		var p: Dictionary = pose.position
		position = bridge.core_pos_to_godot(p.x, p.y, p.z)
		rotation = bridge.core_quat_to_godot(pose.yaw, pose.pitch, pose.roll)
		if bridge.is_opendrive_mode():
			position.y = maxf(position.y, scene.snap_to_road_y(position) + 0.04)
		var velocity: Variant = ego.get("linear_velocity")
		if velocity is Dictionary:
			initial_velocity = bridge.core_pos_to_godot(velocity.x, velocity.y, velocity.z)
		else:
			initial_velocity = rotation * Vector3.RIGHT * float(ego.speed)
	if not bridge.set_ego_control_mode(ego_id, "ExternalPhysics" if manual else "CoreRuleCruise"):
		return session.reason("Control handoff rejected")
	if manual:
		vehicle.apply_kinematic_pose(position, rotation)
	vehicle.set_simulation_paused(paused)
	vehicle.set_manual_enabled(manual, initial_velocity)
	update_intent(0.0, false, false)
	return ""
