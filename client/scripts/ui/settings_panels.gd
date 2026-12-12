extends Control

const ClientConfig := preload("res://scripts/client_config.gd")
const CommandPalette := preload("res://scripts/command_palette.gd")
const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const FloatingPanel := preload("res://scripts/ui/ui_floating_panel.gd")
const DropdownButton := preload("res://scripts/ui/ui_dropdown_button.gd")
const CollapsibleSection := preload("res://scripts/ui/ui_collapsible_section.gd")
const TRAFFIC_DEFAULTS := ClientConfig.TRAFFIC_DEFAULTS
const DebugScenarioPresets := preload("res://scripts/debug_scenario_presets.gd")
const TRAFFIC_FIELDS := ["time_headway_s", "min_gap_m", "max_accel", "comfort_decel"]
const SUN_PRESETS: Array[String] = ["Morning", "Noon", "Golden", "Dusk", "Night"]
const WEATHER_PRESETS: Array[String] = ClientConfig.WEATHER_PRESETS

signal settings_changed
signal driver_view_requested(enabled: bool)
signal ego_model_requested(id: String)
signal cockpit_option_changed(key: String)
signal projection_changed
signal calibration_changed
signal calibration_reset_requested
signal environment_changed(preset: bool)
signal traffic_params_changed(allow_preset_fallback: bool)
signal native_config_changed
signal inspection_requested
signal traffic_heterogeneity_changed
signal signal_controller_changed
signal debug_resolution_changed(resolution: String)
signal debug_visibility_changed(visible: bool)

var _client_config: ClientConfig
var _command_palette: CommandPalette
var _strings: UiStrings
var _scene_3d: Scene3DView
var _viewport_3d: SubViewport
var _anchors: Dictionary
var _icons: Dictionary
var _panels: Dictionary[String, FloatingPanel] = {}
var _is_3d_view := false
var _traffic_available := false
var _traffic_params_supported := false
var _traffic_extended_supported := false
var _traffic_heterogeneity_supported := false
var _native_supported := false
var _inspect: Button
var _native_section: CollapsibleSection
var _native_scroll: ScrollContainer
var _debug_available := false
var _panel_access := true
var _has_contact := false
var _headlight_button: Button
var _hide_wheel_toggle: CheckButton
var _side_mirrors_toggle: CheckButton
var _windshield_hud_toggle: CheckButton
var _calibration_toggle: Button
var _calibration_scroll: ScrollContainer
var _sliders: Dictionary = {}
var _slider_labels: Dictionary = {}
var _sun_index: int = 1
var _weather_index: int = 0
var _env_panel: FloatingPanel
var _cockpit_panel: FloatingPanel
var _traffic_panel: FloatingPanel
var _signal_strategy: OptionButton
var _ego_model_picker: OptionButton
var _cockpit_controls: Array[Control] = []
var _driver_view_toggle: CheckButton
var _immersive_toggle: CheckButton
var _hint_toggle: CheckButton
var _bubble_toggle: CheckButton
var _traffic_status: Label
var _traffic_keep_clear: CheckButton
const VEHICLE_MODELS := ["IdmStandard", "Krauss", "Gipps", "CarlaTm", "MovaraNative"]
var _vehicle_picker: OptionButton
var _pedestrian_picker: OptionButton
var _traffic_style_buttons: Dictionary = {}
var _traffic_style_row: HBoxContainer
var _headway_label: Label
var _env_summary: Label
var _sun_buttons: Array[Button] = []
var _weather_buttons: Array[Button] = []
var _telemetry_toggle: CheckButton
var _debug_panel: FloatingPanel
var _debug_sections: Array[CollapsibleSection] = []
var _debug_actions: Dictionary = {}
var _debug_resolution_picker: OptionButton
var _debug_event_status: Label
var _debug_status_text: Array[String] = ["", ""]
var _debug_events_busy := false


func build(config: ClientConfig, palette: CommandPalette, strings: UiStrings, scene: Scene3DView, viewport: SubViewport, anchors: Dictionary, icons: Dictionary) -> void:
	_client_config = config
	_command_palette = palette
	_strings = strings
	_scene_3d = scene
	_viewport_3d = viewport
	_anchors = anchors
	_icons = icons
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	z_index = 30
	_build_environment_panel()
	_build_cockpit_panel()
	_build_traffic_panel()
	_build_signals_panel()
	_build_debug_panel()
	resized.connect(reflow)


func _make_settings_panel(id: String, english: String, chinese: String, start_pinned: bool = false) -> FloatingPanel:
	var panel := FloatingPanel.new()
	panel.name = id.capitalize() + "Panel"
	panel.z_index = 0
	panel.pinned = start_pinned
	panel.hide()
	add_child(panel)
	panel.configure(_strings.text(english, chinese), _anchors.get(id), _icons["pin"], _icons["close"])
	_strings.label(panel.heading, english, chinese)
	panel.set_language(_strings.language)
	panel.pinned_changed.connect(_on_panel_pin_changed.bind(panel))
	panel.visibility_changed.connect(_on_panel_visibility_changed.bind(id, panel))
	panel.closing_started.connect(_on_panel_visibility_changed.bind(id, panel))
	_panels[id] = panel
	return panel


func _on_panel_visibility_changed(id: String, panel: FloatingPanel) -> void:
	var trigger := _anchors.get(id) as DropdownButton
	if trigger != null:
		trigger.set_expanded(panel.is_open())
	if id == "debug":
		debug_visibility_changed.emit(panel.is_open())


