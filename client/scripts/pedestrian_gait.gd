extends RefCounted

const STRIDE_LENGTH_M := 1.35
const LIMBS := [
	["thigh_l", 0.34], ["thigh_r", -0.34],
	["calf_l", -0.28], ["calf_r", -0.28],
	["upperarm_l", -0.24], ["upperarm_r", 0.24],
]

var _visual: Node3D
var _skeleton: Skeleton3D
var _player: AnimationPlayer
var _walk: StringName
var _limbs: Array[Dictionary] = []
var _phase: float
var _origin: Vector3
var _rotation: Vector3
var _walking := false


func _init(visual: Node3D, entity_id: int) -> void:
	_visual = visual
	_origin = visual.position
	_rotation = visual.rotation
	_phase = fposmod(float(entity_id) * 2.39996, TAU)
	for player: AnimationPlayer in visual.find_children("*", "AnimationPlayer", true, false):
		for clip in player.get_animation_list():
			if "walk" in clip.to_lower():
				_player = player
				_walk = clip
				_player.callback_mode_process = AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL
				return
	var skeletons := visual.find_children("*", "Skeleton3D", true, false)
	if skeletons.is_empty():
		return
	_skeleton = skeletons[0] as Skeleton3D
	var side_axis := _skeleton.global_basis.inverse() * visual.global_basis.z
	for i in LIMBS.size():
		var bone := _skeleton.find_bone(LIMBS[i][0])
		if bone < 0:
			continue
		var frame := _skeleton.get_bone_global_pose(bone).basis
		_limbs.append({
			"bone": bone, "idle": _skeleton.get_bone_pose_rotation(bone),
			"axis": (frame.inverse() * side_axis).normalized(),
			"amplitude": LIMBS[i][1], "knee": i == 2 or i == 3, "right": i % 2 == 1,
		})


func update(speed: float, distance: float) -> void:
	if speed <= 0.05:
		if _walking:
			if _player != null:
				_player.stop()
				_player.advance(0.0)
			for limb in _limbs:
				_skeleton.set_bone_pose_rotation(limb["bone"], limb["idle"])
			_visual.position = _origin
			_visual.rotation = _rotation
		_walking = false
		return
	if distance <= 0.0001:
		return
	var cycles := distance / STRIDE_LENGTH_M
	if _player != null:
		if not _walking or not _player.is_playing():
			_player.play(_walk)
		_player.advance(cycles * _player.get_animation(_walk).length)
	else:
		_phase = fposmod(_phase + TAU * cycles, TAU)
		var stride := sin(_phase)
		var amplitude := clampf(speed / 1.3, 0.0, 1.25)
		for limb in _limbs:
			var wave := stride
			if limb["knee"]:
				wave = maxf(0.0, cos(_phase) * (-1.0 if limb["right"] else 1.0))
			var idle: Quaternion = limb["idle"]
			_skeleton.set_bone_pose_rotation(limb["bone"], idle * Quaternion(limb["axis"], wave * float(limb["amplitude"]) * amplitude))
		_visual.position = _origin + Vector3.UP * absf(cos(_phase)) * 0.022 * amplitude
		if _limbs.is_empty():
			_visual.rotation = _rotation + Vector3.RIGHT * stride * 0.035 * amplitude
	_walking = true
