extends RefCounted

const Profiles := preload("res://scripts/vehicle_profiles.gd")
const LightRig := preload("res://scripts/vehicle_light_rig.gd")
const SpatialFrame := preload("res://scripts/spatial_frame.gd")

## Runtime loader and prototype cache for local CARLA and AWSIM assets.
## Falls back cleanly when `.local/assets/manifest.json` is absent.

const PASSENGER_POOL: Array[String] = ["hatchback", "taxi", "van", "small_car"]
const HEAVY_POOL: Array[String] = ["bus", "truck_2t"]
const PEDESTRIAN_ASSETS: Array[String] = ["human_casual", "human_elegant"]
const PEDESTRIAN_HEIGHTS: Array[float] = [1.38, 1.52, 1.62, 1.68, 1.74, 1.79, 1.84]
const BICYCLE_ASSETS: Array[String] = ["crossbike", "leisurebike", "roadbike"]
const COCKPIT_CACHE_VERSION := 4
const LARGE_GLB_BYTES := 8 * 1024 * 1024
const COCKPIT_MAX_TEX_DIM := 1024
const NPC_MAX_TEX_DIM := 512
# Measured in the imported coordinate system, including the centimeter units of Honda e.
const EGO_ASSET_ID := "lexus_rx450h"
const NPC_PAINT_PALETTE: Array[Color] = [
	Color(0.95, 0.96, 0.98, 1.0), # Pearl White
	Color(0.76, 0.80, 0.85, 1.0), # Metallic Silver
	Color(0.32, 0.48, 0.72, 1.0), # Ocean Blue
	Color(0.74, 0.22, 0.24, 1.0), # Deep Crimson
	Color(0.24, 0.30, 0.42, 1.0), # Midnight Slate
	Color(0.34, 0.56, 0.46, 1.0), # Sage Green
	Color(0.84, 0.76, 0.62, 1.0), # Warm Champagne
	Color(0.82, 0.46, 0.22, 1.0), # Copper Orange
	Color(0.42, 0.45, 0.50, 1.0), # Graphite Grey
]

var _base_dir: String = ""
var _manifest_by_id: Dictionary = {}
var _profile_overrides: Dictionary = {}
var _cockpit_names: Dictionary = {}
var _prototypes: Dictionary = {}
var _loaded_manifest: bool = false
var _carla_passenger: Array[String] = []
var _carla_heavy: Array[String] = []
var _carla_cyclists: Array[String] = []
var _carla_pedestrians: Array[String] = []
var _carla_vehicle_ids: Dictionary = {}
var _motion_sets: Dictionary = {}


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE:
		for proto in _prototypes.values():
			if is_instance_valid(proto):
				(proto as Node).free()
		_prototypes.clear()


func _ensure_manifest() -> void:
	if _loaded_manifest:
		return
	_loaded_manifest = true
	var project_root := ProjectSettings.globalize_path("res://..").simplify_path()
	var candidates: Array[String] = [
		project_root.path_join(".local/assets"),
		project_root.path_join("assets"),
	]
	for candidate in candidates:
		var manifest_path := candidate.path_join("manifest.json")
		if FileAccess.file_exists(manifest_path):
			var parsed = JSON.parse_string(FileAccess.get_file_as_string(manifest_path))
			if typeof(parsed) == TYPE_DICTIONARY:
				_base_dir = candidate
				for item in parsed.get("assets", []):
					if typeof(item) == TYPE_DICTIONARY and item.has("id") and item.has("model"):
						var id := String(item["id"])
						_manifest_by_id[id] = String(item["model"])
						if item.get("source") == "CARLA UE5" and not item.get("archived", false):
							_register_carla(id, item)
						if item.get("profile") is Dictionary:
							_profile_overrides[id] = item["profile"]
						if item.get("category") in ["ego", "cockpit"]:
							_cockpit_names[id] = item.get("display_name", {"lexus_rx450h": "Lexus RX450h", "car_concept": "Car Concept", "ferrari_458": "Ferrari 458"}.get(id, id.capitalize()))
				return


func _register_carla(id: String, item: Dictionary) -> void:
	match item.get("category"):
		"pedestrian":
			_carla_pedestrians.append(id)
			_motion_sets[id] = String(item.get("motion_set", ""))
		"cyclist":
			_carla_cyclists.append(id)
			_carla_vehicle_ids[id] = true
		"bus", "truck":
			_carla_heavy.append(id)
			_carla_vehicle_ids[id] = true
		"special":
			if Profiles.CARLA_FLEET_LENGTHS.get(id, 8.0) >= 7.5:
				_carla_heavy.append(id)
			else:
				_carla_passenger.append(id)
			_carla_vehicle_ids[id] = true
		"sedan", "suv", "van":
			_carla_passenger.append(id)
			_carla_vehicle_ids[id] = true


static func humanoid_path(model: String) -> String:
	return ProjectSettings.globalize_path("res://../.cache/humanoids").simplify_path().path_join(model.sha256_text() + ".scn")


func has_asset(asset_id: String) -> bool:
	_ensure_manifest()
	if not _manifest_by_id.has(asset_id):
		return false
	var path := _asset_path(asset_id)
	if _motion_sets.has(asset_id) or asset_id in PEDESTRIAN_ASSETS:
		return FileAccess.file_exists(path) and FileAccess.file_exists(humanoid_path(path))
	return FileAccess.file_exists(path)


func cockpit_models() -> Dictionary:
	_ensure_manifest()
	var models := {}
	for id in _cockpit_names:
		if has_asset(id):
			models[id] = _cockpit_names[id]
	return models


func _asset_path(asset_id: String) -> String:
	return _base_dir.path_join(String(_manifest_by_id[asset_id]))


func pick_npc_asset_id(entity_id: int, footprint_length: float) -> String:
	_ensure_manifest()
	var heavy := footprint_length >= 7.5
	var available := _available_assets(_carla_heavy if heavy else _carla_passenger, footprint_length)
	if available.is_empty():
		available = _available_assets(_carla_passenger, footprint_length)
	if available.is_empty():
		available = _available_assets(HEAVY_POOL if heavy else PASSENGER_POOL)
	return "" if available.is_empty() else available[posmod(entity_id, available.size())]


func pick_cyclist_asset_id(entity_id: int) -> String:
	_ensure_manifest()
	var available := _available_assets(_carla_cyclists)
	return "" if available.is_empty() else available[posmod(entity_id, available.size())]


func _available_assets(pool: Array[String], footprint_length: float = 0.0) -> Array[String]:
	var available: Array[String] = []
	for aid in pool:
		var length := float(Profiles.CARLA_FLEET_LENGTHS.get(aid, footprint_length))
		if footprint_length > 0.0 and length * _minimum_fleet_scale(aid) > footprint_length + 0.2:
			continue
		if has_asset(aid):
			available.append(aid)
	return available


