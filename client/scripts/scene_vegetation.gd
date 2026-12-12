extends RefCounted

const SpatialFrame := preload("res://scripts/spatial_frame.gd")
const CELL_SIZE := 32.0


static func eligible(leaf: MeshInstance3D) -> bool:
	var name := leaf.name.to_lower()
	if not (name.begins_with("bush_") or name.begins_with("azalea") or name.begins_with("hydrangea")):
		return false
	if "lod0" not in name or not ("foliage" in name or "leaves" in name or "flowers" in name):
		return false
	if leaf.get_child_count() or leaf.skin != null or leaf.mesh.get_blend_shape_count() != 0:
		return false
	if not leaf.get_meta_list().is_empty() or not leaf.get_groups().is_empty():
		return false
	if leaf.material_override != null or leaf.material_overlay != null:
		return false
	for i in leaf.mesh.get_surface_count():
		if leaf.get_surface_override_material(i) != null:
			return false
	var parent: Node3D = leaf
	while parent != null:
		if not parent.visible or parent.top_level:
			return false
		parent = parent.get_parent_node_3d()
	return true


static func batch(root: Node3D, candidates: Array[MeshInstance3D], data: Dictionary) -> void:
	var groups := {}
	for leaf in candidates:
		var center := SpatialFrame.map_transform(leaf) * leaf.mesh.get_aabb().get_center()
		var key := [leaf.mesh, leaf.layers, floori(center.x / CELL_SIZE), floori(center.z / CELL_SIZE)]
		groups.get_or_add(key, []).append(leaf)
	for leaves: Array in groups.values():
		if leaves.size() == 1:
			data.props.append({"path": root.get_path_to(leaves[0]), "foliage": false})
			continue
		var transforms: Array[Transform3D] = []
		var sources: Array[NodePath] = []
		var mesh: Mesh = leaves[0].mesh
		var layers: int = leaves[0].layers
		for leaf: MeshInstance3D in leaves:
			transforms.append(root.transform.affine_inverse() * SpatialFrame.map_transform(leaf))
			sources.append(root.get_path_to(leaf))
			_remove_leaf(leaf, root)
		add_batch(root, mesh, layers, transforms, sources, data)


static func add_batch(root: Node3D, mesh: Mesh, layers: int, transforms: Array[Transform3D],
		sources: Array[NodePath], data: Dictionary) -> MultiMeshInstance3D:
	var batch_node := MultiMeshInstance3D.new()
	batch_node.name = "Vegetation_%d" % data.vegetation_batches
	batch_node.layers = layers
	batch_node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	root.add_child(batch_node, true)
	var instances := MultiMesh.new()
	instances.transform_format = MultiMesh.TRANSFORM_3D
	instances.mesh = mesh
	instances.instance_count = transforms.size()
	var bounds := AABB()
	for i in transforms.size():
		var box := transforms[i] * mesh.get_aabb()
		bounds = box if i == 0 else bounds.merge(box)
		instances.set_instance_transform(i, transforms[i])
	instances.custom_aabb = bounds
	batch_node.multimesh = instances
	batch_node.set_meta("vegetation", true)
	batch_node.set_meta("source_paths", sources)
	# The headless renderer discards MultiMesh buffers. Store the transforms
	# alongside the mesh so a CLI-built package also works on a GPU.
	batch_node.set_meta("transforms", transforms)
	data.props.append({"path": root.get_path_to(batch_node), "foliage": false, "vegetation": true})
	data.vegetation_instances += transforms.size()
	data.vegetation_batches += 1
	return batch_node


static func _remove_leaf(leaf: MeshInstance3D, root: Node3D) -> void:
	var node: Node = leaf
	while true:
		var parent := node.get_parent()
		node.free()
		if parent == root or parent.get_child_count() or parent.get_class() != "Node3D":
			return
		if not parent.get_meta_list().is_empty() or not parent.get_groups().is_empty():
			return
		node = parent
