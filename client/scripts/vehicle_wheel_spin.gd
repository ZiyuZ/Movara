extends RefCounted
class_name VehicleWheelSpin

## Generic speed-driven wheel rotation controller for background vehicles and
## two-wheelers. Automatically discovers wheel bones on Skeleton3D rigs (e.g.
## CARLA UE5 vehicles) or standalone wheel MeshInstance3D/Node3D children and
## projects the vehicle's forward rolling axis into each wheel's local frame.

const DEFAULT_WHEEL_RADIUS := 0.36
const MIN_WHEEL_RADIUS := 0.22
const MAX_WHEEL_RADIUS := 0.65
const MAX_STEER_VISUAL_RAD := 0.52

var _bone_wheels: Array[Dictionary] = []
var _node_wheels: Array[Dictionary] = []
var _angle: float = 0.0


func _init(vehicle_root: Node3D) -> void:
	if vehicle_root == null:
		return
	_discover(vehicle_root, vehicle_root, Transform3D.IDENTITY)


func has_wheels() -> bool:
	return not _bone_wheels.is_empty() or not _node_wheels.is_empty()


func wheel_count() -> int:
	return _bone_wheels.size() + _node_wheels.size()


func update(speed_mps: float, travel_m: float, delta: float, steer_rad: float = 0.0) -> void:
	if not has_wheels():
		return
	var step_dist := 0.0
	if absf(speed_mps) > 0.02:
		var expected := speed_mps * maxf(delta, 0.0)
		var max_dist := maxf(travel_m, absf(expected) * 0.25)
		step_dist = clampf(expected, -max_dist, max_dist)
	elif travel_m > 0.0005:
		step_dist = travel_m

	if absf(step_dist) <= 0.00005 and absf(steer_rad) <= 0.001:
		return

	var clamped_steer := clampf(steer_rad, -MAX_STEER_VISUAL_RAD, MAX_STEER_VISUAL_RAD)
	_angle = fposmod(_angle + step_dist / DEFAULT_WHEEL_RADIUS, TAU)

	for entry in _bone_wheels:
		var sk: Skeleton3D = entry["skeleton"]
		if not is_instance_valid(sk):
			continue
		var idx: int = entry["bone_idx"]
		var radius: float = entry["radius"]
		var spin_angle: float = entry["angle"] + step_dist / radius
		spin_angle = fposmod(spin_angle, TAU)
		entry["angle"] = spin_angle
		var rest_rot: Quaternion = entry["rest_rot"]
		var spin_axis: Vector3 = entry["spin_axis"]
		var q_spin := Quaternion(spin_axis, spin_angle)
		var rot := rest_rot * q_spin
		if bool(entry["is_front"]) and absf(clamped_steer) > 0.001:
			var steer_axis: Vector3 = entry["steer_axis"]
			rot = rest_rot * Quaternion(steer_axis, clamped_steer) * q_spin
		sk.set_bone_pose_rotation(idx, rot)

	for entry in _node_wheels:
		var node: Node3D = entry["node"]
		if not is_instance_valid(node):
			continue
		var radius: float = entry["radius"]
		var spin_angle: float = fposmod(float(entry["angle"]) + step_dist / radius, TAU)
		entry["angle"] = spin_angle
		var rest_basis: Basis = entry["rest_basis"]
		var spin_axis: Vector3 = entry["spin_axis"]
		var basis := rest_basis * Basis(spin_axis, spin_angle)
		if bool(entry["is_front"]) and absf(clamped_steer) > 0.001:
			var steer_axis: Vector3 = entry["steer_axis"]
			basis = rest_basis * Basis(steer_axis, clamped_steer) * Basis(spin_axis, spin_angle)
		node.transform.basis = basis


func _discover(root: Node3D, node: Node, parent_to_root: Transform3D) -> void:
	var local_xform := parent_to_root
	if node != root and node is Node3D:
		local_xform = parent_to_root * (node as Node3D).transform

	if node is Skeleton3D:
		_discover_skeleton_wheels(node as Skeleton3D, local_xform)
		return

	if node != root and node is Node3D and _is_wheel_name(node.name):
		var n3 := node as Node3D
		var basis_inv := local_xform.basis.orthonormalized().inverse()
		var spin_axis := (basis_inv * Vector3(0.0, 0.0, -1.0)).normalized()
		var steer_axis := (basis_inv * Vector3.UP).normalized()
		var radius := clampf(local_xform.origin.y, MIN_WHEEL_RADIUS, MAX_WHEEL_RADIUS)
		if local_xform.origin.y < 0.12:
			radius = DEFAULT_WHEEL_RADIUS
		_node_wheels.append({
			"node": n3,
			"rest_basis": n3.transform.basis,
			"spin_axis": spin_axis if spin_axis.length_squared() > 0.1 else Vector3.BACK,
			"steer_axis": steer_axis if steer_axis.length_squared() > 0.1 else Vector3.UP,
			"radius": radius,
			"is_front": _is_front_wheel_name(node.name),
			"angle": 0.0,
		})
		return

	for child in node.get_children():
		_discover(root, child, local_xform)


func _discover_skeleton_wheels(sk: Skeleton3D, sk_to_root: Transform3D) -> void:
	var count := sk.get_bone_count()
	if count <= 0:
		return
	var sk_basis := sk_to_root.basis.orthonormalized()
	for i in range(count):
		var bone_name := sk.get_bone_name(i)
		if not _is_wheel_name(bone_name):
			continue
		var bone_global := sk.get_bone_global_rest(i)
		var bone_in_root := sk_to_root * bone_global
		var bone_basis_root := (sk_basis * bone_global.basis).orthonormalized()
		var inv_basis := bone_basis_root.inverse()
		# Entity forward is +X, up is +Y, right is +Z -> forward roll axis is -Z.
		var spin_axis := (inv_basis * Vector3(0.0, 0.0, -1.0)).normalized()
		var steer_axis := (inv_basis * Vector3.UP).normalized()
		var radius := clampf(bone_in_root.origin.y, MIN_WHEEL_RADIUS, MAX_WHEEL_RADIUS)
		if bone_in_root.origin.y < 0.12:
			radius = DEFAULT_WHEEL_RADIUS
		_bone_wheels.append({
			"skeleton": sk,
			"bone_idx": i,
			"rest_rot": sk.get_bone_pose_rotation(i),
			"spin_axis": spin_axis if spin_axis.length_squared() > 0.1 else Vector3.RIGHT,
			"steer_axis": steer_axis if steer_axis.length_squared() > 0.1 else Vector3.UP,
			"radius": radius,
			"is_front": _is_front_wheel_name(bone_name),
			"angle": 0.0,
		})


static func _is_wheel_name(raw: String) -> bool:
	var lower := raw.to_lower()
	if "steer" in lower or "hub_cap" in lower or "arch" in lower or "well" in lower or "fender" in lower:
		return false
	return ("wheel" in lower) or ("tire" in lower) or ("tyre" in lower)


static func _is_front_wheel_name(raw: String) -> bool:
	var lower := raw.to_lower()
	return ("front" in lower) or ("_fl" in lower) or ("_fr" in lower) or lower.ends_with("fl") or lower.ends_with("fr")
