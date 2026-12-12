extends RefCounted

const CLIPS := {
	"gen2": ["gen2/AS_GEN2_idle", "gen2/AS_male2_WalkCicle0E", "gen2/AS_Girl_runCicle0E"],
	"gen2_child": ["gen2/AS_Girl_IdleCicle0C", "gen2/AS_Girl_walkCicle0C", "gen2/AS_Girl_runCicle0E"],
	"gen3": ["gen3/AS_idleAXz02_G3", "gen3/AS_walking04_G3", "gen3/AS_joggingG3"],
	"gen3_child": ["gen3/AS_idleAXz03_G3", "gen3/AS_childWalking_G3", "gen3/AS_jogging02G3"],
}
const STATES := [&"idle", &"walk", &"run"]
const HIP := &"Hips"
const ROOT := &"Root"

var rig := preload("res://tools/humanoid_rig.gd").new()
var _sources: Dictionary = {}


func bind_clips(visual: Node3D, paths: Array[String]) -> bool:
	var skeleton := visual.find_child("Skeleton3D", true, false) as Skeleton3D
	if skeleton == null or paths.size() != STATES.size():
		return false
	var library := AnimationLibrary.new()
	for index in STATES.size():
		var source := _load_clip(paths[index])
		if source.is_empty():
			printerr("Invalid humanoid clip: ", paths[index])
			return false
		var clip := _bind_clip(source, skeleton, visual)
		if clip == null:
			printerr("Cannot retarget clip: ", paths[index])
			return false
		library.add_animation(STATES[index], clip)
	var player := AnimationPlayer.new()
	player.name = "Locomotion"
	player.root_node = NodePath("..")
	player.callback_mode_process = AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL
	player.add_animation_library(&"", library)
	visual.add_child(player)
	return true


func _load_clip(path: String) -> Dictionary:
	if _sources.has(path):
		return _sources[path]
	_sources[path] = {}
	if not FileAccess.file_exists(path):
		return {}
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	state.handle_binary_image = GLTFState.HANDLE_BINARY_IMAGE_MODE_DISCARD_TEXTURES
	if doc.append_from_file(path, state) != OK:
		return {}
	var scene := doc.generate_scene(state)
	if scene == null:
		return {}
	var skeleton := scene.find_child("Skeleton3D", true, false) as Skeleton3D
	var players := scene.find_children("*", "AnimationPlayer", true, false)
	if skeleton != null and not players.is_empty():
		var player: AnimationPlayer = players[0]
		var animations := player.get_animation_list()
		if animations.size() == 1:
			skeleton = rig.normalize(scene, player.get_animation(animations[0]))
			if skeleton == null:
				scene.free()
				return {}
			var hip := skeleton.find_bone(HIP)
			var rotations := {}
			for bone in skeleton.get_bone_count():
				rotations[skeleton.get_bone_name(bone)] = skeleton.get_bone_rest(bone).basis.get_rotation_quaternion()
			_sources[path] = {
				"clip": player.get_animation(animations[0]), "rest_rotations": rotations,
				"hip_height": skeleton.get_bone_global_rest(hip).origin.y,
				"hip_up": _hip_up(skeleton, hip),
			}
	scene.free()
	return _sources[path]


func _bind_clip(source: Dictionary, skeleton: Skeleton3D, visual: Node3D) -> Animation:
	var original: Animation = source["clip"]
	var target_path := String(visual.get_path_to(skeleton))
	var rotations := {}
	var hip_translation := -1
	for index in original.get_track_count():
		var path := original.track_get_path(index)
		if path.get_subname_count() != 1:
			continue
		var name := path.get_subname(0)
		if original.track_get_type(index) == Animation.TYPE_ROTATION_3D:
			rotations[name] = index
		elif name == HIP and original.track_get_type(index) == Animation.TYPE_POSITION_3D:
			hip_translation = index

	var hip := skeleton.find_bone(HIP)
	if hip < 0 or not rotations.has(HIP) or not rotations.has(&"LeftUpperLeg") or not rotations.has(&"RightUpperLeg"):
		return null
	var clip := Animation.new()
	clip.length = original.length
	clip.loop_mode = Animation.LOOP_LINEAR
	for bone in skeleton.get_bone_count():
		var name := skeleton.get_bone_name(bone)
		if name == ROOT:
			continue
		var bind_rotation := skeleton.get_bone_rest(bone).basis.get_rotation_quaternion()
		var track := clip.add_track(Animation.TYPE_ROTATION_3D)
		clip.track_set_path(track, NodePath(target_path + ":" + String(name)))
		if rotations.has(name) and source["rest_rotations"].has(name):
			var source_track: int = rotations[name]
			var rest: Quaternion = source["rest_rotations"][name]
			var correction := bind_rotation * rest.inverse()
			for key in original.track_get_key_count(source_track):
				var rotation: Quaternion = original.track_get_key_value(source_track, key)
				clip.rotation_track_insert_key(track, original.track_get_key_time(source_track, key), (correction * rotation).normalized())
		else:
			clip.rotation_track_insert_key(track, 0.0, bind_rotation)

	var hip_track := clip.add_track(Animation.TYPE_POSITION_3D)
	clip.track_set_path(hip_track, NodePath(target_path + ":" + String(HIP)))
	var rest_position := skeleton.get_bone_rest(hip).origin
	if hip_translation < 0:
		clip.position_track_insert_key(hip_track, 0.0, rest_position)
		return clip
	# Preserve vertical bob relative to each clip's own baseline. The simulation owns horizontal travel.
	var source_up: Vector3 = source["hip_up"]
	var heights := PackedFloat32Array()
	var mean := 0.0
	for key in original.track_get_key_count(hip_translation):
		var position: Vector3 = original.track_get_key_value(hip_translation, key)
		var height := position.dot(source_up)
		heights.append(height)
		mean += height
	if heights.is_empty():
		clip.position_track_insert_key(hip_track, 0.0, rest_position)
		return clip
	mean /= heights.size()
	var target_up := _hip_up(skeleton, hip)
	var ratio := clampf(skeleton.get_bone_global_rest(hip).origin.y / maxf(float(source["hip_height"]), 0.1), 0.55, 1.65)
	for key in heights.size():
		var offset := clampf((heights[key] - mean) * ratio, -0.12, 0.12)
		clip.position_track_insert_key(hip_track, original.track_get_key_time(hip_translation, key), rest_position + target_up * offset)
	return clip


static func _hip_up(skeleton: Skeleton3D, hip: int) -> Vector3:
	var parent := skeleton.get_bone_parent(hip)
	return Vector3.UP if parent < 0 else (skeleton.get_bone_global_rest(parent).basis.inverse() * Vector3.UP).normalized()
