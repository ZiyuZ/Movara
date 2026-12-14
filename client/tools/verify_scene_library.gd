extends SceneTree

const Library := preload("res://scripts/scene_library.gd")
const Project := preload("res://scripts/editor/road_project.gd")
const Package := preload("res://scripts/scene_package.gd")
var library := Library.new()
var failed := false


func check(ok: bool, reason: String) -> void:
	if not ok:
		failed = true
		printerr("FAIL: ", reason)


func _initialize() -> void:
	var test := Package.project_root().path_join(".cache/library-" + library._token())
	library.root = test.path_join("scenes")
	var example := Package.project_root().path_join("assets/examples/junction.movara.json")
	var path := test.path_join("original/junction.movara.json")
	check(library._collect(example, path.get_base_dir()).is_empty(), "Prepare input")
	var stage := library.stage_source(path)
	check(stage.ok and library.entries().is_empty(), "Staging must be invisible")
	library.cancel(stage)
	check(not DirAccess.dir_exists_absolute(stage.folder), "Cancel")
	check(not library.publish(library.stage_source(path + ".missing")).ok, "Missing source")
	library._write(path.trim_suffix(".movara.json") + ".scene.json", "[]")
	check(not library.publish(library.stage_source(path)).ok and library.entries().is_empty(), "Invalid sidecar")
	library._collect(example, path.get_base_dir())
	var imported := library.publish(library.stage_source(path))
	if not imported.ok:
		printerr(imported)
		quit(1)
		return
	var entry: Dictionary = imported.entry
	library._cleanup(path.get_base_dir())
	library._cleanup(entry.output)
	library = Library.new()
	library.root = test.path_join("scenes")
	check(library.entries().size() == 1 and Package.open(library.entries()[0]).ok, "Rebuild without original")
	var project := Project.new()
	check(project.read(entry.source).is_empty(), "Open")
	project.change(1, {"forward": 3})
	var saved := library.save(project, "Changed", entry)
	check(saved.ok and not project.dirty() and saved.entry.revision == 2, "Save " + str(saved))
	if not saved.ok:
		quit(1)
		return
	check(library.entries().size() == 1 and library.entries()[0].id == entry.id, "Stable ID")
	check(not library.save(project, "Stale", entry).ok, "Conflicting save")
	check(not Package.scene_settings(project.path).config.trees.is_empty(), "Sidecar lost")
	check(library.rename_scene(saved.entry, "Renamed") == OK and library.entries()[0].name == "Renamed", "Rename")
	var exported := library.export_scene(saved.entry, test)
	if not exported.ok:
		printerr(exported)
		quit(1)
		return
	check(not library.export_scene(saved.entry, test).ok, "Export collision")
	var copy := library.publish(library.stage_source(exported.path.path_join(saved.entry.file)))
	check(copy.ok and copy.entry.id != entry.id and library.entries().size() == 2, "Round trip")
	check(project.read(entry.source).is_empty() and project.roads[0].forward == 2, "Original changed")
	check(not library.save(Project.new(), "Empty").entry.can_run, "Blank draft")
	library.remember(copy.entry.id)
	check(library.entries()[0].id == copy.entry.id, "Recent scene selection")
	var conflict := Project.new()
	conflict.add(Vector2.ZERO, Vector2(90, 0))
	conflict.add(Vector2(20, -30), Vector2(20, 30))
	var crossing := library.save(conflict, "Four-way junction")
	check(crossing.ok and crossing.entry.can_run, "Automatic junction not runnable")
	conflict.add(Vector2(24, -30), Vector2(24, 30))
	var draft := library.save(conflict, "Conflicting roads")
	check(draft.ok and not draft.entry.can_run and not draft.entry.issue.is_empty(), "Keep editable conflict " + str(draft))
	for item in [entry, saved.entry, copy.entry, crossing.get("entry", entry), draft.get("entry", entry)]:
		library._cleanup(item.output)
	library._cleanup(test)
	if not failed:
		print("PASS: scene library")
	quit(int(failed))
