extends RefCounted
## Each gesture replaces an array and only the road it changed. Published records are immutable.

const Models := preload("res://scripts/scene_models.gd")

const Details := preload("res://scripts/semantic_details.gd")
var details: Dictionary = Details.read_config("").config
var _saved_details := details
var grid := false
var _saved_grid := false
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


func add(a: Vector2, b: Vector2, parent_id := 0) -> void:
	var next := roads.duplicate()
	var road := {"id": _allocate_id(), "start": [a.x, a.y], "end": [b.x, b.y], "forward": 1, "reverse": 1}
	if parent_id > 0:
		road.branch_of = parent_id
	next.append(road)
	_commit(next, road.id)


func change(id: int, patch: Dictionary) -> void:
	for i in roads.size():
		if roads[i].id == id:
			var next := roads.duplicate()
			if patch.is_empty():
				# Deleting a main road also removes its branch in this undo step.
				next = roads.filter(func(road: Dictionary) -> bool:
					return road.id != id and road.get("branch_of", 0) != id)
			else:
				next[i] = roads[i].merged(patch, true)
			_commit(next, 0 if patch.is_empty() else id)
			return


func import_roads(items: Array) -> void:
	var next := roads.duplicate()
	for item: Dictionary in items:
		item = item.duplicate()
		item.forward = int(item.forward)
		item.reverse = int(item.reverse)
		item.id = _allocate_id()
		next.append(item)
	_commit(next, 0)


func import_model(source: String, origin: Vector2) -> String:
	var geometry := Models.load_geometry(source)
	if geometry.has("error"):
		return geometry.error
	var id := 1
	for item: Dictionary in models:
		id = maxi(id, item.id + 1)
	files.get_or_add(geometry.digest, source)
	var model := {"id": id, "asset": geometry.digest, "position": [origin.x, origin.y, 0.0],
		"yaw": 0.0, "scale": 1.0, "tint": "ffffff"}
	_commit(roads, 0, models + [model])
	return ""


func edit_model(index: int, patch: Dictionary) -> void:
	var next := models.duplicate()
	if patch.is_empty():
		next.remove_at(index)
	else:
		next[index] = models[index].merged(patch, true)
	_commit(roads, 0, next)


func set_grid(enabled: bool) -> void:
	_commit(roads, selection, models, enabled)


func set_details(next: Dictionary) -> void:
	_commit(roads, selection, models, grid, next)


func edit_detail(kind: String, index: int, patch: Dictionary) -> void:
	var items: Array = details[kind].duplicate()
	if index < 0:
		items.append(patch)
	elif patch.is_empty():
		items.remove_at(index)
	else:
		items[index] = items[index].merged(patch, true)
	set_details(details.merged({kind: items}, true))


func _commit(next: Array, id: int, instances := models, next_grid := grid, appearance := details) -> void:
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
	var json := JSON.new()
	if json.parse(file.get_as_text()) != OK:
		return json.get_error_message()
	var data: Variant = json.data
	if not data is Dictionary or data.size() != 2 + int(data.has("models")) + int(data.has("grid")) or not data.get("grid", false) is bool or not _integer(data.get("version"), 1) or not data.get("roads") is Array:
		return "Expected a Movara road project (v1)."
	var ids := {}
	var branches := {}
	var next_id := 1
	for road in data.roads:
		if not road is Dictionary or not _integer(road.get("id"), 9007199254740991):
			return "Invalid road record."
		road.id = int(road.id)
		if ids.has(road.id):
			return "Duplicate road ID %d." % road.id
		if road.has("branch_of"):
			if not _integer(road.branch_of, 9007199254740991):
				return "Invalid parent for road %d." % road.id
			road.branch_of = int(road.branch_of)
			if branches.has(road.branch_of):
				return "Road %d can have only one branch." % road.branch_of
			branches[road.branch_of] = road.id
		if road.has("branch_of") and data.get("grid", false):
			return "Grid mode requires independent reference lines."
		if road.size() != 5 + int(road.has("branch_of")) + int(road.has("bend")) + int(road.has("elevation")) + int(road.has("ramp_length")):
			return "Invalid fields on road %d." % road.id
		ids[road.id] = road
		next_id = maxi(next_id, road.id + 1)
		for key in ["forward", "reverse"]:
			if not _integer(road.get(key), 4):
				return "Invalid lane count on road %d." % road.id
			road[key] = int(road[key])
		for key in ["start", "end"]:
			var point: Variant = road.get(key)
			if not point is Array or point.size() != 2:
				return "Missing endpoint on road %d." % road.id
			for value in point:
				if not value is float or not is_finite(value) or absf(value) > 10000000.0:
					return "Invalid coordinate on road %d." % road.id
		var distance := Vector2(road.start[0], road.start[1]).distance_to(Vector2(road.end[0], road.end[1]))
		for key in ["bend", "elevation", "ramp_length"]:
			if road.has(key) and (not road[key] is float or not is_finite(road[key])):
				return "Invalid %s on road %d." % [key, road.id]
		if distance < 10.0 or distance > 5000.0:
			return "Road %d must be 10 to 5000 m long." % road.id
	for parent_id in branches:
		if not ids.has(parent_id) or ids[parent_id].has("branch_of"):
			return "Road %d needs a valid main road." % branches[parent_id]
	var sources := {}
	var issue := Models.validate(data.get("models", []), file_path, sources)
	if not issue.is_empty():
		return issue
	var appearance := Details.read_config(file_path.trim_suffix(".movara.json") + ".scene.json")
	if not appearance.ok:
		return appearance.error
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


static func _integer(value: Variant, maximum: int) -> bool:
	return value is float and value >= 1 and value <= maximum and value == floorf(value)
