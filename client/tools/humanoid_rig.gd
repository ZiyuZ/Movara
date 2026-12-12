extends RefCounted

# Source aliases are confined to the offline importer.
const CENTER := {
	"crl_root": "Root", "crl_hips__C": "Hips", "crl_spine__C": "Spine",
	"crl_spine01__C": "Chest", "crl_neck__C": "Neck", "crl_Head__C": "Head",
	"pelvis": "Hips", "spine_01": "Spine", "spine_02": "Chest",
	"spine_03": "UpperChest", "neck_01": "Neck", "head": "Head",
}
const PAIRED := {
	"eye": "Eye", "shoulder": "Shoulder", "arm": "UpperArm", "foreArm": "LowerArm",
	"hand": "Hand", "thigh": "UpperLeg", "leg": "LowerLeg", "foot": "Foot",
	"toe": "Toes", "toeEnd": "ToesEnd", "clavicle": "Shoulder", "upperarm": "UpperArm",
	"lowerarm": "LowerArm", "calf": "LowerLeg", "ball": "Toes",
}

var aliases := CENTER.duplicate()
var reference := {}


func _init() -> void:
	var profile := SkeletonProfileHumanoid.new()
	for i in profile.bone_size:
		var parent := profile.get_bone_parent(i)
		var basis: Basis = reference.get(parent, Basis.IDENTITY)
		reference[profile.get_bone_name(i)] = basis * profile.get_reference_pose(i).basis.orthonormalized()
	for side in ["Left", "Right"]:
		var suffix: String = side.left(1)
		for name: String in PAIRED:
			aliases["crl_" + name + "__" + suffix] = side + PAIRED[name]
			aliases[name + "_" + suffix.to_lower()] = side + PAIRED[name]
		for finger in ["Thumb", "Index", "Middle", "Ring", "Pinky"]:
			var joints := ["Proximal", "Intermediate", "Distal", "End"]
			if finger == "Thumb":
				joints = ["Metacarpal", "Proximal", "Distal", "End"]
			for i in joints.size():
				var name: String = side + ("Little" if finger == "Pinky" else finger) + joints[i]
				aliases["crl_hand" + finger + ["", "01", "02", "End"][i] + "__" + suffix] = name
				aliases["%s_0%d_%s" % [finger.to_lower(), i + 1, suffix.to_lower()]] = name


# Change the bone coordinate frames without moving joints or deforming the mesh.
# NewRest = OldRest * change. Inverse binds and local keys use the inverse change.
func normalize(scene: Node3D, animation: Animation = null) -> Skeleton3D:
	var skeletons := scene.find_children("*", "Skeleton3D", true, false)
	if skeletons.size() != 1:
		return null
	var sk: Skeleton3D = skeletons[0]
	var names := {}
	var change := {-1: Basis.IDENTITY}
	var frame := Basis.IDENTITY
	var node: Node3D = sk
	while node != scene:
		frame = node.transform.basis.orthonormalized() * frame
		node = node.get_parent_node_3d()
	for i in sk.get_bone_count():
		var old := sk.get_bone_name(i)
		var name: StringName = aliases.get(old, old)
		if names.has(name) or String(name).begins_with("crl_"):
			push_error("Duplicate or unknown joint: " + name)
			return null
		names[name] = i
		if reference.has(name):
			var rest := sk.get_bone_global_rest(i).basis.orthonormalized()
			change[i] = (frame * rest).inverse() * reference[name]
		else:
			change[i] = Basis.IDENTITY
	for name in ["Root", "Hips", "Spine", "Chest", "Neck", "Head", "LeftUpperLeg", "LeftLowerLeg",
			"LeftFoot", "RightUpperLeg", "RightLowerLeg", "RightFoot", "LeftUpperArm",
			"LeftLowerArm", "LeftHand", "RightUpperArm", "RightLowerArm", "RightHand"]:
		if not names.has(name):
			push_error("Missing joint: " + name)
			return null
	var skins := {}
	for mesh: MeshInstance3D in scene.find_children("*", "MeshInstance3D", true, false):
		var skin := mesh.skin
		if skin == null or skins.has(skin):
			continue
		skins[skin] = true
		for j in skin.get_bind_count():
			var id := skin.get_bind_bone(j)
			var old := skin.get_bind_name(j)
			if not old.is_empty():
				id = sk.find_bone(old)
				skin.set_bind_name(j, aliases.get(old, old))
			if id < 0 or not change.has(id):
				return null
			var shift := Transform3D(change[id], Vector3.ZERO)
			skin.set_bind_pose(j, shift.inverse() * skin.get_bind_pose(j))
	if animation == null and skins.is_empty():
		push_error("Missing skinned mesh")
		return null
	if animation != null:
		for t in animation.get_track_count():
			var path := animation.track_get_path(t)
			if path.get_subname_count() != 1:
				continue
			var old := path.get_subname(0)
			var i := sk.find_bone(old)
			if i < 0:
				return null
			var parent: Basis = change[sk.get_bone_parent(i)]
			var child: Basis = change[i]
			animation.track_set_path(t, NodePath("%s:%s" % [path.get_concatenated_names(), aliases.get(old, old)]))
			for k in animation.track_get_key_count(t):
				var key = animation.track_get_key_value(t, k)
				match animation.track_get_type(t):
					Animation.TYPE_ROTATION_3D:
						var basis: Basis = parent.inverse() * Basis(key) * child
						animation.track_set_key_value(t, k, basis.get_rotation_quaternion())
					Animation.TYPE_POSITION_3D:
						animation.track_set_key_value(t, k, parent.inverse() * key)
	for name in names:
		var i: int = names[name]
		var parent := Transform3D(change[sk.get_bone_parent(i)], Vector3.ZERO)
		var child := Transform3D(change[i], Vector3.ZERO)
		sk.set_bone_name(i, name)
		sk.set_bone_rest(i, parent.inverse() * sk.get_bone_rest(i) * child)
	sk.reset_bone_poses()
	return sk
