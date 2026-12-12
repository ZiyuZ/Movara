extends SceneTree

const Workspace := preload("res://scripts/editor/road_workspace.gd")
const Package := preload("res://scripts/scene_package.gd")
const Asset := preload("res://scripts/scene_asset.gd")
const Project := preload("res://scripts/editor/road_project.gd")
var folder := Package.project_root().path_join(".cache/editor/import-%d" % OS.get_process_id())
var failed := false


func _initialize() -> void:
	_run.call_deferred()


func _check(ok: bool, message: String) -> void:
	if not ok:
		printerr(message)
		failed = true


func _run() -> void:
	var editor := Workspace.new()
	root.add_child(editor)
	await process_frame
	await _verify(editor)
	editor.free()
	print("Editable import: ", "FAIL" if failed else "PASS")
	quit(1 if failed else 0)


func _verify(editor: Workspace) -> void:
	DirAccess.make_dir_recursive_absolute(folder)
	var source := folder.path_join("draft.xodr")
	var file := FileAccess.open(source, FileAccess.WRITE)
	var section := '<road name="arbitrary" length="80" id="8" junction="-1">
		<planView><geometry s="0" x="10" y="12" hdg="0" length="80"><line/></geometry></planView>
		<lanes><laneSection s="0">
		<left><lane id="1" type="driving"><width sOffset="0" a="3" b="0" c="0" d="0"/></lane></left>
		<right><lane id="-1" type="driving"><width sOffset="0" a="3" b="0" c="0" d="0"/></lane></right>
		</laneSection></lanes></road>'
	file.store_string('<OpenDRIVE><header revMajor="1" revMinor="8"/>' + section +
		section.replace('id="8"', 'id="9"').replace('y="12"', 'y="52"').replace('<line/>', '<arc curvature="0.01"/>') +
		section.replace('id="8"', 'id="10"').replace('<line/>', '<arc curvature="0.035"/>') + '</OpenDRIVE>')
	file.close()
	editor._import_asset(source)
	_check(editor._draft.size() == 2 and editor._report.dialog_text.contains("10: arc"), "Unexpected conversion: " + editor._status.text)
	if failed:
		return
	editor._report.hide()
	editor._accept_import()
	var project := editor.project
	_check(absf(project.roads[1].bend + 100 * (1.0 - cos(0.4))) < 0.0001, "Arc direction or sagitta lost")
	_check(project.roads[0].end == [90.0, 12.0], "Bad reference line")
	editor._history(false)
	_check(project.roads.is_empty(), "Cannot undo import")
	editor._history(true)
	project.change(1, {"forward": 2})
	var node := Node3D.new()
	var mesh := MeshInstance3D.new()
	mesh.mesh = BoxMesh.new()
	mesh.name = "Roads_Road"
	mesh.set_meta("extras", {"movara_role": "sidewalk"})
	var material := StandardMaterial3D.new()
	material.resource_name = "Metal"
	material.set_meta("extras", {"movara_material": "dielectric"})
	mesh.mesh.material = material
	node.add_child(mesh)
	mesh.owner = node
	var path := folder.path_join("static.glb")
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	_check(doc.append_from_scene(node, state) == OK and doc.write_to_filesystem(state, path) == OK, "Cannot prepare model")
	node.free()
	var decoded := await Package.Importer.decode_model(Package.Importer.parse(path))
	_check(decoded.ok, decoded.get("error", ""))
	if decoded.ok:
		var surface: MeshInstance3D = decoded.scene.find_children("*", "MeshInstance3D", true, false)[0]
		_check(Asset.role(surface) == Asset.Role.SIDEWALK, "GLB extras lost the surface type")
		_check(Asset.material_kind(surface.get_active_material(0)) == Asset.MaterialKind.DIELECTRIC, "GLB extras lost the material type")
		decoded.scene.free()
	editor._import_asset(path)
	_check(project.models.size() == 1, editor._status.text)
	if failed:
		return
	editor._models._fields[0].value = 42
	editor._models._fields[4].value = 2.5
	editor._models._tint.color = Color("#abc123")
	editor._models._apply()
	editor._models.hide()
	_check(project.models[0].position[0] == 42 and project.models[0].scale == 2.5, "Model edit lost")
	var origin := editor.canvas._screen(Vector2(42, project.models[0].position[1]))
	editor.canvas._begin(origin)
	var release := InputEventMouseButton.new()
	release.button_index = MOUSE_BUTTON_LEFT
	release.position = origin + Vector2(20, 0)
	editor.canvas._gui_input(release)
	_check(project.models[0].position[0] > 42, "Model drag failed")
	editor._history(false)
	_check(project.models[0].position[0] == 42, "Cannot undo model drag")
	var saved := folder.path_join("copy.movara.json")
	_check(project.save(saved).is_empty(), "Cannot save")
	DirAccess.remove_absolute(path)
	project.edit_model(0, {})
	project.history(false)
	_check(not project.dirty(), "Model undo did not restore saved state")
	var copy := Project.new()
	var issue := copy.read(saved)
	_check(issue.is_empty() and copy.encode() == project.encode(), "Cannot reopen: " + issue)
	var entry := Package.source(saved)
	entry.output = folder.path_join("package")
	var package := Package.prepare(entry)
	_check(package.ok, package.get("error", ""))
	if failed:
		return
	for i in 2:
		var built := await Package.load_visual(package, self)
		_check(built.ok and built.cache_hit == (i == 1), built.get("error", "Cache mismatch"))
		if not built.ok:
			return
		var count := 0
		for part: MeshInstance3D in built.scene.find_children("*", "MeshInstance3D", true, false):
			if Asset.role(part) == Asset.Role.MODEL:
				count += 1
				_check(part.get_parent().position.x == 42 and part.get_parent().scale.x == 2.5, "Incorrect placement")
				_check(part.get_active_material(0).albedo_color.to_html(false) == "abc123", "Tint mismatch")
		_check(count == 1 and built.collider_meshes == 1, "A prop was interpreted as a road")
		built.scene.free()
	entry.name = "Renamed"
	_check(not Package.match_remote([entry], package.info.network).is_empty(), "Remote lookup used a label")
	_check(Package.match_remote([entry], "0".repeat(64)).is_empty(), "Wrong network accepted")
	var wrong := FileAccess.open(copy.files[copy.models[0].asset], FileAccess.WRITE)
	wrong.store_string("invalid")
	wrong.close()
	_check(not copy.read(saved).is_empty() and copy.models.size() == 1, "Damaged geometry replaced draft")