func _on_panel_pin_changed(pinned: bool, panel: FloatingPanel) -> void:
	if not pinned and panel.visible:
		hide_dropdowns(panel)
	panel.move_to_front()
	reflow()


func toggle_panel(id: String) -> void:
	var panel: FloatingPanel = _panels.get(id)
	if not _panel_access or panel == null or (id == "cockpit" and not _is_3d_view):
		return
	if panel.is_open():
		panel.dismiss_animated()
		return
	if not panel.pinned:
		hide_dropdowns(panel)
	panel.show()
	panel.move_to_front()
	panel.reset_size()
	refresh_traffic_controls()
	reflow.call_deferred()


func hide_dropdowns(except: FloatingPanel = null) -> void:
	for panel in _panels.values():
		if not panel.pinned and panel != except:
			panel.dismiss_animated()


func set_panel_access(enabled: bool) -> void:
	_panel_access = enabled
	if not enabled:
		for panel: FloatingPanel in _panels.values():
			panel.hide()


func set_interactive(enabled: bool) -> void:
	focus_behavior_recursive = Control.FOCUS_BEHAVIOR_ENABLED if enabled else Control.FOCUS_BEHAVIOR_DISABLED
	mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_ENABLED if enabled else Control.MOUSE_BEHAVIOR_DISABLED


func has_open_dropdown() -> bool:
	for panel: FloatingPanel in _panels.values():
		if panel.is_open() and not panel.pinned:
			return true
	return false


func environment_visible() -> bool:
	return _env_panel.is_open()


func handle_panel_input(event: InputEvent) -> bool:
	if mouse_behavior_recursive == Control.MOUSE_BEHAVIOR_DISABLED:
		return false
	if event is InputEventMouseButton and event.pressed:
		var hit: FloatingPanel
		for node in get_children():
			var panel := node as FloatingPanel
			if panel.is_open() and panel.get_global_rect().has_point(event.position):
				hit = panel
		for id in _panels:
			var panel := _panels[id]
			var trigger: Control = _anchors.get(id)
			if panel.is_open() and not panel.pinned and panel != hit and (trigger == null or not trigger.get_global_rect().has_point(event.position)):
				panel.dismiss_animated()
		if hit != null:
			hit.move_to_front()
	elif event.is_action_pressed("ui_cancel"):
		for panel in _panels.values():
			if panel.is_open() and not panel.pinned:
				panel.dismiss_animated()
				return true
	return false


func _fit_scroll(panel: FloatingPanel, scroll: ScrollContainer) -> void:
	if not scroll.is_visible_in_tree():
		return
	var fixed_height := panel.get_combined_minimum_size().y - scroll.get_combined_minimum_size().y
	var content_height := (scroll.get_child(0) as Control).get_combined_minimum_size().y
	var y := panel.position.y if not panel.pinned else 0.0
	var scroll_height := clampf(size.y - y - fixed_height - 8.0, 48.0, content_height)
	if not is_equal_approx(scroll.custom_minimum_size.y, scroll_height):
		scroll.custom_minimum_size.y = scroll_height
		panel.reset_size()


func reflow() -> void:
	_fit_scroll(_cockpit_panel, _calibration_scroll)
	_fit_scroll(_traffic_panel, _native_scroll)
	for panel in _panels.values():
		panel.reflow()


func refresh_view(is_3d: bool, driving: bool) -> void:
	_is_3d_view = is_3d
	if not is_3d and not _cockpit_panel.pinned:
		_cockpit_panel.dismiss_animated()
	_driver_view_toggle.set_pressed_no_signal(driving)
	for control in _cockpit_controls:
		if control is HSlider:
			control.editable = driving
			control.modulate.a = 1.0 if driving else 0.45
		elif control is BaseButton:
			control.disabled = not driving
	if not driving and _calibration_toggle.button_pressed:
		_calibration_toggle.button_pressed = false
	var immersive := driving and _immersive_toggle.button_pressed
	for toggle in [_telemetry_toggle, _hint_toggle, _bubble_toggle]:
		toggle.disabled = not immersive


func refresh_language() -> void:
	_refresh_signal_controls()
	for panel in _panels.values():
		panel.set_language(_strings.language)
	for index in SUN_PRESETS.size():
		_sun_buttons[index].text = _command_palette.command_title("sun." + SUN_PRESETS[index].to_lower())
	for index in WEATHER_PRESETS.size():
		_weather_buttons[index].text = _command_palette.command_title("weather." + WEATHER_PRESETS[index].to_lower())
	refresh_headlight_button()
	refresh_environment_summary()
	refresh_traffic_controls()
	_refresh_debug_panel()
	reflow.call_deferred()


func set_runtime_state(ready: bool, halted: bool, has_contact: bool, opendrive: bool, params_supported: bool, heterogeneity_supported: bool, extended_supported: bool, pedestrian_supported: bool, native_supported: bool) -> void:
	_pedestrian_picker.disabled = not (ready and opendrive and pedestrian_supported) or halted
	_debug_available = ready and not halted
	_has_contact = has_contact
	_traffic_params_supported = params_supported
	_traffic_heterogeneity_supported = heterogeneity_supported
	if _traffic_available != opendrive or _traffic_extended_supported != extended_supported or _native_supported != native_supported:
		_native_supported = native_supported
		_traffic_extended_supported = extended_supported
		_traffic_available = opendrive
		refresh_traffic_controls()
	_refresh_debug_panel()


