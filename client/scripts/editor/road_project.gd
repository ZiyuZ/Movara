extends RefCounted
## Rust applies edits. The workspace owns local resources, selection and undo history.

const Models := preload("res://scripts/scene_models.gd")

const Details := preload("res://scripts/semantic_details.gd")
var _compiler := MovaraSceneCompiler.new()
var edit_error := ""
var details: Dictionary = Details.read_config("").config
var _saved_details := details
var grid := true
var _saved_grid := true
var models: Array = []
var files := {}
var _saved_models: Array = []
var roads: Array = []
var selection := 0
var revision := 0
var path := ""
var _saved: Array = []
var _next_id := 1
var _undo: Array[Dictionary] = []
var _redo: Array[Dictionary] = []


func dirty() -> bool:
	return details != _saved_details or grid != _saved_grid or roads != _saved or models != _saved_models


func selected() -> Dictionary:
	for road: Dictionary in roads:
		if road.id == selection:
			return road
	return {}


func branch_of(id: int) -> Dictionary:
	for road: Dictionary in roads:
		if road.get("branch_of", 0) == id:
			return road
	return {}


func _allocate_id() -> int:
	if _next_id > 9007199254740991:
		_next_id = 1
	while roads.any(func(road: Dictionary) -> bool: return road.id == _next_id):
		_next_id += 1
	var id := _next_id
	_next_id += 1
	return id


# Resolve UI selections to stable IDs before crossing the native boundary.
static func _add(kind: String, id: Variant, fields: Dictionary) -> Dictionary:
	var values := fields.duplicate()
	values.erase("id")
	return {"kind": kind, "id": id, "add": values}


static func _update(kind: String, id: Variant, patch: Dictionary) -> Dictionary:
	if patch.is_empty():
		return {"kind": kind, "id": id, "delete": true}
	return {"kind": kind, "id": id, "set": patch}


func add(a: Vector2, b: Vector2, parent_id := 0) -> void:
	var id := _allocate_id()
	var fields := {"start": [a.x, a.y], "end": [b.x, b.y], "forward": 1, "reverse": 1}
	if parent_id > 0:
		fields.branch_of = parent_id
	_geometry(_add("roads", id, fields), id)


func change(id: int, patch: Dictionary) -> void:
	if id > 0:
		var edit := _update("roads", id, patch)
		if patch.has("start") or patch.has("end"):
			_geometry(edit, id)
		else:
			apply_batch([edit], revision, 0 if patch.is_empty() else id)


# Legacy sources retain their original compilation until a drawing gesture.
func _geometry(edit: Dictionary, id: int) -> void:
	var edits := []
	if not grid:
		edits.append({"kind": "project", "id": 0, "set": {"grid": true}})
	edits.append(edit)
	apply_batch(edits, revision, id)


func import_roads(items: Array) -> void:
	var edits := []
	for road: Dictionary in items:
		var fields := road.duplicate()
		fields.forward = int(road.forward)
		fields.reverse = int(road.reverse)
		edits.append(_add("roads", _allocate_id(), fields))
	apply_batch(edits, revision, 0)


func import_model(source: String, origin: Vector2) -> String:
	var geometry := Models.load_geometry(source)
	if geometry.has("error"):
		return geometry.error
	var id := 1
	for item: Dictionary in models:
		id = maxi(id, item.id + 1)
	var model := {"asset": geometry.digest, "position": [origin.x, origin.y, 0.0],
		"yaw": 0.0, "scale": 1.0, "tint": "ffffff"}
	if not apply_batch([_add("models", id, model)], revision, 0, geometry.digest):
		return edit_error
	files.get_or_add(geometry.digest, source)
	return ""


func edit_model(index: int, patch: Dictionary) -> void:
	apply_batch([_update("models", models[index].id, patch)], revision, 0)


func fill_frontage(options := {}) -> bool:
	return apply_batch([{"kind": "scene", "id": 0, "fill": options}], revision, selection)


func junctions() -> Array:
	var raw := _compiler.junction_options(encode())
	if raw.is_empty():
		edit_error = _compiler.last_error()
	return [] if raw.is_empty() else JSON.parse_string(raw)


func sight_line(a: Vector3, b: Vector3) -> Dictionary:
	var raw := _compiler.sight_line(JSON.stringify(details, "", true, true), a, b)
	edit_error = _compiler.last_error()
	return {} if raw.is_empty() else JSON.parse_string(raw)


func edit_detail(kind: String, index: int, patch: Dictionary) -> void:
	var edit := _add(kind, patch.id, patch) if index < 0 else _update(kind, details[kind][index].id, patch)
	apply_batch([edit], revision, selection)


# JSON decodes all numbers as floats. Keep identities and lane counts integral
# for the next command, and reuse immutable records across undo snapshots.
static func _normalize(items: Array, previous: Array, kind: String) -> Array:
	var old := {}
	for item: Dictionary in previous:
		old[item.id] = item
	for i in items.size():
		var item: Dictionary = items[i]
		if kind == "roads":
			for key in ["id", "forward", "reverse", "branch_of"]:
				if item.has(key):
					item[key] = int(item[key])
			for rule: Dictionary in item.get("turns", []):
				rule.cross = int(rule.cross)
				rule.lane = int(rule.lane)
		elif kind == "models":
			item.id = int(item.id)
		if old.get(item.id) == item:
			items[i] = old[item.id]
	return previous if items == previous else items


