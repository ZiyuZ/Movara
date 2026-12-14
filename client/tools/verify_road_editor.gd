extends SceneTree
## Run without --headless for screenshots in .cache/editor.

const Asset := preload("res://scripts/scene_asset.gd")
const Main := preload("res://scripts/main.gd")

class TestConfig extends "res://scripts/client_config.gd":
	func sync_boot_window_override() -> Error:
		return OK

var app: Main
var failed := false
var output := ProjectSettings.globalize_path("res://../.cache/editor/")
var graphical := DisplayServer.get_name() != "headless"


func _initialize() -> void:
	_run.call_deferred()


func _check(ok: bool, message: String) -> void:
	if not ok:
		failed = true
		printerr("FAIL: ", message)


func _buildings(view: Node) -> Array:
	return view.find_children("*", "MeshInstance3D", true, false).filter(
		func(mesh: Node) -> bool: return Asset.role(mesh) == Asset.Role.BUILDING)


func _shot(title: String) -> void:
	if graphical:
		await process_frame
		await RenderingServer.frame_post_draw
		_check(root.get_texture().get_image().save_png(output + title + ".png") == OK, "Screenshot failed")


func _mouse(point: Vector2, pressed: bool) -> void:
	var event := InputEventMouseButton.new()
	event.position = point
	event.button_index = MOUSE_BUTTON_LEFT
	event.pressed = pressed
	root.push_input(event, true)


func _key(code: Key) -> void:
	var event := InputEventKey.new()
	event.keycode = code
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)