func apply_preferences() -> void:
	var cockpit: Dictionary = _client_config.values["cockpit"]
	for row in [[_hide_wheel_toggle, "hide_steering_wheel"], [_side_mirrors_toggle, "virtual_side_mirrors"],
		[_windshield_hud_toggle, "windshield_hud"], [_immersive_toggle, "immersive_driving"],
		[_telemetry_toggle, "show_telemetry"], [_hint_toggle, "show_key_hints"], [_bubble_toggle, "show_sim_bubbles"]]:
		row[0].set_pressed_no_signal(cockpit[row[1]])
	_traffic_keep_clear.set_pressed_no_signal(_client_config.values["traffic"]["keep_clear"])
	var environment: Dictionary = _client_config.values["environment"]
	_sun_index = SUN_PRESETS.find(environment["sun_preset"])
	if _sun_index < 0:
		_sun_index = 1
	environment["sun_preset"] = SUN_PRESETS[_sun_index]
	_weather_index = maxi(0, WEATHER_PRESETS.find(environment["weather_preset"]))
	environment["weather_preset"] = WEATHER_PRESETS[_weather_index]
	refresh_controls()


func select_model(id: String) -> void:
	for index in _ego_model_picker.item_count:
		if _ego_model_picker.get_item_metadata(index) == id:
			_ego_model_picker.select(index)
			break


func model_calibration() -> Dictionary:
	var ego := _scene_3d.ego_vehicle
	return _client_config.model_calibration(ego.ego_model, ego.cluster_default_style())


func _traffic_command_id(preset: String) -> String:
	return "traffic." + preset.trim_prefix("Idm").to_lower()


func sun_index() -> int:
	return _sun_index


func weather_index() -> int:
	return _weather_index


func traffic_status(text: String) -> void:
	if _traffic_status.text == text:
		return
	_traffic_status.text = text
	_traffic_panel.reset_size.call_deferred()
	reflow.call_deferred()


func toggle_cockpit_option(key: String) -> void:
	var cockpit: Dictionary = _client_config.values["cockpit"]
	_on_cockpit_option_changed(not bool(cockpit[key]), key)
	apply_preferences()


func _on_cockpit_option_changed(enabled: bool, key: String) -> void:
	_client_config.values["cockpit"][key] = enabled
	cockpit_option_changed.emit(key)
	settings_changed.emit()


func _build_environment_panel() -> void:
	_env_panel = _make_settings_panel("environment", "Environment", "环境")
	var column := _env_panel.content
	_sun_buttons = _add_environment_options(column, "Sun / Time", "光照时段", SUN_PRESETS, _sun_index, "sun")
	_weather_buttons = _add_environment_options(column, "Weather", "天气", WEATHER_PRESETS, _weather_index, "weather")
	column.add_child(HSeparator.new())
	_add_settings_slider(column, "Streetlight Brightness", "路灯亮度", "streetlight_brightness", 0.0, 2.0, 0.05)
	_add_settings_slider(column, "NPC Headlight Brightness", "NPC 车灯亮度", "npc_headlight_brightness", 0.0, 2.0, 0.05)
	_scene_3d.lighting_availability_changed.connect(_refresh_night_lighting_controls)
	_refresh_night_lighting_controls()
	_add_settings_slider(column, "Sun Elevation", "太阳高度", "sun_elevation_deg", -15.0, 80.0, 1.0)
	_add_settings_slider(column, "Fog Density", "雾浓度", "fog_visibility_m", 0.0, 100.0, 1.0)
	_add_settings_slider(column, "Rain / Snow / Dust", "雨雪／沙尘强度", "precip_intensity", 0.0, 1.0, 0.01)
	_add_settings_slider(column, "Cloud Cover", "云量", "cloud_cover", 0.0, 1.0, 0.01)
	_env_summary = _make_panel_label(column)


func _refresh_night_lighting_controls() -> void:
	_sliders["streetlight_brightness"].editable = _scene_3d.streetlights_available()
	_sliders["npc_headlight_brightness"].editable = _scene_3d.night_lighting_available()