static func _minimum_fleet_scale(id: String) -> float:
	var length := float(Profiles.CARLA_FLEET_LENGTHS.get(id, 0.0))
	return 0.72 if length >= 5.9 and length < 7.5 else 0.85


static func pedestrian_height(entity_id: int) -> float:
	return PEDESTRIAN_HEIGHTS[posmod(entity_id, PEDESTRIAN_HEIGHTS.size())]


func pick_pedestrian_asset_id(entity_id: int) -> String:
	_ensure_manifest()
	var preferred := _available_assets(_carla_pedestrians)
	var pool := preferred if not preferred.is_empty() else PEDESTRIAN_ASSETS
	if pool.is_empty():
		return ""
	var index := posmod(entity_id, pool.size())
	for offset in pool.size():
		var candidate := pool[(index + offset) % pool.size()]
		if has_asset(candidate):
			return candidate
	return ""


func collect_snapshot_asset_ids(snapshot: Dictionary) -> Array[String]:
	_ensure_manifest()
	var seen := {}
	var ids: Array[String] = []
	for entity in snapshot.get("entities", []):
		if not (entity is Dictionary):
			continue
		var kind := String(entity.get("kind", ""))
		var id := int(entity.get("id", 0))
		match kind:
			"BackgroundVehicle":
				var rect: Dictionary = entity.get("footprint", {}).get("Rectangle", {})
				var length := float(rect.get("length", 0.0))
				var asset_id := pick_npc_asset_id(id, length)
				if not asset_id.is_empty() and not seen.has(asset_id):
					seen[asset_id] = true
					ids.append(asset_id)
			"Cyclist":
				var bike_id := pick_cyclist_asset_id(id)
				if not bike_id.is_empty() and not seen.has(bike_id):
					seen[bike_id] = true
					ids.append(bike_id)
				if _carla_cyclists.has(bike_id):
					var rider_id := _pick_adult_carla_pedestrian_id(maxi(0, id))
					if not rider_id.is_empty() and not seen.has(rider_id):
						seen[rider_id] = true
						ids.append(rider_id)
			"Pedestrian":
				var ped_id := pick_pedestrian_asset_id(id)
				if not ped_id.is_empty() and not seen.has(ped_id):
					seen[ped_id] = true
					ids.append(ped_id)
	return ids


func instantiate_pedestrian(entity_id: int) -> Node3D:
	_ensure_manifest()
	var preferred := _available_assets(_carla_pedestrians)
	var pool := preferred if not preferred.is_empty() else PEDESTRIAN_ASSETS
	var index := posmod(entity_id, pool.size())
	for offset in pool.size():
		var id := pool[(index + offset) % pool.size()]
		var prototype := _get_or_load_prototype(id)
		if prototype != null:
			var instance := prototype.duplicate() as Node3D
			if id in PEDESTRIAN_ASSETS:
				instance.scale = Vector3.ONE * (pedestrian_height(entity_id) / float(prototype.get_meta("pose_height")))
			_apply_pedestrian_shadow_proxy(instance)
			return instance
	return null


func instantiate_vehicle(asset_id: String, target_length: float = 0.0, paint_seed: int = -1, rider_seed: int = -1) -> Dictionary:
	var proto := _get_or_load_prototype(asset_id)
	if proto == null:
		return {}
	var wrapper := Node3D.new()
	wrapper.name = "VehicleVisual_" + asset_id
	var instance: Node3D = proto.duplicate()
	if target_length > 0.5:
		var proto_len := float(proto.get_meta("model_length", target_length))
		if proto_len > 0.5:
			# Gently clamp scale so models stay natural while fitting lane footprint
			var min_scale := _minimum_fleet_scale(asset_id)
			var s := clampf(target_length / proto_len, min_scale, 1.12)
			instance.scale *= s
	wrapper.add_child(instance)

	var bounds: AABB = proto.get_meta("model_bounds")
	var profile := Profiles.resolve(_source_profile(asset_id), bounds)
	var lights := LightRig.new()
	lights.mount(wrapper, profile, instance.scale.x)
	wrapper.add_child(lights)
	var rig := {
		"node": wrapper,
		"bounds": instance.transform * bounds,
		"model_scale": instance.scale.x,
		"profile": profile,
		"lights": lights,
		"body_mats": [] as Array[StandardMaterial3D],
	}
	if not _carla_vehicle_ids.has(asset_id):
		_bind_instance_paint(instance, rig["body_mats"])
	if paint_seed >= 0 and asset_id != "taxi" and asset_id != EGO_ASSET_ID:
		var idx := absi(paint_seed * 2654435761) % NPC_PAINT_PALETTE.size()
		var tint := NPC_PAINT_PALETTE[idx]
		var mats: Array = rig["body_mats"]
		for i in range(mats.size()):
			var sm := mats[i] as StandardMaterial3D
			if sm != null:
				sm.albedo_color = tint
	if _carla_cyclists.has(asset_id):
		var pedal_state := _attach_cyclist_rider(wrapper, instance, instance.scale.x, maxi(0, rider_seed if rider_seed >= 0 else paint_seed), asset_id in BICYCLE_ASSETS)
		if pedal_state != null:
			rig["cyclist_pedal"] = pedal_state
	if _carla_vehicle_ids.has(asset_id):
		_apply_shadow_proxy(wrapper, rig["bounds"], _carla_cyclists.has(asset_id))
	else:
		configure_npc_shadows(wrapper)
	return rig


func _pick_adult_carla_pedestrian_id(seed: int) -> String:
	_ensure_manifest()
	var adults: Array[String] = []
	for id in _carla_pedestrians:
		if _motion_sets.get(id, "") in ["gen2", "gen3"] and has_asset(id):
			adults.append(id)
	if adults.is_empty():
		adults = _available_assets(_carla_pedestrians)
	return "" if adults.is_empty() else adults[posmod(seed, adults.size())]


