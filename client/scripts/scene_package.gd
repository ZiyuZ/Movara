extends RefCounted
## Shared by the offline importer and lazy client import. No UI or world state.

const Models := preload("res://scripts/scene_models.gd")
const SemanticScene := preload("res://scripts/semantic_scene.gd")
const Importer := preload("res://scripts/scene_importer.gd")
const FORMAT := "movara.scene"
const VERSION := 1
const NETWORK_REVISION := 10
const MANIFEST := "scene.movara"


static func failed(reason: String) -> Dictionary:
	return {"ok": false, "error": reason}


static func project_root() -> String:
	if OS.has_feature("editor"):
		return ProjectSettings.globalize_path("res://").path_join("..").simplify_path()
	return OS.get_executable_path().get_base_dir()


static func cache_path(folder: String) -> String:
	var base := project_root().path_join(".cache/maps") if OS.has_feature("editor") else ProjectSettings.globalize_path("user://cache/maps")
	return base.path_join(folder.get_file() + "-" + folder.sha256_text().left(12))


static func source(folder: String) -> Dictionary:
	if folder.ends_with(".movara.json"):
		return {"name": folder.get_file().trim_suffix(".movara.json"), "source": folder,
			"model": "", "output": cache_path(folder)}
	var stem := folder.get_basename() if folder.get_extension() == "xodr" else folder.path_join(folder.get_file())
	var name := stem.get_file()
	var model := ""
	for ext in [".glb", ".gltf"]:
		if FileAccess.file_exists(stem + ext):
			model = stem + ext
			break
	return {"name": name, "source": stem + ".xodr", "model": model, "output": cache_path(folder)}


static func discover(builtin: String) -> Array[Dictionary]:
	var maps: Array[Dictionary] = [{"id": builtin, "name": "Built-in Ring", "source": ""}]
	var root := project_root()
	var roots := {"local": root.path_join(".local/maps"), "assets": root.path_join("assets/maps"),
		"user": ProjectSettings.globalize_path("user://maps")}
	for scope: String in roots:
		var dir := DirAccess.open(roots[scope])
		if dir == null:
			continue
		for sub in dir.get_directories():
			var folder := dir.get_current_dir().path_join(sub)
			var path := folder.path_join(MANIFEST)
			var entry := source(folder)
			if FileAccess.file_exists(path):
				var info := _manifest(path)
				if info.is_empty():
					push_warning("Unsupported scene package: " + path)
					continue
				entry = {"name": info.name, "source": path, "model": "", "output": folder}
			elif not FileAccess.file_exists(entry.source):
				continue
			entry.id = "map.%s.%s" % [scope, sub.to_snake_case()]
			maps.append(entry)
	return maps


## A display label can be shared by different revisions of the same map.
static func match_remote(entries: Array, digest: String) -> Dictionary:
	if digest.is_empty():
		return {}
	var uncached := []
	for entry: Dictionary in entries:
		if entry.source.is_empty():
			continue
		var info := _manifest(entry.output.path_join(MANIFEST))
		if info.get("network") == digest:
			var local := open(entry)
			if local.ok and local.info.network == digest and has_visual(local):
				return local
		elif entry.source != entry.output.path_join(MANIFEST) and (
				info.get("network_revision") != NETWORK_REVISION or
				info.get("network_source") != FileAccess.get_sha256(entry.source)):
			uncached.append(entry)
	for entry: Dictionary in uncached:
		var local := open(entry)
		if local.ok and local.info.network == digest and has_visual(local):
			return local
	return {}


static func _digest(value: Variant) -> bool:
	return value is String and value.length() == 64 and value.is_valid_hex_number(false) and not value.begins_with("-") and not value.begins_with("+")


static func _manifest(path: String) -> Dictionary:
	if not FileAccess.file_exists(path):
		return {}
	var data: Variant = JSON.parse_string(FileAccess.get_file_as_string(path))
	if not data is Dictionary or data.get("format") != FORMAT or data.get("version") != VERSION:
		return {}
	if not _digest(data.get("network")) or not data.get("name") is String:
		return {}
	if data.has("visual") and not _digest(data.visual):
		return {}
	data.version = VERSION
	if data.has("network_revision"):
		data.network_revision = int(data.network_revision)
	return data


static func scene_settings(source_path: String, read_models := true) -> Dictionary:
	var stem := source_path.trim_suffix(".movara.json") if source_path.ends_with(".movara.json") else source_path.get_basename()
	var settings := SemanticScene.Details.read_config(stem + ".scene.json" if not stem.is_empty() else "")
	if read_models and settings.ok and source_path.ends_with(".movara.json"):
		var data: Variant = JSON.parse_string(FileAccess.get_file_as_string(source_path))
		if not data is Dictionary:
			return failed("Invalid project: " + source_path)
		settings.files = {}
		var issue := Models.validate(data.get("models", []), source_path, settings.files)
		if not issue.is_empty():
			return failed(issue)
		settings.config.models = data.get("models", [])
		settings.has_roads = data.get("roads") is Array and not data.roads.is_empty()
		if settings.has_roads:
			apply_road_settings(settings.config, data.roads)
	return settings