func _build_cockpit_panel() -> void:
	_cockpit_panel = _make_settings_panel("cockpit", "Cockpit", "座舱")
	var column := _cockpit_panel.content
	_cockpit_panel.custom_minimum_size.x = 380
	_driver_view_toggle = _add_panel_toggle(column, "Driver Cockpit", "座舱视角", driver_view_requested.emit)
	var model_row := HBoxContainer.new()
	column.add_child(model_row)
	var model_label := _make_panel_label(model_row)
	_strings.label(model_label, "Vehicle Model", "座舱车型")
	_ego_model_picker = OptionButton.new()
	_ego_model_picker.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	model_row.add_child(_ego_model_picker)
	var models := _scene_3d.ego_vehicle.cockpit_models()
	for id in models:
		_ego_model_picker.add_item(models[id])
		_ego_model_picker.set_item_metadata(_ego_model_picker.item_count - 1, id)
	_ego_model_picker.disabled = models.is_empty()
	_ego_model_picker.item_selected.connect(func(index: int) -> void:
		ego_model_requested.emit(String(_ego_model_picker.get_item_metadata(index))))
	column.add_child(HSeparator.new())
	_add_settings_slider(column, "Vertical FOV", "竖直视野", "vertical_fov_deg", 45.0, 90.0, 1.0, "cockpit")
	column.add_child(HSeparator.new())
	_hide_wheel_toggle = _add_panel_toggle(column, "Hide Steering Wheel", "隐藏方向盘", _on_cockpit_option_changed.bind("hide_steering_wheel"))
	_side_mirrors_toggle = _add_panel_toggle(column, "Virtual Mirrors", "虚拟后视镜", _on_cockpit_option_changed.bind("virtual_side_mirrors"))
	_windshield_hud_toggle = _add_panel_toggle(column, "Windshield HUD", "前挡抬头显示", _on_cockpit_option_changed.bind("windshield_hud"))
	_headlight_button = UiStrings.button("Headlights", _command_palette.execute_command.bind("ego.headlights"))
	column.add_child(_headlight_button)
	column.add_child(HSeparator.new())
	_immersive_toggle = _add_panel_toggle(column, "Immersive Driving", "沉浸驾驶", _on_cockpit_option_changed.bind("immersive_driving"))
	_telemetry_toggle = _add_panel_toggle(column, "Show Telemetry", "显示状态数据", _on_cockpit_option_changed.bind("show_telemetry"))
	_hint_toggle = _add_panel_toggle(column, "Show Key Hints", "显示操作提示", _on_cockpit_option_changed.bind("show_key_hints"))
	_bubble_toggle = _add_panel_toggle(column, "Show Sim Bubbles", "显示仿真通知", _on_cockpit_option_changed.bind("show_sim_bubbles"))
	for control in [_hide_wheel_toggle, _side_mirrors_toggle, _windshield_hud_toggle, _immersive_toggle,
		_telemetry_toggle, _hint_toggle, _bubble_toggle]:
		_cockpit_controls.append(control)
	column.add_child(HSeparator.new())
	var edit_layout := UiStrings.button("Edit HUD Layout", _command_palette.execute_command.bind("view.edit_layout"))
	_strings.label(edit_layout, "Edit HUD Layout", "编辑界面布局")
	column.add_child(edit_layout)
	_calibration_toggle = Button.new()
	_calibration_toggle.toggle_mode = true
	_calibration_toggle.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_strings.label(_calibration_toggle, "Calibration ▸", "位置校准 ▸")
	_calibration_toggle.toggled.connect(_set_calibration_expanded)
	_cockpit_controls.append(_calibration_toggle)
	column.add_child(_calibration_toggle)
	_calibration_scroll = ScrollContainer.new()
	_calibration_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	column.add_child(_calibration_scroll)
	_calibration_scroll.hide()
	var calibration := VBoxContainer.new()
	calibration.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_calibration_scroll.add_child(calibration)
	for row in [
		["seat_offset_x", "Seat X", "座椅 X"], ["seat_offset_y", "Seat Y", "座椅 Y"], ["seat_offset_z", "Seat Z", "座椅 Z"],
		["center_mirror_x", "Mirror X", "内后视镜 X"], ["center_mirror_y", "Mirror Y", "内后视镜 Y"],
		["center_mirror_z", "Mirror Z", "内后视镜 Z"], ["center_mirror_scale", "Mirror Scale", "内后视镜大小"],
	]:
		var limits: Vector2 = ClientConfig.COCKPIT_CALIBRATION_LIMITS[row[0]]
		_add_settings_slider(calibration, row[1], row[2], row[0], limits.x, limits.y, 0.01, "cockpit_calibration")
	var reset := UiStrings.button("Reset Calibration", calibration_reset_requested.emit)
	_strings.label(reset, "Reset Calibration", "重置校准")
	calibration.add_child(reset)


func _set_calibration_expanded(expanded: bool) -> void:
	_calibration_scroll.visible = expanded
	var arrow := " ▾" if expanded else " ▸"
	_strings.label(_calibration_toggle, "Calibration" + arrow, "位置校准" + arrow)
	_cockpit_panel.reset_size()
	reflow.call_deferred()


func _add_model_picker(column: Container, english: String, chinese: String, models: Array) -> OptionButton:
	var row := HBoxContainer.new()
	column.add_child(row)
	var label := _make_panel_label(row)
	label.custom_minimum_size.x = 100
	_strings.label(label, english, chinese)
	var picker := OptionButton.new()
	picker.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	for model in models:
		picker.add_item(model)
	row.add_child(picker)
	return picker