class CyclistPedal extends RefCounted:
	const PEDAL_REV_DISTANCE_M := 2.6

	var is_bicycle := false
	var phase := 0.0
	var _initial_phase := 0.0
	var _ped_sk: Skeleton3D
	var _bike_sk: Skeleton3D
	var _sk_to_wrapper: Transform3D
	var _crank_center: Vector3
	var _crank_radius := 0.15
	var _pedal_z_l := -0.14
	var _pedal_z_r := 0.14
	var _pedals_bone := -1
	var _pedals_rest_rot := Quaternion.IDENTITY
	var _pedals_axis := Vector3.BACK
	var _leg_bones: PackedInt32Array
	var _leg_rests: Array[Quaternion] = []

	func setup(
		bicycle: bool,
		ped_sk: Skeleton3D,
		bike_sk: Skeleton3D,
		sk_to_wrapper: Transform3D,
		bike_to_wrapper: Transform3D,
		crank_center: Vector3,
		crank_radius: float,
		pedal_l: Vector3,
		pedal_r: Vector3
	) -> void:
		is_bicycle = bicycle
		_ped_sk = ped_sk
		_bike_sk = bike_sk
		_sk_to_wrapper = sk_to_wrapper
		_crank_center = crank_center
		_crank_radius = crank_radius
		_pedal_z_l = pedal_l.z
		_pedal_z_r = pedal_r.z
		_initial_phase = fposmod(atan2(-(pedal_l.y - crank_center.y), pedal_l.x - crank_center.x), TAU)
		phase = _initial_phase
		for bname in [&"LeftUpperLeg", &"LeftLowerLeg", &"LeftFoot", &"RightUpperLeg", &"RightLowerLeg", &"RightFoot"]:
			var idx := ped_sk.find_bone(bname)
			_leg_bones.append(idx)
			_leg_rests.append(ped_sk.get_bone_rest(idx).basis.get_rotation_quaternion() if idx >= 0 else Quaternion.IDENTITY)
		if bike_sk != null:
			_pedals_bone = bike_sk.find_bone(&"PedalsGeo")
			if _pedals_bone >= 0:
				_pedals_rest_rot = bike_sk.get_bone_pose_rotation(_pedals_bone)
				var b_global := bone_global_pose(bike_sk, _pedals_bone).basis
				var sk_right := (bike_to_wrapper.basis.inverse() * Vector3.BACK).normalized()
				_pedals_axis = (b_global.inverse() * sk_right).normalized()

	func update(speed: float, distance: float, _delta: float) -> void:
		if not is_bicycle or not is_instance_valid(_ped_sk):
			return
		if speed <= 0.08 or distance <= 0.0001:
			return
		phase = fposmod(phase + TAU * distance / PEDAL_REV_DISTANCE_M, TAU)
		for i in _leg_bones.size():
			var idx := _leg_bones[i]
			if idx >= 0:
				_ped_sk.set_bone_pose_rotation(idx, _leg_rests[i])
		var pedal_l := Vector3(
			_crank_center.x + cos(phase) * _crank_radius,
			_crank_center.y - sin(phase) * _crank_radius,
			_pedal_z_l
		)
		var pedal_r := Vector3(
			_crank_center.x + cos(phase + PI) * _crank_radius,
			_crank_center.y - sin(phase + PI) * _crank_radius,
			_pedal_z_r
		)
		solve_two_bone_ik(_ped_sk, _sk_to_wrapper, &"LeftUpperLeg", &"LeftLowerLeg", &"LeftFoot", pedal_l, Vector3(1.0, 0.2, -0.25))
		solve_two_bone_ik(_ped_sk, _sk_to_wrapper, &"RightUpperLeg", &"RightLowerLeg", &"RightFoot", pedal_r, Vector3(1.0, 0.2, 0.25))
		align_rider_foot(_ped_sk, _sk_to_wrapper, &"LeftFoot", &"LeftToes")
		align_rider_foot(_ped_sk, _sk_to_wrapper, &"RightFoot", &"RightToes")
		if is_instance_valid(_bike_sk) and _pedals_bone >= 0:
			_bike_sk.set_bone_pose_rotation(_pedals_bone, (_pedals_rest_rot * Quaternion(_pedals_axis, -(phase - _initial_phase))).normalized())

	static func bone_global_pose(sk: Skeleton3D, idx: int) -> Transform3D:
		var xf := sk.get_bone_pose(idx)
		var parent := sk.get_bone_parent(idx)
		while parent >= 0:
			xf = sk.get_bone_pose(parent) * xf
			parent = sk.get_bone_parent(parent)
		return xf

	static func aim_bone_sk(sk: Skeleton3D, bone_idx: int, from_dir_sk: Vector3, to_dir_sk: Vector3) -> void:
		if from_dir_sk.length_squared() < 1e-6 or to_dir_sk.length_squared() < 1e-6:
			return
		var f := from_dir_sk.normalized()
		var t := to_dir_sk.normalized()
		var dot := clampf(f.dot(t), -1.0, 1.0)
		if dot > 0.9999:
			return
		var delta_sk: Quaternion
		if dot < -0.9999:
			var ortho := Vector3.UP.cross(f)
			if ortho.length_squared() < 1e-4:
				ortho = Vector3.RIGHT.cross(f)
			delta_sk = Quaternion(ortho.normalized(), PI)
		else:
			delta_sk = Quaternion(f, t)
		var b_global := bone_global_pose(sk, bone_idx).basis
		var q_local := (b_global.inverse() * Basis(delta_sk) * b_global).get_rotation_quaternion()
		var cur := sk.get_bone_pose_rotation(bone_idx)
		sk.set_bone_pose_rotation(bone_idx, (cur * q_local).normalized())

	static func solve_two_bone_ik(
		sk: Skeleton3D,
		sk_to_wrapper: Transform3D,
		root_name: StringName,
		mid_name: StringName,
		end_name: StringName,
		target_wrapper: Vector3,
		pole_dir_wrapper: Vector3
	) -> void:
		var b_root := sk.find_bone(root_name)
		var b_mid := sk.find_bone(mid_name)
		var b_end := sk.find_bone(end_name)
		if b_root < 0 or b_mid < 0 or b_end < 0:
			return
		var target_sk := sk_to_wrapper.affine_inverse() * target_wrapper
		var pole_sk := (sk_to_wrapper.basis.inverse() * pole_dir_wrapper).normalized()
		var p_root := bone_global_pose(sk, b_root).origin
		var p_mid := bone_global_pose(sk, b_mid).origin
		var p_end := bone_global_pose(sk, b_end).origin
		var l1 := p_root.distance_to(p_mid)
		var l2 := p_mid.distance_to(p_end)
		if l1 < 0.01 or l2 < 0.01:
			return
		var to_target := target_sk - p_root
		var dist := clampf(to_target.length(), absf(l1 - l2) + 0.02, l1 + l2 - 0.008)
		var dir := to_target.normalized() if to_target.length_squared() > 1e-6 else Vector3.DOWN
		var bend_normal := dir.cross(pole_sk)
		if bend_normal.length_squared() < 1e-5:
			bend_normal = dir.cross(Vector3.UP)
		bend_normal = bend_normal.normalized()
		var bend_out := bend_normal.cross(dir).normalized()
		var cos_alpha := clampf((l1 * l1 + dist * dist - l2 * l2) / (2.0 * l1 * dist), -1.0, 1.0)
		var sin_alpha := sqrt(maxf(0.0, 1.0 - cos_alpha * cos_alpha))
		var desired_mid := p_root + dir * (l1 * cos_alpha) + bend_out * (l1 * sin_alpha)
		aim_bone_sk(sk, b_root, p_mid - p_root, desired_mid - p_root)
		var p_mid_new := bone_global_pose(sk, b_mid).origin
		var p_end_new := bone_global_pose(sk, b_end).origin
		aim_bone_sk(sk, b_mid, p_end_new - p_mid_new, target_sk - p_mid_new)

	static func align_rider_foot(sk: Skeleton3D, sk_to_wrapper: Transform3D, foot_name: StringName, toe_name: StringName) -> void:
		var b_foot := sk.find_bone(foot_name)
		var b_toe := sk.find_bone(toe_name)
		if b_foot < 0 or b_toe < 0:
			return
		var p_foot := bone_global_pose(sk, b_foot).origin
		var p_toe := bone_global_pose(sk, b_toe).origin
		var desired := (sk_to_wrapper.basis.inverse() * Vector3(1.0, -0.14, 0.0)).normalized()
		aim_bone_sk(sk, b_foot, p_toe - p_foot, desired)


