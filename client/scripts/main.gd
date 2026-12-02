extends Control

const FIXED_DT := 0.02
const DEFAULT_SEED := 2026

var bridge: MovaraBridge
var map_data: Dictionary = {}
var snapshot_data: Dictionary = {}
var ego_entity_id: int = -1

var is_running: bool = true
var is_3d_view: bool = false
var is_manual_ego: bool = false
var _step_accum: float = 0.0

var _tactical_2d: Tactical2DView
var _viewport_container: SubViewportContainer
var _viewport_3d: SubViewport
var _scene_3d: Scene3DView

var _btn_view: Button
var _btn_play: Button
var _btn_mode: Button
var _btn_clear: Button
var _btn_source: Button
var _status_label: Label
var _hint_label: Label
var _error_banner: PanelContainer
var _error_label: Label


func _ready() -> void:
	bridge = MovaraBridge.new()
	_build_ui()

	var args := OS.get_cmdline_user_args()
	if "--verify-slice3" in args:
		is_running = false
		call_deferred("_run_headless_verification")
		return

	var remote_addr := ""
	for arg in args:
		if arg.begins_with("--remote="):
			remote_addr = arg.trim_prefix("--remote=")

	if not remote_addr.is_empty():
		_connect_remote(remote_addr)
	else:
		_init_local()


func _build_ui() -> void:
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	var root_vbox := VBoxContainer.new()
	root_vbox.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	root_vbox.add_theme_constant_override("separation", 0)
	add_child(root_vbox)

	# Top dark control bar
	var top_bar := PanelContainer.new()
	var bar_style := StyleBoxFlat.new()
	bar_style.bg_color = Color(0.078, 0.098, 0.125, 1.0)
	bar_style.border_width_bottom = 1
	bar_style.border_color = Color(0.145, 0.184, 0.243, 1.0)
	bar_style.content_margin_left = 12
	bar_style.content_margin_right = 12
	bar_style.content_margin_top = 8
	bar_style.content_margin_bottom = 8
	top_bar.add_theme_stylebox_override("panel", bar_style)
	root_vbox.add_child(top_bar)

	var hbox := HBoxContainer.new()
	hbox.add_theme_constant_override("separation", 8)
	top_bar.add_child(hbox)

	var brand := Label.new()
	brand.text = "MOVARA"
	brand.add_theme_color_override("font_color", Color(0.078, 0.722, 0.651, 1.0))
	brand.add_theme_font_size_override("font_size", 15)
	hbox.add_child(brand)

	_btn_view = _make_button("View: 2D Tactical", _toggle_view)
	_btn_play = _make_button("Pause", _toggle_running)
	var btn_step := _make_button("Step", _do_single_step)
	var btn_reset := _make_button("Reset", _do_reset)
	_btn_mode = _make_button("Ego: Rule Cruise", _toggle_ego_mode)
	_btn_clear = _make_button("Clear Contact", _do_clear_contact)
	_btn_source = _make_button("Source: Local", _toggle_source)

	for btn in [_btn_view, _btn_play, btn_step, btn_reset, _btn_mode, _btn_clear, _btn_source]:
		hbox.add_child(btn)

	var spacer := Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	hbox.add_child(spacer)

	_status_label = Label.new()
	_status_label.add_theme_color_override("font_color", Color(0.78, 0.84, 0.90, 1.0))
	_status_label.add_theme_font_size_override("font_size", 13)
	hbox.add_child(_status_label)

	# Hard-abort error banner (hidden unless halted)
	_error_banner = PanelContainer.new()
	var err_style := StyleBoxFlat.new()
	err_style.bg_color = Color(0.45, 0.11, 0.14, 1.0)
	err_style.content_margin_left = 12
	err_style.content_margin_right = 12
	err_style.content_margin_top = 6
	err_style.content_margin_bottom = 6
	_error_banner.add_theme_stylebox_override("panel", err_style)
	_error_banner.visible = false
	root_vbox.add_child(_error_banner)

	var err_row := HBoxContainer.new()
	_error_banner.add_child(err_row)
	_error_label = Label.new()
	_error_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_error_label.add_theme_color_override("font_color", Color(1.0, 0.92, 0.92, 1.0))
	err_row.add_child(_error_label)
	err_row.add_child(_make_button("Reset Simulation", _do_reset))

	# Main view area hosting both 2D tactical view and 3D SubViewport
	var stage := Control.new()
	stage.size_flags_vertical = Control.SIZE_EXPAND_FILL
	stage.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	root_vbox.add_child(stage)

	_tactical_2d = Tactical2DView.new()
	_tactical_2d.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_tactical_2d.pedestrian_clicked.connect(_on_pedestrian_clicked)
	stage.add_child(_tactical_2d)

	_viewport_container = SubViewportContainer.new()
	_viewport_container.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_viewport_container.stretch = true
	_viewport_container.visible = false
	stage.add_child(_viewport_container)

	_viewport_3d = SubViewport.new()
	_viewport_3d.handle_input_locally = false
	_viewport_3d.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	_viewport_container.add_child(_viewport_3d)

	_scene_3d = Scene3DView.new()
	_viewport_3d.add_child(_scene_3d)

	# Bottom-right subtle hotkey hint
	var hint_panel := PanelContainer.new()
	var hint_style := StyleBoxFlat.new()
	hint_style.bg_color = Color(0.06, 0.08, 0.11, 0.80)
	hint_style.corner_radius_top_left = 6
	hint_style.corner_radius_top_right = 6
	hint_style.corner_radius_bottom_left = 6
	hint_style.corner_radius_bottom_right = 6
	hint_style.content_margin_left = 10
	hint_style.content_margin_right = 10
	hint_style.content_margin_top = 6
	hint_style.content_margin_bottom = 6
	hint_panel.add_theme_stylebox_override("panel", hint_style)
	hint_panel.set_anchors_preset(Control.PRESET_BOTTOM_RIGHT)
	hint_panel.offset_left = -500
	hint_panel.offset_right = -14
	hint_panel.offset_top = -42
	hint_panel.offset_bottom = -12
	stage.add_child(hint_panel)

	_hint_label = Label.new()
	_hint_label.add_theme_color_override("font_color", Color(0.70, 0.78, 0.86, 1.0))
	_hint_label.add_theme_font_size_override("font_size", 12)
	hint_panel.add_child(_hint_label)
	_refresh_labels()