func _build_traffic_panel() -> void:
	_traffic_panel = _make_settings_panel("traffic", "Traffic", "交通流")
	var column := _traffic_panel.content
	_traffic_panel.custom_minimum_size.x = 365
	_vehicle_picker = _add_model_picker(column, "Vehicles", "车辆模型", VEHICLE_MODELS)
	_vehicle_picker.item_selected.connect(func(index: int) -> void:
		_command_palette.execute_command(_traffic_command_id(VEHICLE_MODELS[index])))
	_inspect = UiStrings.button("", func() -> void:
		hide_dropdowns()
		inspection_requested.emit())
	_strings.label(_inspect, "Inspect", "车辆诊断")
	_vehicle_picker.get_parent().add_child(_inspect)
	_pedestrian_picker = _add_model_picker(column, "Pedestrians", "行人模型", ClientConfig.PEDESTRIAN_MODELS.keys())
	_pedestrian_picker.item_selected.connect(func(index: int) -> void:
		_client_config.values["connection"]["pedestrian_model"] = ClientConfig.PEDESTRIAN_MODELS.keys()[index]
		traffic_params_changed.emit(false)
		settings_changed.emit())

	_traffic_style_row = HBoxContainer.new()
	column.add_child(_traffic_style_row)
	var styles := ["IdmCautious", "IdmStandard", "IdmAggressive"]
	var english := ["Cautious", "Standard", "Aggressive"]
	var chinese := ["保守", "标准", "激进"]
	for index in styles.size():
		var button := UiStrings.button(english[index], _select_traffic_style.bind(styles[index]))
		_strings.label(button, english[index], chinese[index])
		button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		button.toggle_mode = true
		_traffic_style_row.add_child(button)
		_traffic_style_buttons[styles[index]] = button
	column.add_child(HSeparator.new())
	_add_settings_slider(column, "Target Vehicles", "目标车辆数", "target_vehicle_count", 8, 80, 2, "traffic")
	_add_settings_slider(column, "Min Gap s₀ (m)", "最小净距 s₀ (米)", "min_gap_m", 0.8, 8.0, 0.1, "traffic")
	_add_settings_slider(column, "Max Accel a", "最大加速度 a", "max_accel", 0.5, 6.0, 0.1, "traffic")
	_add_settings_slider(column, "Comfort Decel b", "舒适减速度 b", "comfort_decel", 1.0, 8.0, 0.1, "traffic")
	_add_settings_slider(column, "Heterogeneity", "车流多样性", "heterogeneity", 0.0, 1.0, 0.01, "traffic")
	_traffic_keep_clear = _add_panel_toggle(column, "Junction Keep-Clear", "保持路口畅通", _on_keep_clear_changed)
	column.add_child(HSeparator.new())
	_headway_label = _add_settings_slider(column, "Time Headway (s)", "期望车头时距（秒）", "time_headway_s", 0.4, 4.0, 0.1, "traffic")
	_add_settings_slider(column, "Dawdle", "随机慢化系数", "dawdle", 0.0, 1.0, 0.01, "traffic")
	_add_settings_slider(column, "Leader Decel Estimate", "前车制动估计", "leader_decel_est", 1.0, 8.0, 0.1, "traffic")
	_add_settings_slider(column, "Speed Difference", "超速倾向", "speed_diff_pct", -0.30, 0.40, 0.01, "traffic")
	_add_settings_slider(column, "Ignore Signals", "忽略信号概率", "ignore_lights_ratio", 0.0, 1.0, 0.01, "traffic")
	_add_settings_slider(column, "Lane Change Aggression", "换道积极度", "lane_change_aggression", 0.2, 2.5, 0.05, "traffic")
	_native_section = CollapsibleSection.new()
	column.add_child(_native_section)
	_native_section.configure("", false)
	_native_section.hide()
	_native_scroll = ScrollContainer.new()
	_native_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_native_section.content.add_child(_native_scroll)
	var native_controls := VBoxContainer.new()
	native_controls.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_native_scroll.add_child(native_controls)
	for section in ClientConfig.NATIVE_PARAMETERS:
		if section == "braking":
			native_controls.add_child(HSeparator.new())
		for key in ClientConfig.NATIVE_PARAMETERS[section]:
			var spec: Array = ClientConfig.NATIVE_PARAMETERS[section][key]
			var title := _add_settings_slider(native_controls, spec[0], spec[1], key, spec[2], spec[3], spec[4], section)
			if key == "emergency_decel":
				_strings.tooltip(title, "Maximum deceleration requested by the driver.", "驾驶员紧急制动时请求的最大减速度。")
			(_sliders[key] as HSlider).scrollable = false
	_native_section.content.visibility_changed.connect(func() -> void:
		_traffic_panel.reset_size.call_deferred()
		reflow.call_deferred())
	_traffic_status = _make_panel_label(column)
	_traffic_status.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART


func _build_signals_panel() -> void:
	var panel := _make_settings_panel("signals", "Signals", "信号")
	panel.custom_minimum_size.x = 370
	var label := _make_panel_label(panel.content)
	_strings.label(label, "Scheduling Model", "调度模型")
	_signal_strategy = OptionButton.new()
	for strategy in ClientConfig.SIGNAL_STRATEGIES:
		_signal_strategy.add_item(strategy)
	_signal_strategy.item_selected.connect(func(index: int) -> void:
		select_signal_strategy(ClientConfig.SIGNAL_STRATEGIES.keys()[index]))
	panel.content.add_child(_signal_strategy)
	for key in ClientConfig.SIGNAL_PARAMETERS:
		var spec: Array = ClientConfig.SIGNAL_PARAMETERS[key]
		_add_settings_slider(panel.content, spec[0], spec[1], key, spec[2], spec[3], spec[4], "signal_controller")
	_refresh_signal_controls()


func select_signal_strategy(strategy: String) -> void:
	_client_config.values["signal_controller"]["strategy"] = strategy
	_refresh_signal_controls()
	signal_controller_changed.emit()
	settings_changed.emit()


func _refresh_signal_controls() -> void:
	var controller: Dictionary = _client_config.values["signal_controller"]
	var strategies := ClientConfig.SIGNAL_STRATEGIES.keys()
	for index in strategies.size():
		var titles: Array = ClientConfig.SIGNAL_STRATEGIES[strategies[index]]
		_signal_strategy.set_item_text(index, _strings.text(titles[0], titles[1]))
	var strategy: String = controller["strategy"]
	_signal_strategy.select(strategies.find(strategy))
	for key in ["min_green_s", "max_green_s", "gap_out_s"]:
		_sliders[key].set_block_signals(true)
	_sliders["min_green_s"].max_value = controller["max_green_s"]
	_sliders["max_green_s"].min_value = controller["min_green_s"]
	_sliders["gap_out_s"].max_value = controller["max_green_s"]
	for key in ["min_green_s", "max_green_s", "gap_out_s"]:
		_sliders[key].set_block_signals(false)
	var adaptive := strategy in ["Actuated", "MaxPressure"]
	_sliders["min_green_s"].editable = adaptive
	_sliders["max_green_s"].editable = adaptive
	_sliders["gap_out_s"].editable = strategy == "Actuated"
	_sliders["progression_speed_mps"].editable = strategy == "GreenWave"


