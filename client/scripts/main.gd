extends Control

const FIXED_DT := 0.02
const DEFAULT_SEED := 2026

var bridge: MovaraBridge
var map_data: Dictionary = {}
var prev_snapshot_data: Dictionary = {}
var snapshot_data: Dictionary = {}
var ego_entity_id: int = -1

var is_running: bool = true
var is_3d_view: bool = false
var is_driver_cam: bool = false
var is_manual_ego: bool = false
var _step_accum: float = 0.0

var _tactical_2d: Tactical2DView
var _viewport_container: SubViewportContainer
var _viewport_3d: SubViewport
var _scene_3d: Scene3DView

var _btn_view: Button
var _btn_cam: Button
var _btn_play: Button
var _btn_mode: Button
var _btn_clear: Button
var _btn_source: Button
var _map_selector: OptionButton
var _available_maps: Array[Dictionary] = []
var _status_label: Label
var _hint_label: Label
var _error_banner: PanelContainer
var _error_label: Label
var _notice_banner: PanelContainer
var _notice_label: Label


func _ready() -> void:
	bridge = MovaraBridge.new()
	_build_ui()

	var args := OS.get_cmdline_user_args()
	if "--verify-slice3" in args:
		is_running = false
		call_deferred("_run_headless_verification")
		return
	if "--verify-opendrive" in args:
		is_running = false
		call_deferred("_run_opendrive_verification")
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

	# Top dark control bar (always on top)
	var top_bar := PanelContainer.new()
	top_bar.z_index = 10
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

	_map_selector = OptionButton.new()
	_map_selector.focus_mode = Control.FOCUS_NONE
	_populate_map_selector()
	_map_selector.item_selected.connect(_on_map_selected)
	hbox.add_child(_map_selector)

	_btn_view = _make_button("View: 2D Tactical", _toggle_view)
	_btn_cam = _make_button("Cam: Chase", _toggle_camera_mode)
	_btn_play = _make_button("Pause", _toggle_running)
	var btn_step := _make_button("Step", _do_single_step)
	var btn_reset := _make_button("Reset", _do_reset)
	_btn_mode = _make_button("Ego: Rule Cruise", _toggle_ego_mode)
	_btn_clear = _make_button("Clear Contact", _do_clear_contact)
	_btn_source = _make_button("Source: Local", _toggle_source)

	for btn in [_btn_view, _btn_cam, _btn_play, btn_step, btn_reset, _btn_mode, _btn_clear, _btn_source]:
		hbox.add_child(btn)

	var spacer := Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	hbox.add_child(spacer)

	_status_label = Label.new()
	_status_label.add_theme_color_override("font_color", Color(0.78, 0.84, 0.90, 1.0))
	_status_label.add_theme_font_size_override("font_size", 13)
	hbox.add_child(_status_label)

	# Non-fatal notice banner (e.g., remote server not started)
	_notice_banner = PanelContainer.new()
	_notice_banner.z_index = 10
	var notice_style := StyleBoxFlat.new()
	notice_style.bg_color = Color(0.36, 0.25, 0.08, 1.0)
	notice_style.content_margin_left = 12
	notice_style.content_margin_right = 12
	notice_style.content_margin_top = 6
	notice_style.content_margin_bottom = 6
	_notice_banner.add_theme_stylebox_override("panel", notice_style)
	_notice_banner.visible = false
	root_vbox.add_child(_notice_banner)

	var notice_row := HBoxContainer.new()
	_notice_banner.add_child(notice_row)
	_notice_label = Label.new()
	_notice_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_notice_label.add_theme_color_override("font_color", Color(1.0, 0.95, 0.85, 1.0))
	notice_row.add_child(_notice_label)
	notice_row.add_child(_make_button("Dismiss", func() -> void: _notice_banner.visible = false))

	# Hard-abort error banner (hidden unless core/session halted)
	_error_banner = PanelContainer.new()
	_error_banner.z_index = 10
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

	# Main view area hosting both 2D tactical view and 3D SubViewport (clipped below top bar)
	var stage := Control.new()
	stage.clip_contents = true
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
	_viewport_3d.msaa_3d = Viewport.MSAA_4X
	_viewport_3d.screen_space_aa = Viewport.SCREEN_SPACE_AA_FXAA
	_viewport_3d.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	_viewport_container.add_child(_viewport_3d)

	_scene_3d = Scene3DView.new()
	_viewport_3d.add_child(_scene_3d)

	# Bottom-right subtle hotkey hint
	var hint_panel := PanelContainer.new()
	var hint_style := StyleBoxFlat.new()
	hint_style.bg_color = Color(0.06, 0.08, 0.11, 0.82)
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
	hint_panel.offset_left = -560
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


