extends SceneTree

const Assets := preload("res://scripts/vehicle_asset_library.gd")
const Gait := preload("res://scripts/pedestrian_gait.gd")
const Rig := preload("res://tools/humanoid_rig.gd")
var rig := Rig.new()


func _initialize() -> void:
	call_deferred("_verify")


func _verify() -> void:
	var assets := Assets.new()
	assets._ensure_manifest()
	var count := 0
	for id: String in assets._carla_pedestrians + assets.PEDESTRIAN_ASSETS:
		if not assets.has_asset(id):
			continue
		var prototype := assets._get_or_load_prototype(id)
		if prototype == null:
			printerr("Cannot instantiate ", id)
			quit(1)
			return
		var visual := prototype.duplicate() as Node3D
		root.add_child(visual)
		var valid := _check(visual, id in assets._carla_pedestrians)
		visual.free()
		if not valid:
			printerr("Invalid humanoid: ", id)
			quit(1)
			return
		count += 1
	var bicycles := 0
	if not assets._pick_adult_carla_pedestrian_id(0).is_empty():
		for id in Assets.BICYCLE_ASSETS:
			if id in assets._carla_cyclists and assets.has_asset(id):
				if not _check_bicycle(assets, id):
					printerr("Invalid cyclist: ", id)
					quit(1)
					return
				bicycles += 1
	print("Verified humanoids: ", count, ", bicycles: ", bicycles)
	quit(0 if count > 0 else 1)


func _check(visual: Node3D, animated: bool) -> bool:
	var sk := visual.find_child("Skeleton3D", true, false) as Skeleton3D
	if sk == null:
		return false
	var hips := sk.find_bone("Hips")
	var leg := sk.find_bone("LeftUpperLeg")
	if hips < 0 or leg < 0:
		return false
	var binds := 0
	var textured := false
	for mesh: MeshInstance3D in visual.find_children("*", "MeshInstance3D", true, false):
		if not mesh.skin:
			continue
		for surface in mesh.mesh.get_surface_count():
			var material := mesh.get_active_material(surface) as StandardMaterial3D
			if material != null and material.albedo_texture != null:
				textured = true
		var skin := mesh.skin
		for index in skin.get_bind_count():
			var bone := skin.get_bind_bone(index)
			if not skin.get_bind_name(index).is_empty():
				bone = sk.find_bone(skin.get_bind_name(index))
			if bone < 0 or bone >= sk.get_bone_count():
				return false
			var bind := sk.get_bone_global_rest(bone) * skin.get_bind_pose(index)
			if not bind.is_finite():
				return false
			if animated and (bind.origin.length() > 0.001 or bind.basis.get_rotation_quaternion().angle_to(Quaternion.IDENTITY) > 0.002):
				printerr("Invalid bind: ", sk.get_bone_name(bone), " ", bind)
				return false
			binds += 1
	if binds == 0 or not textured:
		return false
	if animated:
		for i in sk.get_bone_count():
			var name := sk.get_bone_name(i)
			if rig.reference.has(name) and not sk.get_bone_global_rest(i).basis.is_equal_approx(rig.reference[name]):
				printerr("Invalid rest: ", name)
				return false
		var player := visual.find_child("Locomotion", true, false) as AnimationPlayer
		if player == null:
			return false
		for state in [&"idle", &"walk", &"run"]:
			if not player.has_animation(state):
				return false
			var clip := player.get_animation(state)
			for i in clip.get_track_count():
				var path := clip.track_get_path(i)
				if player.get_node(player.root_node).get_node_or_null(path) != sk or sk.find_bone(path.get_subname(0)) < 0:
					return false
	var gait := Gait.new(visual, 0)
	var pose := sk.get_bone_pose_rotation(leg)
	for speed in [0.0, 1.3, 3.0]:
		for i in 20:
			gait.update(speed, speed / 30.0, 1.0 / 30.0)
			if not sk.get_bone_global_pose(leg).is_finite():
				return false
	return gait.state == &"run" and sk.get_bone_pose_rotation(leg).angle_to(pose) > 0.01


func _check_bicycle(assets: Assets, id: String) -> bool:
	var vehicle := assets.instantiate_vehicle(id)
	if vehicle.is_empty():
		return false
	var wrapper: Node3D = vehicle["node"]
	root.add_child(wrapper)
	var rider := wrapper.find_child("CyclistRider", true, false)
	var ok := rider != null and vehicle.has("cyclist_pedal") and not rider.find_child("Locomotion", true, false)
	if ok:
		var sk := rider.find_child("Skeleton3D", true, false) as Skeleton3D
		var foot := sk.find_bone("LeftFoot")
		var start := sk.get_bone_global_pose(foot).origin
		vehicle["cyclist_pedal"].update(3.0, 0.65, 0.2)
		var end := sk.get_bone_global_pose(foot).origin
		ok = end.is_finite() and start.distance_to(end) > 0.01
	wrapper.free()
	return ok