func _add_panel_toggle(column: VBoxContainer, english: String, chinese: String, callback: Callable) -> CheckButton:
	var button := CheckButton.new()
	_strings.label(button, english, chinese)
	button.focus_mode = Control.FOCUS_NONE
	button.toggled.connect(callback)
	column.add_child(button)
	return button


func _make_panel_label(column: Container) -> Label:
	var label := Label.new()
	label.add_theme_font_size_override("font_size", 12)
	column.add_child(label)
	return label


func _add_settings_slider(column: VBoxContainer, title: String, title_zh: String, key: String, minimum: float, maximum: float, step: float, section: String = "environment") -> Label:
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 10)
	column.add_child(row)
	var label := Label.new()
	_strings.label(label, title, title_zh)
	label.custom_minimum_size.x = 143
	label.add_theme_font_size_override("font_size", 13)
	row.add_child(label)
	var slider := HSlider.new()
	slider.min_value = minimum
	slider.max_value = maximum
	slider.step = step
	slider.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	slider.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	slider.focus_mode = Control.FOCUS_CLICK
	slider.set_meta("settings_section", section)
	slider.value_changed.connect(_on_settings_slider_changed.bind(key, section))
	if section in ["cockpit", "cockpit_calibration"]:
		_cockpit_controls.append(slider)
	row.add_child(slider)
	_sliders[key] = slider
	var value := Label.new()
	value.custom_minimum_size.x = 112 if key == "vertical_fov_deg" else 42
	value.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	value.add_theme_font_size_override("font_size", 13)
	row.add_child(value)
	_slider_labels[key] = value
	return label


func _settings_for_section(section: String) -> Dictionary:
	return model_calibration() if section == "cockpit_calibration" else _client_config.values[section]


func _on_settings_slider_changed(value: float, key: String, section: String) -> void:
	var stored: Variant = value
	if key == "fog_visibility_m":
		stored = lerpf(2000.0, 30.0, value / 100.0)
	elif key == "target_vehicle_count":
		stored = roundi(value)
	_settings_for_section(section)[key] = stored
	match section:
		"cockpit":
			projection_changed.emit()
		"cockpit_calibration":
			calibration_changed.emit()
		"perception", "braking":
			native_config_changed.emit()
		"traffic":
			if key == "heterogeneity":
				refresh_traffic_controls()
				traffic_heterogeneity_changed.emit()
			else:
				traffic_params_changed.emit(false)
		"signal_controller":
			if key == "max_green_s":
				var controller: Dictionary = _client_config.values[section]
				controller["gap_out_s"] = minf(controller["gap_out_s"], value)
				_sliders["gap_out_s"].set_value_no_signal(controller["gap_out_s"])
				update_slider_label("gap_out_s", controller["gap_out_s"])
			_refresh_signal_controls()
			signal_controller_changed.emit()
		"environment":
			if key in ClientConfig.LIGHT_BRIGHTNESS_KEYS:
				var environment: Dictionary = _client_config.values["environment"]
				_scene_3d.set_lighting_brightness(environment["streetlight_brightness"], environment["npc_headlight_brightness"])
			else:
				environment_changed.emit(false)
				refresh_environment_summary()
	update_slider_label(key, value)
	settings_changed.emit()


func update_slider_label(key: String, value: float) -> void:
	var label: Label = _slider_labels[key]
	match key:
		"streetlight_brightness", "npc_headlight_brightness":
			label.text = "%d%%" % roundi(value * 100.0)
		"sun_elevation_deg", "fov_deg":
			label.text = "%d°" % roundi(value)
		"vertical_fov_deg":
			var aspect := float(_viewport_3d.size.x) / float(_viewport_3d.size.y)
			var horizontal_fov := rad_to_deg(2.0 * atan(tan(deg_to_rad(value) * 0.5) * aspect))
			label.text = "V: %d° · H: %d°" % [roundi(value), roundi(horizontal_fov)]
		"fog_visibility_m":
			label.text = "%d%%" % roundi(value)
		"precip_intensity", "cloud_cover", "heterogeneity", "ignore_lights_ratio":
			label.text = "%d%%" % roundi(value * 100.0)
		"speed_diff_pct":
			label.text = "%+d%%" % roundi(value * 100.0)
		"target_vehicle_count", "range_m", "mass_kg", "max_brake_force_n":
			label.text = str(roundi(value))
		"sample_period_s":
			label.text = _strings.text("Step", "每步") if value == 0.0 else "%.2f" % value
		"dawdle", "lane_change_aggression", "progression_speed_mps", "reaction_delay_s", "brake_response_time_s", "tire_mu_dry":
			label.text = "%.2f" % value
		"center_mirror_scale":
			label.text = "%.2f×" % value
		_:
			label.text = "%+.2f m" % value if ClientConfig.COCKPIT_CALIBRATION_LIMITS.has(key) else "%.1f" % value


func refresh_controls() -> void:
	_refresh_signal_controls()
	for key in _sliders:
		var slider: HSlider = _sliders[key]
		var value := float(_settings_for_section(slider.get_meta("settings_section"))[key])
		if key == "fog_visibility_m":
			value = inverse_lerp(2000.0, 30.0, value) * 100.0
		slider.set_value_no_signal(value)
		update_slider_label(key, slider.value)
	for index in _sun_buttons.size():
		_sun_buttons[index].set_pressed_no_signal(index == _sun_index)
	for index in _weather_buttons.size():
		_weather_buttons[index].set_pressed_no_signal(index == _weather_index)
	refresh_environment_summary()
	refresh_traffic_controls()