static func apply_road_settings(config: Dictionary, roads: Array) -> void:
	for road in roads:
		if not road is Dictionary:
			continue
		var height: Variant = road.get("elevation", 0)
		if (height is float or height is int) and height > 0:
			config.bridges = true
			return


static func prepare(entry: Dictionary, compiled := {}) -> Dictionary:
	var path: String = entry.output.path_join(MANIFEST)
	var info := _manifest(path)
	if entry.source == path:
		if info.is_empty():
			return failed("Invalid or incompatible package: " + path)
		if info.get("network_revision") != NETWORK_REVISION:
			return failed("Incompatible road data. Reimport the source map: " + path)
		return {"ok": true, "path": path, "info": info, "model": "", "compiled": true, "network_hit": true}
	var key := FileAccess.get_sha256(entry.source)
	if key.is_empty():
		return failed("Cannot read map source: " + entry.source)
	var hit: bool = info.get("network_source") == key and info.get("network_revision") == NETWORK_REVISION
	if hit:
		hit = FileAccess.get_sha256(entry.output.path_join(info.network + ".json")) == info.network
	if not hit:
		var digest: String
		if compiled.is_empty():
			var compiler := MovaraSceneCompiler.new()
			digest = compiler.compile_network(entry.source, entry.output)
			if digest.is_empty():
				return failed(compiler.last_error())
		else:
			if not compiled.ok:
				return compiled
			digest = compiled.digest
		if info.get("network_source") != key:
			clear_visual(info)
		# A semantic rebuild does not invalidate a verified, unchanged GLB.
		# The visual reader checks the source and renderer version independently.
		info.merge({"format": FORMAT, "version": VERSION, "network": digest,
			"network_source": key, "network_revision": NETWORK_REVISION}, true)
	var settings := {}
	if entry.model.is_empty():
		# A malformed sidecar affects 3D only. Digital maps can still use the network.
		settings = scene_settings(entry.source)
		if settings.ok and info.get("visual_source") != SemanticScene.cache_key(info.network, settings.config):
			clear_visual(info)
	info.name = entry.name
	return {"ok": true, "path": path, "info": info, "model": entry.model, "compiled": false,
		"network_hit": hit, "settings": settings}


static func clear_visual(info: Dictionary) -> void:
	for key in ["visual", "visual_source", "visual_version", "engine", "batch_vegetation"]:
		info.erase(key)


static func open(entry: Dictionary, compiled := {}) -> Dictionary:
	var package := prepare(entry, compiled)
	if package.ok:
		var err := publish(package)
		if err != OK:
			return failed("Cannot publish network: " + error_string(err))
	return package


static func publish(package: Dictionary) -> Error:
	if package.compiled:
		return OK
	var path: String = package.path
	var content := JSON.stringify(package.info, "\t") + "\n"
	if FileAccess.file_exists(path) and FileAccess.get_file_as_string(path) == content:
		return OK
	var temp := path + ".%d.tmp" % OS.get_process_id()
	var file := FileAccess.open(temp, FileAccess.WRITE)
	if file == null:
		return FileAccess.get_open_error()
	var written := file.store_string(content)
	file.close()
	if not written:
		return ERR_FILE_CANT_WRITE
	return DirAccess.rename_absolute(temp, path)


static func visual_dependencies(path: String) -> Dictionary:
	var file := FileAccess.open(path, FileAccess.READ)
	if not file:
		return failed("Cannot open " + path)
	var json_text: String
	if path.get_extension() == "glb":
		if file.get_length() < 20 or file.get_32() != 0x46546c67:
			return failed("Invalid glTF: " + path)
		file.seek(12)
		var size := file.get_32()
		if size > file.get_length() - 20 or file.get_32() != 0x4e4f534a:
			return failed("Invalid glTF: " + path)
		json_text = file.get_buffer(size).get_string_from_utf8()
	else:
		json_text = file.get_as_text()
	var gltf: Variant = JSON.parse_string(json_text)
	if not gltf is Dictionary:
		return failed("Invalid glTF: " + path)
	var files := []
	for field in ["buffers", "images"]:
		if not gltf.get(field, []) is Array:
			return failed("Invalid glTF resources")
		for item in gltf.get(field, []):
			if not item is Dictionary or not item.get("uri", "") is String:
				return failed("Invalid glTF resource")
			var uri: String = item.get("uri", "")
			if not uri.is_empty() and not uri.begins_with("data:"):
				files.append(uri.uri_decode())
	return {"ok": true, "files": files}


