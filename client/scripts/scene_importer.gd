extends RefCounted

const TextureImport := preload("res://scripts/texture_import.gd")
const SpatialFrame := preload("res://scripts/spatial_frame.gd")
const Vegetation := preload("res://scripts/scene_vegetation.gd")
const Asset := preload("res://scripts/scene_asset.gd")
const Adapter := preload("res://scripts/scene_model_adapter.gd")
const Role := Asset.Role
const VISUAL_VERSION := 2
const WORLD_MAX_TEX_DIM := 1024


static func parse(asset_path: String) -> Dictionary:
	if not FileAccess.file_exists(asset_path):
		return {"ok": false, "error": "3D asset not found: " + asset_path}
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	var err := doc.append_from_file(asset_path, state)
	if err != OK:
		return {"ok": false, "error": "GLTFDocument.append_from_file failed (code %d)" % err}
	var opt_images: Array = []
	var src_images := state.get_images()
	opt_images.resize(src_images.size())
	for i in src_images.size():
		var tex := src_images[i]
		if tex == null:
			continue
		var img := tex.get_image()
		if img == null or img.is_empty():
			continue
		var copy := img.duplicate() as Image
		if TextureImport.optimize_image_in_place(copy, WORLD_MAX_TEX_DIM, true):
			opt_images[i] = copy
	return {"ok": true, "doc": doc, "state": state, "opt_images": opt_images}


static func build(parsed: Dictionary, tree: SceneTree = null, progress: Callable = Callable(), batch_vegetation: bool = true) -> Dictionary:
	var model := await decode_model(parsed, tree)
	if not model.ok:
		return model
	return await prepare_scene(model.scene, model.flipped_fixed, tree, progress, batch_vegetation)


static func decode_model(parsed: Dictionary, tree: SceneTree = null) -> Dictionary:
	if not bool(parsed.get("ok", false)):
		return {"ok": false, "error": String(parsed.get("error", "parse failed")), "collider_meshes": 0}

	var doc: GLTFDocument = parsed["doc"]
	var state: GLTFState = parsed["state"]
	var opt_images: Array = parsed.get("opt_images", [])
	if not opt_images.is_empty():
		var imgs := state.get_images()
		var replaced := false
		var uploaded := 0
		for i in mini(imgs.size(), opt_images.size()):
			var opt_img: Variant = opt_images[i]
			if opt_img is Image:
				imgs[i] = ImageTexture.create_from_image(opt_img)
				replaced = true
				uploaded += 1
				if tree != null and uploaded % 8 == 0:
					await tree.process_frame
		if replaced:
			state.set_images(imgs)
	if tree != null:
		await tree.process_frame

	var scene_node := doc.generate_scene(state)
	if scene_node == null:
		return {"ok": false, "error": "GLTFDocument.generate_scene returned null", "collider_meshes": 0}

	var road_runner: bool = state.json.get("asset", {}).get("generator") == "RoadRunner"
	var error := Adapter.tag_materials(state, road_runner)
	if not error.is_empty():
		return _reject(scene_node, error)
	var meshes := _collect_mesh_instances(scene_node)
	for i in meshes.size():
		var mi := meshes[i]
		if mi.mesh != null:
			error = Adapter.tag_mesh(mi, road_runner)
			if not error.is_empty():
				return _reject(scene_node, error + " at " + str(scene_node.get_path_to(mi)))
		if tree != null and (i + 1) % 1024 == 0:
			await tree.process_frame
	var flipped := SpatialFrame.normalize_map_root(scene_node)
	for mi in meshes:
		if Asset.role(mi) == Role.SIGNAL:
			var lens := Asset.signal_data(mi)
			if lens.group.is_empty():
				lens.group = SpatialFrame.signal_group_from_flat_mesh(mi)
	return {"ok": true, "scene": scene_node, "flipped_fixed": flipped}


static func _reject(scene: Node3D, error: String) -> Dictionary:
	scene.free()
	return {"ok": false, "error": error, "collider_meshes": 0}