func _attach_cyclist_rider(wrapper: Node3D, bike_instance: Node3D, bike_scale: float, seed: int, is_bicycle: bool = false) -> CyclistPedal:
	var bike_sk := bike_instance.find_child("Skeleton3D", true, false) as Skeleton3D
	if bike_sk == null:
		return null
	var ped_id := _pick_adult_carla_pedestrian_id(seed)
	if ped_id.is_empty():
		return null
	var ped_proto := _get_or_load_prototype(ped_id)
	if ped_proto == null:
		return null

	var seat_idx := bike_sk.find_bone(&"Seat")
	var hl_idx := bike_sk.find_bone(&"HandlerLeftSocket")
	var hr_idx := bike_sk.find_bone(&"HandlerRightSocket")
	var pl_idx := bike_sk.find_bone(&"LeftPedalGeo")
	var pr_idx := bike_sk.find_bone(&"RightPedalGeo")
	var pedals_idx := bike_sk.find_bone(&"PedalsGeo")
	if seat_idx < 0 or hl_idx < 0 or hr_idx < 0:
		return null

	var bike_to_wrapper := _transform_relative_to(bike_sk, wrapper)
	var seat_pos := bike_to_wrapper * _bone_global_pose(bike_sk, seat_idx).origin
	var hand_l := bike_to_wrapper * _bone_global_pose(bike_sk, hl_idx).origin
	var hand_r := bike_to_wrapper * _bone_global_pose(bike_sk, hr_idx).origin
	var pedal_l := bike_to_wrapper * _bone_global_pose(bike_sk, pl_idx).origin if pl_idx >= 0 else seat_pos + Vector3(0.05, -0.58, -0.16)
	var pedal_r := bike_to_wrapper * _bone_global_pose(bike_sk, pr_idx).origin if pr_idx >= 0 else seat_pos + Vector3(-0.08, -0.58, 0.16)
	pedal_l.z = minf(pedal_l.z, -0.14)
	pedal_r.z = maxf(pedal_r.z, 0.14)

	var crank_center := bike_to_wrapper * _bone_global_pose(bike_sk, pedals_idx).origin if pedals_idx >= 0 else 0.5 * (pedal_l + pedal_r)
	var measured_r := 0.5 * Vector2(pedal_l.x - pedal_r.x, pedal_l.y - pedal_r.y).length()
	var crank_radius := clampf(measured_r, 0.12, 0.165)
	if is_bicycle:
		var init_angle := atan2(-(pedal_l.y - crank_center.y), pedal_l.x - crank_center.x)
		pedal_l = Vector3(crank_center.x + cos(init_angle) * crank_radius, crank_center.y - sin(init_angle) * crank_radius, pedal_l.z)
		pedal_r = Vector3(crank_center.x + cos(init_angle + PI) * crank_radius, crank_center.y - sin(init_angle + PI) * crank_radius, pedal_r.z)

	var rider := ped_proto.duplicate() as Node3D
	rider.name = "CyclistRider"
	var locomotion := rider.find_child("Locomotion", true, false)
	if locomotion != null:
		locomotion.get_parent().remove_child(locomotion)
		locomotion.free()
	var ped_sk := rider.find_child("Skeleton3D", true, false) as Skeleton3D
	if ped_sk == null:
		rider.free()
		return null
	# Do NOT call force_update_all_bone_transforms() while off-tree; Godot 4.7 caches
	# the T-pose and skips skinning updates after entering the SceneTree.
	ped_sk.reset_bone_poses()
	rider.scale = Vector3.ONE * clampf(bike_scale, 0.90, 1.05)
	wrapper.add_child(rider)

	var sk_to_wrapper := _transform_relative_to(ped_sk, wrapper)
	var hips_idx := ped_sk.find_bone(&"Hips")
	var handle_mid := 0.5 * (hand_l + hand_r)
	var seat_anchor := seat_pos + Vector3(clampf((handle_mid.x - seat_pos.x - 0.50) * 0.48, 0.0, 0.18), 0.065, 0.0)
	if hips_idx >= 0:
		var hips_pos := sk_to_wrapper * _bone_global_pose(ped_sk, hips_idx).origin
		rider.position += seat_anchor - hips_pos
		sk_to_wrapper = _transform_relative_to(ped_sk, wrapper)

	var reach := handle_mid - seat_anchor
	var lean_rad := clampf(atan2(maxf(reach.x - 0.06, 0.08), 0.32 + maxf(reach.y, -0.15)), deg_to_rad(14.0), deg_to_rad(62.0))
	var sk_right := (sk_to_wrapper.basis.inverse() * Vector3.BACK).normalized()
	_rotate_bone_around_sk_axis(ped_sk, &"Hips", sk_right, -lean_rad * 0.22)
	_rotate_bone_around_sk_axis(ped_sk, &"Spine", sk_right, -lean_rad * 0.39)
	_rotate_bone_around_sk_axis(ped_sk, &"Chest", sk_right, -lean_rad * 0.39)
	_rotate_bone_around_sk_axis(ped_sk, &"Neck", sk_right, lean_rad * 0.72)

	_solve_two_bone_ik(ped_sk, sk_to_wrapper, &"LeftUpperLeg", &"LeftLowerLeg", &"LeftFoot", pedal_l, Vector3(1.0, 0.2, -0.25))
	_solve_two_bone_ik(ped_sk, sk_to_wrapper, &"RightUpperLeg", &"RightLowerLeg", &"RightFoot", pedal_r, Vector3(1.0, 0.2, 0.25))
	_align_rider_foot(ped_sk, sk_to_wrapper, &"LeftFoot", &"LeftToes")
	_align_rider_foot(ped_sk, sk_to_wrapper, &"RightFoot", &"RightToes")
	_solve_two_bone_ik(ped_sk, sk_to_wrapper, &"LeftUpperArm", &"LeftLowerArm", &"LeftHand", hand_l, Vector3(-0.35, -0.85, -0.45))
	_solve_two_bone_ik(ped_sk, sk_to_wrapper, &"RightUpperArm", &"RightLowerArm", &"RightHand", hand_r, Vector3(-0.35, -0.85, 0.45))

	var pedal_state := CyclistPedal.new()
	pedal_state.setup(is_bicycle, ped_sk, bike_sk, sk_to_wrapper, bike_to_wrapper, crank_center, crank_radius, pedal_l, pedal_r)
	return pedal_state