func _run() -> void:
	create_timer(40).timeout.connect(func() -> void: quit(1))
	if not graphical:
		root.size = Vector2i(1280, 720)
	DirAccess.make_dir_recursive_absolute(output)
	var prefix := output + str(OS.get_process_id())
	var path := prefix + ".movara.json"
	app = load("res://scenes/main.tscn").instantiate()
	app._client_config = TestConfig.new(prefix + ".json")
	var config := app._client_config.values
	config.connection.last_map = Main.BUILT_IN_MAP
	config.connection.start_paused = true
	config.connection.startup_view = "flat_2d"
	config.ui.flat_2d_only = true
	root.add_child(app)
	for i in 180:
		await process_frame
		if app._launcher.visible or app._viewport_input_enabled():
			break
	if app._launcher.visible:
		await _shot("launcher")
		app._launcher._editor.pressed.emit()
		await process_frame
		_check(app.map_data.is_empty() and app._editor != null, "Blank launch required a world")
		app._editor.request_close()
		await process_frame
		await app._launch_local_from_overlay(Main.BUILT_IN_MAP, "IdmStandard")
	_check(not app.snapshot_data.is_empty(), "Missing baseline")
	var original := app._session
	var before := app.bridge.get_snapshot_json()
	app.is_running = true
	_check(app._command_palette.execute_command("file.editor"), "Editor unavailable")
	await process_frame
	await process_frame
	var editor := app._editor
	var project := editor.project
	var center := editor.canvas.get_global_rect().get_center()
	_mouse(center + Vector2(-320, 85), true)
	_mouse(center + Vector2(320, -85), false)
	_check(project.roads.size() == 1, "Drag did not create a road")
	if failed:
		quit(1)
		return
	editor._set_lanes(2, "forward")
	_check(project.selected().forward == 3 and project.selected().reverse == 1, "Direction changed")
	editor._history(false)
	_check(project.selected().forward == 1, "Undo failed")
	editor._history(true)
	await _shot("draft")
	_check(editor.project.save(path).is_empty(), "Fixture write failed")
	_check(not project.dirty(), "Save failed")
	editor._delete()
	var settings := FileAccess.open(prefix + ".scene.json", FileAccess.WRITE)
	settings.store_string(JSON.stringify({"buildings": [{"id": "office", "elevation": 0, "height": 12,
		"footprint": [[-30, 12], [-8, 12], [-8, 26], [-30, 26]]}],
		"trees": [{"id": "a", "position": [6, 16, 0], "height": 8, "crown_diameter": 5}]}))
	settings.close()
	editor._read(path)
	_check(project.roads.size() == 1 and project.selected().is_empty(), "Reopen failed")
	editor._read(prefix + ".json")
	_check(project.roads.size() == 1, "Invalid file replaced draft")
	editor.canvas.road_selected.emit(1)
	editor._set_lanes(1, "reverse")
	var zoom := editor.canvas._zoom
	editor._start()
	editor._stop()
	while editor.trial.candidate:
		await process_frame
	_check(editor.trial.session == null, "Cancelled result installed")
	editor._start()
	project.history(false)
	project.history(true)
	while editor.trial.candidate:
		await process_frame
	_check(editor.trial.session == null, "Stale result installed")
	editor._start()
	while editor.trial.candidate:
		await process_frame
	var trial := editor.trial.session
	_check(trial != null and trial != original, "Trial failed: " + editor._status.text)
	if trial != null:
		var entities := JSON.stringify(trial.snapshot.entities)
		for i in 20:
			await physics_frame
		_check(trial.map.driving_lanes.size() == 5 and trial.snapshot.tick > 0 and entities != JSON.stringify(trial.snapshot.entities), "Trial did not move")
		editor._toggle_pause()
		var tick: float = trial.snapshot.tick
		await physics_frame
		await physics_frame
		_check(tick == trial.snapshot.tick, "Pause advanced")
		await _shot("trial")
		editor._switch_view()
		await process_frame
		_check(editor._preview._vehicles.size() == trial.snapshot.entities.size(), "3D vehicle count")
		_check(_buildings(editor._preview).any(func(mesh: Node) -> bool: return mesh.get_meta("building_id") == "office"), "Missing 3D building")
		var wheel := InputEventMouseButton.new()
		wheel.position = center
		wheel.pressed = true
		wheel.button_index = MOUSE_BUTTON_WHEEL_UP
		var distance := editor._preview._distance
		root.push_input(wheel, true)
		_check(editor._preview._distance < distance, "3D zoom did not receive input")
		await _shot("preview")
		editor._switch_view()
		_check(editor._map.visible and trial.snapshot.tick == tick, "View changed trial state")
		editor._stop()
	_check(project.selection == 1 and editor.canvas._zoom == zoom and project.dirty(), "Draft lost")
	editor.canvas.road_drawn.emit(Vector2(-30, project.roads[0].start[1]), Vector2(30, project.roads[0].start[1]))
	editor._start()
	while editor.trial.candidate:
		await process_frame
	_check(editor.trial.session == null and editor._status.text.contains("overlap"), "Missing conflict " + editor._status.text)
	editor._history(false)
	editor._history(false)
	_check(not project.dirty(), "Undo missed saved state")
	await _mixed_junctions(editor)

	editor._read(ProjectSettings.globalize_path("res://../assets/examples/avenue.movara.json"))
	_key(KEY_F5)
	while editor.trial.candidate:
		await process_frame
	_check(editor.trial.session != null, "Example could not start")
	if editor.trial.session:
		_key(KEY_TAB)
		_check(_buildings(editor._preview).size() == editor.project.details.buildings.size() and not editor.project.details.buildings.is_empty(), "Example buildings missing")
		await _shot("avenue")
		editor.request_close()
		_check(editor.trial.session == null and app._editor == editor, "Back skipped draft")
	await _test_junction(prefix)
	_check(original == app._session and app.bridge.get_snapshot_json() == before, "Original world changed")
	editor.request_close()
	_check(app.is_running and app._viewport_input_enabled(), "Original session not restored")
	app.is_running = false
	await process_frame
	if graphical:
		# Let the audio mixer release its last playback before terminating the test.
		app._driving_audio.configure(false, 0)
		await create_timer(0.15).timeout
	app.free()
	for file in [path, prefix + ".json", prefix + ".scene.json"]:
		if FileAccess.file_exists(file):
			DirAccess.remove_absolute(file)
	print("Road editor verification ", "FAILED" if failed else "passed")
	quit(1 if failed else 0)