static func prepare_scene(scene_node: Node3D, flipped: bool, tree: SceneTree, progress: Callable, batch_vegetation: bool) -> Dictionary:
	var data := {
		"ok": true, "scene": scene_node, "collider_meshes": 0,
		"flipped_fixed": flipped,
		"vegetation_instances": 0, "vegetation_batches": 0,
		"surfaces": [], "props": [], "signals": [],
		"streetlight_positions": [], "streetlight_lens_sizes": [],
	}
	var meshes := _collect_mesh_instances(scene_node)
	var seen := {}
	var uploads := 0
	for i in meshes.size():
		uploads += _normalize_mesh_materials(meshes[i], seen)
		if tree != null and (uploads >= 8 or (i + 1) % 64 == 0):
			if progress.is_valid():
				progress.call(float(i + 1) / meshes.size() * 0.7)
			uploads = 0
			await tree.process_frame
	var pairs := {}
	var candidates: Array[MeshInstance3D] = []
	var can_batch := batch_vegetation and scene_node.find_children("*", "AnimationPlayer", true, false).is_empty()
	for i in meshes.size():
		var mi := meshes[i]
		if mi.mesh == null:
			continue
		if Asset.role(mi) == Role.SIGNAL:
			var lens: Variant = mi.get_meta(&"movara_signal", {})
			if not Asset.valid_signal(lens):
				return _reject(scene_node, "Invalid signal at " + str(scene_node.get_path_to(mi)))
			var key := [mi.get_parent(), lens.color, lens.pair_id]
			var pair: Dictionary = pairs.get_or_add(key, {"color": lens.color})
			var state := "on" if lens.powered else "off"
			if pair.has(state):
				return _reject(scene_node, "Duplicate signal lens at " + str(scene_node.get_path_to(mi)))
			pair[state] = scene_node.get_path_to(mi)
			if lens.powered:
				pair["group"] = lens.group
				pair["position"] = SpatialFrame.map_transform(mi) * mi.mesh.get_aabb().get_center()
			mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		else:
			_prepare_mesh(scene_node, mi, data, candidates, can_batch)
		if tree != null and (i + 1) % 512 == 0:
			if progress.is_valid():
				progress.call(0.7 + float(i + 1) / meshes.size() * 0.25)
			await tree.process_frame
	for pair: Dictionary in pairs.values():
		if pair.has("on"):
			data.signals.append(pair)
	Vegetation.batch(scene_node, candidates, data)
	if progress.is_valid():
		progress.call(1.0)
	return data


static func _prepare_mesh(root: Node, mi: MeshInstance3D, data: Dictionary,
		candidates: Array[MeshInstance3D], can_batch: bool) -> void:
	var role := Asset.role(mi)
	if role == Role.UNKNOWN:
		return
	if Asset.is_surface(role):
		mi.create_trimesh_collision()
		data.collider_meshes += 1
		data.surfaces.append({"path": root.get_path_to(mi), "road": role == Role.ROAD,
			"cover": mi.get_meta(&"movara_cover", true)})
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	elif role == Role.STREETLIGHT:
		var bounds := SpatialFrame.map_transform(mi) * mi.mesh.get_aabb()
		var point := bounds.get_center()
		point.y = bounds.position.y - 0.01
		data.streetlight_positions.append(point)
		data.streetlight_lens_sizes.append(Vector2(clampf(bounds.size.x * 0.68, 0.12, 0.58), clampf(bounds.size.z * 0.68, 0.12, 0.58)))
	elif role == Role.MARKING:
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	elif role in [Role.PROP, Role.VEGETATION]:
		mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		if can_batch and Vegetation.eligible(mi):
			candidates.append(mi)
		else:
			data.props.append({"path": root.get_path_to(mi), "foliage": false})
	elif role == Role.FOLIAGE:
		data.props.append({"path": root.get_path_to(mi), "foliage": true})


static func save_visual(imported: Dictionary, path: String) -> Error:
	if not imported.get("ok", false) or not imported.get("scene") is Node3D or path.get_extension() != "scn":
		return ERR_INVALID_PARAMETER
	var scene: Node3D = imported.scene
	for node in scene.find_children("*", "", true, false):
		node.owner = scene
	var packed := PackedScene.new()
	var error := packed.pack(scene)
	if error != OK:
		return error
	var data := imported.duplicate()
	data.erase("scene")
	packed.set_meta("visual_version", VISUAL_VERSION)
	packed.set_meta("visual_data", data)
	return ResourceSaver.save(packed, path, ResourceSaver.FLAG_BUNDLE_RESOURCES)