static func _bone_global_pose(sk: Skeleton3D, idx: int) -> Transform3D:
	return CyclistPedal.bone_global_pose(sk, idx)


static func _transform_relative_to(node: Node3D, ancestor: Node3D) -> Transform3D:
	var xf := Transform3D.IDENTITY
	var cur: Node = node
	while cur != null and cur != ancestor:
		if cur is Node3D:
			xf = (cur as Node3D).transform * xf
		cur = cur.get_parent()
	return xf


static func _rotate_bone_around_sk_axis(sk: Skeleton3D, bone_name: StringName, sk_axis: Vector3, angle_rad: float) -> void:
	var idx := sk.find_bone(bone_name)
	if idx < 0:
		return
	var b_global := _bone_global_pose(sk, idx).basis
	var local_axis := (b_global.inverse() * sk_axis).normalized()
	var cur := sk.get_bone_pose_rotation(idx)
	sk.set_bone_pose_rotation(idx, (cur * Quaternion(local_axis, angle_rad)).normalized())


static func _aim_bone_sk(sk: Skeleton3D, bone_idx: int, from_dir_sk: Vector3, to_dir_sk: Vector3) -> void:
	CyclistPedal.aim_bone_sk(sk, bone_idx, from_dir_sk, to_dir_sk)


static func _solve_two_bone_ik(
	sk: Skeleton3D,
	sk_to_wrapper: Transform3D,
	root_name: StringName,
	mid_name: StringName,
	end_name: StringName,
	target_wrapper: Vector3,
	pole_dir_wrapper: Vector3
) -> void:
	CyclistPedal.solve_two_bone_ik(sk, sk_to_wrapper, root_name, mid_name, end_name, target_wrapper, pole_dir_wrapper)


static func _align_rider_foot(sk: Skeleton3D, sk_to_wrapper: Transform3D, foot_name: StringName, toe_name: StringName) -> void:
	CyclistPedal.align_rider_foot(sk, sk_to_wrapper, foot_name, toe_name)


static func configure_npc_shadows(visual: Node3D) -> void:
	var meshes: Array[Node] = visual.find_children("*", "MeshInstance3D", true, false)
	if visual is MeshInstance3D:
		meshes.append(visual)
	for child in meshes:
		var mesh := child as MeshInstance3D
		if mesh == null or mesh.mesh == null or mesh.get_parent() is LightRig:
			continue
		if (mesh.layers & 1) == 0 or mesh.name in ["DigitalClusterScreen", "ClusterBacking"]:
			continue
		var opaque := false
		for surface in mesh.mesh.get_surface_count():
			var material := mesh.get_active_material(surface)
			if not material is BaseMaterial3D or (
				material.transparency != BaseMaterial3D.TRANSPARENCY_ALPHA
				and material.transparency != BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS
			):
				opaque = true
				break
		mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_ON if opaque else GeometryInstance3D.SHADOW_CASTING_SETTING_OFF


static func _disable_visual_shadows(visual: Node3D, visibility_end: float = 0.0) -> void:
	var meshes: Array[Node] = visual.find_children("*", "MeshInstance3D", true, false)
	if visual is MeshInstance3D:
		meshes.append(visual)
	for child in meshes:
		var mesh := child as MeshInstance3D
		if mesh == null or mesh.mesh == null or mesh.get_parent() is LightRig:
			continue
		if (mesh.layers & 1) == 0 or mesh.name in ["DigitalClusterScreen", "ClusterBacking"]:
			continue
		mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		if visibility_end > 0.0:
			mesh.visibility_range_end = visibility_end


static func _attach_box_shadow_proxy(parent: Node3D, proxy_name: String, size: Vector3, center: Vector3, visibility_end: float) -> void:
	var box := BoxMesh.new()
	box.size = size
	var proxy := MeshInstance3D.new()
	proxy.name = proxy_name
	proxy.mesh = box
	proxy.position = center
	proxy.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_SHADOWS_ONLY
	proxy.visibility_range_end = visibility_end
	parent.add_child(proxy)


static func _apply_shadow_proxy(wrapper: Node3D, bounds: AABB, is_cyclist: bool) -> void:
	_disable_visual_shadows(wrapper, 180.0 if is_cyclist else 220.0)
	if bounds.size.length_squared() < 0.01:
		return
	var s := bounds.size
	var c := bounds.get_center()
	if is_cyclist:
		_attach_box_shadow_proxy(wrapper, "CyclistShadowProxy", Vector3(s.x * 0.85, s.y * 0.85, maxf(s.z * 0.55, 0.35)), Vector3(c.x, bounds.position.y + s.y * 0.45, c.z), 100.0)
		return
	var lower_h := s.y * 0.52
	_attach_box_shadow_proxy(wrapper, "BodyShadowProxy", Vector3(s.x * 0.94, lower_h, s.z * 0.90), Vector3(c.x, bounds.position.y + lower_h * 0.5 + 0.14, c.z), 135.0)
	var upper_h := s.y * 0.42
	_attach_box_shadow_proxy(wrapper, "CabinShadowProxy", Vector3(s.x * 0.54, upper_h, s.z * 0.78), Vector3(c.x - s.x * 0.06, bounds.position.y + lower_h + upper_h * 0.45, c.z), 135.0)


static func _apply_pedestrian_shadow_proxy(visual: Node3D) -> void:
	_disable_visual_shadows(visual, 120.0)
	_attach_box_shadow_proxy(visual, "PedestrianShadowProxy", Vector3(0.38, 1.62, 0.38), Vector3(0.0, 0.82, 0.0), 85.0)