static func _visual_key(path: String, batch: bool) -> String:
	var hash := FileAccess.get_sha256(path)
	var deps := visual_dependencies(path)
	if hash.is_empty() or not deps.ok:
		return ""
	for relative in deps.files:
		var dep := FileAccess.get_sha256(path.get_base_dir().path_join(relative))
		if dep.is_empty():
			return ""
		hash += dep
	return ("%s:%s:%s:%s" % [hash, Importer.VISUAL_VERSION, Engine.get_version_info().hex, batch]).sha256_text()


static func _read_visual(package: Dictionary, batch: bool) -> Dictionary:
	var info: Dictionary = package.info
	var key := ""
	var generate: bool = package.model.is_empty() and not package.compiled
	if generate:
		if not package.settings.ok:
			return package.settings
		key = SemanticScene.cache_key(info.network, package.settings.config)
	elif not package.compiled:
		key = _visual_key(package.model, batch)
		if key.is_empty():
			return failed("Cannot read model or dependencies: " + package.model)
	if package.compiled or (info.has("visual") and key == info.get("visual_source")):
		var path: String = package.path.get_base_dir().path_join(info.visual + ".scn")
		if info.get("engine") != Engine.get_version_info().hex or info.get("visual_version") != Importer.VISUAL_VERSION:
			return failed("Incompatible visual version, reimport the scene.")
		if FileAccess.get_sha256(path) == info.visual:
			var result := Importer.load_visual(path)
			if result.ok and result.has("procedural") and result.procedural.version != SemanticScene.VERSION:
				result.scene.free()
				return failed("Incompatible procedural scene, reimport the source map.")
			result.cache_hit = true
			return result
		if package.compiled:
			return failed("Missing or damaged visual: " + path)
		push_warning("Rebuilding damaged visual cache: " + path)
	if generate:
		var source: String = package.path.get_base_dir().path_join(info.network + ".json")
		var network: Variant = JSON.parse_string(FileAccess.get_file_as_string(source))
		if not network is Dictionary or network.get("road_surfaces", []).is_empty():
			return failed("No road surfaces in " + source)
		return {"ok": true, "key": key, "network": network}
	var parsed := Importer.parse(package.model)
	parsed.key = key
	return parsed


static func has_visual(package: Dictionary) -> bool:
	return not package.compiled or package.info.has("visual")


static func generate_visual(network: Dictionary, settings: Dictionary, tree: SceneTree, progress := Callable()) -> Dictionary:
	var config: Dictionary = settings.config
	var extras := Models.instantiate(config.get("models", []), settings.get("files", {}))
	if extras.has("error"):
		return failed(extras.error)
	var generated := SemanticScene.new().generate(network, config)
	generated.add_child(extras.root)
	var built := await Importer.prepare_scene(generated, false, tree, progress, false)
	if not built.ok:
		return built
	SemanticScene.Details.add_trees(generated, config, built)
	return built


static func load_visual(package: Dictionary, tree: SceneTree, batch := true,
		progress := Callable(), converting := Callable()) -> Dictionary:
	if package.has("draft_network"):
		return await generate_visual(package.draft_network, package.settings, tree, progress)
	if not has_visual(package):
		return failed("This map contains only road data.")
	var worker := Thread.new()
	var err := worker.start(_read_visual.bind(package, batch))
	if err != OK:
		return failed(error_string(err))
	while worker.is_alive():
		await tree.process_frame
	var parsed: Dictionary = worker.wait_to_finish()
	if not parsed.ok or parsed.get("cache_hit", false):
		return parsed
	if converting.is_valid():
		await converting.call()
	var built: Dictionary
	if parsed.has("network"):
		built = await generate_visual(parsed.network, package.settings, tree, progress)
		if not built.ok:
			return built
		built.procedural = {"version": SemanticScene.VERSION, "network": package.info.network, "config": package.settings.config}
	else:
		built = await Importer.build(parsed, tree, progress, batch)
	if not built.ok:
		return built
	var folder: String = package.path.get_base_dir()
	var temp := folder.path_join(".visual-%d.scn" % OS.get_process_id())
	err = Importer.save_visual(built, temp)
	if err == OK:
		var digest := FileAccess.get_sha256(temp)
		if digest.is_empty():
			err = ERR_FILE_CANT_READ
		else:
			err = DirAccess.rename_absolute(temp, folder.path_join(digest + ".scn"))
			if err == OK:
				package.info.merge({"visual": digest, "visual_source": parsed.key,
					"visual_version": Importer.VISUAL_VERSION, "engine": Engine.get_version_info().hex,
					"batch_vegetation": batch}, true)
				err = publish(package)
	if err != OK:
		built.scene.free()
		return failed("Cannot save scene package: " + error_string(err))
	built.cache_hit = false
	return built