static func load_visual(path: String) -> Dictionary:
	var failure := {"ok": false, "error": "Invalid visual scene: " + path, "collider_meshes": 0}
	if not FileAccess.file_exists(path):
		return failure
	var packed := ResourceLoader.load(path, "PackedScene", ResourceLoader.CACHE_MODE_IGNORE) as PackedScene
	if packed == null or packed.get_meta("visual_version", 0) != VISUAL_VERSION:
		return failure
	var data: Dictionary = packed.get_meta("visual_data", {})
	if not data.get("ok", false) or not data.has_all([
			"props", "surfaces", "signals", "streetlight_positions", "streetlight_lens_sizes",
			"flipped_fixed", "collider_meshes", "vegetation_instances", "vegetation_batches"]):
		return failure
	if data.streetlight_positions.size() != data.streetlight_lens_sizes.size():
		return failure
	var scene := packed.instantiate() as Node3D
	if scene == null:
		return failure
	if not _restore_bindings(scene, data):
		scene.free()
		return failure
	data.scene = scene
	return data


static func _restore_bindings(scene: Node3D, data: Dictionary) -> bool:
	for surface in data.surfaces:
		if not surface is Dictionary or not surface.get("road") is bool or not surface.get("cover") is bool:
			return false
		if not surface.get("path") is NodePath or not scene.get_node_or_null(surface.path) is MeshInstance3D:
			return false
	for signal_anchor: Dictionary in data.signals:
		if not scene.get_node_or_null(signal_anchor.on) is MeshInstance3D or (
				signal_anchor.has("off") and not scene.get_node_or_null(signal_anchor.off) is MeshInstance3D):
			return false
	for prop: Dictionary in data.props:
		var node := scene.get_node_or_null(prop.path)
		if not node is GeometryInstance3D:
			return false
		if not prop.get("vegetation", false):
			continue
		var batch := node as MultiMeshInstance3D
		if batch == null or batch.multimesh == null or not batch.has_meta("transforms"):
			return false
		var transforms: Array = batch.get_meta("transforms")
		if transforms.size() != batch.multimesh.instance_count:
			return false
		for i in transforms.size():
			batch.multimesh.set_instance_transform(i, transforms[i])
	return true


static func _collect_mesh_instances(root: Node) -> Array[MeshInstance3D]:
	var meshes: Array[MeshInstance3D] = []
	if root is MeshInstance3D:
		meshes.append(root as MeshInstance3D)
	for child in root.find_children("*", "MeshInstance3D", true, false):
		if child is MeshInstance3D:
			meshes.append(child as MeshInstance3D)
	return meshes


static func _normalize_mesh_materials(mi: MeshInstance3D, seen: Dictionary) -> int:
	if mi.mesh == null:
		return 0
	var uploads := 0
	for s in mi.mesh.get_surface_count():
		var mat := mi.get_active_material(s) as StandardMaterial3D
		if mat == null or seen.has(mat.get_instance_id()):
			continue
		seen[mat.get_instance_id()] = true
		var kind := Asset.material_kind(mat)
		if kind == Asset.MaterialKind.UNKNOWN:
			continue
		if mat.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_HASH:
			mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
		# Ensure mipmaps on any texture not already optimized at GLTF image level.
		for prop in ["albedo_texture", "normal_texture", "roughness_texture", "metallic_texture"]:
			var tex = mat.get(prop)
			if tex is ImageTexture:
				var img := (tex as ImageTexture).get_image()
				if img != null and not img.has_mipmaps():
					var copy := img.duplicate() as Image
					if TextureImport.optimize_image_in_place(copy, WORLD_MAX_TEX_DIM, true):
						mat.set(prop, ImageTexture.create_from_image(copy))
						uploads += 1
		if kind == Asset.MaterialKind.GLASS:
			mat.normal_enabled = false
			mat.metallic = 0.15
			mat.metallic_texture = null
			mat.roughness = 0.12
			mat.roughness_texture = null
		elif kind == Asset.MaterialKind.METAL:
			mat.metallic = minf(mat.metallic, 0.72)
			if mat.roughness_texture == null:
				mat.roughness = maxf(mat.roughness, 0.28)
		elif kind == Asset.MaterialKind.DIELECTRIC:
			# RoadRunner glTF omits metallicFactor (defaults to 1.0 in glTF 2.0), which
			# zeroes out diffuse on brick/concrete/wood/stone/asphalt and causes black noise.
			mat.metallic = 0.0
			mat.metallic_texture = null
			if mat.normal_enabled:
				mat.normal_scale = minf(mat.normal_scale, 0.75)
			if mat.roughness_texture == null:
				mat.roughness = maxf(mat.roughness, 0.35)
	return uploads