static func configure_ego_shadows(visual: Node3D, bounds: AABB) -> void:
	_disable_visual_shadows(visual, 0.0)
	if bounds.size.length_squared() < 0.01:
		return
	var s := bounds.size
	var c := bounds.get_center()
	var lower_h := s.y * 0.52
	_attach_box_shadow_proxy(visual, "EgoBodyShadowProxy", Vector3(s.x * 0.94, lower_h, s.z * 0.90), Vector3(c.x, bounds.position.y + lower_h * 0.5 + 0.14, c.z), 140.0)
	var upper_h := s.y * 0.42
	_attach_box_shadow_proxy(visual, "EgoCabinShadowProxy", Vector3(s.x * 0.54, upper_h, s.z * 0.78), Vector3(c.x - s.x * 0.06, bounds.position.y + lower_h + upper_h * 0.45, c.z), 140.0)
	for child in visual.find_children("*", "MeshInstance3D", true, false):
		var mesh := child as MeshInstance3D
		if mesh == null or mesh.mesh == null or (mesh.layers & 1) == 0:
			continue
		var lower := mesh.name.to_lower()
		if "seat" in lower or "dash" in lower or "doorpanel" in lower or "console" in lower or "caliper" in lower or "disc" in lower or "carpet" in lower:
			mesh.visibility_range_end = 14.0


static func optimize_image_in_place(img: Image, max_dim: int, use_s3tc: bool = true) -> bool:
	if img == null or img.is_empty():
		return false
	var changed := false
	var w := img.get_width()
	var h := img.get_height()
	if w > max_dim or h > max_dim:
		var scale_f := float(max_dim) / float(maxi(w, h))
		var nw := maxi(4, (roundi(float(w) * scale_f) + 3) & ~3)
		var nh := maxi(4, (roundi(float(h) * scale_f) + 3) & ~3)
		if img.is_compressed():
			img.decompress()
		img.resize(nw, nh, Image.INTERPOLATE_BILINEAR)
		w = nw
		h = nh
		changed = true
	if not img.has_mipmaps():
		if img.is_compressed():
			img.decompress()
		img.generate_mipmaps()
		changed = true
	if use_s3tc and not img.is_compressed() and w >= 4 and h >= 4 and (w % 4 == 0) and (h % 4 == 0):
		var fmt := img.get_format()
		if fmt == Image.FORMAT_RGB8 or fmt == Image.FORMAT_RGBA8:
			if img.compress(Image.COMPRESS_S3TC) == OK:
				changed = true
	return changed


static func _optimize_subtree_textures(root: Node, max_dim: int) -> void:
	var tex_cache: Dictionary = {}
	var seen_mats: Dictionary = {}
	var meshes: Array[Node] = root.find_children("*", "MeshInstance3D", true, false)
	if root is MeshInstance3D:
		meshes.append(root)
	for child in meshes:
		var mi := child as MeshInstance3D
		if mi == null or mi.mesh == null:
			continue
		for s in mi.mesh.get_surface_count():
			var mat := mi.get_active_material(s) as StandardMaterial3D
			if mat == null or seen_mats.has(mat.get_instance_id()):
				continue
			seen_mats[mat.get_instance_id()] = true
			for prop in ["albedo_texture", "normal_texture", "roughness_texture", "metallic_texture", "ao_texture", "emission_texture"]:
				var tex = mat.get(prop)
				if not tex is Texture2D:
					continue
				var rid: RID = (tex as Texture2D).get_rid()
				if tex_cache.has(rid):
					mat.set(prop, tex_cache[rid])
					continue
				var img := (tex as Texture2D).get_image()
				if img == null or img.is_empty():
					continue
				var copy := img.duplicate() as Image
				if optimize_image_in_place(copy, max_dim, true):
					var new_tex := ImageTexture.create_from_image(copy)
					tex_cache[rid] = new_tex
					mat.set(prop, new_tex)
				else:
					tex_cache[rid] = tex


static func mount_fallback_lights(visual: Node3D, bounds: AABB) -> LightRig:
	var lights := LightRig.new()
	lights.mount(visual, Profiles.resolve({}, bounds))
	visual.add_child(lights)
	return lights


func _source_profile(id: String) -> Dictionary:
	var overrides: Dictionary = _profile_overrides.get(id, {})
	var profile := Profiles.source_profile(id, overrides)
	if overrides.has("forward_axis") or overrides.has("units"):
		profile["normalization_override"] = true
	return profile


func prepare_cockpit(asset_id: String, tree: SceneTree) -> bool:
	if _prototypes.has(asset_id):
		return true
	if not cockpit_models().has(asset_id):
		return false
	var source := _asset_path(asset_id)
	if source.get_extension().to_lower() != "glb" or DisplayServer.get_name() == "headless":
		return _get_or_load_prototype(asset_id) != null
	var loader := Thread.new()
	if loader.start(_load_prototype.bind(asset_id, source, _cockpit_cache_path(asset_id), _source_profile(asset_id))) != OK:
		return false
	while loader.is_alive():
		await tree.process_frame
	var prototype := loader.wait_to_finish() as Node3D
	if prototype == null:
		return false
	_prototypes[asset_id] = prototype
	return true


func prepare_fleet_for_snapshot(snapshot: Dictionary, tree: SceneTree, progress: Callable = Callable()) -> void:
	if snapshot.is_empty():
		return
	var asset_ids := collect_snapshot_asset_ids(snapshot)
	await prepare_assets_async(asset_ids, tree, progress)


func prepare_assets_async(asset_ids: Array[String], tree: SceneTree, progress: Callable = Callable()) -> void:
	_ensure_manifest()
	var jobs: Array[Dictionary] = []
	var seen := {}
	for raw_id in asset_ids:
		var asset_id := String(raw_id)
		if asset_id.is_empty() or seen.has(asset_id) or _prototypes.has(asset_id):
			continue
		seen[asset_id] = true
		if not has_asset(asset_id):
			continue
		var full_path := _asset_path(asset_id)
		jobs.append({
			"id": asset_id,
			"path": full_path,
			"cache": _prototype_cache_path(asset_id, full_path),
			"profile": _source_profile(asset_id),
		})
	if jobs.is_empty():
		return
	if tree == null or DisplayServer.get_name() == "headless":
		for job in jobs:
			_get_or_load_prototype(String(job["id"]))
		return
	var loader := Thread.new()
	if loader.start(_load_prototype_batch.bind(jobs, progress)) != OK:
		for job in jobs:
			_get_or_load_prototype(String(job["id"]))
		return
	while loader.is_alive():
		await tree.process_frame
	var loaded: Variant = loader.wait_to_finish()
	if loaded is Dictionary:
		for asset_id: String in loaded:
			var prototype := loaded[asset_id] as Node3D
			if prototype == null:
				continue
			if not _prototypes.has(asset_id):
				_prototypes[asset_id] = prototype
			else:
				prototype.free()


func _load_prototype_batch(jobs: Array[Dictionary], progress: Callable) -> Dictionary:
	var loaded := {}
	for i in jobs.size():
		var job := jobs[i]
		var asset_id := String(job["id"])
		var prototype := _load_prototype(asset_id, String(job["path"]), String(job["cache"]), job["profile"])
		if prototype != null:
			loaded[asset_id] = prototype
		if progress.is_valid():
			progress.call_deferred(i + 1, jobs.size())
	return loaded