func _add_environment_options(
	column: VBoxContainer,
	title: String,
	title_zh: String,
	options: Array[String],
	selected: int,
	command_group: String
) -> Array[Button]:
	var label := Label.new()
	_strings.label(label, title, title_zh)
	label.add_theme_font_size_override("font_size", 13)
	column.add_child(label)
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 4)
	column.add_child(row)
	var group := ButtonGroup.new()
	var buttons: Array[Button] = []
	for index in options.size():
		var command_id := command_group + "." + options[index].to_lower()
		var button := UiStrings.button(_command_palette.command_title(command_id), _command_palette.execute_command.bind(command_id))
		button.custom_minimum_size.x = 74
		button.toggle_mode = true
		button.button_group = group
		button.button_pressed = index == selected
		row.add_child(button)
		buttons.append(button)
	return buttons


func select_sun(index: int) -> void:
	_sun_index = index
	var environment: Dictionary = _client_config.values["environment"]
	environment["sun_preset"] = SUN_PRESETS[index]
	environment["sun_elevation_deg"] = [22.0, 56.0, 13.0, 6.0, -12.0][index]
	if _weather_index == 0:
		environment["fog_visibility_m"] = 1200.0 if SUN_PRESETS[index] == "Night" else 2000.0
		environment["cloud_cover"] = 0.25 if SUN_PRESETS[index] == "Night" else 0.15
	environment_changed.emit(true)
	refresh_controls()
	settings_changed.emit()


func select_weather(index: int) -> void:
	_weather_index = index
	var environment: Dictionary = _client_config.values["environment"]
	environment["weather_preset"] = WEATHER_PRESETS[index]
	if environment["weather_preset"] == "Sandstorm":
		environment.merge(ClientConfig.SANDSTORM_DEFAULTS, true)
	else:
		var clear_at_night := index == 0 and SUN_PRESETS[_sun_index] == "Night"
		environment["fog_visibility_m"] = 1200.0 if clear_at_night else [2000.0, 65.0, 350.0, 160.0][index]
		environment["precip_intensity"] = [0.0, 0.0, 1.0, 1.0][index]
		environment["cloud_cover"] = 0.25 if clear_at_night else [0.15, 0.65, 0.85, 0.90][index]
	environment_changed.emit(true)
	refresh_controls()
	settings_changed.emit()


func refresh_environment_summary() -> void:
	var visibility := float(_client_config.values["environment"]["fog_visibility_m"])
	var grip := _scene_3d.ego_vehicle.surface_friction_scale
	_env_summary.text = _strings.text("Grip μ: %.2f · Visibility: %.0f m", "附着 μ %.2f · 能见度 %.0f 米") % [grip, visibility]


func refresh_headlight_button() -> void:
	var mode := String(_client_config.values["cockpit"]["headlight_mode"])
	var translated: String = {"Auto": "自动", "Off": "关闭", "Low Beam": "近光", "High Beam": "远光"}[mode]
	_headlight_button.text = _strings.text("Headlights · ", "车灯 · ") + _strings.text(mode, translated)
	_headlight_button.tooltip_text = _strings.text("Cycle Headlights (L)", "切换车灯模式（L）")


func assign_traffic_values(preset: String) -> void:
	var values: Array = TRAFFIC_DEFAULTS[preset]
	var parameters: Dictionary = _client_config.values["traffic"]
	for index in TRAFFIC_FIELDS.size():
		parameters[TRAFFIC_FIELDS[index]] = values[index]


func _select_traffic_style(idm_preset: String) -> void:
	var connection: Dictionary = _client_config.values["connection"]
	connection["last_traffic_model"] = idm_preset
	assign_traffic_values(idm_preset)
	refresh_controls()
	traffic_params_changed.emit(false)
	settings_changed.emit()


func _on_keep_clear_changed(enabled: bool) -> void:
	_client_config.values["traffic"]["keep_clear"] = enabled
	traffic_params_changed.emit(false)
	settings_changed.emit()


func refresh_traffic_controls() -> void:
	var old_size := _traffic_panel.size
	var model := String(_client_config.values["connection"]["last_traffic_model"])
	var family := "IdmStandard" if model.begins_with("Idm") else model
	for index in VEHICLE_MODELS.size():
		_vehicle_picker.set_item_text(index, _command_palette.command_title(_traffic_command_id(VEHICLE_MODELS[index])))
	_vehicle_picker.select(VEHICLE_MODELS.find(family))
	var walkers := ClientConfig.PEDESTRIAN_MODELS.keys()
	for index in walkers.size():
		var titles: Array = ClientConfig.PEDESTRIAN_MODELS[walkers[index]]
		_pedestrian_picker.set_item_text(index, _strings.text(titles[0], titles[1]))
	_pedestrian_picker.select(walkers.find(_client_config.values["connection"]["pedestrian_model"]))
	var is_idm := family == "IdmStandard"
	_native_section.visible = _traffic_available and _native_supported and family == "MovaraNative"
	_inspect.visible = _native_section.visible
	_native_section.set_title(_strings.text("Perception & Braking", "感知与制动"))
	update_slider_label("sample_period_s", _sliders["sample_period_s"].value)
	_traffic_style_row.visible = is_idm
	for key in _traffic_style_buttons:
		(_traffic_style_buttons[key] as Button).set_pressed_no_signal(key == model)
	var headway_title: Array = {
		"Krauss": ["Reaction Time (s)", "反应时间（秒）"],
		"Gipps": ["Reaction Interval (s)", "反应间隔（秒）"],
	}.get(family, ["Time Headway (s)", "期望车头时距（秒）"])
	_headway_label.text = _strings.text(headway_title[0], headway_title[1])
	for key in ["time_headway_s", "dawdle", "leader_decel_est", "speed_diff_pct", "ignore_lights_ratio", "lane_change_aggression"]:
		var row := (_sliders[key] as Control).get_parent() as Control
		match key:
			"time_headway_s":
				row.visible = family != "CarlaTm"
			"dawdle":
				row.visible = family == "Krauss"
			"leader_decel_est":
				row.visible = family == "Gipps"
			_:
				row.visible = family == "CarlaTm"
	if not _traffic_available:
		_traffic_status.text = _strings.text("Settings apply to OpenDRIVE maps.", "设置适用于 OpenDRIVE 地图。")
	elif not _traffic_params_supported:
		_traffic_status.text = _strings.text("Live parameters require an updated Core bridge.", "实时参数需要更新核心桥接。")
	elif not _traffic_extended_supported:
		_traffic_status.text = _strings.text("This Core applies density on map load. Model-specific options are saved.", "当前核心在加载地图时应用车辆数。模型专属参数已保存。")
	elif not _traffic_heterogeneity_supported:
		_traffic_status.text = _strings.text("Heterogeneity requires an updated Core bridge.", "车流多样性需要更新核心桥接。")
	else:
		_traffic_status.text = ""
	if _traffic_panel.get_combined_minimum_size().y != old_size.y:
		_traffic_panel.reset_size.call_deferred()