func _make_button(label: String, callback: Callable) -> Button:
	var btn := Button.new()
	btn.text = label
	btn.focus_mode = Control.FOCUS_NONE
	btn.pressed.connect(callback)
	return btn


func _init_local() -> void:
	if not bridge.init_local(FIXED_DT, DEFAULT_SEED):
		_sync_error_banner()
		return
	_on_backend_ready()


func _connect_remote(addr: String) -> void:
	if not bridge.connect_remote(addr, "godot-client", "Controller"):
		_sync_error_banner()
		return
	_on_backend_ready()


func _on_backend_ready() -> void:
	ego_entity_id = bridge.get_ego_entity_id()
	is_manual_ego = false
	_scene_3d.ego_vehicle.set_manual_enabled(false)
	map_data = JSON.parse_string(bridge.get_map_json())
	_tactical_2d.set_map_data(map_data)
	_scene_3d.build_from_map(bridge, map_data)
	_pull_and_render_snapshot(0.0)
	_sync_error_banner()
	_refresh_labels()


func _unhandled_key_input(event: InputEvent) -> void:
	if not (event is InputEventKey):
		return
	var key := event as InputEventKey
	if not key.pressed or key.echo:
		return
	match key.keycode:
		KEY_TAB, KEY_V:
			_toggle_view()
		KEY_SPACE:
			_toggle_running()
		KEY_N:
			_do_single_step()
		KEY_R:
			_do_reset()
		KEY_M:
			_toggle_ego_mode()
		KEY_C:
			_do_clear_contact()


