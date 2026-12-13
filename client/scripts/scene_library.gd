extends RefCounted
## A committed revision owns all inputs. Only the derived network and visuals live in cache.
const Package := preload("res://scripts/scene_package.gd")
const Project := preload("res://scripts/editor/road_project.gd")

var root := ProjectSettings.globalize_path("user://scenes")


func entries(removed := false) -> Array[Dictionary]:
	var latest := {}
	var recent := _recent()
	if DirAccess.dir_exists_absolute(root):
		for folder in DirAccess.get_directories_at(root):
			var path := root.path_join(folder)
			if folder.length() != 41 or folder[32] != "-" or not FileAccess.file_exists(path.path_join("entry.json")):
				continue
			if removed != FileAccess.file_exists(_trash_path(folder.left(32))):
				continue
			var info: Variant = JSON.parse_string(FileAccess.get_file_as_string(path.path_join("entry.json")))
			if not info is Dictionary or not info.get("name") is String or not info.get("can_run") is bool or not info.get("file") is String or not _safe(info.file) or "/" in info.file:
				push_error("Invalid scene record: " + path)
				continue
			var id := folder.left(32)
			var revision := folder.right(8).to_int()
			if not latest.has(id) or revision > latest[id].revision:
				latest[id] = _entry(path, id, revision, info)
	var result: Array[Dictionary] = []
	result.assign(latest.values())
	result.sort_custom(func(a, b):
		var left := recent.find(a.id)
		var right := recent.find(b.id)
		if left == right:
			return a.updated > b.updated
		return left >= 0 and (right < 0 or left < right))
	return result


func _trash_path(id: String) -> String:
	return root.path_join(id + ".removed")


func set_removed(entry: Dictionary, removed: bool) -> Error:
	var id: String = entry.id
	if id.length() != 32 or not id.is_valid_hex_number(false):
		return ERR_INVALID_PARAMETER
	var marker := _trash_path(id)
	if removed:
		return _write(marker, str(Time.get_unix_time_from_system()))
	return DirAccess.remove_absolute(marker)


func _recent() -> Array:
	var path := root.path_join("recent.json")
	if FileAccess.file_exists(path):
		var data: Variant = JSON.parse_string(FileAccess.get_file_as_string(path))
		if data is Array:
			return data
	return []


func remember(id: String) -> void:
	var recent := _recent()
	recent.erase(id)
	recent.push_front(id)
	var path := root.path_join("recent.json")
	var error := _write(path + ".tmp", JSON.stringify(recent.slice(0, 20)))
	if error == OK:
		error = DirAccess.rename_absolute(path + ".tmp", path)
	if error != OK:
		push_warning("Cannot save recent scenes: " + error_string(error))


func _entry(folder: String, id: String, revision: int, info: Dictionary) -> Dictionary:
	var entry := Package.source(folder.path_join("input").path_join(info.file))
	entry.name = info.name
	entry.file = info.file
	entry.can_run = info.can_run
	entry.issue = info.get("issue", "")
	entry.id = id
	entry.revision = revision
	entry.editable = entry.source.ends_with(".movara.json")
	entry.updated = FileAccess.get_modified_time(folder.path_join("entry.json"))
	return entry


func _safe(relative: String) -> bool:
	for part in relative.replace("\\", "/").split("/"):
		if part in ["", ".", ".."] or not part.is_valid_filename() or part.ends_with(".") or part != part.strip_edges():
			return false
	return not relative.is_absolute_path() and "\\" not in relative


func _write(path: String, data: String) -> Error:
	var file := FileAccess.open(path, FileAccess.WRITE)
	if not file:
		return FileAccess.get_open_error()
	var ok := file.store_string(data)
	file.flush()
	return file.get_error() if ok else ERR_FILE_CANT_WRITE


func _copy(source: String, target: String) -> Error:
	var error := DirAccess.make_dir_recursive_absolute(target.get_base_dir())
	if error == OK:
		error = DirAccess.copy_absolute(source, target)
	return error