func apply_batch(edits: Array, expected_revision: int, selected_id := 0, imported_asset := "") -> bool:
	if expected_revision != revision:
		edit_error = "Draft changed. Preview the edits again."
		return false
	var raw := _compiler.edit_draft(encode(), JSON.stringify(details, "", true, true),
			JSON.stringify(edits, "", true, true))
	var candidate := _candidate(raw, imported_asset)
	if candidate.is_empty():
		return false
	_accept(candidate, selected_id)
	return true


func preview_batch(source: String) -> Dictionary:
	var raw := _compiler.preview_draft(encode(), JSON.stringify(details, "", true, true), source)
	return _candidate(raw, "")


func accept_preview(candidate: Dictionary) -> bool:
	if candidate.get("owner") != get_instance_id() or candidate.get("revision") != revision:
		edit_error = "Draft changed. Preview the edits again."
		return false
	edit_error = ""
	_accept(candidate, 0)
	return true


func _candidate(raw: String, imported_asset: String) -> Dictionary:
	edit_error = _compiler.last_error()
	if raw.is_empty():
		return {}
	var result: Dictionary = JSON.parse_string(raw)
	var data: Dictionary = result.project
	var instances := _normalize(data.get("models", []), models, "models")
	for model: Dictionary in instances:
		if not files.has(model.asset) and model.asset != imported_asset:
			edit_error = "Missing model asset: " + model.asset
			return {}
	var appearance: Dictionary = result.scene
	appearance.seed = int(appearance.seed)
	for kind in ["trees", "buildings", "plazas"]:
		appearance[kind] = _normalize(appearance[kind], details[kind], kind)
	return {"owner": get_instance_id(), "revision": revision, "roads": _normalize(data.roads, roads, "roads"),
			"models": instances, "grid": data.get("grid", false), "details": appearance, "changes": result.get("changes", [])}


func _accept(candidate: Dictionary, selected_id: int) -> void:
	_commit(candidate.roads, selected_id, candidate.models, candidate.grid, candidate.details)


func _commit(next: Array, id: int, instances: Array, next_grid: bool, appearance: Dictionary) -> void:
	if appearance == details and roads == next and instances == models and grid == next_grid:
		return
	_undo.append({"roads": roads, "selection": selection, "models": models, "grid": grid, "details": details})
	_redo.clear()
	details = appearance
	grid = next_grid
	roads = next
	models = instances
	selection = id
	revision += 1


func history(redo: bool) -> void:
	edit_error = ""
	var source := _redo if redo else _undo
	var target := _undo if redo else _redo
	if source.is_empty():
		return
	target.append({"roads": roads, "selection": selection, "models": models, "grid": grid, "details": details})
	var state: Dictionary = source.pop_back()
	details = state.details
	grid = state.grid
	roads = state.roads
	models = state.models
	selection = state.selection
	revision += 1


func encode() -> String:
	var data := {"version": 1, "roads": roads}
	if grid:
		data.grid = true
	if not models.is_empty():
		data.models = models
	return JSON.stringify(data, "\t", true, true)


func save(file_path: String) -> String:
	var issue := Models.store(models, files, file_path)
	if not issue.is_empty():
		return issue
	var temporary := file_path + ".%d.tmp" % OS.get_process_id()
	var file := FileAccess.open(temporary, FileAccess.WRITE)
	if not file:
		return error_string(FileAccess.get_open_error())
	file.store_string(encode() + "\n")
	file.flush()
	var error := file.get_error()
	file.close()
	if error == OK:
		error = DirAccess.rename_absolute(temporary, file_path)
	if error != OK:
		DirAccess.remove_absolute(temporary)
		return error_string(error)
	mark_saved(file_path)
	return ""


func mark_saved(file_path: String) -> void:
	path = file_path
	for item: Dictionary in models:
		files[item.asset] = Models.asset_path(path, item.asset)
	_saved_details = details
	_saved_grid = grid
	_saved_models = models
	_saved = roads


func read(file_path: String) -> String:
	var file := FileAccess.open(file_path, FileAccess.READ)
	if not file:
		return error_string(FileAccess.get_open_error())
	var appearance := Details.read_config(file_path.trim_suffix(".movara.json") + ".scene.json")
	if not appearance.ok:
		return appearance.error
	var raw := _compiler.edit_draft(file.get_as_text(), JSON.stringify(appearance.config, "", true, true), "[]")
	if raw.is_empty():
		return _compiler.last_error()
	var data: Dictionary = JSON.parse_string(raw).project
	_normalize(data.roads, [], "roads")
	var next_id := 1
	for road: Dictionary in data.roads:
		next_id = maxi(next_id, road.id + 1)
	var sources := {}
	var issue := Models.validate(data.get("models", []), file_path, sources)
	if not issue.is_empty():
		return issue
	edit_error = ""
	details = appearance.config
	grid = data.get("grid", false)
	files = sources
	models = data.get("models", [])
	_saved_details = details
	_saved_grid = grid
	_saved_models = models
	roads = data.roads
	_saved = roads
	path = file_path
	_next_id = next_id
	selection = 0
	_undo.clear()
	_redo.clear()
	revision += 1
	return ""
