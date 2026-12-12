extends RefCounted
## Static model instances. Embedded GLB geometry is immutable. Only the project
## knows placement and appearance. Neither node nor material labels are inputs.

const Asset := preload("res://scripts/scene_asset.gd")
const Frame := preload("res://scripts/spatial_frame.gd")


static func asset_path(project_path: String, digest: String) -> String:
	return project_path.get_base_dir().path_join("models").path_join(digest + ".glb")


static func inspect_file(path: String) -> Dictionary:
	var file := FileAccess.open(path, FileAccess.READ)
	if not file or file.get_length() < 20 or file.get_32() != 0x46546c67:
		return {"error": "Expected a binary glTF model: " + path}
	file.seek(12)
	var length := file.get_32()
	if length > file.get_length() - 20 or file.get_32() != 0x4e4f534a:
		return {"error": "Invalid GLB header."}
	var json := JSON.new()
	if json.parse(file.get_buffer(length).get_string_from_utf8()) != OK or not json.data is Dictionary:
		return {"error": "Invalid GLB document."}
	var doc: Dictionary = json.data
	for key in ["images", "buffers"]:
		if not doc.get(key, []) is Array:
			return {"error": "Invalid GLB resources."}
		for item in doc.get(key, []):
			if not item is Dictionary or (item.has("uri") and not str(item.uri).begins_with("data:")):
				return {"error": "Embed textures and buffers before importing a model."}
	if doc.has("skins") or doc.has("animations"):
		return {"error": "Only static models are supported."}
	return {"digest": FileAccess.get_sha256(path)}


static func validate(items: Variant, project_path: String, files: Dictionary) -> String:
	if not items is Array:
		return "Expected a model list."
	var ids := {}
	for item in items:
		if not item is Dictionary or item.size() != 6 or not item.has_all(["id", "asset", "position", "yaw", "scale", "tint"]):
			return "Invalid model fields."
		if not item.id is float or item.id != floorf(item.id) or item.id < 1 or item.id > 2147483647 or ids.has(int(item.id)):
			return "Invalid or duplicate model ID."
		item.id = int(item.id)
		ids[item.id] = true
		if not item.position is Array or item.position.size() != 3:
			return "Invalid model position."
		for number in item.position + [item.yaw, item.scale]:
			if not number is float or not is_finite(number) or absf(number) > 1e7:
				return "Invalid model transform."
		if item.scale < 0.001 or item.scale > 1000 or not item.tint is String or item.tint.length() != 6 or not item.tint.is_valid_hex_number(false) or item.tint.begins_with("-") or item.tint.begins_with("+"):
			return "Invalid model scale or tint."
		if not item.asset is String or item.asset.length() != 64 or not item.asset.is_valid_hex_number(false):
			return "Invalid model digest."
		if not files.has(item.asset):
			var path := asset_path(project_path, item.asset)
			var result := inspect_file(path)
			if result.get("digest") != item.asset:
				return result.get("error", "Damaged model: " + path)
			files[item.asset] = path
	return ""


static func store(items: Array, files: Dictionary, project_path: String) -> String:
	for item: Dictionary in items:
		var target := asset_path(project_path, item.asset)
		if FileAccess.file_exists(target):
			if FileAccess.get_sha256(target) != item.asset:
				return "Damaged model: " + target
			continue
		var error := DirAccess.make_dir_recursive_absolute(target.get_base_dir())
		var temp := target + ".%d.tmp" % OS.get_process_id()
		if error == OK:
			error = DirAccess.copy_absolute(files[item.asset], temp)
		if error == OK and FileAccess.get_sha256(temp) != item.asset:
			error = ERR_FILE_CORRUPT
		if error == OK:
			error = DirAccess.rename_absolute(temp, target)
		if error != OK:
			if FileAccess.file_exists(temp):
				DirAccess.remove_absolute(temp)
			return "Cannot store model: " + error_string(error)
	return ""


static func load_geometry(path: String, digest := "") -> Dictionary:
	var checked := inspect_file(path)
	if checked.has("error") or (not digest.is_empty() and checked.digest != digest):
		return {"error": checked.get("error", "Model changed since import: " + path)}
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	var error := doc.append_from_file(path, state)
	if error != OK:
		return {"error": error_string(error)}
	var scene := doc.generate_scene(state) as Node3D
	if not scene:
		return {"error": "Cannot read static model."}
	# Keep only static triangles. Ignore cameras, lights, physics and source labels.
	var meshes := scene.find_children("*", "MeshInstance3D", true, false)
	if scene is MeshInstance3D:
		meshes.append(scene)
	var parts := []
	var bounds := AABB()
	for mesh: MeshInstance3D in meshes:
		if mesh.mesh == null:
			continue
		var xf := Frame.map_transform(mesh)
		var box := xf * mesh.get_aabb()
		bounds = box if parts.is_empty() else bounds.merge(box)
		parts.append({"mesh": mesh.mesh, "transform": xf})
	scene.free()
	if parts.is_empty():
		return {"error": "No mesh in model."}
	var pivot := bounds.get_center()
	pivot.y = bounds.position.y
	for part: Dictionary in parts:
		part.transform.origin -= pivot
	return {"parts": parts, "digest": checked.digest}


static func instantiate(items: Array, files: Dictionary) -> Dictionary:
	var loaded := {}
	var root := Node3D.new()
	for item: Dictionary in items:
		if not loaded.has(item.asset):
			var result := load_geometry(files[item.asset], item.asset)
			if result.has("error"):
				root.free()
				return result
			loaded[item.asset] = result.parts
		var holder := Node3D.new()
		holder.name = "Model_%d" % item.id
		holder.set_meta(&"model_id", item.id)
		holder.position = Vector3(item.position[0], item.position[2], -item.position[1])
		holder.rotation.y = deg_to_rad(item.yaw)
		holder.scale = Vector3.ONE * item.scale
		root.add_child(holder)
		for part: Dictionary in loaded[item.asset]:
			var node := MeshInstance3D.new()
			node.mesh = part.mesh
			node.transform = part.transform
			Asset.set_role(node, Asset.Role.MODEL)
			holder.add_child(node)
			if item.tint != "ffffff":
				for i in node.mesh.get_surface_count():
					var source := node.get_active_material(i) as BaseMaterial3D
					var mat: BaseMaterial3D = source.duplicate() if source else StandardMaterial3D.new()
					mat.albedo_color *= Color(item.tint)
					node.set_surface_override_material(i, mat)
	return {"root": root}