func _collect(path: String, target: String, project: Project = null) -> String:
	var error := DirAccess.make_dir_recursive_absolute(target)
	if error != OK:
		return error_string(error)
	var draft := project != null or path.ends_with(".movara.json")
	var file := "roads.movara.json" if project else path.get_file()
	var dest := target.path_join(file)
	if project:
		error = _write(dest, project.encode() + "\n")
	else:
		if not draft and not path.ends_with(".xodr"):
			return "Choose an OpenDRIVE or Movara project file."
		error = _copy(path, dest)
	if error != OK:
		return "Cannot copy source: " + error_string(error)
	if project:
		error = _write(dest.trim_suffix(".movara.json") + ".scene.json", JSON.stringify(project.details, "", true, true))
		if error != OK:
			return error_string(error)
	elif not path.is_empty():
		var sidecar := (path.trim_suffix(".movara.json") if draft else path.get_basename()) + ".scene.json"
		if FileAccess.file_exists(sidecar):
			var out := (dest.trim_suffix(".movara.json") if draft else dest.get_basename()) + ".scene.json"
			error = _copy(sidecar, out)
			if error != OK:
				return error_string(error)
	if draft:
		if project:
			return Package.Models.store(project.models, project.files, dest)
		# Staging runs on a Godot worker. Only collect resources here.
		var settings := Package.scene_settings(path)
		if not settings.ok:
			return settings.error
		return Package.Models.store(settings.config.models, settings.files, dest)
	var model: String = Package.source(path).model
	if not model.is_empty():
		var deps := Package.visual_dependencies(model)
		if not deps.ok:
			return deps.error
		for relative: String in [model.get_file()] + deps.files:
			if not _safe(relative):
				return "Keep model dependencies inside the scene folder: " + relative
			error = _copy(path.get_base_dir().path_join(relative), target.path_join(relative))
			if error != OK:
				return "Cannot copy %s: %s" % [relative, error_string(error)]
	return ""


func _cleanup(folder: String) -> void:
	if not DirAccess.dir_exists_absolute(folder):
		return
	for file in DirAccess.get_files_at(folder):
		DirAccess.remove_absolute(folder.path_join(file))
	for sub in DirAccess.get_directories_at(folder):
		_cleanup(folder.path_join(sub))
	DirAccess.remove_absolute(folder)


func _token() -> String:
	return Crypto.new().generate_random_bytes(16).hex_encode()


func export_scene(entry: Dictionary, parent: String) -> Dictionary:
	var destination := parent.path_join(entry.name.validate_filename() + "-" + entry.id.left(6) + "-r" + str(entry.revision))
	if DirAccess.dir_exists_absolute(destination):
		return Package.failed("Destination already exists: " + destination)
	var error := DirAccess.make_dir_absolute(destination)
	if error != OK:
		return Package.failed("Cannot create export folder: " + error_string(error))
	var issue := _collect(entry.source, destination)
	if not issue.is_empty():
		_cleanup(destination)
		return Package.failed(issue)
	return {"ok": true, "path": destination}


func rename_scene(entry: Dictionary, title: String) -> Error:
	if title.strip_edges().is_empty():
		return ERR_INVALID_PARAMETER
	var record: String = entry.source.get_base_dir().get_base_dir().path_join("entry.json")
	var info: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(record))
	info.name = title.strip_edges()
	var error := _write(record + ".tmp", JSON.stringify(info))
	if error == OK:
		error = DirAccess.rename_absolute(record + ".tmp", record)
	return error


func stage_source(path: String, project: Project = null, previous := {}) -> Dictionary:
	if not project and not _safe(path.get_file()):
		return Package.failed("Invalid scene file name")
	var id: String = previous.get("id", _token())
	var revision := int(previous.get("revision", 0)) + 1
	var folder := root.path_join("%s-%08d" % [id, revision])
	var error := DirAccess.make_dir_recursive_absolute(root)
	if error != OK:
		return Package.failed(error_string(error))
	# Reserve exclusively. Windows can reject renaming a populated directory.
	# Publish just a small commit record after the inputs are complete.
	error = DirAccess.make_dir_absolute(folder)
	if error != OK:
		return Package.failed("Cannot reserve scene revision. Save a copy. " + error_string(error))
	var issue := _collect(path, folder.path_join("input"), project)
	if not issue.is_empty():
		_cleanup(folder)
		return Package.failed(issue)
	var file := "roads.movara.json" if project else path.get_file()
	return {"ok": true, "id": id, "revision": revision, "folder": folder, "source": folder.path_join("input").path_join(file)}


func cancel(stage: Dictionary) -> void:
	if stage.ok and stage.folder.get_base_dir() == root and stage.folder.get_file() == "%s-%08d" % [stage.id, stage.revision] and not FileAccess.file_exists(stage.folder.path_join("entry.json")):
		_cleanup(stage.folder)
		_cleanup(Package.cache_path(stage.source))