func _cockpit_cache_path(asset_id: String) -> String:
	return ProjectSettings.globalize_path("res://../.cache/cockpit").simplify_path().path_join(asset_id + ".scn")


func _prototype_cache_path(asset_id: String, full_path: String) -> String:
	if full_path.get_extension().to_lower() != "glb":
		return ""
	if _cockpit_names.has(asset_id):
		return _cockpit_cache_path(asset_id)
	if _carla_vehicle_ids.has(asset_id) and FileAccess.get_size(full_path) > LARGE_GLB_BYTES:
		return ProjectSettings.globalize_path("res://../.cache/carla").simplify_path().path_join(asset_id + ".scn")
	return ""


func _get_or_load_prototype(asset_id: String) -> Node3D:
	if _prototypes.has(asset_id):
		return _prototypes[asset_id]
	if not has_asset(asset_id):
		return null
	var full_path := _asset_path(asset_id)
	var cache := _prototype_cache_path(asset_id, full_path)
	var prototype := _load_prototype(asset_id, full_path, cache, _source_profile(asset_id))
	if prototype != null:
		_prototypes[asset_id] = prototype
	return prototype


func _load_prototype(asset_id: String, full_path: String, cache: String, profile: Dictionary) -> Node3D:
	var stamp := {}
	if not cache.is_empty():
		stamp = {
			"version": COCKPIT_CACHE_VERSION,
			"source": full_path,
			"size": FileAccess.get_size(full_path),
			"mtime": FileAccess.get_modified_time(full_path),
		}
		if profile.get("normalization_override", false):
			stamp["normalization"] = [profile["forward_axis"], profile["units"]]
		if FileAccess.file_exists(cache):
			var packed := ResourceLoader.load(cache, "PackedScene", ResourceLoader.CACHE_MODE_IGNORE) as PackedScene
			if packed != null and packed.get_meta("cockpit_source", {}) == stamp:
				return packed.instantiate() as Node3D

	var gltf := full_path.get_extension().to_lower() in ["glb", "gltf"]
	var raw_scene: Node
	if _motion_sets.has(asset_id) or asset_id in PEDESTRIAN_ASSETS:
		var packed := ResourceLoader.load(humanoid_path(full_path), "PackedScene") as PackedScene
		if packed == null:
			return null
		raw_scene = packed.instantiate()
	elif gltf:
		var doc := GLTFDocument.new()
		var state := GLTFState.new()
		var error: Error
		if asset_id in ["crossbike", "cybertruck"] and _carla_vehicle_ids.has(asset_id):
			error = doc.append_from_buffer(_trim_empty_glb_accessors(full_path), full_path.get_base_dir(), state)
		else:
			error = doc.append_from_file(full_path, state)
		if error != OK:
			return null
		raw_scene = doc.generate_scene(state)
	else:
		var fbx := FBXDocument.new()
		var state := FBXState.new()
		if fbx.append_from_file(full_path, state) != OK:
			return null
		raw_scene = fbx.generate_scene(state)
	if raw_scene == null or not (raw_scene is Node3D):
		if raw_scene != null:
			raw_scene.free()
		return null

	var raw_3d := raw_scene as Node3D
	if asset_id in PEDESTRIAN_ASSETS:
		var pedestrian := _prepare_pedestrian(raw_3d, full_path.get_base_dir(), asset_id == "human_elegant")
		return pedestrian

	_strip_collider_meshes(raw_3d)
	if not gltf:
		var body_tex := _find_body_texture(full_path.get_base_dir())
		_polish_prototype_materials(raw_3d, body_tex, asset_id == EGO_ASSET_ID)

	# Normalize once at asset import boundary into MovaraEntityLocal (+X fwd, +Y up, -Z left)
	var forward: String = profile["forward_axis"]
	var units: float = profile["units"]
	var source_bounds: AABB = profile.get("bounds", AABB())
	raw_3d.scale *= units
	var norm := SpatialFrame.normalize_entity_asset(raw_3d, forward, "+Y", AABB(source_bounds.position * units, source_bounds.size * units))
	var proto: Node3D = norm["node"]
	proto.name = "Proto_" + asset_id
	var bounds: AABB = norm["bounds"]
	proto.set_meta("model_bounds", bounds)
	proto.set_meta("model_length", bounds.size.x if bounds.size.x > 0.5 else 4.5)
	_optimize_subtree_textures(proto, COCKPIT_MAX_TEX_DIM if _cockpit_names.has(asset_id) else NPC_MAX_TEX_DIM)
	if not cache.is_empty():
		_save_prototype_cache(proto, cache, stamp)
	return proto


# The crossbike export contains two unreferenced zero-count accessors at the end of
# the JSON table. Remove them from the in-memory GLB before Godot validates it.
static func _trim_empty_glb_accessors(path: String) -> PackedByteArray:
	var data := FileAccess.get_file_as_bytes(path)
	if data.size() < 20 or data.decode_u32(0) != 0x46546c67 or data.decode_u32(16) != 0x4e4f534a:
		return data
	var json_end := 20 + int(data.decode_u32(12))
	if json_end > data.size():
		return data
	var document: Variant = JSON.parse_string(data.slice(20, json_end).get_string_from_utf8())
	if not document is Dictionary or not document.get("accessors") is Array:
		return data
	var accessors: Array = document["accessors"]
	var count := accessors.size()
	while not accessors.is_empty() and int(accessors.back().get("count", -1)) == 0:
		accessors.pop_back()
	if accessors.size() == count:
		return data
	var json := JSON.stringify(document).to_utf8_buffer()
	while json.size() % 4 != 0:
		json.append(0x20)
	var result := data.slice(0, 20)
	result.append_array(json)
	result.append_array(data.slice(json_end))
	result.encode_u32(8, result.size())
	result.encode_u32(12, json.size())
	return result


func _save_prototype_cache(prototype: Node3D, cache: String, stamp: Dictionary) -> void:
	for child in prototype.find_children("*", "", true, false):
		child.owner = prototype
	var packed := PackedScene.new()
	packed.set_meta("cockpit_source", stamp)
	var error := packed.pack(prototype)
	if error == OK:
		error = DirAccess.make_dir_recursive_absolute(cache.get_base_dir())
	if error == OK:
		var temporary := "%s.%d.scn" % [cache.get_basename(), OS.get_process_id()]
		error = ResourceSaver.save(packed, temporary)
		if error == OK:
			error = DirAccess.rename_absolute(temporary, cache)
		if FileAccess.file_exists(temporary):
			DirAccess.remove_absolute(temporary)
	if error != OK:
		push_warning("Could not cache asset %s (%s)" % [cache, error_string(error)])


