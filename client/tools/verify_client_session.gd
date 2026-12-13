extends SceneTree
## Pass an OpenDRIVE lockstep server address and optionally a local map name.
## The default run uses only the built-in ring.
const Gesture := preload("res://scripts/map_gesture.gd")
const Main := preload("res://scripts/main.gd")

class TestConfig extends "res://scripts/client_config.gd":
	func sync_boot_window_override() -> Error:
		return OK


var failed := false
var app: Main


func _initialize() -> void:
	_run.call_deferred()


func _check(condition: bool, message: String) -> void:
	if not condition:
		failed = true
		printerr("FAIL: ", message)


func _gestures() -> void:
	var gesture := Gesture.new()
	var button := InputEventMouseButton.new()
	button.button_index = MOUSE_BUTTON_LEFT
	button.pressed = true
	button.double_click = true
	gesture.feed(button)
	var move := InputEventMouseMotion.new()
	move.position = Vector2(3, 3)
	_check(gesture.feed(move) == Gesture.Action.NONE, "Small movement started a pan")
	button.pressed = false
	_check(gesture.feed(button) == Gesture.Action.PICK and gesture.double_click, "Double click lost")
	button.pressed = true
	gesture.feed(button)
	gesture.feed(move)
	move.position = Vector2(4, 3)
	_check(gesture.feed(move) == Gesture.Action.BEGIN_PAN and gesture.motion == move.position, "Pan dropped initial displacement")
	button.pressed = false
	_check(gesture.feed(button) == Gesture.Action.NONE, "Pan ended with a click")
	button.pressed = true
	gesture.feed(button)
	gesture.reset()
	button.pressed = false
	_check(gesture.feed(button) == Gesture.Action.NONE, "Cancelled gesture clicked")
	button.button_index = MOUSE_BUTTON_WHEEL_DOWN
	button.pressed = true
	button.factor = 0.5
	_check(gesture.feed(button) == Gesture.Action.ZOOM and gesture.zoom_steps == -0.5, "Lost fractional wheel input")


func _ego_position() -> Vector3:
	for entity in app.snapshot_data.entities:
		if int(entity.id) == app.ego_entity_id:
			var p: Dictionary = entity.pose.position
			return app.bridge.core_pos_to_godot(p.x, p.y, p.z)
	return Vector3.INF


func _map_controls() -> void:
	for i in 45:
		_check(app._advance_core_step(), "Automatic step failed")
	app._render_views(0.0, 1.0)
	var before := _ego_position()
	_check(not app.is_3d_view and not app._can_switch_driver(), "Digital map allowed driver handoff")
	_check(not app._command_palette.execute_shortcut(KEY_M) and not app._toggle_ego_mode(), "Manual entry bypassed guard")
	_check(not app.is_manual_ego and app._advance_core_step(), "Lost automatic control")
	_check(before.distance_to(_ego_position()) < 1.0, "Ego jumped on digital map")
	_check(not app._hud.key_hints_visible(), "Key hints should be opt-in")
	app._command_palette.execute_command("view.key_hints")
	_check(app._hud.key_hints_visible() and not app._client_config.values.cockpit.show_key_hints, "HUD settings crossed into cockpit")
	app._command_palette.execute_command("view.key_hints")
	_check(not app._hud.key_hints_visible(), "Key hints did not hide")
	app._command_palette.execute_command("preferences.lane_guides")
	_check(app._tactical_2d._lane_guides_visible and app._preferences_dialog._lane_guides.button_pressed, "Map settings out of sync")
	app._preferences_dialog._reset_graphics_defaults()
	_check(not app._tactical_2d._lane_guides_visible, "Map defaults were not restored")
	var session := app._session
	_check(not await app._start_local_map("missing.map", "MovaraNative") and session == app._session, "Invalid map replaced active session")
	await app._toggle_flat_2d_mode()
	_check(app.is_3d_view and app._can_switch_driver(), "No handoff after mounting physics")
	if not app.bridge.is_opendrive_mode():
		await _switch_views()
	var expected := _ego_position()
	var vehicle := app._scene_3d.ego_vehicle
	vehicle.global_position = expected + Vector3(20, 0, 20)
	_check(app._toggle_ego_mode() and app.is_manual_ego, "Manual takeover failed")
	var offset := vehicle.global_position - expected
	_check(Vector2(offset.x, offset.z).length() < 0.001, "Handoff reused stale physical pose")
	var pose := vehicle.global_transform
	var snapshot := app.bridge.get_snapshot_json()
	_check(app._command_palette.execute_command("file.editor"), "Editor refused local session")
	await physics_frame
	await physics_frame
	_check(vehicle.freeze and app.is_manual_ego and not app._can_switch_driver(), "Unprotected manual vehicle")
	app._editor.request_close()
	_check(app.bridge.get_snapshot_json() == snapshot and vehicle.global_transform.is_equal_approx(pose),
		"Editor changed manual session")
	_check(not app.is_running and app.is_manual_ego, "Paused manual state lost")
	await app._toggle_flat_2d_mode()
	_check(not app.is_manual_ego and not app.is_3d_view and app._advance_core_step(), "Digital map did not return control")


