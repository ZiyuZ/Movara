extends SceneTree
## Run without --headless for screenshots in .cache/editor.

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
	editor._store(path)
	editor._store(path)
	_check(not project.dirty(), "Save failed")
	editor._delete()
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
		var settings := FileAccess.open(prefix + ".scene.json", FileAccess.WRITE)
		settings.store_string(JSON.stringify({"buildings": [{"id": "office", "elevation": 0, "height": 12,
			"footprint": [[-30, 12], [-8, 12], [-8, 26], [-30, 26]]}],
			"trees": [{"id": "a", "position": [6, 16, 0], "height": 8, "crown_diameter": 5}]}))
		settings.close()
		editor._switch_view()
		await process_frame
		_check(editor._preview._vehicles.size() == trial.snapshot.entities.size(), "3D vehicle count")
		_check(editor._preview.find_child("Building_*", true, false) != null, "Missing 3D building")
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
	editor.canvas.road_drawn.emit(Vector2(0, -30), Vector2(0, 30))
	editor._start()
	while editor.trial.candidate:
		await process_frame
	_check(editor.trial.session == null and editor._status.text.contains("overlap"), "Missing conflict")
	editor._history(false)
	editor._history(false)
	_check(not project.dirty(), "Undo missed saved state")
	editor._read(ProjectSettings.globalize_path("res://../assets/examples/avenue.movara.json"))
	_key(KEY_F5)
	while editor.trial.candidate:
		await process_frame
	_check(editor.trial.session != null, "Example could not start")
	if editor.trial.session:
		_key(KEY_TAB)
		_check(editor._preview.find_children("Building_*", "MeshInstance3D", true, false).size() == 4, "Example buildings missing")
		await _shot("avenue")
		editor.request_close()
		_check(editor.trial.session == null and app._editor == editor, "Back skipped draft")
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
