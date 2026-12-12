extends RefCounted

const Asset := preload("res://scripts/scene_asset.gd")

## Single-boundary spatial frame normalizer for the Movara Godot client.
##
## Canonical frames inside Movara (never convert ad-hoc outside this module):
##   - Core (ENU):          +X = East, +Y = North, +Z = Up, yaw = 0 along +X (CCW +)
##   - MovaraWorld (Godot): +X = East, +Y = Up,    -Z = North
##   - MovaraEntityLocal:   +X = Forward, +Y = Up, -Z = Left
##
## Every external map (.glb/.gltf) or 3D asset (.fbx/.glb) is normalized once at
## import time here, so downstream physics, cameras, lights, and UI only ever see
## MovaraWorld and MovaraEntityLocal.


static func parse_axis(axis_name: String) -> Vector3:
	match axis_name.strip_edges().to_upper():
		"+X", "X":
			return Vector3.RIGHT
		"-X":
			return Vector3.LEFT
		"+Y", "Y":
			return Vector3.UP
		"-Y":
			return Vector3.DOWN
		"+Z", "Z":
			return Vector3.BACK
		"-Z":
			return Vector3.FORWARD
		_:
			return Vector3.BACK


## Build the rotation Basis that maps an asset's native (forward_axis, up_axis)
## onto MovaraEntityLocal (+X forward, +Y up, -Z left).
static func asset_alignment_basis(forward_axis: String = "+Z", up_axis: String = "+Y") -> Basis:
	var src_fwd := parse_axis(forward_axis).normalized()
	var src_up := parse_axis(up_axis).normalized()
	var src_right := src_fwd.cross(src_up).normalized()
	# Source frame columns: [src_fwd, src_up, src_right]
	# Target MovaraEntityLocal columns: [+X (fwd), +Y (up), +Z (right)] = Identity
	# Therefore R * [src_fwd, src_up, src_right] = I  =>  R = [src_fwd, src_up, src_right]^T
	return Basis(src_fwd, src_up, src_right).transposed()


## Wrap and normalize an imported 3D asset into MovaraEntityLocal:
##   - aligned to (+X forward, +Y up, -Z left)
##   - grounded at y = 0.0
##   - horizontally centered at (x = 0, z = 0)
## Pass posed bounds in the imported frame when a skinned mesh differs from its bind AABB.
## Returns { "node": Node3D, "bounds": AABB } in MovaraEntityLocal.
static func normalize_entity_asset(
	raw_root: Node3D,
	forward_axis: String = "+Z",
	up_axis: String = "+Y",
	source_pose_bounds: AABB = AABB()
) -> Dictionary:
	var align := asset_alignment_basis(forward_axis, up_axis)
	var holder := Node3D.new()
	raw_root.basis = align * raw_root.basis
	holder.add_child(raw_root)

	var bounds := compute_world_aabb(raw_root, Transform3D.IDENTITY)
	if source_pose_bounds.has_volume():
		bounds = Transform3D(align, Vector3.ZERO) * source_pose_bounds
	if bounds.size != Vector3.ZERO:
		var center := bounds.get_center()
		var offset := Vector3(-center.x, -bounds.position.y, -center.z)
		raw_root.position += offset
		bounds.position += offset
	return {
		"node": holder,
		"bounds": bounds,
	}


## Normalize a RoadRunner-exported GLB scene root into MovaraWorld (+Y Up).
## Detects RoadRunner's (+Y Up, +Z Forward) export basis where +Z maps to -Y
## and applies a lossless 180-deg X rotation once at the map boundary.
static func normalize_map_root(map_root: Node3D) -> bool:
	if _has_inverted_road_basis(map_root):
		map_root.rotate_x(PI)
		return true
	return false


## Classify a world-space flat signal lens mesh into Movara's canonical
## SignalGroup ("EastWest" vs "NorthSouth"), matching movara-core's |x| >= |y| rule.
static func signal_group_from_flat_mesh(mesh_inst: MeshInstance3D) -> String:
	if mesh_inst == null or mesh_inst.mesh == null:
		return "EastWest"
	# Opposite lens faces reinforce the same road axis. Transform normals with
	# the inverse transpose so scaled instances retain the right orientation.
	var world_transform := map_transform(mesh_inst)
	var basis := world_transform.basis.inverse().transposed()
	var facing := Vector2.ZERO
	for surface in mesh_inst.mesh.get_surface_count():
		var normals: Variant = mesh_inst.mesh.surface_get_arrays(surface)[Mesh.ARRAY_NORMAL]
		if not normals is PackedVector3Array:
			continue
		for normal: Vector3 in normals:
			var world := (basis * normal).normalized()
			facing += Vector2(world.x * world.x, world.z * world.z)
	if facing.length_squared() > 0.0001 and not is_equal_approx(facing.x, facing.y):
		return "EastWest" if facing.x > facing.y else "NorthSouth"
	var world_bb := world_transform * mesh_inst.mesh.get_aabb()
	# Flat circular lens is thin (~0.06m) along its facing normal.
	return "EastWest" if world_bb.size.x <= world_bb.size.z else "NorthSouth"


static func compute_world_aabb(node: Node, parent_xf: Transform3D) -> AABB:
	var xf := parent_xf
	if node is Node3D:
		xf = parent_xf * (node as Node3D).transform
	var acc := AABB()
	var has_any := false
	if node is MeshInstance3D:
		var mi := node as MeshInstance3D
		if mi.mesh != null:
			acc = xf * mi.mesh.get_aabb()
			has_any = true
	for child in node.get_children():
		var cbb := compute_world_aabb(child, xf)
		if cbb.size != Vector3.ZERO:
			if has_any:
				acc = acc.merge(cbb)
			else:
				acc = cbb
				has_any = true
	return acc


static func _has_inverted_road_basis(node: Node) -> bool:
	if node is MeshInstance3D:
		var m := node as MeshInstance3D
		if Asset.role(m) in [Asset.Role.ROAD, Asset.Role.SIGNAL_POST]:
			if map_transform(m).basis.z.y < -0.9:
				return true
	for child in node.get_children():
		if _has_inverted_road_basis(child):
			return true
	return false


## Import runs before the map is attached to the SceneTree.
static func map_transform(node: Node3D) -> Transform3D:
	var result := node.transform
	while not node.top_level and node.get_parent_node_3d() != null:
		node = node.get_parent_node_3d()
		result = node.transform * result
	return result