func _switch_views() -> void:
	# Complete each round trip before handing control to the driver.
	for i in 13:
		if i % 2 == 0:
			_check(app._advance_core_step(), "Step between view changes failed")
		var before := app.bridge.get_snapshot_json()
		for target in [Main.View.DIGITAL_MAP, Main.View.SCENE_OVERVIEW]:
			await app._change_view(target)
			_check(app.is_3d_view == (target == Main.View.SCENE_OVERVIEW), "View did not switch")
			_check(app.bridge.get_snapshot_json() == before, "View switch changed the world")


func _replay(bridge: MovaraBridge, pedestrian: int) -> String:
	if not bridge.reset():
		return ""
	for tick in 1000:
		if tick == 100 and not bridge.trigger_pedestrian_jaywalk(pedestrian, 0, 0, 2.2):
			return ""
		if bridge.step().is_empty():
			return ""
	return bridge.get_snapshot_json()


func _ring_replay() -> void:
	var bridge := MovaraBridge.new()
	if not bridge.init_local(Main.FIXED_DT, Main.DEFAULT_SEED):
		_check(false, bridge.last_error())
		return
	var initial: Dictionary = JSON.parse_string(bridge.get_snapshot_json())
	var pedestrians: Array = initial.entities.filter(func(e: Dictionary) -> bool: return e.kind == "Pedestrian")
	if pedestrians.is_empty():
		_check(false, "No pedestrian on ring")
		return
	var id := int(pedestrians[0].id)
	var first := _replay(bridge, id)
	if first.is_empty():
		_check(false, "Ring replay failed")
		return
	_check(first == _replay(bridge, id), "1000-step replay diverged after reset")
	var network: Dictionary = JSON.parse_string(bridge.get_map_json())
	for entity in JSON.parse_string(first).entities:
		var p: Dictionary = entity.pose.position
		_check(Vector2(p.x, p.y).length() <= network.ring_radius + 12, "Entity escaped the ring")
	_check(bridge.step_with_dt(0).is_empty() and bridge.is_halted(), "Invalid dt did not halt")
	_check(bridge.reset() and not bridge.is_halted(), "Reset did not recover from halt")


func _remote(address: String) -> void:
	var error := await app._connect_remote(address)
	_check(error.is_empty(), "Connect failed: " + error)
	if not error.is_empty():
		return
	_check(app.bridge.is_remote() and not app._session.supports_external_physics(), "Unexpected server capability")
	_check(app._advance_core_step(), "Initial remote step failed")
	var tick := int(app.snapshot_data.tick)
	var version := int(app.snapshot_data.state_version)
	_check(app.bridge.set_environment_params(35, 30, "Clear", 0.0, 75.0, 0.2, 0.0, 0.0), "Environment rejected")
	_check(app._pull_snapshot(true) and int(app.snapshot_data.tick) == tick and int(app.snapshot_data.state_version) == version + 1,
		"Expected a same-step environment revision")
	_check(is_same(app.snapshot_data, app._session.previous), "Paused edit retained an outdated frame")
	_check(not app.bridge.set_ego_control_mode(app.ego_entity_id, "ExternalPhysics"), "Server accepted unsupported handoff")
	_check(not app.bridge.is_halted() and app._advance_core_step(), "Rejected command halted simulation")
	_check((await app._connect_remote(address)).is_empty(), "Reusing controller failed")


func _run() -> void:
	create_timer(45.0).timeout.connect(func() -> void: quit(1))
	_gestures()
	_ring_replay()
	app = load("res://scenes/main.tscn").instantiate()
	var path := ProjectSettings.globalize_path("res://../.cache/session-test-%d.json" % OS.get_process_id())
	app._client_config = TestConfig.new(path)
	var config := app._client_config.values
	config.connection.last_map = Main.BUILT_IN_MAP
	config.connection.start_paused = true
	config.connection.startup_view = "flat_2d"
	config.ui.flat_2d_only = true
	root.add_child(app)
	for i in 180:
		await process_frame
		if not app.snapshot_data.is_empty() and app._viewport_input_enabled():
			break
	_check(not app.snapshot_data.is_empty(), "Failed to start built-in map")
	if not failed:
		await _map_controls()
	var args := OS.get_cmdline_user_args()
	if not failed and args.size() >= 2:
		var entry := app._available_maps.filter(func(item: Dictionary) -> bool: return item.name == args[1])
		_check(not entry.is_empty(), "Local map not found")
		if not entry.is_empty():
			_check(await app._start_local_map(entry[0].id, "MovaraNative"), "Local map could not start")
			app._apply_startup_options()
			if not failed:
				await _map_controls()
	if not failed and not args.is_empty():
		await _remote(args[0])
	app.free()
	if FileAccess.file_exists(path):
		DirAccess.remove_absolute(path)
	print("Client session verification ", "FAILED" if failed else "passed")
	quit(1 if failed else 0)