func _mixed_junctions(editor: Node) -> void:
	editor._new_project()
	var c: Control = editor.canvas
	var center := c.get_global_rect().get_center()
	for pair in [[Vector2(-450, 0), Vector2(450, 0)], [Vector2(0, 3), Vector2(6, 220)],
			[Vector2(-235, -218), Vector2(-227, 218)], [Vector2(230, -218), Vector2(232, -6)]]:
		_mouse(center + pair[0], true)
		_mouse(center + pair[1], false)
		await process_frame
	_check(editor.project.roads.size() == 4 and editor.project.junctions().size() == 1, "Drawing mixed crossings")
	_check(editor._property_panel.get_rect().end.x <= c.size.x and editor._property_panel.size.y < c.size.y, "Inspector overflow")
	var edit: PopupMenu = editor._commands.menus.edit
	edit.index_pressed.emit(0)
	_check(editor.project.roads.size() == 3, "Menu undo")
	edit.index_pressed.emit(1)
	_check(editor.project.roads.size() == 4, "Menu redo")
	editor._run.pressed.emit()
	while editor.trial.candidate:
		await process_frame
	if not editor.trial.session:
		_check(false, "T / cross compilation: " + editor._status.text)
		return
	_check(editor.trial.session.map.entry_lanes.size() == 6, "Incorrect entry count")
	app._chrome._return.pressed.emit()
	_check(editor.visible and editor.project.roads.size() == 4 and not editor.trial.session, "Back lost draft")
	editor._new_project()
	for pair in [[Vector2(-320, 145), Vector2(320, -145)], [Vector2(-95, -224), Vector2(117, 220)]]:
		_mouse(center + pair[0], true)
		_mouse(center + pair[1], false)
		await process_frame
	_check(editor.project.junctions().size() == 1, "Rotated road did not snap to crossing")
	editor._start()
	while editor.trial.candidate:
		await process_frame
	_check(editor.trial.session != null, "Rotated crossing failed: " + editor._status.text)
	if editor.trial.session:
		editor._stop()


