extends SceneTree
## Exercise the user-facing sample and the full draft handoff, including unsaved edits.

const Main := preload("res://scripts/main.gd")
const Library := preload("res://scripts/scene_library.gd")
const Canvas := preload("res://scripts/editor/road_canvas.gd")

class Config extends "res://scripts/client_config.gd":
	func sync_boot_window_override() -> Error:
		return OK

var app: Main
var failed := false


func _initialize() -> void:
	_run.call_deferred()


func check(condition: bool, message: String) -> void:
	if not condition:
		failed = true
		printerr("FAIL: ", message)


func key(code: Key) -> void:
	var event := InputEventKey.new()
	event.keycode = code
	event.pressed = true
	root.push_input(event, true)
	event.pressed = false
	root.push_input(event, true)


func _run() -> void:
	create_timer(90).timeout.connect(func() -> void: quit(1))
	root.size = Vector2i(1120, 680)
	var test := Library.Package.project_root().path_join(".cache/district-" + Library.new()._token())
	DirAccess.make_dir_recursive_absolute(test)
	app = load("res://scenes/main.tscn").instantiate()
	app._client_config = Config.new(test.path_join("test.json"))
	root.add_child(app)
	for i in 120:
		await process_frame
		if app._launcher.visible:
			break
	var home := app._launcher
	var library := home.library
	library.root = test.path_join("scenes")
	home.present(app._client_config.values.connection, false)
	home._samples.get_popup().id_pressed.emit(0)
	if home.scenes().size() != 1 or home._launch.disabled:
		printerr("District import failed: ", home._error_message, home.scenes())
		quit(1)
		return
	var entry := home.scenes()[0]
	for i in 4:
		await process_frame
	var editor := app._editor
	var project := editor.project
	var canvas := editor.canvas
	check(app._chrome._page.visible and editor.header.is_visible_in_tree(), "Editor has no menu bar")
	check(app._chrome._return.visible and not app._chrome._brand.visible, "Back button must replace brand")
	check(editor._commands.menus.size() == 4 and editor._run.visible, "Missing workspace commands")
	check(editor._rail.size.y >= 290 and editor._rail.size.y < canvas.size.y, "Tool strip does not fit")
	check(project.grid and canvas.grid and project.roads.size() == 6, "Missing grid")
	check(canvas.details.trees.size() > 100, "Missing background")
	check(editor.get_combined_minimum_size().x <= root.size.x, "Editor overflow")
	var trees: int = project.details.trees.size()
	editor._set_layer(1)
	canvas._add_detail(Vector2.ZERO)
	editor._resize_detail(1)
	check(project.details.trees.size() == trees + 1 and project.details.trees.back().height == 9.0, "Place and resize tree")
	editor._delete()
	check(not project.dirty(), "Deleting a new tree should restore original state")
	editor._history(false)
	check(project.details.trees.size() == trees + 1, "Cannot undo removal")
	editor._history(true)
	editor._set_layer(2)
	check(editor._buttons[2].button_pressed and not editor._buttons[1].button_pressed, "Only the active tool should be selected")
	check(editor._commands.menus.edit.theme == app.theme, "Menu lost application theme")
	var old: Array = project.details.buildings[0].footprint
	canvas.detail_index = 0
	editor._edit_detail("buildings", 0, canvas._translated(Vector2(2, 1)))
	check(absf(project.details.buildings[0].footprint[0][0] - old[0][0] - 2) < 0.001, "Move building")
	editor._history(false)
	editor._set_layer(0)
	check(not project.dirty(), "Lost original layout")
	canvas.road_selected.emit(5)
	check(editor._ramps.visible and project.selected().ramp_length == 115, "Missing bridge ramps")
	editor._ramps.item_selected.emit(0)
	check(project.selected().ramp_length == 0, "Cannot flatten bridge")
	editor._history(false)
	check(project.selected().ramp_length == 115 and not project.dirty(), "Cannot undo bridge change")
	editor._height.item_selected.emit(0)
	check(project.selected().elevation == 0 and project.selected().ramp_length == 0, "Invalid ground road")
	editor._history(false)
	canvas.road_selected.emit(6)
	var road := project.selected()
	var a := canvas._point(road.start)
	var b := canvas._point(road.end)
	var mid := Canvas._midpoint(a, b, road.bend)
	check(canvas._pick(canvas._screen(mid)) == 6, "Cannot select curved road")
	canvas._begin(canvas._screen(mid))
	canvas._finish(canvas._screen(mid + Vector2.UP * 4))
	check(is_equal_approx(project.selected().bend, 20.0), "Bend handle")
	editor._history(false)
	check(not project.dirty(), "Undo failed")
	editor._history(true)
	check(project.dirty(), "Redo failed")
	editor._set_layer(3)
	var inspector := editor._inspector
	check(inspector.junctions.size() == 4, "Wrong junctions")
	canvas._begin(canvas._screen(Vector2(-72, -56)))
	await process_frame
	var dialog := inspector.turns
	if dialog._rows.size() != 4:
		printerr("Missing turn rows: ", editor._status.text)
		quit(1)
		return
	var lane: Dictionary = dialog._rows[0].buttons
	lane.left.button_pressed = false
	lane.left.pressed.emit()
	lane.right.button_pressed = false
	lane.right.pressed.emit()
	check(lane.straight.disabled, "Allowed an empty lane")
	dialog.confirmed.emit()
	dialog.hide()
	check(project.roads[0].get("turns", []) == [{"cross": 3, "lane": -1, "allowed": ["straight"]}], "Wrong turn restriction")
	var constrained := project.encode()
	project.change(3, {})
	check(project.roads[0].turns.is_empty(), "Dangling relation")
	editor._history(false)
	check(project.encode() == constrained, "Lost relation on undo")
	canvas._begin(canvas._screen(Vector2(-72, -56)))
	check(not dialog._rows[0].buttons.left.button_pressed, "Rule not restored")
	dialog._reset.pressed.emit()
	dialog.confirmed.emit()
	dialog.hide()
	check(project.roads[0].turns.is_empty(), "Reset did not clear restriction")
	editor._history(false)
	editor._set_layer(4)
	var building: Dictionary = project.details.buildings[0]
	var center := Vector2.ZERO
	for corner: Array in building.footprint:
		center += canvas._point(corner) / building.footprint.size()
	canvas._begin(canvas._screen(center))
	canvas._begin(canvas._screen(center + Vector2.RIGHT * 2))
	check(not inspector.result.visible and inspector.result.occluder.id == building.id, "Wrong static occluder")
	check(project.encode() == constrained, "Inspection changed draft")
	editor._set_layer(0)
	canvas.road_selected.emit(6)
	var encoded := project.encode()
	var zoom := canvas._zoom
	key(KEY_F5)
	for i in 2800:
		await process_frame
		if app._viewport_input_enabled() or (editor.visible and not editor.trial.candidate):
			break
	if not app._viewport_input_enabled():
		printerr("Trial unavailable: ", editor._status.text)
		quit(1)
		return
	app.is_running = false
	check(app._running_draft() and app.is_3d_view and app._session.physics_ready, "No 3D trial physics")
	check(app._scene_3d._glb_signal_nodes.size() == 48, "Signal lens count")
	check(app._scene_3d._streetlight_positions.size() > 10, "No streetlights")
	check(app.snapshot_data.junction_signals.size() == 4, "Missing junction signals")
	check(app._chrome.get_combined_minimum_size().x <= root.size.x, "Trial toolbar overflow")
	await physics_frame
	var space := app._scene_3d.ego_vehicle.get_world_3d().direct_space_state
	for station in [-189.0, -132.5, -56.0, 0.0, 56.0, 132.5, 189.0]:
		var point := app.bridge.core_pos_to_godot(139.75, station, 0)
		var hit := space.intersect_ray(PhysicsRayQueryParameters3D.create(
			point + Vector3.UP * 10, point + Vector3.DOWN, 1))
		var height := 7.0 * smoothstep(0.0, 115.0, 190.0 - absf(station))
		check(not hit.is_empty() and absf(hit.position.y - height) < 0.04, "Wrong deck collision at %s: %s" % [station, hit.get("position")])
	for i in 100:
		if not app._advance_core_step():
			check(false, "Core step failed")
			break
	check(app._can_switch_driver() and app._toggle_ego_mode(), "Handoff failed")
	check(app.is_manual_ego and app._toggle_ego_mode(), "Could not release ego")
	await app._change_view(Main.View.DIGITAL_MAP)
	check(not app._tactical_2d.details.is_empty(), "2D details lost")
	key(KEY_ESCAPE)
	await process_frame
	check(app._editor == editor and editor.visible and app.map_data.is_empty(), "Esc did not restore editor")
	check(project.encode() == encoded and project.selection == 6 and canvas._zoom == zoom and project.dirty(), "Draft changed")
	editor._history(false)
	editor._history(false)
	check(not project.dirty(), "Lost history")
	editor._history(true)
	editor._history(true)
	editor._set_layer(1)
	canvas._add_detail(Vector2.ZERO)
	editor._save()
	check(not project.dirty(), "Save visual changes")
	var saved := library.entries()[0]
	var reloaded := Library.Project.new()
	check(reloaded.read(saved.source).is_empty() and reloaded.details.trees.size() == trees + 1, "Tree missing after reopen")
	check(reloaded.encode() == encoded, "Lost turn rules on reopen")
	editor.request_close()
	await process_frame
	check(home.visible and home.selected_id() == entry.id, "Library return")
	for sample in [1, 2]:
		home._samples.get_popup().id_pressed.emit(sample)
		await process_frame
		var page := app._editor
		check(page != null and not page._edits.visible and not page.project.dirty(), "Sample opened as an edit patch")
		check(not page.entry.is_empty() and page.project.roads.size() == (4 if sample == 1 else 2), "Sample has no library copy")
		app._chrome._return.pressed.emit()
		await process_frame
		check(home.visible and not app._chrome._page.visible and app._chrome._brand.visible, "Close sample")

	app.free()
	library._cleanup(saved.output)
	library._cleanup(entry.output)
	library._cleanup(test)
	print("District workspace: ", "FAIL" if failed else "PASS")
	quit(int(failed))
