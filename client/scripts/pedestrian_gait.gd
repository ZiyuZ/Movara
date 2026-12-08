extends RefCounted

const STRIDE_LENGTH_M := 1.35
const RUN_STRIDE_LENGTH_M := 2.3
const IDLE_SPEED := 0.05
const RUN_SPEED := 2.2
const WALK_SPEED := 0.15
const RUN_EXIT_SPEED := 1.65
const BLEND_SECONDS := 0.25

const LIMBS := [
	["thigh_l", "crl_thigh__L", 0.34], ["thigh_r", "crl_thigh__R", -0.34],
	["calf_l", "crl_leg__L", -0.28], ["calf_r", "crl_leg__R", -0.28],
	["upperarm_l", "crl_arm__L", -0.24], ["upperarm_r", "crl_arm__R", 0.24],
]

var state: StringName = &""
var _visual: Node3D
var _skeleton: Skeleton3D
var _player: AnimationPlayer
var _limbs: Array[Dictionary] = []
var _phase: float
var _origin: Vector3
var _rotation: Vector3
var _amplitude := 0.0
var _run_blend := 0.0
var _playback_rate := 1.0
var _blend_remaining := 0.0


func _init(visual: Node3D, entity_id: int) -> void:
	_visual = visual
	_origin = visual.position
	_rotation = visual.rotation
	_phase = fposmod(float(entity_id) * 2.39996, TAU)
	for player: AnimationPlayer in visual.find_children("*", "AnimationPlayer", true, false):
		if player.has_animation(&"idle") and player.has_animation(&"walk") and player.has_animation(&"run"):
			_player = player
			_player.callback_mode_process = AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL
			return

	var skeletons := visual.find_children("*", "Skeleton3D", true, false)
	if skeletons.is_empty():
		return
	_skeleton = skeletons[0]
	var side_axis := _skeleton.global_basis.inverse() * visual.global_basis.z
	for index in LIMBS.size():
		var spec: Array = LIMBS[index]
		var bone := _skeleton.find_bone(spec[0])
		if bone < 0:
			bone = _skeleton.find_bone(spec[1])
		if bone < 0:
			continue
		var frame := _skeleton.get_bone_global_pose(bone).basis
		_limbs.append({
			"bone": bone, "idle": _skeleton.get_bone_pose_rotation(bone),
			"axis": (frame.inverse() * side_axis).normalized(),
			"amplitude": spec[2], "knee": index == 2 or index == 3, "right": index % 2 == 1,
		})
		# CARLA holds the unanimated figure in a T-pose. Lower the procedural arms.
		if index >= 4 and String(_skeleton.get_bone_name(bone)).begins_with("crl_"):
			var down_axis := _skeleton.global_basis.inverse() * visual.global_basis.x
			var local_axis := (frame.inverse() * down_axis).normalized()
			_limbs.back()["idle"] = _limbs.back()["idle"] * Quaternion(local_axis, -1.2 if index == 4 else 1.2)


func update(speed: float, distance: float, delta: float) -> void:
	var next := state
	if speed >= RUN_SPEED:
		next = &"run"
	elif speed <= IDLE_SPEED:
		next = &"idle"
	elif state == &"run" and speed <= RUN_EXIT_SPEED:
		next = &"walk"
	elif (state.is_empty() or state == &"idle") and speed >= WALK_SPEED:
		next = &"walk"
	elif state.is_empty():
		next = &"idle"
	if next != state:
		if _player != null:
			_player.play(next, BLEND_SECONDS if not state.is_empty() else 0.0)
			if state.is_empty() and next == &"idle":
				_player.seek(_player.get_animation(next).length * _phase / TAU)
			_player.advance(0.0)
			_blend_remaining = BLEND_SECONDS
		state = next
	if _player != null:
		var reference := 2.8 if state == &"run" else 1.35
		var target_rate := 1.0 if state == &"idle" else clampf(speed / reference, 0.10, 2.0)
		_playback_rate = lerpf(_playback_rate, target_rate, 1.0 - exp(-delta * 12.0))
		_player.speed_scale = _playback_rate
		if state == &"idle" or distance > 0.0001 or _blend_remaining > 0.0:
			_player.advance(delta)
			_blend_remaining = maxf(0.0, _blend_remaining - delta * _playback_rate)
		return

	var weight := 1.0 - exp(-delta * 14.0)
	_run_blend = lerpf(_run_blend, 1.0 if state == &"run" else 0.0, weight)
	var target := 0.0 if state == &"idle" else clampf(speed / 1.3, 0.0, 1.25)
	_amplitude = lerpf(_amplitude, target, weight)
	_phase = fposmod(_phase + TAU * distance / lerpf(STRIDE_LENGTH_M, RUN_STRIDE_LENGTH_M, _run_blend), TAU)
	var stride := sin(_phase)
	var amplitude := _amplitude * lerpf(1.0, 1.85, _run_blend)
	for limb in _limbs:
		var wave := stride
		if limb["knee"]:
			wave = maxf(0.0, cos(_phase) * (-1.0 if limb["right"] else 1.0))
		var idle: Quaternion = limb["idle"]
		var bone: int = limb["bone"]
		var pose := idle * Quaternion(limb["axis"], wave * float(limb["amplitude"]) * amplitude)
		_skeleton.set_bone_pose_rotation(bone, _skeleton.get_bone_pose_rotation(bone).slerp(pose, weight))
	_visual.position = _origin + Vector3.UP * absf(cos(_phase)) * 0.022 * amplitude
	var sway := stride * 0.035 * amplitude if _limbs.is_empty() else 0.0
	_visual.rotation = _rotation + Vector3(sway, 0.0, -0.16 * _run_blend)