func _test_junction(prefix: String) -> void:
	var editor := app._editor
	editor._new_project()
	editor._import_asset(ProjectSettings.globalize_path("res://../assets/examples/crossroads.edits.json"))
	await process_frame
	var preview := editor._edits
	_check(preview.visible and editor.project.roads.is_empty(), "Review changed the draft")
	preview._original.button_pressed = true
	_check(preview._map.roads.is_empty(), "Preview lost original")
	preview._original.button_pressed = false
	_check(preview._map.roads.size() == 4 and preview._map.details.buildings.size() > 10, "Missing preview")
	var hall: int = preview.candidate.changes.find_custom(func(item: Dictionary) -> bool: return item.kind == "buildings" and item.id == "hall")
	if hall >= 0:
		preview._changes.select(hall)
		preview._changes.item_selected.emit(hall)
		_check(preview._map._center == Vector2(12, 59), "Could not locate changed building")
	else:
		_check(false, "Hall missing from changes")
	preview.confirmed.emit()
	preview.hide()
	var market := editor.project
	_check(market.grid and market.junctions().size() == 1 and market.roads[0].turns.size() == 2, "Market import")
	var line := market.sight_line(Vector3(0, 25, 1.6), Vector3(0, 60, 1.6))
	_check(not line.visible and line.occluder.id == "hall" and line.occluder.distance_m == 23, "Market sight probe")
	_check(market.sight_line(Vector3(0, 25, 20), Vector3(0, 60, 20)).visible, "Roof clearance")
	editor._history(false)
	_check(market.roads.is_empty() and not market.dirty(), "Market undo")
	_check(not market.accept_preview(preview.candidate), "Accepted stale preview")
	editor._history(true)
	_check(market.roads.size() == 4 and market.details.trees.size() > 10, "Market redo")
	var next := market.preview_batch('[{"kind":"buildings","id":"hall","set":{"height":28}}]')
	preview.present(market, next, editor.strings)
	preview._changes.select(0)
	preview._changes.item_selected.emit(0)
	_check("height" in preview._values.text and "15" in preview._values.text and "28" in preview._values.text, "Missing field comparison")
	preview.hide()
	_check(market.details.buildings[0].height == 15, "Preview mutated height")
	editor.canvas._zoom = 7
	editor.canvas.queue_redraw()
	await process_frame
	_key(KEY_F5)
	while editor.trial.candidate:
		await process_frame
	if editor.trial.session:
		_check(editor.trial.session.map.driving_lanes.size() == 27, "Market CLI and trial lane counts differ")
		_key(KEY_ESCAPE)
	else:
		_check(false, "Market trial failed: " + editor._status.text)
	editor._new_project()
	editor._read(ProjectSettings.globalize_path("res://../assets/examples/junction.movara.json"))
	var doc := editor.project
	if doc.roads.size() != 2:
		_check(false, "T-junction example not loaded")
		return
	var source := doc.encode()
	editor.canvas.road_selected.emit(1)
	editor._delete()
	_check(doc.roads.size() == 1 and doc.roads[0].id == 2, "Deleting the main road also removed the independent side road")
	editor._history(false)
	_check(doc.encode() == source and not doc.dirty(), "Junction undo lost geometry")
	editor.canvas.road_selected.emit(2)
	editor._delete()
	_check(doc.roads.size() == 1, "Branch removal lost main road")
	editor._history(false)
	await _shot("junction")
	_key(KEY_F5)
	while editor.trial.candidate:
		await process_frame
	var session := editor.trial.session
	if not session:
		_check(false, "T-junction compilation failed: " + editor._status.text)
		return
	var index := editor._map.lane_index()
	var exits := {}
	for entry in session.map.entry_lanes:
		var paths := index.paths_from(int(entry))
		_check(not paths.is_empty(), "Junction has a disconnected entrance")
		for path in paths:
			exits[path[-1]] = true
	_check(exits.size() == session.map.exit_lanes.size(), "Unreachable exit")
	var point := editor._map.core_to_screen(Vector2(1.75, -26))
	await process_frame
	var click := editor._map.get_global_rect().position + point
	_mouse(click, true)
	_mouse(click, false)
	await process_frame
	_check(editor._card.visible and not editor._card.selected.is_empty(), "Missing lane inspector")
	if not editor._card.selected.is_empty():
		var paths := index.paths_from(editor._card.selected.index)
		_check(paths.size() == 2, "Branch should offer two turns")
		if not paths.is_empty():
			editor._card._toggle_path(paths[0])
			_check(editor._map._route.size() > 2, "Turn path invisible")
	await _shot("junction-map")
	_key(KEY_V)
	await process_frame
	_check(editor._street_active and editor._preview.visible and not editor._card.visible, "Street view switch")
	await _shot("junction-street")
	_key(KEY_SPACE)
	var state := session.bridge.get_snapshot_json()
	for preset in [1, 2, 0]:
		editor._lighting.select(preset)
		editor._lighting.item_selected.emit(preset)
		await process_frame
	_check(state == session.bridge.get_snapshot_json(), "Lighting changed the simulation")
	_key(KEY_V)
	_check(not editor._street_active and editor._preview.visible, "Orbit view switch")
	await _shot("junction-orbit")
	_key(KEY_ESCAPE)
	_check(editor.project.selection == 2 and editor.project.encode() == source, "Trial mutated junction")
	var path := prefix + "-branch.movara.json"
	_check(editor.project.save(path).is_empty(), "Fixture write failed")
	editor._read(path)
	_check(doc.encode() == source, "Junction round trip changed IDs or shape")
	DirAccess.remove_absolute(path)
	editor._new_project()
	editor.canvas.road_drawn.emit(Vector2(-60, 0), Vector2(60, 0))
	editor.canvas.road_drawn.emit(Vector2.ZERO, Vector2(0, 45))
	_check(editor.project.roads.size() == 2 and not editor.project.roads[1].has("branch_of"), "Canvas should record independent axes")
	editor._history(false)
	editor._history(false)
