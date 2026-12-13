extends SceneTree
## Native edits applied through the UI's draft boundary, without a simulation.

const Project := preload("res://scripts/editor/road_project.gd")
const Frontage := preload("res://scripts/editor/frontage.gd")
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
	]
	check(draft.apply_batch(edits, from, 5), draft.edit_error)
	check(draft.revision == from + 1 and draft.selected().ramp_length == 110, "One gesture must be one revision")
	check(draft.details.trees[0].position[0] == old.trees[0].position[0] + 1, "Tree translation")
	check(draft.details.buildings[0].height == 18, "Building height")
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
	draft.append_frontage(Frontage.fill(draft.roads, draft.details))
	check(draft.details.streetscape and not draft.details.trees.is_empty(), draft.edit_error)
	draft.history(false)
	check(not draft.details.streetscape and draft.details.trees.is_empty(), "Partial infill after undo")
	print("Shared draft editing: ", "FAIL" if failed else "PASS")
	quit(int(failed))