func _populate_map_selector() -> void:
	_available_maps.clear()
	_map_selector.clear()
	_available_maps.append({"name": "Built-in Ring", "xodr": "", "glb": ""})
	_map_selector.add_item("Map: Built-in Ring")

	var project_dir := ProjectSettings.globalize_path("res://")
	var repo_root := project_dir.path_join("..").simplify_path()
	for rel in [".local/maps", "assets/maps"]:
		var maps_dir := repo_root.path_join(rel)
		var dir := DirAccess.open(maps_dir)
		if dir == null:
			continue
		dir.list_dir_begin()
		var sub := dir.get_next()
		while sub != "":
			if dir.current_is_dir() and not sub.begins_with("."):
				var sub_path := maps_dir.path_join(sub)
				var xodr_path := sub_path.path_join(sub + ".xodr")
				if FileAccess.file_exists(xodr_path):
					var glb_path := sub_path.path_join(sub + ".glb")
					if not FileAccess.file_exists(glb_path):
						glb_path = sub_path.path_join(sub + ".gltf")
					_available_maps.append({
						"name": sub,
						"xodr": xodr_path,
						"glb": glb_path,
					})
					_map_selector.add_item("Map: " + sub)
			sub = dir.get_next()
		dir.list_dir_end()


func _on_map_selected(index: int) -> void:
	if index < 0 or index >= _available_maps.size():
		return
	var entry: Dictionary = _available_maps[index]
	if String(entry["xodr"]).is_empty():
		_init_local()
		return
	_load_opendrive_package(String(entry["name"]), String(entry["xodr"]), String(entry["glb"]))


func _load_opendrive_package(map_name: String, xodr_path: String, glb_path: String) -> void:
	_notice_banner.visible = false
	if not bridge.load_opendrive_map(xodr_path, 24, FIXED_DT, DEFAULT_SEED):
		_notice_label.text = "Failed to load OpenDRIVE `%s`: %s" % [map_name, bridge.last_error()]
		_notice_banner.visible = true
		return
	ego_entity_id = bridge.get_ego_entity_id()
	is_manual_ego = false
	_scene_3d.ego_vehicle.set_manual_enabled(false)
	map_data = {"opendrive": map_name}
	var net: Dictionary = JSON.parse_string(bridge.get_opendrive_network_json())
	_tactical_2d.set_opendrive_network(net)
	var load_res := _scene_3d.load_roadrunner_glb(glb_path)
	if not bool(load_res.get("ok", false)):
		_notice_label.text = "3D scene notice (%s): %s" % [map_name, String(load_res.get("error", ""))]
		_notice_banner.visible = true
	prev_snapshot_data = {}
	_pull_snapshot(true)
	_render_views(0.0, 1.0)
	_sync_error_banner()
	_refresh_labels()


func _init_local() -> void:
	_notice_banner.visible = false
	if not bridge.init_local(FIXED_DT, DEFAULT_SEED):
		_sync_error_banner()
		return
	_on_backend_ready()


func _connect_remote(addr: String) -> void:
	if not bridge.connect_remote(addr, "godot-client", "Controller"):
		_notice_label.text = "Remote connect failed: " + bridge.last_error()
		_notice_banner.visible = true
		_sync_error_banner()
		return
	_notice_banner.visible = false
	_on_backend_ready()


func _on_backend_ready() -> void:
	ego_entity_id = bridge.get_ego_entity_id()
	is_manual_ego = false
	_scene_3d.ego_vehicle.set_manual_enabled(false)
	map_data = JSON.parse_string(bridge.get_map_json())
	_tactical_2d.set_map_data(map_data)
	_scene_3d.build_from_map(bridge, map_data)
	prev_snapshot_data = {}
	_pull_snapshot(true)
	_render_views(0.0, 1.0)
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
		KEY_F:
			_toggle_camera_mode()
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
	if bridge == null or map_data.is_empty() or bridge.is_halted():
		_sync_error_banner()
		return

	if is_running and is_manual_ego:
		_scene_3d.ego_vehicle.step_keyboard_physics(delta)

	if not is_running:
		return

	_step_accum += delta
	var stepped := false
	while _step_accum >= FIXED_DT:
		_step_accum -= FIXED_DT
		prev_snapshot_data = snapshot_data
		if not _advance_core_step():
			break
		_pull_snapshot(false)
		stepped = true
	if stepped:
		_refresh_labels()


func _process(delta: float) -> void:
	if bridge == null or snapshot_data.is_empty():
		return
	var alpha := clampf(_step_accum / FIXED_DT, 0.0, 1.0) if is_running else 1.0
	_render_views(delta, alpha)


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


func _pull_snapshot(reset_prev: bool) -> void:
	var raw := bridge.get_snapshot_json()
	if raw.is_empty():
		_sync_error_banner()
		return
	var parsed = JSON.parse_string(raw)
	if typeof(parsed) != TYPE_DICTIONARY:
		return
	snapshot_data = parsed
	if reset_prev or prev_snapshot_data.is_empty():
		prev_snapshot_data = snapshot_data


func _render_views(delta: float, alpha: float) -> void:
	_tactical_2d.set_snapshot_data(snapshot_data, prev_snapshot_data, alpha)
	_scene_3d.sync_snapshot(bridge, snapshot_data, delta, prev_snapshot_data, alpha)