# Call the extension only on the main thread. A structurally valid draft
# may still fail network compilation and be retained as an editable scene.
func _validate_stage(stage: Dictionary) -> String:
	if not stage.source.ends_with(".movara.json"):
		return ""
	var compiler := MovaraSceneCompiler.new()
	var sidecar: String = stage.source.trim_suffix(".movara.json") + ".scene.json"
	var details := FileAccess.get_file_as_string(sidecar) if FileAccess.file_exists(sidecar) else "{}"
	compiler.edit_draft(FileAccess.get_file_as_string(stage.source), details, "[]")
	return compiler.last_error()


func publish(stage: Dictionary, title := "") -> Dictionary:
	if not stage.ok:
		return stage
	var problem := _validate_stage(stage)
	if not problem.is_empty():
		cancel(stage)
		return Package.failed(problem)
	return _publish_record(stage, _prepare_record(stage, title))


func import_async(stage: Dictionary, title: String, tree: SceneTree, cancelled: Callable) -> Dictionary:
	if not stage.ok:
		return stage
	var problem := _validate_stage(stage)
	if not problem.is_empty():
		cancel(stage)
		return Package.failed(problem)
	var compiler := MovaraSceneCompiler.new()
	var issue := compiler.begin_compile(stage.source, Package.cache_path(stage.source))
	if not issue.is_empty():
		cancel(stage)
		return Package.failed(issue)
	var digest := "pending"
	while digest == "pending":
		await tree.process_frame
		digest = compiler.poll_compile()
	if cancelled.call():
		cancel(stage)
		return Package.failed("Cancelled")
	# JSON decoding and thumbnail sampling can dominate the cost on large networks.
	var compiled := Package.failed(compiler.last_error()) if digest.is_empty() else {"ok": true, "digest": digest}
	var worker := Thread.new()
	var error := worker.start(_prepare_record.bind(stage, title, compiled))
	if error != OK:
		cancel(stage)
		return Package.failed(error_string(error))
	while worker.is_alive():
		await tree.process_frame
	var record: Dictionary = worker.wait_to_finish()
	if cancelled.call():
		cancel(stage)
		return Package.failed("Cancelled")
	return _publish_record(stage, record)


func _publish_record(stage: Dictionary, result: Dictionary) -> Dictionary:
	if result.ok:
		var error := DirAccess.rename_absolute(stage.folder.path_join("entry.tmp"), stage.folder.path_join("entry.json"))
		if error == OK:
			return {"ok": true, "entry": _entry(stage.folder, stage.id, stage.revision, result.info)}
		result = Package.failed("Cannot publish scene revision: " + error_string(error))
	cancel(stage)
	return result


func _prepare_record(stage: Dictionary, title: String, compiled := {}) -> Dictionary:
	var id: String = stage.id
	var revision: int = stage.revision
	var final_path: String = stage.folder
	var source := Package.source(stage.source)
	var info := {"name": title.strip_edges() if not title.strip_edges().is_empty() else source.name,
		"file": stage.source.get_file(), "can_run": true}
	var entry := _entry(final_path, id, revision, info)
	var settings := Package.scene_settings(source.source)
	if not settings.ok:
		return settings
	if entry.editable:
		info.can_run = settings.has_roads
	var error := OK
	if info.can_run:
		source.output = entry.output
		var package := Package.open(source, compiled)
		if not package.ok:
			if not entry.editable:
				return package
			info.can_run = false
			info.issue = package.error
		else:
			var network: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(source.output.path_join(package.info.network + ".json")))
			var lines := []
			for lane in network.driving_lanes:
				var points := []
				for i in lane.polyline.size():
					if i % 4 == 0 or i == lane.polyline.size() - 1:
						var point: Dictionary = lane.polyline[i]
						points.append([point.x, point.y])
				if points.size() > 1:
					lines.append(points)
			error = _write(stage.folder.path_join("preview.json"), JSON.stringify(lines))
	if error == OK:
		error = _write(stage.folder.path_join("entry.tmp"), JSON.stringify(info))
	if error != OK:
		return Package.failed("Cannot prepare scene revision: " + error_string(error))
	return {"ok": true, "info": info}


func save(project: Project, title: String, previous := {}) -> Dictionary:
	var result := publish(stage_source(project.path, project, previous), title)
	if result.ok:
		remember(result.entry.id)
		project.mark_saved(result.entry.source)
	return result