func _physics_process(delta: float) -> void:
	if bridge == null or bridge.is_halted():
		_sync_error_banner()
		return

	if is_running and is_manual_ego:
		_scene_3d.ego_vehicle.step_keyboard_physics(delta)

	if not is_running:
		return

	_step_accum += delta
	while _step_accum >= FIXED_DT:
		_step_accum -= FIXED_DT
		if not _advance_core_step():
			break
	_pull_and_render_snapshot(delta)


func _advance_core_step() -> bool:
	if is_manual_ego and ego_entity_id >= 0:
		var ev := _scene_3d.ego_vehicle
		var ok := bridge.sync_ego_godot_pose(
			ego_entity_id,
			ev.global_position,
			ev.quaternion,
			ev.linear_velocity,
			ev.angular_velocity
		)
		if not ok:
			is_running = false
			_sync_error_banner()
			return false

	var res_json := bridge.step()
	if res_json.is_empty() or bridge.is_halted():
		is_running = false
		_sync_error_banner()
		return false
	return true


func _pull_and_render_snapshot(delta: float) -> void:
	var raw := bridge.get_snapshot_json()
	if raw.is_empty():
		_sync_error_banner()
		return
	var parsed = JSON.parse_string(raw)
	if typeof(parsed) != TYPE_DICTIONARY:
		return
	snapshot_data = parsed
	_tactical_2d.set_snapshot_data(snapshot_data)
	_scene_3d.sync_snapshot(bridge, snapshot_data, delta)
	_refresh_labels()


func _toggle_view() -> void:
	is_3d_view = not is_3d_view
	_tactical_2d.visible = not is_3d_view
	_viewport_container.visible = is_3d_view
	_refresh_labels()


func _toggle_running() -> void:
	if bridge.is_halted():
		return
	is_running = not is_running
	_refresh_labels()


func _do_single_step() -> void:
	if bridge.is_halted():
		return
	is_running = false
	if _advance_core_step():
		_pull_and_render_snapshot(FIXED_DT)
	_refresh_labels()


func _do_reset() -> void:
	if bridge.reset():
		is_manual_ego = false
		_scene_3d.ego_vehicle.set_manual_enabled(false)
		is_running = true
		_step_accum = 0.0
		_pull_and_render_snapshot(0.0)
	_sync_error_banner()
	_refresh_labels()


func _toggle_ego_mode() -> void:
	if ego_entity_id < 0 or bridge.is_halted():
		return
	var next_manual := not is_manual_ego
	var mode_str := "ExternalPhysics" if next_manual else "CoreRuleCruise"
	if bridge.set_ego_control_mode(ego_entity_id, mode_str):
		is_manual_ego = next_manual
		_scene_3d.ego_vehicle.set_manual_enabled(is_manual_ego)
		_refresh_labels()
	else:
		is_running = false
		_sync_error_banner()


func _do_clear_contact() -> void:
	if bridge.is_halted():
		return
	var contacts: Array = snapshot_data.get("active_contacts", [])
	for c in contacts:
		bridge.clear_contact(int(c["first"]))
	_pull_and_render_snapshot(0.0)
	_sync_error_banner()


func _toggle_source() -> void:
	if bridge.is_remote():
		_init_local()
	else:
		_connect_remote("127.0.0.1:17890")


func _on_pedestrian_clicked(entity_id: int, target_core: Vector2) -> void:
	if bridge.is_halted():
		return
	if not bridge.trigger_pedestrian_jaywalk(entity_id, target_core.x, target_core.y, 2.2):
		is_running = false
		_sync_error_banner()
		return
	_pull_and_render_snapshot(0.0)


func _sync_error_banner() -> void:
	if bridge.is_halted():
		_error_label.text = "HALTED: " + bridge.last_error()
		_error_banner.visible = true
	else:
		_error_banner.visible = false