func _prepare_pedestrian(raw: Node3D, model_dir: String, elegant: bool) -> Node3D:
	var atlas := "humanElegant_ElegantHuman" if elegant else "humanCasual_HumanCaucasian"
	var textures := model_dir.path_join("textures")
	var material := StandardMaterial3D.new()
	material.roughness = 0.76
	material.albedo_texture = _load_local_texture(textures.path_join(atlas + "_BaseMap.png"))
	material.normal_texture = _load_local_texture(textures.path_join(atlas + "_Normal.png"))
	material.normal_enabled = material.normal_texture != null
	var cutout := material.duplicate() as StandardMaterial3D
	cutout.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
	cutout.alpha_scissor_threshold = 0.42

	for child in raw.find_children("*", "MeshInstance3D", true, false):
		var mesh := child as MeshInstance3D
		var name_lower := mesh.name.to_lower()
		if name_lower.ends_with("_lod1"):
			mesh.free()
			continue
		if material.albedo_texture != null:
			mesh.material_override = cutout if "_short" in name_lower or "eyebrow" in name_lower else material
		else:
			var muted := material.duplicate() as StandardMaterial3D
			if "_body" in name_lower:
				muted.albedo_color = Color("#b99278")
			elif "suit" in name_lower:
				muted.albedo_color = Color("#353d46") if elegant else Color("#465972")
			else:
				muted.albedo_color = Color("#282823")
			mesh.material_override = muted

	# The FBX bind vertices are in mixed scales. These are the LOD0 skinned pose
	# bounds measured after applying the bind matrices, in imported Godot units.
	var pose_bounds := AABB(Vector3(-0.266641, 0.000089, -0.224187), Vector3(0.595795, 1.766382, 0.455383)) if elegant else (
		AABB(Vector3(-0.252323, 0.000078, -0.222469), Vector3(0.561937, 1.770869, 0.461795))
	)
	var normalized := SpatialFrame.normalize_entity_asset(raw, "+Z", "+Y", pose_bounds)
	var prototype: Node3D = normalized["node"]
	prototype.name = "PedestrianElegant" if elegant else "PedestrianCasual"
	prototype.set_meta("pose_height", pose_bounds.size.y)
	return prototype


func _load_local_texture(path: String) -> ImageTexture:
	if not FileAccess.file_exists(path):
		return null
	var image := Image.load_from_file(path)
	if image == null or image.is_empty():
		return null
	optimize_image_in_place(image, NPC_MAX_TEX_DIM, true)
	return ImageTexture.create_from_image(image)


func _strip_collider_meshes(node: Node) -> void:
	for child in node.get_children():
		if child is MeshInstance3D and child.name.to_lower().contains("collider"):
			child.get_parent().remove_child(child)
			child.free()
			continue
		_strip_collider_meshes(child)


func _find_body_texture(model_dir: String) -> ImageTexture:
	var search_dirs: Array[String] = [
		model_dir.path_join("Textures"),
		model_dir.path_join("Texture"),
		model_dir.get_base_dir().path_join("Textures"),
		model_dir.get_base_dir().path_join("Texture"),
	]
	for d in search_dirs:
		if not DirAccess.dir_exists_absolute(d):
			continue
		var da := DirAccess.open(d)
		if da == null:
			continue
		da.list_dir_begin()
		var fname := da.get_next()
		while fname != "":
			var lower := fname.to_lower()
			if lower.ends_with(".png") and (
				lower.contains("basemap") or lower.contains("basecolor") or lower == "diffuse.png"
			) and not lower.contains("redroof"):
				var img := Image.load_from_file(d.path_join(fname))
				if img != null and not img.is_empty():
					da.list_dir_end()
					return ImageTexture.create_from_image(img)
			fname = da.get_next()
		da.list_dir_end()
	return null


func _polish_prototype_materials(node: Node, body_tex: ImageTexture, lexus: bool) -> void:
	if node is MeshInstance3D:
		var mi := node as MeshInstance3D
		if mi.mesh != null:
			for i in range(mi.mesh.get_surface_count()):
				var mat := mi.mesh.surface_get_material(i)
				if mat == null:
					continue
				var dup := mat.duplicate() as StandardMaterial3D
				if dup == null:
					continue
				var mname := dup.resource_name.to_lower()
				if body_tex != null and dup.albedo_texture == null and (
					mname == "body" or mname.contains("body_white") or mname == "mhatchback"
				):
					dup.albedo_texture = body_tex
					dup.albedo_color = Color.WHITE
					dup.roughness = 0.35
					dup.metallic = 0.15
				elif lexus and mname == "window":
					dup.albedo_color = Color(0.82, 0.90, 0.96, 0.14)
					dup.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
					dup.cull_mode = BaseMaterial3D.CULL_DISABLED
					dup.roughness = 0.05
					dup.metallic = 0.0
					dup.metallic_specular = 0.12
				elif lexus and mname == "interior":
					dup.albedo_color = Color(0.11, 0.12, 0.14)
					dup.roughness = 0.68
					dup.metallic = 0.08
					dup.cull_mode = BaseMaterial3D.CULL_DISABLED
				elif mname.contains("window") or mname.contains("glass"):
					dup.albedo_color = Color(0.08, 0.11, 0.16, 0.86)
					dup.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
					dup.roughness = 0.08
					dup.metallic = 0.25
				elif mname.contains("whitemetal"):
					dup.albedo_color = Color(0.92, 0.94, 0.97, 1.0)
					dup.roughness = 0.26
					dup.metallic = 0.35
				mi.set_surface_override_material(i, dup)
	for child in node.get_children():
		_polish_prototype_materials(child, body_tex, lexus)


func _bind_instance_paint(node: Node, materials: Array[StandardMaterial3D]) -> void:
	if node is MeshInstance3D and node.mesh != null:
		for surface in node.mesh.get_surface_count():
			var source := node.get_active_material(surface) as StandardMaterial3D
			if source == null:
				continue
			var key := source.resource_name.to_lower()
			if key == "body" or "whitemetal" in key or key == "mhatchback" or "body_white" in key:
				var paint := source.duplicate() as StandardMaterial3D
				node.set_surface_override_material(surface, paint)
				materials.append(paint)
	for child in node.get_children():
		_bind_instance_paint(child, materials)


func _compute_aabb(node: Node, parent_xf: Transform3D) -> AABB:
	var xf := parent_xf
	if node is Node3D:
		xf = parent_xf * (node as Node3D).transform
	var acc := AABB()
	var has_any := false
	if node is MeshInstance3D:
		var mi := node as MeshInstance3D
		if mi.mesh != null:
			var world_bb := xf * mi.mesh.get_aabb()
			acc = world_bb
			has_any = true
	for child in node.get_children():
		var cbb := _compute_aabb(child, xf)
		if cbb.size != Vector3.ZERO:
			if has_any:
				acc = acc.merge(cbb)
			else:
				acc = cbb
				has_any = true
	return acc