func _build_debug_panel() -> void:
	if _anchors.get("debug") == null:
		return
	_debug_panel = _make_settings_panel("debug", "Debug Panel", "调试面板", true)
	_debug_panel.position = Vector2(28, 56)
	_debug_panel.custom_minimum_size.x = 300
	for index in 2:
		var section := CollapsibleSection.new()
		_debug_panel.content.add_child(section)
		section.configure("", index == 0)
		section.content.visibility_changed.connect(func() -> void: _debug_panel.reset_size.call_deferred())
		_debug_sections.append(section)
	var events := _debug_sections[0].content
	var row := HBoxContainer.new()
	events.add_child(row)
	var label := Label.new()
	_strings.label(label, "Resolution", "目标解析")
	row.add_child(label)
	_debug_resolution_picker = OptionButton.new()
	_debug_resolution_picker.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	for resolution: String in DebugScenarioPresets.RESOLUTIONS:
		_debug_resolution_picker.add_item(resolution)
	_debug_resolution_picker.select(1)
	_debug_resolution_picker.item_selected.connect(func(index: int) -> void:
		debug_resolution_changed.emit(DebugScenarioPresets.RESOLUTIONS[index]))
	row.add_child(_debug_resolution_picker)
	for key: String in DebugScenarioPresets.PRESETS:
		_add_debug_button(events, "scenario." + key)
	_debug_event_status = _make_panel_label(events)
	_debug_event_status.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	for id in ["sim.step", "contact.clear", "hazard.clear"]:
		_add_debug_button(_debug_sections[1].content, id)
	_debug_panel.visibility_changed.connect(_refresh_debug_panel)
	_debug_panel.hide()


func _add_debug_button(parent: Control, id: String) -> void:
	var button := UiStrings.button("", _command_palette.execute_command.bind(id))
	parent.add_child(button)
	_debug_actions[id] = button


func set_debug_resolution(resolution: String) -> void:
	if _debug_resolution_picker != null:
		_debug_resolution_picker.select(DebugScenarioPresets.RESOLUTIONS.find(resolution))


func set_debug_events_busy(busy: bool) -> void:
	_debug_events_busy = busy
	_refresh_debug_panel()


func set_debug_event_status(english: String, chinese: String) -> void:
	_debug_status_text = [english, chinese]
	if _debug_event_status != null:
		_debug_event_status.text = _strings.text(english, chinese)


func set_debug_event_result(titles: Array, phase: String, result: Dictionary) -> void:
	if phase == "skipped":
		var reason := String(result["reason"])
		set_debug_event_status("%s · Skipped · %s" % [titles[0], reason], "%s · 已跳过 · %s" % [titles[1], reason])
		return
	var en := "%s · %s" % [titles[0], "Completed" if phase == "completed" else "Triggered"]
	var zh := "%s · %s" % [titles[1], "已完成" if phase == "completed" else "已触发"]
	var target: Variant = result.get("target_id")
	if target != null:
		en += " · Target #%d" % int(target)
		zh += " · 目标 #%d" % int(target)
	if result.get("spawned_ephemeral", false):
		en += " · Temporary spawn"
		zh += " · 临时生成"
	set_debug_event_status(en, zh)


func _refresh_debug_panel() -> void:
	if _debug_panel == null:
		return
	_debug_sections[0].set_title(_strings.text("Scenario Events", "场景事件"))
	_debug_sections[1].set_title(_strings.text("Simulation", "仿真"))
	_debug_resolution_picker.set_item_text(0, _strings.text("Existing Only", "仅用现有主体"))
	_debug_resolution_picker.set_item_text(1, _strings.text("Existing or Spawn", "优先现有／允许生成"))
	_debug_resolution_picker.disabled = not _debug_available or _debug_events_busy
	_debug_event_status.text = _strings.text(_debug_status_text[0], _debug_status_text[1])
	for id: String in _debug_actions:
		var button: Button = _debug_actions[id]
		button.text = _command_palette.command_title(id)
		button.disabled = not _debug_available or (id.begins_with("scenario.") and _debug_events_busy)
		if id == "contact.clear":
			button.disabled = button.disabled or not _has_contact