func _refresh_labels() -> void:
	_btn_view.text = "View: 3D Scene" if is_3d_view else "View: 2D Tactical"
	_btn_play.text = "Pause" if is_running else "Run"
	_btn_mode.text = "Ego: Jolt Manual" if is_manual_ego else "Ego: Rule Cruise"
	_btn_source.text = "Source: Remote" if bridge != null and bridge.is_remote() else "Source: Local"

	var contacts: Array = snapshot_data.get("active_contacts", [])
	_btn_clear.disabled = contacts.is_empty()

	var tick := int(snapshot_data.get("tick", 0))
	var sim_t := float(snapshot_data.get("sim_time", 0.0))
	var sigs: Dictionary = snapshot_data.get("signals", {})
	var ns_s := String(sigs.get("north_south", "-"))
	var ew_s := String(sigs.get("east_west", "-"))
	_status_label.text = "Tick %d | %.2fs | NS:%s EW:%s | Contacts:%d | %d FPS" % [
		tick, sim_t, ns_s, ew_s, contacts.size(), Engine.get_frames_per_second()
	]

	if is_3d_view:
		_hint_label.text = "[Tab] 2D/3D  [M] Rule/Jolt  [WASD] Drive (Jolt)  [Space] Run/Pause  [C] Clear  [R] Reset"
	else:
		_hint_label.text = "[Click Ped] Jaywalk  [Wheel/RMB] Zoom/Pan  [Tab] 2D/3D  [Space] Run/Pause  [N] Step  [R] Reset"


func _run_headless_verification() -> void:
	print("SLICE3_VERIFY_START")
	if not bridge.init_local(FIXED_DT, DEFAULT_SEED):
		printerr("FAIL: init_local failed: ", bridge.last_error())
		get_tree().quit(1)
		return
	_on_backend_ready()

	# 1. Verify 25 consecutive 2D <-> 3D switches in both running and paused states have diff == 0
	for i in range(25):
		if i % 2 == 0:
			var step_out := bridge.step()
			if step_out.is_empty():
				printerr("FAIL: step failed at switch ", i)
				get_tree().quit(1)
				return
		var before_json := bridge.get_snapshot_json()
		_toggle_view()
		_pull_and_render_snapshot(0.0)
		var after_json := bridge.get_snapshot_json()
		if before_json != after_json:
			printerr("FAIL: snapshot mismatch across 2D/3D switch ", i)
			get_tree().quit(1)
			return
	print("PASS: 25x 2D/3D view switches bit-identical (diff == 0)")

	# 2. Verify 1000-step determinism + jaywalk stimulus
	bridge.reset()
	var snap0: Dictionary = JSON.parse_string(bridge.get_snapshot_json())
	var ped_id := -1
	for e in snap0["entities"]:
		if e["kind"] == "Pedestrian":
			ped_id = int(e["id"])
			break
	if ped_id < 0:
		printerr("FAIL: no pedestrian found")
		get_tree().quit(1)
		return

	for step_idx in range(1000):
		if step_idx == 100:
			if not bridge.trigger_pedestrian_jaywalk(ped_id, 0.0, 0.0, 2.2):
				printerr("FAIL: trigger_pedestrian_jaywalk failed")
				get_tree().quit(1)
				return
		if bridge.step().is_empty():
			printerr("FAIL: step failed at ", step_idx)
			get_tree().quit(1)
			return
	var snap1000_a := bridge.get_snapshot_json()

	bridge.reset()
	for step_idx in range(1000):
		if step_idx == 100:
			bridge.trigger_pedestrian_jaywalk(ped_id, 0.0, 0.0, 2.2)
		bridge.step()
	var snap1000_b := bridge.get_snapshot_json()
	if snap1000_a != snap1000_b:
		printerr("FAIL: 1000-step Godot determinism mismatch")
		get_tree().quit(1)
		return
	print("PASS: 1000-step Godot CoreRuleCruise bit-identical")

	# 3. Verify hard-abort on invalid dt without crashing Godot host
	var bad_step := bridge.step_with_dt(0.0)
	if not bad_step.is_empty() or not bridge.is_halted():
		printerr("FAIL: invalid dt did not trigger hard-abort")
		get_tree().quit(1)
		return
	if not bridge.reset() or bridge.is_halted():
		printerr("FAIL: reset did not recover from halt")
		get_tree().quit(1)
		return
	print("PASS: hard-abort on dt <= 0 and reset recovery")

	print("SLICE3_VERIFY_OK")
	get_tree().quit(0)
