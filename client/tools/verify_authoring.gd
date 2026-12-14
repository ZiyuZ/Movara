extends SceneTree
## Native edits applied through the UI's draft boundary, without a simulation.

const Project := preload("res://scripts/editor/road_project.gd")
var failed := false


func check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		printerr("FAIL: ", message)


func _initialize() -> void:
	var draft := Project.new()
	var path := ProjectSettings.globalize_path("res://../assets/examples/district.movara.json")
	var issue := draft.read(path)
	if not issue.is_empty():
		printerr(issue)
		quit(1)
		return
	var compiler := MovaraSceneCompiler.new()
	var location: Dictionary = JSON.parse_string(compiler.road_station(draft.encode(), 5, 57.5))
	check(is_equal_approx(location.position[2], 3.5) and location.grade > 0, "Ramp query")
	check(compiler.road_station(draft.encode(), 5, -1).is_empty() and not compiler.last_error().is_empty(), "Invalid station")
	var original := draft.encode()
	var old := draft.details
	var from := draft.revision
	var edits := [
		{"kind": "roads", "id": 5, "set": {"ramp_length": 110}},
		{"kind": "trees", "id": old.trees[0].id, "move": [1, 0]},
		{"kind": "buildings", "id": old.buildings[0].id, "set": {"height": 18}},
		{"kind": "trees", "id": old.trees[2].id, "place": {"road": 1, "station": 40, "side": "right", "setback": 5}},
	]
	check(draft.apply_batch(edits, from, 5), draft.edit_error)
	check(draft.revision == from + 1 and draft.selected().ramp_length == 110, "One gesture must be one revision")
	check(draft.details.trees[0].position[0] == old.trees[0].position[0] + 1, "Tree translation")
	check(draft.details.buildings[0].height == 18, "Building height")
	check(draft.details.trees[2].position == [-140.0, -64.5, 0.0], "Roadside placement")
	check(is_same(old.trees[1], draft.details.trees[1]), "Unchanged records were copied into history")
	check(not draft.apply_batch(edits, from), "Stale edit accepted")
	draft.history(false)
	check(draft.encode() == original and draft.details == old and not draft.dirty(), "Undo lost original")
	var base := draft.revision
	edits.append({"kind": "roads", "id": 12345, "delete": true})
	check(not draft.apply_batch(edits, base), "Missing target accepted")
	check(draft.revision == base and draft.encode() == original and draft.details == old, "Partial mutation")
	draft.history(true)
	check(draft.selected().ramp_length == 110, "Failed edit erased redo")
	draft = Project.new()
	draft.add(Vector2(-100, 0), Vector2(100, 0))
	draft.add(Vector2.ZERO, Vector2(0, 80), 1)
	draft.change(1, {})
	check(draft.roads.is_empty(), "Dependent branch left behind")
	draft.history(false)
	check(draft.branch_of(1).id == 2, "Branch missing after undo")
	draft.fill_frontage()
	check(draft.details.streetscape and not draft.details.trees.is_empty(), draft.edit_error)
	draft.history(false)
	check(not draft.details.streetscape and draft.details.trees.is_empty(), "Partial infill after undo")
	# Opening an old map must not silently change its simulation. A gesture
	# that introduces a crossing opts in atomically, including undo and redo.
	var legacy := Project.new()
	var avenue := ProjectSettings.globalize_path("res://../assets/examples/avenue.movara.json")
	check(legacy.read(avenue).is_empty() and not legacy.grid and not legacy.dirty(), "Legacy source changed on open")
	var saved := legacy.encode()
	legacy.add(Vector2(0, -40), Vector2(0, 40))
	check(legacy.grid and legacy.junctions().size() == 1, "No automatic junction in an old draft")
	legacy.history(false)
	check(saved == legacy.encode() and not legacy.dirty(), "Undo did not restore the old source")
	legacy.history(true)
	check(legacy.grid and legacy.junctions().size() == 1, "Redo lost automatic junction")
	# Optional cross-process parity check using a previously generated CLI copy.
	var args := OS.get_cmdline_user_args()
	if not args.is_empty():
		var copy := Project.new()
		check(copy.read(args[0]).is_empty(), "Cannot open CLI copy")
		var reference := Project.new()
		check(reference.read(path).is_empty(), "Cannot open source")
		edits.pop_back()
		check(reference.apply_batch(edits, reference.revision), reference.edit_error)
		check(copy.encode() == reference.encode() and copy.details == reference.details, "CLI and client differ")
	print("Shared draft editing: ", "FAIL" if failed else "PASS")
	quit(int(failed))
