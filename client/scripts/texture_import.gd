extends RefCounted


## FBXDocument uses ResourceLoader for linked images. Files alongside an
## external model have no Godot import metadata. Limit reads to that model.
class ExternalTextures extends ResourceFormatLoader:
	var _folder: String

	func _init(folder: String) -> void:
		_folder = folder.simplify_path() + "/"

	func _get_recognized_extensions() -> PackedStringArray:
		return PackedStringArray(["png", "jpg", "jpeg", "webp", "tga"])

	func _handles_type(type: StringName) -> bool:
		return type in [&"", &"Texture2D", &"ImageTexture"]

	func _recognize_path(path: String, type: StringName) -> bool:
		return _handles_type(type) and path.simplify_path().begins_with(_folder) and path.get_extension().to_lower() in _get_recognized_extensions()

	func _load(path: String, _original_path: String, _use_sub_threads: bool, _cache_mode: int) -> Variant:
		var image := Image.new()
		var error := image.load(path)
		if error != OK:
			return error
		return ImageTexture.create_from_image(image)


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


static func optimize_subtree(root: Node, max_dim: int) -> void:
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