func _toggle_view() -> void:
	is_3d_view = not is_3d_view
	_tactical_2d.visible = not is_3d_view
	_viewport_container.visible = is_3d_view
	_refresh_labels()


func _toggle_camera_mode() -> void:
	is_driver_cam = not is_driver_cam
	if not is_3d_view:
		is_3d_view = true
		_tactical_2d.visible = false
		_viewport_container.visible = true
	_scene_3d.set_driver_cockpit_mode(is_driver_cam)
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
	prev_snapshot_data = snapshot_data
	if _advance_core_step():
		_pull_snapshot(true)
		_render_views(FIXED_DT, 1.0)
	_refresh_labels()


func _do_reset() -> void:
	if bridge.reset():
		is_manual_ego = false
		_scene_3d.ego_vehicle.set_manual_enabled(false)
		is_running = true
		_step_accum = 0.0
		_pull_snapshot(true)
		_render_views(0.0, 1.0)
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
	_pull_snapshot(true)
	_render_views(0.0, 1.0)
	_sync_error_banner()
	_refresh_labels()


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
	_pull_snapshot(true)
	_render_views(0.0, 1.0)


func _sync_error_banner() -> void:
	if bridge.is_halted():
		_error_label.text = "HALTED: " + bridge.last_error()
		_error_banner.visible = true
	else:
		_error_banner.visible = false


func _refresh_labels() -> void:
	_btn_view.text = "View: 3D Scene" if is_3d_view else "View: 2D Tactical"
	_btn_cam.text = "Cam: Driver" if is_driver_cam else "Cam: Chase"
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
		_hint_label.text = "[Tab] 2D/3D  [F] Chase/Driver  [M] Rule/Jolt  [WASD] Drive  [Space] Run/Pause  [C] Clear  [R] Reset"
	else:
		_hint_label.text = "[Click Ped] Jaywalk  [Wheel/RMB] Zoom/Pan  [Tab] 2D/3D  [F] Driver View  [Space] Run/Pause  [R] Reset"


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
		_pull_snapshot(true)
		_render_views(0.0, 1.0)
		var after_json := bridge.get_snapshot_json()
		if before_json != after_json:
			printerr("FAIL: snapshot mismatch across 2D/3D switch ", i)
			get_tree().quit(1)
			return
	print("PASS: 25x 2D/3D view switches bit-identical (diff == 0)")

	# 2. Verify 1000-step determinism + jaywalk stimulus + ring road containment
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

	var ring_r := float(map_data.get("ring_radius", 48.0))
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
	var parsed_a: Dictionary = JSON.parse_string(snap1000_a)
	for e in parsed_a["entities"]:
		var p: Dictionary = e["pose"]["position"]
		var r := Vector2(float(p["x"]), float(p["y"])).length()
		if r > ring_r + 12.0:
			printerr("FAIL: entity escaped ring road: id=", e["id"], " r=", r)
			get_tree().quit(1)
			return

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
	print("PASS: 1000-step Godot CoreRuleCruise bit-identical and stayed inside ring road")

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


func _run_opendrive_verification() -> void:
	print("OPENDRIVE_VERIFY_START")
	var project_dir := ProjectSettings.globalize_path("res://")
	var repo_root := project_dir.path_join("..").simplify_path()
	for name_str in ["ScenarioBasic", "TunnelAndBridge"]:
		var base_dir := repo_root.path_join(".local/maps").path_join(name_str)
		var xodr := base_dir.path_join(name_str + ".xodr")
		var glb := base_dir.path_join(name_str + ".glb")
		if not FileAccess.file_exists(xodr) or not FileAccess.file_exists(glb):
			print("SKIP: ", name_str)
			continue
		if not bridge.load_opendrive_map(xodr, 16, FIXED_DT, DEFAULT_SEED):
			printerr("FAIL: load_opendrive_map failed for ", name_str, ": ", bridge.last_error())
			get_tree().quit(1)
			return
		var net: Dictionary = JSON.parse_string(bridge.get_opendrive_network_json())
		_tactical_2d.set_opendrive_network(net)
		var res := _scene_3d.load_roadrunner_glb(glb)
		if not bool(res.get("ok", false)):
			printerr("FAIL: load_roadrunner_glb failed for ", name_str, ": ", res)
			get_tree().quit(1)
			return
		var colliders := int(res.get("collider_meshes", 0))
		if colliders <= 0:
			printerr("FAIL: no road colliders generated for ", name_str)
			get_tree().quit(1)
			return
		for _i in range(50):
			if bridge.step().is_empty():
				printerr("FAIL: step failed on ", name_str)
				get_tree().quit(1)
				return
		_pull_snapshot(true)
		_render_views(0.0, 1.0)
		print("PASS: %s (.xodr + .glb loaded, road_colliders=%d, active_vehicles=%d)" % [
			name_str, colliders, snapshot_data.get("entities", []).size()
		])
	print("OPENDRIVE_VERIFY_OK")
	get_tree().quit(0)
