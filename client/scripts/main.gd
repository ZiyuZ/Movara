extends Control

const ScenePackage := preload("res://scripts/scene_package.gd")
const DebugScenarioPresets := preload("res://scripts/debug_scenario_presets.gd")
const RemoteMovaraClient := preload("res://scripts/remote_movara_client.gd")
const LauncherOverlay := preload("res://scripts/launcher_overlay.gd")
const RoadWorkspace := preload("res://scripts/editor/road_workspace.gd")
const ClientConfig := preload("res://scripts/client_config.gd")
const CommandPalette := preload("res://scripts/command_palette.gd")
const DrivingAudio := preload("res://scripts/driving_audio.gd")
const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const ClientTheme := preload("res://scripts/ui/ui_theme.gd")
const WindowChrome := preload("res://scripts/ui/window_chrome.gd")
const UiInteractionMode = WindowChrome.UiInteractionMode
const SettingsPanels := preload("res://scripts/ui/settings_panels.gd")
const ViewportHud := preload("res://scripts/ui/viewport_hud.gd")
const PreferencesDialog := preload("res://scripts/preferences_dialog.gd")
const UiProgressBar := preload("res://scripts/ui/ui_progress_bar.gd")

const FIXED_DT := 0.02
const DriverControl := preload("res://scripts/driver_control.gd")
const DEFAULT_SEED := 2026
const EGO_SYNC_DRIFT_LIMIT_M := 1.5
const BUILT_IN_MAP := "map.built_in_ring"
const TRAFFIC_MODELS := {
	"IdmStandard": ["IDM", "IDM"],
	"IdmCautious": ["IDM Cautious", "保守 IDM"],
	"IdmAggressive": ["IDM Aggressive", "激进 IDM"],
	"Krauss": ["Krauss (SUMO)", "Krauss (SUMO)"],
	"Gipps": ["Gipps (1981)", "Gipps (1981)"],
	"CarlaTm": ["Traffic Manager (CARLA)", "Traffic Manager (CARLA)"],
	"MovaraNative": ["Movara Native", "Movara 原生"],
}
const LAUNCHER_TRAFFIC_MODELS := {
	"IdmStandard": ["IDM", "IDM"],
	"Krauss": ["Krauss (SUMO)", "Krauss (SUMO)"],
	"Gipps": ["Gipps (1981)", "Gipps (1981)"],
	"CarlaTm": ["Traffic Manager (CARLA)", "Traffic Manager (CARLA)"],
	"MovaraNative": ["Movara Native", "Movara 原生"],
}

const SUN_PRESETS := SettingsPanels.SUN_PRESETS
const WEATHER_PRESETS := SettingsPanels.WEATHER_PRESETS

var _remote_connect_worker: Thread
var _remote_events: RemoteMovaraClient
var _debug_resolution := "ExistingOrSpawn"
var _debug_event_ids: Dictionary = {}
var _debug_signal_ids: Dictionary = {}
var _debug_event_keys: Dictionary = {}
var _debug_event_active: Dictionary = {}
var _debug_event_pending: Dictionary = {}
var _launch_stage_timings: Dictionary = {}
var _launch_active_stage := ""
var _launch_previous_options := {}
var _launch_stage_start_ms := 0
var _debug_event_epoch := 0
var _debug_remote_scope := ""
var _debug_status_event_id := ""
var _debug_event_serial := 0
var _debug_events_busy := false
var _debug_fog := false
const ClientSession := preload("res://scripts/client_session.gd")
var _session := ClientSession.new()
var _launch_error := ""
var bridge: MovaraBridge:
	get: return _session.bridge
var map_data: Dictionary:
	get: return _session.map
var snapshot_data: Dictionary:
	get: return _session.snapshot
var ego_entity_id: int = -1
var is_running: bool = true
const MapViewOverlay := preload("res://scripts/ui/map_view_overlay.gd")
enum View { DIGITAL_MAP, SCENE_OVERVIEW, CHASE, FIRST_PERSON }
var _view := View.DIGITAL_MAP
var is_3d_view: bool:
	get: return _view != View.DIGITAL_MAP
var map_orbit_mode: bool:
	get: return _view == View.SCENE_OVERVIEW
var _map_overlay: MapViewOverlay
const NativeInspector := preload("res://scripts/ui/native_inspector.gd")
var _inspector: NativeInspector
const MapGesture := preload("res://scripts/map_gesture.gd")
var _map_gesture := MapGesture.new()
var _chase_lmb_press := Vector2.INF
var _driver := DriverControl.new()
var is_manual_ego: bool:
	get: return _scene_3d != null and _scene_3d.ego_vehicle != null and _scene_3d.ego_vehicle.manual_enabled
var _driving_audio: DrivingAudio
var _step_accum: float = 0.0
var _critical_sync_fault: String = ""
var _tactical_2d: Tactical2DView
var _viewport_3d: SubViewport
var _viewport_display: TextureRect
var _scene_3d: Scene3DView
var _command_palette: CommandPalette
var _launcher: LauncherOverlay
var _editor: RoadWorkspace
var _ui_interaction_mode := UiInteractionMode.LOCKED_ALL
var _mode_before_loading := UiInteractionMode.LOCKED_ALL
var _loading_in_progress := false
var _quit_pending := false
var _client_config := ClientConfig.new()
var _settings_timer: Timer
var _settings_ready := false
var _settings_load_error: Error
var _using_core_environment_params := false
var _core_sandstorm_supported := true
var _available_maps: Array[Dictionary] = []
var _error_banner: PanelContainer
var _error_label: Label
var _notice_banner: PanelContainer
var _notice_label: Label
var _theme_mode := ""
var _loading_overlay: ColorRect
var _loading_label: Label
var _loading_bar: UiProgressBar
var _preferences_dialog: PreferencesDialog
var _strings := UiStrings.new()
var _chrome: WindowChrome
var _titlebar_space: Control
var _free_look_dragging := false
var _panels: SettingsPanels
var _hud: ViewportHud
var _pending_scene: Dictionary = {}
var _pending_ring_3d: bool = false


func _ready() -> void:
	_settings_load_error = _client_config.load_settings()
	_settings_ready = _settings_load_error in [OK, ERR_FILE_NOT_FOUND]
	var cmd_args := OS.get_cmdline_user_args()
	if "--verify-slice3" in cmd_args or "--verify-opendrive" in cmd_args:
		_client_config.values["ui"]["flat_2d_only"] = false
	_chrome = WindowChrome.new()
	_chrome.configure_native(self, _client_config.values["window"], _quit_client)
	_panels = SettingsPanels.new()
	_command_palette = CommandPalette.new()
	_register_commands()
	_build_ui()
	add_child(_command_palette)
	_command_palette.visibility_changed.connect(_refresh_toolbar_availability)
	set_ui_interaction_mode(UiInteractionMode.LOCKED_ALL)
	if _chrome.native_enabled:
		_driving_audio = DrivingAudio.new()
		add_child(_driving_audio)
	_settings_timer = Timer.new()
	_settings_timer.one_shot = true
	_settings_timer.wait_time = 0.45
	_settings_timer.timeout.connect(_save_client_settings)
	add_child(_settings_timer)
	await _apply_client_settings()
	if _chrome.native_enabled:
		if _settings_load_error == ERR_FILE_NOT_FOUND:
			_save_client_settings()
		elif _settings_load_error != OK:
			_report_settings_error("Could not read client settings", _settings_load_error)
		else:
			var boot_error := _client_config.sync_boot_window_override()
			if boot_error != OK:
				_report_settings_error("Could not save startup window settings", boot_error)
		_chrome.window_changed.connect(_on_window_changed)

	var args := OS.get_cmdline_user_args()
	if "--verify-slice3" in args:
		is_running = false
		set_ui_interaction_mode(UiInteractionMode.FULL_INTERACTIVE)
		call_deferred("_run_headless_verification")
		return
	if "--verify-opendrive" in args:
		is_running = false
		set_ui_interaction_mode(UiInteractionMode.FULL_INTERACTIVE)
		call_deferred("_run_opendrive_verification")
		return

	var remote_addr := ""
	for arg in args:
		if arg.begins_with("--road-editor="):
			is_running = false
			_open_startup_launcher()
			_open_road_editor()
			var path: String = arg.trim_prefix("--road-editor=").replace("\\", "/")
			if not path.is_absolute_path():
				path = ScenePackage.project_root().path_join(path)
			_editor._read(path)
			return
		if arg.begins_with("--remote="):
			remote_addr = arg.trim_prefix("--remote=")

	if not remote_addr.is_empty():
		var error := await _connect_remote(remote_addr)
		if error.is_empty():
			await _ensure_ego_visual_loaded()
			_apply_startup_options()
			set_ui_interaction_mode(UiInteractionMode.FULL_INTERACTIVE)
		else:
			_open_startup_launcher()
			_launcher.show_failure("remote", error)
	elif _chrome.native_enabled:
		is_running = false
		_open_startup_launcher()
	else:
		if await _start_saved_local():
			_apply_startup_options()
			set_ui_interaction_mode(UiInteractionMode.FULL_INTERACTIVE)
		else:
			_open_startup_launcher()
			_launcher.show_failure("local", _launch_error)


func _build_ui() -> void:
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_theme_mode = _client_config.values["ui"]["theme"]
	theme = ClientTheme.build(_theme_mode)
	var root_vbox := VBoxContainer.new()
	root_vbox.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root_vbox.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	root_vbox.add_theme_constant_override("separation", 0)
	add_child(root_vbox)
	_populate_maps()
	_titlebar_space = Control.new()
	_titlebar_space.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root_vbox.add_child(_titlebar_space)
	add_child(_chrome)
	_chrome.set_anchors_and_offsets_preset(Control.PRESET_TOP_WIDE)
	_chrome.return_to_editor.connect(_return_to_draft)
	_chrome.minimum_size_changed.connect(_update_titlebar_height)
	_chrome.build(_command_palette, _strings, BUILT_IN_MAP, LAUNCHER_TRAFFIC_MODELS, WEATHER_PRESETS, SUN_PRESETS)
	_update_titlebar_height()
	# Main view area hosting both 2D tactical view and 3D SubViewport (clipped below top bar)
	var stage := Control.new()
	stage.clip_contents = true
	stage.mouse_filter = Control.MOUSE_FILTER_IGNORE
	stage.size_flags_vertical = Control.SIZE_EXPAND_FILL
	stage.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	root_vbox.add_child(stage)

	_tactical_2d = Tactical2DView.new()
	_tactical_2d.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_tactical_2d.pedestrian_clicked.connect(_on_pedestrian_clicked)
	stage.add_child(_tactical_2d)

	_viewport_3d = SubViewport.new()
	_viewport_3d.handle_input_locally = false
	_viewport_3d.msaa_3d = Viewport.MSAA_2X
	_viewport_3d.use_taa = false
	_viewport_3d.screen_space_aa = Viewport.SCREEN_SPACE_AA_FXAA
	_viewport_3d.render_target_update_mode = SubViewport.UPDATE_DISABLED
	stage.add_child(_viewport_3d)

	_viewport_display = TextureRect.new()
	_viewport_display.texture = _viewport_3d.get_texture()
	_viewport_display.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_viewport_display.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	_viewport_display.stretch_mode = TextureRect.STRETCH_KEEP
	stage.add_child(_viewport_display)
	_viewport_display.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_viewport_display.hide()
	_viewport_display.gui_input.connect(_on_map_gui_input)
	stage.resized.connect(_update_driver_projection)

	_scene_3d = Scene3DView.new()
	_scene_3d.defer_ego_visual = true
	_viewport_3d.add_child(_scene_3d)
	_hud = ViewportHud.new()
	stage.add_child(_hud)
	_hud.build(_client_config, _command_palette, _strings, _scene_3d, _viewport_3d)
	_map_overlay = MapViewOverlay.new()
	stage.add_child(_map_overlay)
	_map_overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_map_overlay.build(_strings, _chrome.icon("close"), _tactical_2d)
	_inspector = NativeInspector.new()
	_map_overlay.add_child(_inspector)
	_map_overlay.move_child(_inspector, 0)
	_inspector.build(_strings, _chrome.icon("close"))
	_map_overlay.draw.connect(_inspector.draw_map.bind(_map_overlay, _tactical_2d))
	_inspector.focus_requested.connect(func(id: int) -> void:
		if _map_overlay.map_active:
			_map_overlay.set_follow(id)
		else:
			_focus_vehicle_chase(id))
	_map_overlay.entity_card.inspect_requested.connect(_inspect_vehicle)
	_panels.inspection_requested.connect(_inspect_vehicle)
	_map_overlay.junction_card.timing_requested.connect(_set_junction_signal)
	_map_overlay.junction_card.advance_requested.connect(_advance_junction_signal)
	_map_overlay.junction_focus_requested.connect(_focus_map_junction)
	_map_overlay.vehicle_chase_requested.connect(_focus_vehicle_chase)
	_map_overlay.driver_view_requested.connect(_open_entity_view)
	_map_overlay.return_to_ego_requested.connect(_return_to_ego)
	_map_overlay.follow_changed.connect(_set_map_follow)
	_map_overlay.reset_north_requested.connect(_reset_map_north)
	_tactical_2d.map_clicked.connect(_pick_map)
	_tactical_2d.map_pointer_moved.connect(_map_overlay.set_pointer)
	_tactical_2d.map_panned.connect(_map_overlay.set_follow.bind(-1))
	_tactical_2d.map_projection_changed.connect(_refresh_map_overlay)
	_viewport_display.mouse_exited.connect(_map_overlay.set_pointer.bind(Vector2.INF))
	_hud.settings_changed.connect(_schedule_settings_save)
	_hud.camera_changed.connect(_on_editor_camera_changed)
	_hud.calibration_reset_requested.connect(_reset_cockpit_calibration)
	_hud.editing_finished.connect(_set_hud_layout_editing.bind(false))
	_hud.ego_contact_started.connect(func() -> void:
		if _driving_audio != null:
			_driving_audio.play_cue(true))

	_build_overlays(stage)
	_build_launcher(stage)
	add_child(_panels)
	_panels.build(_client_config, _command_palette, _strings, _scene_3d, _viewport_3d, _chrome.panel_anchors(), {
		"pin": _chrome.icon("pin"), "close": _chrome.icon("close"),
	})
	_chrome.toolbar_layout_changed.connect(_panels.reflow)
	_panels.settings_changed.connect(_schedule_settings_save)
	_panels.driver_view_requested.connect(_set_driver_view)
	_panels.ego_model_requested.connect(_select_ego_model.bind(true))
	_panels.cockpit_option_changed.connect(_on_cockpit_option_changed)
	_panels.projection_changed.connect(_update_driver_projection)
	_panels.calibration_changed.connect(_on_editor_camera_changed)
	_panels.calibration_reset_requested.connect(_reset_cockpit_calibration)
	_panels.environment_changed.connect(_on_environment_changed)
	_panels.traffic_params_changed.connect(_send_traffic_params)
	_panels.native_config_changed.connect(_send_native_config)
	_panels.traffic_heterogeneity_changed.connect(_send_traffic_heterogeneity)
	_panels.signal_controller_changed.connect(_send_signal_controller)
	_panels.debug_resolution_changed.connect(_set_debug_resolution)
	_panels.debug_visibility_changed.connect(func(visible: bool) -> void: _chrome.set_command_checked("debug.panel", visible))
	_loading_overlay.visibility_changed.connect(_refresh_toolbar_availability)
	_preferences_dialog = PreferencesDialog.new()
	add_child(_preferences_dialog)
	_preferences_dialog.build(_client_config, _strings, _chrome.icon("close"))
	_preferences_dialog.graphics_settings_changed.connect(_on_graphics_settings_changed)
	_preferences_dialog.lane_guides_changed.connect(_set_lane_guides)
	_preferences_dialog.settings_changed.connect(_schedule_settings_save)
	_preferences_dialog.closed.connect(_refresh_toolbar_availability)
	_preferences_dialog.visibility_changed.connect(_refresh_toolbar_availability)
	get_window().focus_exited.connect(_end_free_look)
	get_window().focus_exited.connect(_reset_map_gesture)
	_chrome.install_resize_handles()
	_refresh_labels()


func _build_overlays(stage: Control) -> void:
	# Floating notice overlay (never pushes or shrinks the main viewport)
	_notice_banner = PanelContainer.new()
	_notice_banner.z_index = 25
	_notice_banner.anchor_left = 0.5
	_notice_banner.anchor_right = 0.5
	_notice_banner.anchor_top = 0.0
	_notice_banner.anchor_bottom = 0.0
	_notice_banner.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_notice_banner.offset_top = 12
	_notice_banner.theme_type_variation = &"WarningCard"
	_notice_banner.visible = false
	stage.add_child(_notice_banner)

	var notice_row := HBoxContainer.new()
	notice_row.add_theme_constant_override("separation", 10)
	_notice_banner.add_child(notice_row)
	_notice_label = Label.new()
	_notice_label.theme_type_variation = &"WarningLabel"
	_notice_label.add_theme_font_size_override("font_size", 12)
	notice_row.add_child(_notice_label)
	notice_row.add_child(UiStrings.button("Dismiss", func() -> void: _notice_banner.visible = false))

	# Floating hard-abort error overlay (never shrinks the main viewport)
	_error_banner = PanelContainer.new()
	_error_banner.z_index = 26
	_error_banner.anchor_left = 0.5
	_error_banner.anchor_right = 0.5
	_error_banner.anchor_top = 0.0
	_error_banner.anchor_bottom = 0.0
	_error_banner.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_error_banner.offset_top = 12
	_error_banner.theme_type_variation = &"DangerCard"
	_error_banner.visible = false
	stage.add_child(_error_banner)

	var err_row := HBoxContainer.new()
	err_row.add_theme_constant_override("separation", 10)
	_error_banner.add_child(err_row)
	_error_label = Label.new()
	_error_label.add_theme_font_size_override("font_size", 12)
	err_row.add_child(_error_label)
	err_row.add_child(UiStrings.button("Reset", _command_palette.execute_command.bind("sim.reset")))

	# Map loading progress overlay (light modal card)
	_loading_overlay = ColorRect.new()
	_loading_overlay.color = Color(0.945, 0.961, 0.976, 0.72)
	_loading_overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_loading_overlay.visible = false
	_loading_overlay.z_index = 35
	stage.add_child(_loading_overlay)

	var center_box := CenterContainer.new()
	center_box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_loading_overlay.add_child(center_box)

	var card := PanelContainer.new()
	card.theme_type_variation = &"InputCard"
	card.custom_minimum_size = Vector2(360, 0)
	center_box.add_child(card)

	var card_vbox := VBoxContainer.new()
	card_vbox.add_theme_constant_override("separation", 10)
	card.add_child(card_vbox)

	_loading_label = Label.new()
	_loading_label.text = "Loading map..."
	_loading_label.add_theme_font_size_override("font_size", 14)
	card_vbox.add_child(_loading_label)

	_loading_bar = UiProgressBar.new()
	_loading_bar.set_mode(UiProgressBar.Mode.INDETERMINATE)
	_loading_bar.set_active(false)
	card_vbox.add_child(_loading_bar)




func _register_commands() -> void:
	_command_palette.register_command("preferences.graphics", "Preferences", "偏好设置", "Display & Graphics Settings",
		"显示与画质设置", ["graphics", "quality", "shadow", "msaa", "display", "preferences", "画质", "阴影", "显示", "图形", "抗锯齿"], _open_preferences_dialog)
	_command_palette.register_command("preferences.theme", "Preferences", "偏好设置", "Toggle Light / Dark Theme",
		"切换亮色 / 暗色主题", ["theme", "light", "dark", "主题", "亮色", "暗色"], _toggle_theme)
	if OS.is_debug_build() or OS.has_feature("editor"):
		_command_palette.register_command("debug.panel", "Debug", "调试", "Debug Panel", "调试面板",
			["debug", "调试"], _panels.toggle_panel.bind("debug"))
	_command_palette.register_command("view.edit_layout", "View", "视图", "Edit HUD Layout", "编辑界面布局",
		["layout", "edit", "布局", "调整", "后视镜"], _toggle_hud_layout, [KEY_F2])
	_command_palette.register_command("ui.commands", "View", "视图", "Open Command Palette", "打开命令面板",
		["search", "搜索"], _toggle_command_palette)
	_command_palette.register_command("file.editor", "File", "文件", "Road editor",
		"道路编辑器", ["road", "project", "道路", "工程"], _open_road_editor.bind(true))
	_command_palette.register_command("file.launcher", "File", "文件", "Scene library",
		"场景库", ["startup", "launcher", "connection", "启动", "本地", "连接"], _open_startup_launcher)
	_command_palette.register_command("app.quit", "File", "文件", "Quit", "退出客户端", ["close"], _quit_client)
	if _chrome.native_enabled:
		_command_palette.register_command("window.minimize", "Window", "窗口", "Minimize", "最小化", [], _chrome.minimize_window)
		_command_palette.register_command("window.maximize", "Window", "窗口", "Maximize / Restore", "最大化或还原", [], _chrome.toggle_window_maximized)
	_command_palette.register_command("cockpit.controls", "Cockpit", "座舱", "Open Cockpit Controls", "打开座舱调节",
		["cockpit", "fov", "座舱", "视野"], _panels.toggle_panel.bind("cockpit"))
	_command_palette.register_command("traffic.controls", "Traffic", "交通流", "Open Traffic Controls", "打开交通流调节",
		["traffic", "headway", "交通流", "参数"], _panels.toggle_panel.bind("traffic"))
	_command_palette.register_command("signals.controls", "Signals", "信号", "Open Signal Controls", "打开信号调节",
		["signal", "junction", "信号灯", "路口"], _panels.toggle_panel.bind("signals"))
	for strategy in ClientConfig.SIGNAL_STRATEGIES:
		var titles: Array = ClientConfig.SIGNAL_STRATEGIES[strategy]
		_command_palette.register_command("signals." + strategy.to_lower(), "Signals", "信号", titles[0], titles[1],
			["signal", "信号调度"], _panels.select_signal_strategy.bind(strategy))
	_command_palette.register_command("environment.controls", "Environment", "环境", "Open Environment Controls",
		"打开环境调节", ["sliders", "天气", "光照", "滑块"], _panels.toggle_panel.bind("environment"))
	_command_palette.register_command("cockpit.side_mirrors", "Cockpit", "座舱", "Virtual Mirrors",
		"虚拟后视镜", ["side", "rearview", "mirror", "后视镜", "外后视镜", "左右镜"], _toggle_cockpit_option.bind("virtual_side_mirrors"))
	_command_palette.register_command("view.windshield_hud", "View", "视图", "Toggle Windshield HUD",
		"切换前挡抬头显示", ["hud", "抬头显示", "前挡"], _toggle_cockpit_option.bind("windshield_hud"))
	_command_palette.register_command("preferences.language", "Preferences", "偏好设置", "Toggle Language (EN / 中文)",
		"切换语言（英文 / 中文）", ["language", "语言", "中文", "英文"], _toggle_command_language)
	_command_palette.register_command("preferences.scene_details", "Preferences", "偏好设置", "Digital Map Trees and Buildings",
		"电子地图树木与建筑", ["trees", "building", "树木", "建筑"], func() -> void:
			_client_config.values.ui.scene_details = not _client_config.values.ui.scene_details
			_apply_map_layers()
			_schedule_settings_save())
	_command_palette.register_command("preferences.lane_guides", "Preferences", "偏好设置", "Digital Map Lane Centerlines",
		"电子地图车道中心线", ["guides", "trajectory", "轨迹"], func() -> void: _set_lane_guides(not _client_config.values.ui.lane_guides))
	_command_palette.register_command("preferences.flat_2d_mode", "Preferences", "偏好设置", "Digital Map Mode",
		"电子地图轻量模式", ["2d", "flat", "lightweight", "digital", "电子地图", "轻量"], _toggle_flat_2d_mode)
	_command_palette.register_command("preferences.auto_hide_titlebar", "Preferences", "偏好设置", "Auto-hide Titlebar",
		"自动隐藏标题栏", ["titlebar", "标题栏"], _toggle_titlebar_option.bind("auto_hide_titlebar"))
	_command_palette.register_command("preferences.auto_hide_titlebar_in_3d", "Preferences", "偏好设置", "Auto-hide in Scene / Driving",
		"实景与驾驶视角自动隐藏标题栏", ["titlebar", "标题栏"], _toggle_titlebar_option.bind("auto_hide_titlebar_in_3d"))
	_command_palette.register_command("preferences.open", "Preferences", "偏好设置", "Open Client Settings (JSON)",
		"打开客户端配置文件", ["配置", "配置文件", "设置", "settings", "json"], _open_client_settings)
	_command_palette.register_command("preferences.reload", "Preferences", "偏好设置", "Reload Client Settings",
		"重载客户端设置", ["reload", "重载", "刷新设置"], _reload_client_settings)
	for key: String in DebugScenarioPresets.PRESETS:
		var titles: Array = DebugScenarioPresets.PRESETS[key]
		_command_palette.register_command("scenario." + key, "Debug", "调试", titles[0], titles[1],
			["scenario", "event", "场景事件"], _trigger_debug_event.bind(key))
	_command_palette.register_command("pedestrian.sudden_cross", "Debug", "调试", "Trigger Sudden Cross", "触发鬼探头",
		["pedestrian", "行人", "鬼探头"], _trigger_debug_event.bind("sudden_cross"))
	_command_palette.register_command("hazard.clear", "Hazard", "抛洒物", "Clear All Hazards", "清除抛洒物",
		["remove", "障碍"], _clear_hazards)
	_command_palette.register_command("ego.blinker_left", "Driving", "驾驶", "Toggle Left Blinker", "左转向灯",
		["blinker", "turn", "left", "左转", "转向灯"], func() -> void: _scene_3d.ego_vehicle.toggle_manual_left_blinker(), [KEY_Q])
	_command_palette.register_command("ego.blinker_right", "Driving", "驾驶", "Toggle Right Blinker", "右转向灯",
		["blinker", "turn", "right", "右转", "转向灯"], func() -> void: _scene_3d.ego_vehicle.toggle_manual_right_blinker(), [KEY_E])
	_command_palette.register_command("ego.hazard_lights", "Driving", "驾驶", "Toggle Hazard Lights", "双闪警示灯",
		["hazard", "blinkers", "双闪", "警示灯"], func() -> void: _scene_3d.ego_vehicle.toggle_manual_hazard_lights(), [KEY_H])
	_command_palette.register_command("ego.gear_down", "Driving", "驾驶", "Shift Toward Park", "向驻车挡切换",
		["gear", "shift", "reverse", "PRND", "换挡", "倒挡", "降挡"], _shift_ego_gear.bind(-1), [KEY_Z, KEY_PAGEUP])
	_command_palette.register_command("ego.gear_up", "Driving", "驾驶", "Shift Toward Drive", "向前进挡切换",
		["gear", "shift", "drive", "PRND", "换挡", "前进挡", "升挡"], _shift_ego_gear.bind(1), [KEY_X, KEY_PAGEDOWN])
	_command_palette.register_command("ego.headlights", "Driving", "驾驶", "Cycle Headlights", "切换车灯模式",
		["headlights", "lights", "beam", "车灯", "远光", "近光"], _cycle_headlights, [KEY_L])
	_command_palette.register_command("preferences.mute_audio", "Preferences", "偏好设置", "Toggle Driving Audio Mute", "切换驾驶音效静音",
		["audio", "mute", "sound", "音效", "静音"], _toggle_audio_mute)
	_command_palette.register_command("preferences.volume_up", "Preferences", "偏好设置", "Increase Audio Volume", "提高音量",
		["audio", "volume", "音效", "音量"], _change_audio_volume.bind(0.1))
	_command_palette.register_command("preferences.volume_down", "Preferences", "偏好设置", "Decrease Audio Volume", "降低音量",
		["audio", "volume", "音效", "音量"], _change_audio_volume.bind(-0.1))
	_command_palette.register_command("view.toggle", "View", "视图", "Toggle Scene Overview / Driving View", "切换实景总览与驾驶视角",
		["switch", "视角"], _toggle_view, [KEY_TAB])
	_command_palette.register_command("view.map", "View", "视图", "Scene Overview", "实景总览",
		["map", "overview", "总览", "实景"], _change_view.bind(View.SCENE_OVERVIEW))
	_command_palette.register_command("view.flat", "View", "视图", "Digital Map", "电子地图",
		["map", "vector", "digital", "电子地图"], _change_view.bind(View.DIGITAL_MAP))
	_command_palette.register_command("view.drive", "View", "视图", "Driving View", "驾驶视角",
		["camera", "驾驶"], _change_view.bind(View.FIRST_PERSON))
	_command_palette.register_command("camera.toggle", "Camera", "相机", "Toggle Chase / Driver Cockpit", "切换追尾与座舱视角",
		["camera", "first person", "第一人称", "驾驶舱"], _toggle_camera_mode, [KEY_V, KEY_F])
	_command_palette.register_command("camera.return_to_ego", "Camera", "相机", "Return to Ego", "回到主车",
		["home", "ego", "主车"], _return_to_ego, [KEY_HOME])
	_command_palette.register_command("cockpit.steering_wheel", "Cockpit", "座舱", "Toggle Hide Steering Wheel", "隐藏方向盘",
		["show", "wheel", "显示方向盘", "物理方向盘"], _toggle_cockpit_option.bind("hide_steering_wheel"))
	_command_palette.register_command("sim.run", "Simulation", "仿真", "Run / Pause", "运行或暂停",
		["resume", "play", "继续"], _toggle_running, [KEY_SPACE])
	_command_palette.register_command("sim.step", "Simulation", "仿真", "Single Step", "单步",
		["advance", "tick", "步进"], _do_single_step, [KEY_N])
	_command_palette.register_command("sim.reset", "Simulation", "仿真", "Reset", "重置",
		["restart", "恢复"], _do_reset, [KEY_R])
	_command_palette.register_command("control.toggle", "Control", "驾驶控制", "Toggle Auto / Jolt", "切换自动和手动驾驶",
		["physics", "manual", "cruise", "巡航", "物理"], _toggle_ego_mode, [KEY_M])
	_command_palette.register_command("contact.clear", "Contact", "碰撞", "Clear Lock", "解除碰撞锁定",
		["unlock", "collision", "解锁"], _do_clear_contact, [KEY_C])
	_command_palette.register_command("backend.toggle", "Backend", "后端", "Switch Local / Remote", "切换本地和远程",
		["server", "本机", "服务器"], _toggle_source)
	_command_palette.register_command("view.telemetry", "View", "视图", "Toggle Telemetry Overlay",
		"显示/隐藏状态信息", ["telemetry", "status", "fps", "状态", "帧率"], _toggle_overlay.bind("show_telemetry"))
	_command_palette.register_command("view.key_hints", "View", "视图", "Show Key Hints",
		"显示操作提示", ["shortcuts", "keys", "help", "快捷键", "帮助"], _toggle_overlay.bind("show_key_hints"))
	for preset in TRAFFIC_MODELS:
		var titles: Array = TRAFFIC_MODELS[preset]
		_command_palette.register_command(_traffic_command_id(preset), "Traffic", "交通流",
			titles[0], titles[1], ["traffic", "交通流"], _set_traffic_model.bind(preset))
	var sun_titles := ["早晨", "正午", "黄金时刻", "黄昏", "夜间"]
	for index in SUN_PRESETS.size():
		var preset := SUN_PRESETS[index]
		_command_palette.register_command("sun." + preset.to_lower(), "Sun", "光照",
			preset, sun_titles[index], ["lighting", "time", "太阳", "时段"], _panels.select_sun.bind(index))
	var weather_titles := ["晴天", "雾天", "雨天", "雪天", "沙尘暴"]
	var weather_terms := [
		PackedStringArray(["sunny", "晴", "晴朗"]), PackedStringArray(["mist", "雾", "大雾"]),
		PackedStringArray(["wet", "下雨", "降雨"]), PackedStringArray(["snowfall", "下雪", "降雪"]),
		PackedStringArray(["sandstorm", "dust", "sand", "沙尘暴", "沙尘", "黄沙"]),
	]
	for index in WEATHER_PRESETS.size():
		var preset := WEATHER_PRESETS[index]
		_command_palette.register_command("weather." + preset.to_lower(), "Weather", "天气",
			preset, weather_titles[index], weather_terms[index], _panels.select_weather.bind(index))


func _build_launcher(stage: Control) -> void:
	_launcher = LauncherOverlay.new()
	_launcher.theme = theme
	stage.add_child(_launcher)
	_launcher.configure(LAUNCHER_TRAFFIC_MODELS)
	_launcher.import_finished.connect(func() -> void:
		if _quit_pending:
			_quit_client.call_deferred())
	_launcher.local_requested.connect(_launch_local_from_overlay)
	_launcher.remote_requested.connect(_launch_remote_from_overlay)
	_launcher.launch_option_changed.connect(_set_launch_option)
	_launcher.language_requested.connect(_command_palette.execute_command.bind("preferences.language"))
	_launcher.editor_requested.connect(func(entry: Dictionary) -> void: _open_road_editor(false, entry))
	_launcher.return_requested.connect(_cancel_launcher)
	_launcher.end_requested.connect(_end_local_session)
	_launcher.visibility_changed.connect(_refresh_toolbar_availability)


func _open_road_editor(return_to_session := false, entry := {}) -> void:
	if _editor != null or bridge.is_remote() or _loading_in_progress or _launcher.is_pending():
		return
	_set_hud_layout_editing(false)
	_panels.hide_dropdowns()
	_launcher.hide()
	_editor = RoadWorkspace.new()
	_editor.library = _launcher.library
	_editor.strings.language = _strings.language
	# Keep an already-running experiment and its Jolt world intact. An editor
	# opened over that world uses the isolated observation preview.
	if map_data.is_empty():
		_editor.run_ready.connect(_run_draft)
	_editor.z_index = 40
	_launcher.get_parent().add_child(_editor)
	set_ui_interaction_mode(UiInteractionMode.LOCKED_ALL)
	if not entry.is_empty():
		_editor._read(entry.source, entry)
		if not _editor.entry.is_empty():
			_editor.library.remember(entry.id)
	_editor.closed.connect(func() -> void:
		var selected: String = _editor.entry.get("id", _launcher.selected_id())
		_launcher.reload(selected)
		_editor.queue_free()
		_editor = null
		if return_to_session:
			set_ui_interaction_mode(UiInteractionMode.FULL_INTERACTIVE)
		else:
			_launcher.show()
			set_ui_interaction_mode(UiInteractionMode.LOCKED_ALL))


func _running_draft() -> bool:
	return _editor != null and not _editor.visible


func _run_draft(candidate: ClientSession, package: Dictionary) -> void:
	_editor.hide()
	is_running = false
	_set_loading(true, _strings.text("Preparing test run…", "正在准备试跑…"))
	await _activate_session(candidate, package)
	_send_traffic_params(true)
	_send_traffic_heterogeneity()
	await _ensure_ego_visual_loaded()
	_apply_startup_options()
	is_running = not _simulation_halted()
	set_ui_interaction_mode(UiInteractionMode.FULL_INTERACTIVE)
	_refresh_labels()


func _return_to_draft() -> void:
	if not _running_draft() or _loading_in_progress or _debug_events_busy:
		return
	_clear_local_session()
	_editor.show()
	_editor._stop()
	set_ui_interaction_mode(UiInteractionMode.LOCKED_ALL)
	_editor.canvas.grab_focus()


func _end_local_session() -> void:
	if bridge.is_remote() or not _launcher.visible or _launcher.is_pending() or _debug_events_busy:
		return
	_clear_local_session()
	_launcher.present(_client_config.values.connection, false, _flat_2d_only())
	set_ui_interaction_mode(UiInteractionMode.LOCKED_ALL)


func _clear_local_session() -> void:
	is_running = false
	_panels.hide_dropdowns()
	_set_hud_layout_editing(false)
	_driver.reset(_scene_3d.ego_vehicle)
	_scene_3d.ego_vehicle.set_simulation_paused(true)
	_apply_view_mode(View.DIGITAL_MAP, false, -1)
	_scene_3d.build_from_map(bridge, {})
	_tactical_2d.set_snapshot_data({})
	_tactical_2d.set_opendrive_network({})
	_tactical_2d.details = {}
	_session = ClientSession.new()
	_step_accum = 0.0
	_pending_scene = {}
	_critical_sync_fault = ""
	_reset_debug_events()
	_notice_banner.hide()
	ego_entity_id = -1
	_pending_ring_3d = false
	_error_banner.hide()
	_inspector.hide()
	_hud.reset_contacts()


func _session_suspended() -> bool:
	return (_editor != null and _editor.visible) or _launcher.visible or _loading_in_progress


func _open_startup_launcher() -> void:
	if _editor != null or _loading_overlay.visible or _launcher.visible:
		return
	_set_hud_layout_editing(false)
	_panels.hide_dropdowns()
	if _preferences_dialog != null:
		_preferences_dialog.close_dialog()
	var connection: Dictionary = _client_config.values["connection"]
	_launch_previous_options = {"startup_view": connection["startup_view"], "start_paused": connection["start_paused"], "flat_2d_only": _flat_2d_only()}
	_launcher.present(connection, not map_data.is_empty(), _flat_2d_only(), not bridge.is_remote())
	set_ui_interaction_mode(UiInteractionMode.LOCKED_ALL)


func _set_launch_option(key: String, value: Variant) -> void:
	_client_config.values["connection"][key] = value
	if key == "startup_view":
		_client_config.values["ui"]["flat_2d_only"] = String(value) == "flat_2d"
	_schedule_settings_save()


func _save_local_launcher_options(map_id: String, preset: String) -> void:
	var connection: Dictionary = _client_config.values["connection"]
	connection["last_map"] = map_id
	if preset != connection["last_traffic_model"] and TRAFFIC_MODELS.has(preset):
		connection["last_traffic_model"] = preset
		_panels.assign_traffic_values(preset)
	_schedule_settings_save()


func _start_saved_local() -> bool:
	var connection: Dictionary = _client_config.values["connection"]
	return await _start_local_map(connection["last_map"], connection["last_traffic_model"])


func _apply_startup_options() -> void:
	var connection: Dictionary = _client_config.values["connection"]
	var initial := View.CHASE if connection.get("startup_view") == "driving" else View.SCENE_OVERVIEW
	if not _scene_available():
		initial = View.DIGITAL_MAP
	is_running = not connection["start_paused"] and not _simulation_halted()
	_step_accum = 0.0
	_scene_3d.ego_vehicle.set_simulation_paused(not is_running)
	_apply_view_mode(initial, false, ego_entity_id)


func _start_local_map(map_id: String, preset: String) -> bool:
	for entry in _launcher.scenes() + _available_maps:
		if entry["id"] != map_id or entry["source"] == "":
			continue
		if not await _load_scene_package(entry):
			return false
		if entry.has("revision"):
			_launcher.library.remember(entry.id)
		_save_local_launcher_options(map_id, preset)
		_send_traffic_params(true)
		_panels.refresh_controls()
		_send_traffic_heterogeneity()
		await _ensure_ego_visual_loaded()
		return true
	if map_id != BUILT_IN_MAP:
		_launch_error = "Unknown map: " + map_id
		return false
	if not await _init_local():
		return false
	_save_local_launcher_options(BUILT_IN_MAP, preset)
	_panels.refresh_controls()
	await _ensure_ego_visual_loaded()
	is_running = true
	_step_accum = 0.0
	_refresh_labels()
	return true


func _launch_local_from_overlay(map_id: String, preset: String) -> void:
	if _loading_overlay.visible or _launcher.is_pending():
		return
	var duration_key := "%s|%s" % [map_id, "digital_map" if _flat_2d_only() else "scene"]
	var durations: Dictionary = _client_config.values["connection"].get("launch_durations", {})
	var saved_stages: Variant = durations.get(duration_key, {})
	var prev_stages: Dictionary = saved_stages if saved_stages is Dictionary else {}
	_begin_launch_timing()
	_launcher.set_pending("local", prev_stages)
	set_ui_interaction_mode(UiInteractionMode.LOCKED_ALL)
	if not _flat_2d_only():
		await get_tree().process_frame
	if await _start_local_map(map_id, preset):
		var measured := _finish_launch_timing()
		if not measured.is_empty():
			var merged := {}
			for stage_name in measured:
				var cur := float(measured[stage_name])
				var previous = prev_stages.get(stage_name)
				var old := float(previous) if previous is float or previous is int else 0.0
				merged[stage_name] = snappedf(cur if old <= 0.0 else (0.6 * cur + 0.4 * old), 0.001)
			durations[duration_key] = merged
			_client_config.values["connection"]["launch_durations"] = durations
			_schedule_settings_save()
		_apply_startup_options()
		await _complete_launch()
	else:
		_launch_active_stage = ""
		_launcher.show_failure("local", _launch_error)
		set_ui_interaction_mode(UiInteractionMode.LOCKED_ALL)
		if _quit_pending:
			_quit_client.call_deferred()


func _launch_remote_from_overlay(address: String) -> void:
	if _loading_overlay.visible or _launcher.is_pending():
		return
	_client_config.values["connection"]["remote_address"] = address
	_schedule_settings_save()
	_launcher.set_pending("remote")
	set_ui_interaction_mode(UiInteractionMode.LOCKED_ALL)
	await get_tree().process_frame
	var error := await _connect_remote(address)
	if not error.is_empty():
		_launcher.show_failure("remote", error)
		set_ui_interaction_mode(UiInteractionMode.LOCKED_ALL)
		if _quit_pending:
			_quit_client.call_deferred()
		return
	await _ensure_ego_visual_loaded()
	_apply_startup_options()
	await _complete_launch()


func _complete_launch() -> void:
	_launcher.set_stage("Ready", "准备就绪", 100.0)
	if not _flat_2d_only():
		await get_tree().create_timer(0.3).timeout
	_dismiss_launcher()
	if _quit_pending:
		_quit_client.call_deferred()


func _cancel_launcher() -> void:
	var connection: Dictionary = _client_config.values["connection"]
	connection["startup_view"] = _launch_previous_options["startup_view"]
	connection["start_paused"] = _launch_previous_options["start_paused"]
	_client_config.values["ui"]["flat_2d_only"] = _launch_previous_options["flat_2d_only"]
	_schedule_settings_save()
	_dismiss_launcher()


func _dismiss_launcher() -> void:
	_chrome.set_command_checked("preferences.flat_2d_mode", _flat_2d_only())
	_launcher.complete()
	set_ui_interaction_mode(UiInteractionMode.FULL_INTERACTIVE)


func _begin_launch_timing() -> void:
	_launch_stage_timings = {}
	_launch_active_stage = "core"
	_launch_stage_start_ms = Time.get_ticks_msec()


func _record_launch_stage(next_stage: String) -> void:
	var now := Time.get_ticks_msec()
	if not _launch_active_stage.is_empty() and _launch_stage_start_ms > 0:
		var dt := float(now - _launch_stage_start_ms) / 1000.0
		if dt > 0.0:
			_launch_stage_timings[_launch_active_stage] = float(_launch_stage_timings.get(_launch_active_stage, 0.0)) + dt
	_launch_active_stage = next_stage
	_launch_stage_start_ms = now


func _finish_launch_timing() -> Dictionary:
	_record_launch_stage("")
	return _launch_stage_timings.duplicate()


func _launch_stage(english: String, chinese: String, progress: float, stage_key: String = "") -> void:
	if not _launch_active_stage.is_empty() and not stage_key.is_empty():
		_record_launch_stage(stage_key)
	if _launcher.is_pending():
		_launcher.set_stage(english, chinese, progress, stage_key)
		await get_tree().process_frame


func _toggle_command_palette() -> void:
	if not _chrome.command_search_enabled():
		return
	_set_hud_layout_editing(false)
	_panels.hide_dropdowns()
	if _preferences_dialog != null:
		_preferences_dialog.close_dialog()
	_command_palette.toggle()


func _open_preferences_dialog() -> void:
	if _loading_overlay.visible or _launcher.visible:
		return
	_set_hud_layout_editing(false)
	_panels.hide_dropdowns()
	if _preferences_dialog != null:
		_preferences_dialog.open_dialog()


func _on_graphics_settings_changed(quality_preset: String, shadow_quality: String) -> void:
	if _scene_3d != null:
		_scene_3d.apply_graphics_settings(quality_preset, shadow_quality)


func _apply_graphics_settings() -> void:
	var graphics: Dictionary = _client_config.values["graphics"]
	if _scene_3d != null:
		_scene_3d.apply_graphics_settings(String(graphics["quality_preset"]), String(graphics["shadow_quality"]))
		_scene_3d.set_signal_arrow_style(String(graphics.get("signal_arrow_style", "auto")))
	if _preferences_dialog != null:
		_preferences_dialog.apply_preferences()


func _toggle_command_language() -> void:
	var language := "zh" if _command_palette.display_language == "en" else "en"
	_client_config.values["ui"]["language"] = language
	_command_palette.display_language = language
	_refresh_client_language()
	_schedule_settings_save()


func _toggle_theme() -> void:
	var settings: Dictionary = _client_config.values["ui"]
	settings["theme"] = "light" if settings["theme"] == "dark" else "dark"
	_apply_theme()
	_schedule_settings_save()


func _toggle_audio_mute() -> void:
	var audio: Dictionary = _client_config.values["audio"]
	audio["enabled"] = not audio["enabled"]
	_apply_audio_settings()
	_schedule_settings_save()


func _change_audio_volume(change: float) -> void:
	var audio: Dictionary = _client_config.values["audio"]
	audio["master_volume"] = clampf(snappedf(float(audio["master_volume"]) + change, 0.01), 0.0, 1.0)
	_apply_audio_settings()
	_push_sim_event(_strings.text("Driving audio %d%%", "驾驶音效 %d%%") % roundi(float(audio["master_volume"]) * 100.0))
	_schedule_settings_save()


func _cycle_headlights() -> void:
	var cockpit: Dictionary = _client_config.values["cockpit"]
	var modes := ClientConfig.HEADLIGHT_MODES
	var index := (modes.find(cockpit["headlight_mode"]) + 1) % modes.size()
	cockpit["headlight_mode"] = modes[index]
	_scene_3d.ego_vehicle.set_headlight_mode(modes[index])
	_panels.refresh_headlight_button()
	_schedule_settings_save()


func _open_client_settings() -> void:
	if not _chrome.native_enabled:
		return
	if not FileAccess.file_exists(_client_config.path):
		var write_error := _client_config.save_settings()
		if write_error != OK:
			_report_settings_error("Could not create client settings", write_error)
			return
		_settings_ready = true
	elif not _settings_timer.is_stopped():
		_save_client_settings()
	var open_error := OS.shell_open(_client_config.path)
	if open_error == OK:
		_push_sim_event("Client settings: " + _client_config.path)
	else:
		_report_settings_error("Could not open client settings", open_error)


func _reload_client_settings() -> void:
	var was_flat := _flat_2d_only()
	_settings_timer.stop()
	var error := _client_config.load_settings()
	if error != OK:
		_settings_ready = false
		_report_settings_error("Could not reload client settings", error)
		return
	_settings_ready = true
	if _flat_2d_only() != was_flat and not map_data.is_empty():
		_client_config.values.ui.flat_2d_only = was_flat
		await _toggle_flat_2d_mode()
	await _apply_client_settings()
	_push_sim_event("Client settings reloaded")


func _schedule_settings_save() -> void:
	if _chrome.native_enabled and _settings_ready and _settings_timer != null:
		_settings_timer.start()


func _report_settings_error(message: String, error: Error) -> void:
	_push_sim_event("%s (%s)" % [message, error_string(error)], "warn")


func _quit_client() -> void:
	if _loading_overlay.visible or _launcher.is_pending():
		_quit_pending = true
		_launcher.cancel_import()
		return
	if _editor != null:
		_editor.confirm_discard(_finish_quit)
		return
	_finish_quit()


func _finish_quit() -> void:
	_save_client_settings()
	get_tree().quit()


func _toggle_hud_layout() -> void:
	if _launcher.visible or _loading_overlay.visible:
		return
	_set_hud_layout_editing(not _hud.editing())


func _traffic_command_id(preset: String) -> String:
	return "traffic." + preset.trim_prefix("Idm").to_lower()


func _set_traffic_model(preset: String) -> void:
	if _loading_overlay.visible:
		return
	_client_config.values["connection"]["last_traffic_model"] = preset
	_panels.assign_traffic_values(preset)
	_panels.refresh_controls()
	if _send_traffic_params(true):
		_refresh_toolbar_availability()
		_push_sim_event(_strings.text("Traffic: ", "交通流：") + _command_palette.command_title(_traffic_command_id(preset)))
	_schedule_settings_save()


func _send_traffic_params(allow_preset_fallback: bool) -> bool:
	_panels.refresh_traffic_controls()
	if not bridge.is_opendrive_mode() or _simulation_halted() or _loading_overlay.visible:
		return false
	var preset: String = _client_config.values["connection"]["last_traffic_model"]
	var params: Dictionary = _client_config.values["traffic"]
	var ok: bool
	if bridge.has_method("set_traffic_params"):
		var payload := params.duplicate()
		payload.erase("heterogeneity")
		if preset != "CarlaTm":
			payload.erase("ignore_lights_ratio")
			payload.erase("speed_diff_pct")
			payload.erase("lane_change_aggression")
		ok = bool(bridge.call("set_traffic_params", preset, JSON.stringify(payload)))
	elif bridge.has_method("set_traffic_model_params"):
		ok = bool(bridge.call("set_traffic_model_params", preset, float(params["time_headway_s"]),
			float(params["min_gap_m"]), float(params["max_accel"]), float(params["comfort_decel"]),
			bool(params["keep_clear"])))
	elif allow_preset_fallback and bridge.has_method("set_traffic_model"):
		ok = bool(bridge.call("set_traffic_model", preset))
	else:
		return false
	if ok and not bridge.is_remote() and bridge.has_method("set_pedestrian_model"):
		ok = bool(bridge.call("set_pedestrian_model", _client_config.values["connection"]["pedestrian_model"]))
	if ok and not bridge.is_remote() and preset == "MovaraNative":
		if not _send_native_config():
			return false
	if ok:
		_pull_snapshot(true)
	else:
		_panels.traffic_status(_strings.text("Traffic update failed: ", "交通流参数更新失败：") + bridge.last_error())
	return ok


func _send_native_config() -> bool:
	if bridge.is_remote() or not bridge.is_opendrive_mode() or _simulation_halted() or _loading_overlay.visible:
		return false
	if _client_config.values["connection"]["last_traffic_model"] != "MovaraNative":
		return false
	if not bridge.has_method("set_native_config"):
		_panels.traffic_status(_strings.text("Update the Core bridge to configure perception and braking.", "请更新核心桥接以配置感知与制动。"))
		return false
	var payload := JSON.stringify(_client_config.native_config(), "", true, true)
	if not bridge.call("set_native_config", payload):
		_panels.traffic_status(_strings.text("Native settings failed: ", "原生参数更新失败：") + bridge.last_error())
		return false
	_inspector.configuration_changed(int(snapshot_data.get("tick", -1)))
	_panels.traffic_status("")
	return true


func _send_traffic_heterogeneity() -> void:
	if not bridge.is_opendrive_mode() or _simulation_halted() or _loading_overlay.visible:
		return
	if not bridge.has_method("set_traffic_heterogeneity"):
		return
	var value := float(_client_config.values["traffic"]["heterogeneity"])
	if not bridge.call("set_traffic_heterogeneity", value):
		_panels.traffic_status(_strings.text("Heterogeneity update failed: ", "车流多样性更新失败：") + bridge.last_error())


func _reset_debug_events() -> void:
	_debug_event_epoch += 1
	_debug_events_busy = false
	if _remote_events != null:
		_remote_events.close()
	_remote_events = RemoteMovaraClient.new() if bridge.is_remote() else null
	_debug_event_ids.clear()
	_debug_signal_ids.clear()
	_debug_event_keys.clear()
	_debug_event_active.clear()
	_debug_event_pending.clear()
	_debug_status_event_id = ""
	_debug_fog = false
	_panels.set_debug_event_status("", "")
	_panels.set_debug_events_busy(false)


func _next_debug_event_id(key: String) -> String:
	_debug_event_serial += 1
	# A remote world can host several controller sessions.
	if bridge.is_remote() and _debug_remote_scope.is_empty():
		_debug_remote_scope = Crypto.new().generate_random_bytes(8).hex_encode() + "."
	var scope := _debug_remote_scope if bridge.is_remote() else ""
	return "movara.debug.%s%d.%s" % [scope, _debug_event_serial, key]


func _set_debug_events_busy(busy: bool) -> void:
	_debug_events_busy = busy
	_panels.set_debug_events_busy(busy)


func _debug_register(events: Array, remote: RemoteMovaraClient) -> String:
	if remote != null:
		if not await remote.connect_server(_session.address, get_tree()):
			return remote.last_error
		if not await remote.register_scenario_events(events, get_tree()):
			return remote.last_error
		return ""
	var reply: Variant = JSON.parse_string(bridge.call("register_scenario_events_json", JSON.stringify(events)))
	if reply is Dictionary and int(reply.get("registered", -1)) == events.size():
		return ""
	return str(reply.get("error", "Invalid registration reply")) if reply is Dictionary else "Invalid registration reply"


func _set_debug_resolution(resolution: String) -> void:
	if _debug_events_busy or _simulation_halted() or map_data.is_empty():
		_panels.set_debug_resolution(_debug_resolution)
		return
	await _register_debug_presets(resolution)


func _register_debug_presets(resolution: String) -> bool:
	if _remote_events == null and not bridge.has_method("register_scenario_events_json"):
		_debug_resolution = resolution
		return false
	var epoch := _debug_event_epoch
	var remote := _remote_events
	var ids := {}
	var events := []
	var junction := DebugScenarioPresets.nearest_junction(snapshot_data)
	for key: String in DebugScenarioPresets.PRESETS:
		var id := _next_debug_event_id(key)
		ids[key] = id
		events.append(DebugScenarioPresets.spec(key, id, resolution, snapshot_data))
	_set_debug_events_busy(true)
	var error := await _debug_register(events, remote)
	if epoch != _debug_event_epoch:
		return false
	if not error.is_empty():
		_set_debug_events_busy(false)
		_panels.set_debug_resolution(_debug_resolution)
		_panels.set_debug_event_status("Registration failed · " + error, "注册失败 · " + error)
		return false
	var old_ids := _debug_event_keys.keys()
	_debug_event_ids = ids
	_debug_signal_ids = {junction: ids["all_red"]}
	for key: String in ids:
		_debug_event_keys[ids[key]] = key
	_debug_resolution = resolution
	_panels.set_debug_resolution(resolution)
	for id: String in old_ids:
		# Let running actions finish under the policy they were triggered with.
		if not _debug_event_active.has(id) and not _debug_event_pending.has(id):
			var cancelled := await _cancel_debug_event(id, remote)
			if epoch != _debug_event_epoch:
				return false
			if cancelled:
				_debug_event_keys.erase(id)
	_set_debug_events_busy(false)
	_panels.set_debug_event_status("Manual events ready", "手动事件已就绪")
	return true


func _cancel_debug_event(id: String, remote: RemoteMovaraClient) -> bool:
	if remote != null:
		return await remote.cancel_scenario_event(id, get_tree())
	return bool(bridge.call("cancel_scenario_event", id))


func _trigger_debug_event(key: String) -> void:
	if _debug_events_busy or map_data.is_empty() or _launcher.visible or _loading_overlay.visible or _simulation_halted():
		return
	var remote := _remote_events
	if remote == null and not bridge.has_method("trigger_scenario_event_now"):
		if key == "sudden_cross" and bridge.has_method("trigger_sudden_cross"):
			var triggered := bool(bridge.call("trigger_sudden_cross"))
			_panels.set_debug_event_status("Legacy crossing triggered" if triggered else "No qualifying target",
				"已触发旧版鬼探头" if triggered else "无合规主体")
			if triggered:
				_pull_snapshot(true)
		else:
			_panels.set_debug_event_status("Scenario events require an updated Core", "场景事件需要更新核心")
		return
	var epoch := _debug_event_epoch
	if _debug_event_ids.is_empty() and not await _register_debug_presets(_debug_resolution):
		return
	if epoch != _debug_event_epoch:
		return
	_set_debug_events_busy(true)
	var id: String = _debug_event_ids[key]
	var error := ""
	if key == "all_red":
		var junction := DebugScenarioPresets.nearest_junction(snapshot_data)
		if not _debug_signal_ids.has(junction):
			id = _next_debug_event_id(key)
			error = await _debug_register([DebugScenarioPresets.spec(key, id, _debug_resolution, snapshot_data)], remote)
			if epoch != _debug_event_epoch:
				return
			if error.is_empty():
				_debug_signal_ids[junction] = id
				_debug_event_keys[id] = key
		else:
			id = _debug_signal_ids[junction]
	var ok := false
	if error.is_empty():
		_debug_status_event_id = id
		_debug_event_pending[id] = int(snapshot_data.get("tick", 0))
		_panels.set_debug_event_status("Queued · runs on the next simulation step", "已排队 · 下个仿真步执行")
		if remote != null:
			ok = await remote.connect_server(_session.address, get_tree()) and await remote.trigger_scenario_event_now(id, get_tree())
			error = remote.last_error
		else:
			ok = bool(bridge.call("trigger_scenario_event_now", id))
			error = bridge.last_error()
	if epoch != _debug_event_epoch:
		return
	if not ok:
		_debug_event_pending.erase(id)
		_panels.set_debug_event_status("Trigger failed · " + error, "触发失败 · " + error)
	_set_debug_events_busy(false)


func _consume_debug_events(events: Array) -> void:
	for record: Dictionary in events:
		for phase in ["ScenarioEventTriggered", "ScenarioEventSkipped", "ScenarioEventCompleted"]:
			if not record.has(phase):
				continue
			var result: Dictionary = record[phase]
			var id := String(result["event_id"])
			var key: String = _debug_event_keys.get(id, "")
			if key.is_empty():
				continue
			_debug_event_pending.erase(id)
			var titles: Array = DebugScenarioPresets.PRESETS[key]
			if phase == "ScenarioEventTriggered":
				_debug_status_event_id = id
				_debug_event_active[id] = result
				_debug_fog = _debug_fog or key == "fog"
				_panels.set_debug_event_result(titles, "triggered", result)
			elif phase == "ScenarioEventSkipped":
				_debug_status_event_id = id
				_panels.set_debug_event_result(titles, "skipped", result)
			elif _debug_event_active.has(id):
				if id == _debug_status_event_id:
					_panels.set_debug_event_result(titles, "completed", _debug_event_active[id])
				_debug_event_active.erase(id)


func _clear_hazards() -> void:
	if map_data.is_empty() or _simulation_halted() or _loading_overlay.visible:
		return
	if not bridge.has_method("clear_hazards"):
		_push_sim_event("Clearing hazards requires an updated Core bridge", "warn")
		return
	if not bool(bridge.call("clear_hazards")):
		_push_sim_event("Could not clear hazards: " + bridge.last_error(), "warn")
		return
	_pull_snapshot(true)
	_render_views(0.0, 1.0)
	_push_sim_event("Road hazards cleared")


func _populate_maps() -> void:
	_available_maps = ScenePackage.discover(BUILT_IN_MAP)
	_command_palette.register_command(BUILT_IN_MAP, "Map", "地图", "Built-in Ring", "内置环路",
		["switch", "scenario", "切换", "场景"], _start_ring)


func _start_ring() -> void:
	if not _critical_sync_fault.is_empty() or _loading_overlay.visible:
		return
	if await _start_local_map(BUILT_IN_MAP, _client_config.values["connection"]["last_traffic_model"]):
		_apply_view_mode(_view if _scene_available() else View.DIGITAL_MAP, false, ego_entity_id)


func _set_loading(active: bool, text: String = "", indeterminate: bool = true) -> void:
	if _loading_overlay == null:
		return
	if active:
		if not _loading_in_progress:
			_mode_before_loading = _ui_interaction_mode
			_loading_in_progress = true
			set_ui_interaction_mode(UiInteractionMode.LOCKED_ALL)
		_loading_label.text = text
		_loading_bar.set_mode(UiProgressBar.Mode.INDETERMINATE if indeterminate else UiProgressBar.Mode.DETERMINATE)
		var show_overlay := not _launcher.is_pending()
		_loading_overlay.visible = show_overlay
		_loading_bar.set_active(show_overlay)
	elif _loading_in_progress:
		_loading_in_progress = false
		_loading_bar.set_active(false)
		_loading_overlay.hide()
		set_ui_interaction_mode(_mode_before_loading)
		if _quit_pending and not _launcher.is_pending():
			_quit_client.call_deferred()


func _set_lane_guides(enabled: bool) -> void:
	_client_config.values.ui.lane_guides = enabled
	_apply_map_layers()
	_preferences_dialog.apply_preferences()
	_schedule_settings_save()


func _apply_map_layers() -> void:
	var enabled := bool(_client_config.values.ui.lane_guides)
	_tactical_2d.show_details = _client_config.values.ui.scene_details
	_tactical_2d.queue_redraw()
	_chrome.set_command_checked("preferences.scene_details", _tactical_2d.show_details)
	_tactical_2d.set_lane_guides_visible(enabled)
	_chrome.set_command_checked("preferences.lane_guides", enabled)


func _flat_2d_only() -> bool:
	return bool(_client_config.values["ui"].get("flat_2d_only", false))


func _toggle_flat_2d_mode() -> void:
	if _loading_overlay.visible or _launcher.visible:
		return
	var next := not _flat_2d_only()
	if next and is_manual_ego and not _toggle_ego_mode():
		return
	_client_config.values["ui"]["flat_2d_only"] = next
	if not next and _client_config.values["connection"]["startup_view"] == "flat_2d":
		_client_config.values["connection"]["startup_view"] = "map"
	_chrome.set_command_checked("preferences.flat_2d_mode", next)
	_launcher.apply_preferences(_client_config.values["connection"], next)
	_schedule_settings_save()
	if next:
		await _change_view(View.DIGITAL_MAP)
		return
	if not map_data.is_empty():
		var was_running := is_running
		is_running = false
		_scene_3d.ego_vehicle.set_simulation_paused(true)
		await _select_ego_model(String(_client_config.values["cockpit"]["ego_model"]), false)
		await _prepare_deferred_scene()
		await _change_view(View.SCENE_OVERVIEW)
		_render_views(0.0, 1.0)
		is_running = was_running and not _simulation_halted()
		_scene_3d.ego_vehicle.set_simulation_paused(not is_running)
	_refresh_labels()


func _prepare_deferred_scene() -> void:
	if not _pending_scene.is_empty() and not bool(_pending_scene.get("loaded", false)):
		await _mount_scene()
	elif _pending_ring_3d:
		_pending_ring_3d = false
		_scene_3d.build_from_map(bridge, map_data)
		_session.physics_ready = true
	_sync_environment_preset()
	await _prepare_fleet_for_snapshot()
	_set_loading(false)


func _load_scene_package(entry: Dictionary) -> bool:
	var map_name: String = entry.name
	_notice_banner.visible = false
	var was_running := is_running
	is_running = false
	await _launch_stage("Loading road network…", "正在加载路网…", 35.0, "network")
	_set_loading(true, _strings.text("Loading road network (%s)…" % map_name, "正在加载路网 (%s)…" % map_name), true)
	await get_tree().process_frame

	var package := ScenePackage.open(entry)
	var candidate := ClientSession.new()
	if not package.ok:
		_launch_error = package.error
	elif not candidate.bridge.load_opendrive_map(package.path, int(_client_config.values["traffic"]["target_vehicle_count"]), FIXED_DT, DEFAULT_SEED):
		_launch_error = candidate.bridge.last_error()
	else:
		_launch_error = candidate.prepare()
	if not _launch_error.is_empty():
		_set_loading(false)
		is_running = was_running
		_notice_label.text = "Failed to load map %s: %s" % [map_name, _launch_error]
		_notice_banner.visible = true
		return false
	await _activate_session(candidate, package)
	is_running = true
	_refresh_labels()
	return true


func _prepare_fleet_for_snapshot() -> void:
	if _flat_2d_only() or snapshot_data.is_empty():
		return
	await _launch_stage("Preparing vehicles and pedestrians…", "正在准备车辆与行人资产…", 90.0, "fleet")
	_set_loading(true, _strings.text("Preparing vehicles and pedestrians…", "正在准备车辆与行人资产…"), true)
	await get_tree().process_frame
	await _scene_3d.prepare_fleet_for_snapshot(snapshot_data, get_tree(), _launcher.set_fleet_progress)


func _show_conversion_stage() -> void:
	await _launch_stage("Preparing materials and collisions…", "正在处理材质与碰撞体…", 75.0, "convert")


func _mount_scene() -> void:
	var map_name: String = _pending_scene.info.name
	await _launch_stage("Loading 3D map…", "正在加载三维场景…", 55.0, "map_glb")
	_set_loading(true, _strings.text("Loading %s…" % map_name, "正在加载 %s…" % map_name), true)
	await get_tree().process_frame
	var imported := await ScenePackage.load_visual(_pending_scene, get_tree(), true,
		_launcher.set_stage_progress, _show_conversion_stage)
	await _launch_stage("Mounting scene…", "正在挂载场景…", 85.0, "mount")
	var result := _scene_3d.mount_imported_scene(imported)
	_pending_scene.loaded = result.ok
	_session.physics_ready = result.ok and result.get("collider_meshes", 0) > 0
	if not result.ok:
		_notice_label.text = "3D scene notice (%s): %s" % [map_name, result.error]
		_notice_banner.visible = true


func _init_local() -> bool:
	var candidate := ClientSession.new()
	if not candidate.bridge.init_local(FIXED_DT, DEFAULT_SEED):
		_launch_error = candidate.bridge.last_error()
		return false
	_launch_error = candidate.prepare()
	if not _launch_error.is_empty():
		return false
	await _activate_session(candidate)
	return true


func _connect_remote(addr: String) -> String:
	if bridge.is_remote() and addr == _session.address and not bridge.is_halted():
		# Keep the existing controller lease when changing launch options.
		if is_manual_ego and _flat_2d_only():
			var release := _driver.toggle(_session, _scene_3d, ego_entity_id, true)
			if not release.is_empty():
				return release
		if not _pull_snapshot(true):
			return _session.reason("Unable to refresh remote snapshot")
		if not _flat_2d_only() and (_pending_ring_3d or not _scene_available()):
			await _prepare_deferred_scene()
		return ""
	var candidate := ClientSession.new()
	_remote_connect_worker = Thread.new()
	var start_error := _remote_connect_worker.start(candidate.open_remote.bind(addr))
	if start_error != OK:
		_remote_connect_worker = null
		return error_string(start_error)
	while _remote_connect_worker.is_alive():
		await get_tree().process_frame
	var error := String(_remote_connect_worker.wait_to_finish())
	_remote_connect_worker = null
	if not error.is_empty():
		return error
	await _activate_session(candidate)
	return ""


func _exit_tree() -> void:
	if _remote_events != null:
		_remote_events.close()
	if _remote_connect_worker != null:
		_remote_connect_worker.wait_to_finish()


func _activate_session(candidate: ClientSession, package: Dictionary = {}) -> void:
	# Never dismantle the active world during connection or map validation.
	_session = candidate
	_step_accum = 0.0
	_notice_banner.hide()
	_reset_debug_events()
	_critical_sync_fault = ""
	_hud.reset_contacts()
	_inspector.hide()
	_scene_3d.clear_entities()
	ego_entity_id = bridge.get_ego_entity_id()
	_driver.reset(_scene_3d.ego_vehicle)
	_pending_scene = package
	_pending_ring_3d = false
	if map_data.has("driving_lanes"):
		_tactical_2d.set_opendrive_network(map_data)
		_scene_3d.build_from_map(bridge, {})
		_scene_3d.set_signal_network(bridge, map_data)
		if bridge.is_remote():
			_pending_scene = ScenePackage.match_remote(_launcher.library.entries() + _available_maps, candidate.network_digest)
		_tactical_2d.details = _pending_scene.get("settings", {}).get("config", {})
		if not _flat_2d_only() and not _pending_scene.is_empty():
			await _mount_scene()
	else:
		_tactical_2d.details = {}
		_tactical_2d.set_map_data(map_data)
		_pending_ring_3d = _flat_2d_only()
		if not _pending_ring_3d:
			await _launch_stage("Loading map scene…", "正在加载地图场景…", 65.0, "mount")
			_scene_3d.build_from_map(bridge, map_data)
			_session.physics_ready = true
	_scene_3d.set_map_extent(_tactical_2d.get_map_span_m())
	_accept_snapshot(snapshot_data, true)
	_sync_environment_preset()
	await _prepare_fleet_for_snapshot()
	await _register_debug_presets(_debug_resolution)
	if not bridge.is_remote():
		_send_signal_controller(bridge.is_opendrive_mode())
	_reset_map_context()
	_render_views(0.0, 1.0)
	_set_loading(false)
	_sync_error_banner()
	_refresh_labels()


func _unhandled_key_input(event: InputEvent) -> void:
	if not _viewport_input_enabled():
		get_viewport().set_input_as_handled()
		return
	if _command_palette.visible or _launcher.visible or _preferences_dialog.visible or not event is InputEventKey or not event.pressed or event.echo:
		return
	if _hud.editing() and event.keycode != KEY_F2:
		return
	if not event.ctrl_pressed and not event.alt_pressed and not event.meta_pressed:
		if _command_palette.execute_shortcut(event.keycode):
			get_viewport().set_input_as_handled()


func _physics_process(delta: float) -> void:
	var blocked := map_data.is_empty() or _simulation_halted() or _session_suspended()
	_scene_3d.ego_vehicle.set_simulation_paused(not is_running or blocked)
	if blocked:
		_driver.update_intent(0.0, false, false)
		_sync_error_banner()
		return

	var accepts_controls := _viewport_input_enabled() and _scene_3d.is_ego_target() and not (_command_palette.visible or _preferences_dialog.visible or _hud.editing())
	var takeover := is_running and accepts_controls and not is_manual_ego and _can_switch_driver()
	var brake := Input.is_key_pressed(KEY_S) or Input.is_key_pressed(KEY_DOWN)
	var left := Input.is_key_pressed(KEY_A) or Input.is_key_pressed(KEY_LEFT)
	var right := Input.is_key_pressed(KEY_D) or Input.is_key_pressed(KEY_RIGHT)
	if _driver.update_intent(delta, takeover and brake, takeover and (left != right)):
		_toggle_ego_mode(true)

	if is_running and is_manual_ego:
		var vehicle := _scene_3d.ego_vehicle
		if not vehicle.global_position.is_finite():
			_halt_for_sync_fault("Core/Godot sync fault (non-finite Godot position)")
			return
		if _using_core_environment_params and bridge.has_method("get_friction_at_godot_pos"):
			vehicle.surface_friction_scale = float(bridge.call("get_friction_at_godot_pos", vehicle.global_position))
		vehicle.step_keyboard_physics(delta, accepts_controls)

	if not is_running:
		return

	_step_accum = minf(_step_accum + delta, FIXED_DT * 3.0)
	var stepped := false
	while _step_accum >= FIXED_DT:
		_step_accum -= FIXED_DT
		_session.remember()
		if not _advance_core_step():
			break
		stepped = true
	if stepped:
		_refresh_labels()


func _process(delta: float) -> void:
	_update_titlebar()
	if _free_look_dragging and not _can_free_look():
		_end_free_look()
	if _map_gesture.active() or _tactical_2d.has_active_gesture() or _chase_lmb_press.is_finite():
		if not _map_input_available():
			_reset_map_gesture()
	if _driving_audio != null and _driving_audio.playing:
		var cluster := _scene_3d.ego_vehicle._cluster
		var weather: Dictionary = _client_config.values["environment"]
		_driving_audio.update_driving(cluster.speed_kmh / 3.6,
			is_running and not _session_suspended() and not map_data.is_empty(),
			cluster.left_on or cluster.right_on, weather["weather_preset"], weather["precip_intensity"])
	if bridge == null or not _critical_sync_fault.is_empty() or snapshot_data.is_empty() or _session_suspended():
		return
	var alpha := clampf(_step_accum / FIXED_DT, 0.0, 1.0) if is_running else 1.0
	if _inspector.is_open():
		_inspector.update_data(bridge, snapshot_data, is_running)
	_render_views(delta, alpha)


func _inspect_vehicle(id: int = -1) -> void:
	if id < 0:
		id = _map_overlay.selected_entity
	if id < 0:
		id = _map_overlay.follow_id if _map_overlay.map_active else _scene_3d.target_entity_id
	for entity: Dictionary in snapshot_data.entities:
		if int(entity.id) == id and not NativeInspector.eligible(entity):
			id = -1
			break
	_map_overlay.dismiss_cards()
	_inspector.inspect(id)
	_inspector.update_data(bridge, snapshot_data, is_running)


func _advance_core_step() -> bool:
	if _simulation_halted():
		return false
	if is_manual_ego and ego_entity_id >= 0:
		var ev := _scene_3d.ego_vehicle
		if not ev.global_position.is_finite():
			_halt_for_sync_fault("Core/Godot sync fault (non-finite Godot position)")
			return false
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
	var step_result: Variant = JSON.parse_string(res_json)
	var step_events: Array = step_result.get("events", []) if step_result is Dictionary else []
	_consume_debug_events(step_events)
	if _pull_snapshot(false, true, step_events):
		for id: String in _debug_event_pending.keys():
			if not _debug_events_busy and int(snapshot_data.get("tick", 0)) > int(_debug_event_pending[id]):
				_debug_event_pending.erase(id)
				if id == _debug_status_event_id:
					_panels.set_debug_event_status("No new event · cooldown or action still active",
						"无新事件 · 冷却中或动作仍在执行")
		return true
	is_running = false
	_refresh_labels()
	return false


func _pull_snapshot(reset_prev: bool, verify_manual_pose: bool = false, step_events: Array = []) -> bool:
	var raw := bridge.get_snapshot_json()
	var parsed: Variant = JSON.parse_string(raw) if not raw.is_empty() else null
	if not parsed is Dictionary:
		if verify_manual_pose and is_manual_ego:
			_halt_for_sync_fault("Core/Godot sync fault (invalid Core snapshot)")
		else:
			_sync_error_banner()
		return false
	return _accept_snapshot(parsed, reset_prev, verify_manual_pose, step_events)


func _accept_snapshot(parsed: Dictionary, reset_prev: bool, verify_manual_pose := false, step_events: Array = []) -> bool:
	for entity in parsed.get("entities", []):
		if entity.get("kind") == "EgoVehicle":
			ego_entity_id = int(entity["id"])
	if verify_manual_pose and is_manual_ego and not _check_ego_sync(parsed):
		return false
	var previous_tick := int(snapshot_data.get("tick", -1))
	_session.snapshot = parsed
	var snapshot_events: Array = parsed.get("events", [])
	if int(parsed.get("tick", -1)) != previous_tick and snapshot_events != step_events:
		_consume_debug_events(snapshot_events)
	var environment: Dictionary = snapshot_data.get("environment", {})
	_scene_3d.sync_environment(environment if _using_core_environment_params or _debug_fog else {})
	if _debug_fog and environment.has("fog_visibility_m"):
		_scene_3d.sync_scenario_fog(float(environment["fog_visibility_m"]))
	if _panels.environment_visible():
		_panels.refresh_environment_summary()
	if reset_prev or _session.previous.is_empty():
		_inspector.invalidate()
		_session.remember()
	return true


func _check_ego_sync(candidate: Dictionary) -> bool:
	var vehicle := _scene_3d.ego_vehicle
	if vehicle.locked_by_contact:
		return true
	for contact in candidate.get("active_contacts", []):
		if int(contact["first"]) == ego_entity_id or int(contact["second"]) == ego_entity_id:
			return true

	for entity in candidate.get("entities", []):
		if int(entity["id"]) != ego_entity_id:
			continue
		if entity.get("motion_status") is Dictionary:
			return true
		var pose: Variant = entity.get("pose")
		var p: Variant = pose.get("position") if pose is Dictionary else null
		if not p is Dictionary:
			_halt_for_sync_fault("Core/Godot sync fault (missing Core position)")
			return false
		var x := _position_component(p.get("x"))
		var y := _position_component(p.get("y"))
		var z := _position_component(p.get("z"))
		if not is_finite(x) or not is_finite(y) or not is_finite(z):
			_halt_for_sync_fault("Core/Godot sync fault (non-finite Core position)")
			return false
		var core_ego_pos := bridge.core_pos_to_godot(x, y, z)
		var drift := vehicle.global_position.distance_to(core_ego_pos)
		if not is_finite(drift):
			_halt_for_sync_fault("Core/Godot sync fault (non-finite position drift)")
			return false
		if drift > EGO_SYNC_DRIFT_LIMIT_M:
			_halt_for_sync_fault("Core/Godot sync drift (%.2fm)" % drift)
			return false
		return true
	_halt_for_sync_fault("Core/Godot sync fault (ego missing from Core snapshot)")
	return false


func _position_component(value: Variant) -> float:
	return float(value) if value is float or value is int else NAN


func _halt_for_sync_fault(reason: String) -> void:
	if not _critical_sync_fault.is_empty():
		return
	_critical_sync_fault = reason + " — Simulation halted"
	is_running = false
	_step_accum = 0.0
	var vehicle := _scene_3d.ego_vehicle
	vehicle.freeze = true
	vehicle.linear_velocity = Vector3.ZERO
	vehicle.angular_velocity = Vector3.ZERO
	_sync_error_banner()
	_refresh_labels()
	_push_sim_event(_critical_sync_fault, "critical")


func _simulation_halted() -> bool:
	return not _critical_sync_fault.is_empty() or (bridge != null and bridge.is_halted())


func _render_views(delta: float, alpha: float, sim_moving: bool = false) -> void:
	_tactical_2d.set_snapshot_data(snapshot_data, _session.previous, alpha, _session.previous_by_id)
	if _scene_available():
		_scene_3d.sync_snapshot(bridge, snapshot_data, delta, _session.previous, alpha, is_running or sim_moving, _session.previous_by_id)
	_sync_2d_3d_blend()
	_follow_flat_entity(delta)
	_refresh_map_overlay()
	_refresh_return_to_ego()
	_hud.update_windshield_hud()
	_hud.refresh_physical_mirror_markers()


func _sync_2d_3d_blend() -> void:
	if _viewport_display == null or _scene_3d == null or _tactical_2d == null:
		return
	if is_3d_view and map_orbit_mode:
		var blend := _scene_3d.map_2d_blend()
		_viewport_display.visible = true
		_viewport_display.modulate.a = 1.0 - blend
		_viewport_3d.render_target_update_mode = SubViewport.UPDATE_ALWAYS if blend < 0.999 else SubViewport.UPDATE_DISABLED
		if blend > 0.001:
			_tactical_2d.visible = true
			var focus := _scene_3d.map_focus()
			_tactical_2d.camera_center_core = Vector2(focus.x, -focus.z)
			_tactical_2d.camera_yaw = _scene_3d.map_yaw()
			_tactical_2d.pixels_per_meter = _scene_3d.map_pixels_per_meter(float(_viewport_3d.size.y))
			_tactical_2d.queue_redraw()
		else:
			_tactical_2d.visible = false
	elif is_3d_view:
		_viewport_display.visible = true
		_viewport_display.modulate.a = 1.0
		_viewport_3d.render_target_update_mode = SubViewport.UPDATE_ALWAYS
		_tactical_2d.visible = false
	else:
		_viewport_display.visible = false
		_viewport_display.modulate.a = 1.0
		_viewport_3d.render_target_update_mode = SubViewport.UPDATE_DISABLED
		_tactical_2d.visible = true


func _in_driver_view() -> bool:
	return is_3d_view and _view == View.FIRST_PERSON and _scene_3d != null and _scene_3d.is_ego_target()


func _update_driver_projection() -> void:
	if _viewport_display == null or _scene_3d == null:
		return
	var vertical_fov := float(_client_config.values["cockpit"]["vertical_fov_deg"])
	_scene_3d.set_driver_fov(vertical_fov)
	var stage_size := (_viewport_3d.get_parent() as Control).size
	_viewport_3d.size = Vector2i(maxi(2, roundi(stage_size.x)), maxi(2, roundi(stage_size.y)))
	_sync_2d_3d_blend()
	if _panels.is_inside_tree():
		_panels.update_slider_label("vertical_fov_deg", vertical_fov)


func _scene_available() -> bool:
	return not _flat_2d_only() and (not map_data.has("driving_lanes") or bool(_pending_scene.get("loaded", false)))


func _toggle_view() -> void:
	if not _scene_available():
		return
	if not is_3d_view or not map_orbit_mode:
		if is_3d_view:
			_scene_3d.prepare_map_from_target(_scene_3d.target_entity_id, false)
		await _change_view(View.SCENE_OVERVIEW)
	else:
		var want_first := _scene_3d.last_vehicle_mode() == Scene3DView.CameraMode.FIRST_PERSON
		if not want_first:
			_scene_3d.prepare_vehicle_chase()
		await _change_view(View.FIRST_PERSON if want_first else View.CHASE, _scene_3d.target_entity_id)


func _toggle_camera_mode() -> void:
	if not _scene_available():
		return
	if not is_3d_view or map_orbit_mode:
		await _change_view(View.FIRST_PERSON, ego_entity_id)
	else:
		var want_first := _scene_3d.camera_mode != Scene3DView.CameraMode.FIRST_PERSON
		if not want_first:
			_scene_3d.prepare_vehicle_chase(Scene3DView.CHASE_MIN_DISTANCE)
		await _change_view(View.FIRST_PERSON if want_first else View.CHASE, _scene_3d.target_entity_id)


func _focus_vehicle_chase(id: int) -> void:
	if not _scene_available():
		_map_overlay.set_follow(id)
		return
	if id != ego_entity_id and not _scene_3d.has_entity(id):
		return
	_scene_3d.prepare_vehicle_chase()
	await _change_view(View.CHASE, id)


func _open_entity_view(id: int) -> void:
	if id == ego_entity_id or (id >= 0 and _scene_3d.has_entity(id)):
		await _change_view(View.FIRST_PERSON, id)


func _can_return_to_ego() -> bool:
	return _viewport_input_enabled() and not (snapshot_data.is_empty() or _launcher.visible or _preferences_dialog.visible or _loading_overlay.visible
		or _hud.editing() or _hud.contact_details_visible())


func _return_to_ego() -> void:
	if not _can_return_to_ego():
		return
	if not _scene_available():
		_map_overlay.set_follow(ego_entity_id)
		return
	_scene_3d.prepare_vehicle_chase()
	await _change_view(View.CHASE, ego_entity_id)


func _refresh_return_to_ego() -> void:
	var viewing_other := is_3d_view and not map_orbit_mode and not _scene_3d.is_ego_target()
	if viewing_other and not _scene_3d.has_entity(_scene_3d.target_entity_id):
		_return_to_ego()
		return
	var away := false
	if _map_overlay.map_active and _map_overlay.follow_id != ego_entity_id:
		var follow := _map_overlay.follow_id >= 0
		if map_orbit_mode:
			away = follow or _scene_3d.map_focus().distance_to(_scene_3d.ego_vehicle.global_position) > 30.0
		else:
			for entity: Dictionary in snapshot_data.get("entities", []):
				if int(entity["id"]) == ego_entity_id:
					var position: Dictionary = entity["pose"]["position"]
					away = follow or _tactical_2d.camera_center_core.distance_to(Vector2(position["x"], position["y"])) > 30.0
					break
	_map_overlay.set_return_visible(_viewport_input_enabled() and not snapshot_data.is_empty()
		and (viewing_other or map_orbit_mode or away))


func _change_view(next: View, target_id: int = -1) -> void:
	if _loading_overlay.visible or _launcher.visible or map_data.is_empty():
		return
	if next != View.DIGITAL_MAP and not _scene_available():
		return
	if next == View.DIGITAL_MAP and is_manual_ego and not _toggle_ego_mode():
		return
	var warm_up := next != View.DIGITAL_MAP and not is_3d_view and not snapshot_data.is_empty()
	var was_running := is_running
	if warm_up:
		is_running = false
		_scene_3d.ego_vehicle.set_simulation_paused(true)
		_set_loading(true, _strings.text("Preparing 3D view…", "正在准备 3D 视角…"))
		await get_tree().process_frame
		if _chrome.native_enabled and RenderingServer.is_render_loop_enabled() and get_window().mode != Window.MODE_MINIMIZED:
			await RenderingServer.frame_post_draw
	_apply_view_mode(next, is_3d_view and next != View.DIGITAL_MAP, target_id)
	if warm_up:
		_render_views(FIXED_DT, 1.0)
		await get_tree().process_frame
		if _chrome.native_enabled and RenderingServer.is_render_loop_enabled() and get_window().mode != Window.MODE_MINIMIZED:
			await RenderingServer.frame_post_draw
		is_running = was_running and not _simulation_halted()
		_scene_3d.ego_vehicle.set_simulation_paused(not is_running)
		_set_loading(false)
		_refresh_labels()


func _set_driver_view(enabled: bool) -> void:
	await _change_view(View.FIRST_PERSON if enabled else View.CHASE, ego_entity_id)


func _apply_view_mode(next: View, animate_camera: bool, target_id: int) -> void:
	_view = next
	_end_free_look()
	_scene_3d.reset_free_look()
	_update_titlebar()
	_reset_map_gesture()
	_map_overlay.dismiss_cards()
	_map_overlay.set_map_active(not is_3d_view or map_orbit_mode)
	_viewport_display.mouse_filter = Control.MOUSE_FILTER_STOP if map_orbit_mode else Control.MOUSE_FILTER_IGNORE
	if not _map_overlay.map_active:
		_map_overlay.set_follow(-1)
	var next_mode := Scene3DView.CameraMode.FREE_MAP
	if next == View.FIRST_PERSON:
		next_mode = Scene3DView.CameraMode.FIRST_PERSON
	elif next == View.CHASE:
		next_mode = Scene3DView.CameraMode.CHASE
	var resolved_id := target_id if target_id >= 0 else (_scene_3d.target_entity_id if _scene_3d.target_entity_id >= 0 else ego_entity_id)
	_scene_3d.set_camera_mode(next_mode, resolved_id, animate_camera)
	_update_driver_projection()
	_refresh_cockpit_interaction()
	_refresh_labels()
	_refresh_map_overlay()


func _map_workspace_available() -> bool:
	return (not is_3d_view or map_orbit_mode) and _map_input_available()


func _map_input_available() -> bool:
	return _viewport_input_enabled() and not (
		_loading_overlay.visible or _launcher.visible or _preferences_dialog.visible or _command_palette.visible or _hud.editing()
		or _hud.contact_details_visible() or _chrome.menu_open())


func _preferred_initial_map_focus_core() -> Vector3:
	for entity: Dictionary in snapshot_data.get("entities", []):
		if String(entity.get("kind", "")) == "EgoVehicle":
			var p: Dictionary = entity.get("pose", {}).get("position", {})
			if p.has("x") and p.has("y"):
				return Vector3(float(p["x"]), float(p["y"]), float(p.get("z", 0.0)))
	for entity: Dictionary in snapshot_data.get("entities", []):
		if String(entity.get("kind", "")) in ["BackgroundVehicle", "Cyclist", "Pedestrian"]:
			var p: Dictionary = entity.get("pose", {}).get("position", {})
			if p.has("x") and p.has("y"):
				return Vector3(float(p["x"]), float(p["y"]), float(p.get("z", 0.0)))
	var center := _tactical_2d.camera_center_core
	return Vector3(center.x, center.y, 0.0)


func _reset_map_context() -> void:
	_inspector.hide()
	_map_overlay.dismiss_cards()
	_map_overlay.set_follow(-1)
	var focus := _preferred_initial_map_focus_core()
	_scene_3d.reset_map_orbit(bridge.core_pos_to_godot(focus.x, focus.y, focus.z))


func _refresh_map_overlay() -> void:
	if not _map_overlay.map_active:
		return
	var yaw := _scene_3d.map_yaw() if map_orbit_mode else _tactical_2d.camera_yaw
	_map_overlay.set_compass_state(yaw, 14.0)
	if map_orbit_mode and _scene_3d.map_2d_blend() < 0.999:
		_map_overlay.sync_projection(snapshot_data, _scene_3d.map_semantic_tier(),
			_scene_3d.project_map_junction.bind(bridge), _scene_3d.project_map_entity)
	else:
		var tier := MapViewOverlay.semantic_tier(_tactical_2d.pixels_per_meter)
		_map_overlay.sync_projection(snapshot_data, tier, _tactical_2d.project_junction, _tactical_2d.project_entity,
			_tactical_2d.contains_entity)


func _reset_map_north() -> void:
	if map_orbit_mode:
		_scene_3d.reset_map_north()
	else:
		_tactical_2d.reset_north()


func _pick_map(pointer: Vector2, activate: bool = false) -> void:
	if _map_workspace_available():
		_map_overlay.pick(pointer, activate)


func _focus_map_junction(junction: Dictionary) -> void:
	_map_overlay.set_follow(-1)
	if map_orbit_mode:
		var z := float(junction.get("z", 0.0)) + 0.8
		_scene_3d.focus_map_junction(bridge.core_pos_to_godot(junction["x"], junction["y"], z), int(junction["junction_id"]))
	else:
		_tactical_2d.focus_junction(junction)


func _set_map_follow(id: int) -> void:
	_tactical_2d.cancel_focus()
	_scene_3d.set_map_follow_id(id)


func _follow_flat_entity(delta: float) -> void:
	if is_3d_view or _map_overlay.follow_id < 0:
		return
	for entity: Dictionary in snapshot_data.get("entities", []):
		if int(entity["id"]) == _map_overlay.follow_id:
			var bounds := _tactical_2d.project_entity(entity)
			var target := _tactical_2d.screen_to_core(bounds.get_center())
			_tactical_2d.camera_center_core = _tactical_2d.camera_center_core.lerp(target, 1.0 - exp(-10.0 * delta))
			return
	_map_overlay.set_follow(-1)


func _reset_map_gesture() -> void:
	_map_gesture.reset()
	_chase_lmb_press = Vector2.INF
	if _tactical_2d != null:
		_tactical_2d.reset_gestures()


func _on_map_gui_input(event: InputEvent) -> void:
	if not map_orbit_mode or not _map_workspace_available():
		_reset_map_gesture()
		return
	if event is InputEventMouseMotion:
		_map_overlay.set_pointer(event.position)
	var action := _map_gesture.feed(event)
	match action:
		MapGesture.Action.ZOOM:
			_scene_3d.zoom_map(_map_gesture.zoom_steps)
		MapGesture.Action.PICK:
			_pick_map(event.position, _map_gesture.double_click)
		MapGesture.Action.ROTATE:
			_scene_3d.rotate_map(_map_gesture.motion)
		MapGesture.Action.BEGIN_PAN, MapGesture.Action.PAN:
			if action == MapGesture.Action.BEGIN_PAN:
				_map_overlay.set_follow(-1)
				_scene_3d.begin_map_pan()
			_scene_3d.pan_map(_map_gesture.motion)
	_viewport_display.accept_event()


func _toggle_running() -> void:
	if map_data.is_empty() or _simulation_halted() or _loading_overlay.visible:
		return
	is_running = not is_running
	if _scene_3d != null and _scene_3d.ego_vehicle != null:
		_scene_3d.ego_vehicle.set_simulation_paused(not is_running)
	_refresh_labels()


func _do_single_step() -> void:
	if map_data.is_empty() or _simulation_halted() or _loading_overlay.visible:
		return
	is_running = false
	_session.remember()
	if _advance_core_step():
		_session.remember()
		_render_views(FIXED_DT, 1.0, true)
	_refresh_labels()


func _do_reset() -> void:
	if map_data.is_empty() or _loading_overlay.visible or _debug_events_busy:
		return
	if bridge.reset():
		_critical_sync_fault = ""
		_hud.reset_contacts()
		_scene_3d.clear_entities()
		_driver.reset(_scene_3d.ego_vehicle)
		is_running = true
		_step_accum = 0.0
		_reset_debug_events()
		_sync_environment_preset()
		_pull_snapshot(true)
		await _register_debug_presets(_debug_resolution)
		_send_traffic_params(true)
		_send_traffic_heterogeneity()
		_send_signal_controller()
		_render_views(0.0, 1.0)
		_push_sim_event("Scenario reset", "info")
	_sync_error_banner()
	_refresh_labels()


func _push_sim_event(text: String, level: String = "info") -> void:
	if _hud != null:
		_hud.push_event(text, level)


func _can_switch_driver() -> bool:
	return not _simulation_halted() and not _session_suspended() and _driver.can_switch(
		_session, _scene_3d.ego_vehicle, ego_entity_id, not is_3d_view or _flat_2d_only())


func _shift_ego_gear(direction: int) -> void:
	if ego_entity_id < 0 or _simulation_halted() or _loading_overlay.visible:
		return
	if not is_manual_ego:
		_push_sim_event(_strings.text("Switch to Jolt to change gear", "切换至 Jolt 手动驾驶后可换挡"))
		return
	var vehicle := _scene_3d.ego_vehicle
	if vehicle.locked_by_contact:
		return
	if not vehicle.shift_gear(direction):
		_push_sim_event(_strings.text("Slow below 1.0 m/s to select P or R", "低于 1.0 米/秒后可挂入 P 或 R 挡"), "alert")
	_hud.update_windshield_hud()


func _toggle_ego_mode(driver_takeover := false) -> bool:
	if not _can_switch_driver():
		return false
	var error := _driver.toggle(_session, _scene_3d, ego_entity_id, not is_running)
	if not error.is_empty():
		_notice_label.text = error
		_notice_banner.show()
		_sync_error_banner()
		return false
	if not is_manual_ego:
		_pull_snapshot(true)
	if _driving_audio != null and is_manual_ego:
		_driving_audio.play_cue(false)
	if driver_takeover:
		_push_sim_event(_strings.text("Driver takeover (Jolt Manual)", "驾驶员已接管（Jolt 手动）"), "alert")
	else:
		_push_sim_event(_strings.text("Control: Jolt Manual", "驾驶控制：Jolt 手动") if is_manual_ego else _strings.text("Control: Auto Cruise", "驾驶控制：自动巡航"))
	_refresh_labels()
	return true


func _do_clear_contact() -> void:
	if map_data.is_empty() or _simulation_halted():
		return
	var contacts: Array = snapshot_data.get("active_contacts", [])
	for c in contacts:
		bridge.clear_contact(int(c["first"]))
	if not contacts.is_empty():
		_hud.hide_contact_details()
		_push_sim_event("Contact cleared — vehicle unlocked", "info")
	_pull_snapshot(true)
	_render_views(0.0, 1.0)
	_sync_error_banner()
	_refresh_labels()


func _sync_environment_preset(animate: bool = false) -> void:
	_apply_environment_controls(true, animate)
	if map_data.is_empty() or not _critical_sync_fault.is_empty() or bridge.is_remote():
		return
	if not bridge.has_method("set_environment_params") and bridge.has_method("set_environment_preset"):
		var weather := WEATHER_PRESETS[_panels.weather_index()]
		if weather == "Sandstorm":
			weather = "Fog"
		if not bool(bridge.call("set_environment_preset", weather, SUN_PRESETS[_panels.sun_index()])):
			_notice_label.text = "Environment preset failed: " + bridge.last_error()
			_notice_banner.show()
	_pull_snapshot(true)


func _apply_environment_controls(send_to_core: bool, animate: bool = false) -> void:
	_debug_fog = false
	var environment: Dictionary = _client_config.values["environment"]
	_scene_3d.set_environment_controls(environment, animate)
	if not send_to_core or map_data.is_empty() or not _critical_sync_fault.is_empty() or bridge.is_remote() or not bridge.has_method("set_environment_params"):
		_using_core_environment_params = false
		return
	var weather: String = environment["weather_preset"]
	var client_dust := weather == "Sandstorm" and not _core_sandstorm_supported
	var applied := _send_environment_params(environment, "Fog" if client_dust else weather)
	if not applied and weather == "Sandstorm" and not client_dust and 'unknown value "Sandstorm"' in bridge.last_error():
		_core_sandstorm_supported = false
		client_dust = true
		applied = _send_environment_params(environment, "Fog")
	_using_core_environment_params = applied and not client_dust
	if applied:
		_inspector.configuration_changed(int(snapshot_data.get("tick", -1)))
	else:
		_notice_label.text = "Environment update failed: " + bridge.last_error()
		_notice_banner.show()


func _send_environment_params(environment: Dictionary, weather: String) -> bool:
	var intensity: float = environment["precip_intensity"]
	var azimuth: float = [-68.0, 35.0, 118.0, 138.0, 160.0][_panels.sun_index()]
	return bool(bridge.call("set_environment_params",
		float(environment["sun_elevation_deg"]), azimuth, weather,
		intensity if weather in ["Rain", "Snow", "Sandstorm"] else 0.0,
		float(environment["fog_visibility_m"]), float(environment["cloud_cover"]),
		intensity if weather == "Rain" else 0.0, intensity if weather == "Snow" else 0.0))


func _toggle_source() -> void:
	if not _critical_sync_fault.is_empty() or _loading_overlay.visible:
		return
	if bridge.is_remote():
		_start_saved_local()
	else:
		_open_startup_launcher()
		if _launcher.visible:
			_launcher.focus_remote()


func _send_signal_controller(during_load: bool = false) -> void:
	if map_data.is_empty() or _simulation_halted() or (_loading_overlay.visible and not during_load):
		return
	if bridge.has_method("set_signal_controller"):
		var wire := JSON.stringify(_client_config.values["signal_controller"])
		_finish_signal_command(bool(bridge.call("set_signal_controller", wire)))


func _set_junction_signal(id: int, timing: Dictionary, mode: String) -> void:
	if not _can_edit_junction() or not bridge.has_method("set_junction_signal"):
		return
	_finish_signal_command(bool(bridge.call("set_junction_signal", id, JSON.stringify(timing), mode)))


func _advance_junction_signal(id: int) -> void:
	if not _can_edit_junction() or not bridge.has_method("advance_junction_signal_phase"):
		return
	_finish_signal_command(bool(bridge.call("advance_junction_signal_phase", id)))


func _can_edit_junction() -> bool:
	return _map_workspace_available() and not _simulation_halted()


func _finish_signal_command(success: bool) -> void:
	if not success:
		_notice_label.text = _strings.text("Signal update failed: ", "信号更新失败：") + bridge.last_error()
		_notice_banner.show()
	if _pull_snapshot(true):
		# Update signal widgets immediately, including while the simulation is paused.
		_tactical_2d.set_snapshot_data(snapshot_data, _session.previous, 1.0, _session.previous_by_id)
		_scene_3d.sync_signals(bridge, snapshot_data)
		_refresh_map_overlay()


func _on_pedestrian_clicked(entity_id: int, target_core: Vector2) -> void:
	if _simulation_halted():
		return
	if not bridge.trigger_pedestrian_jaywalk(entity_id, target_core.x, target_core.y, 2.2):
		is_running = false
		_sync_error_banner()
		return
	_pull_snapshot(true)
	_render_views(0.0, 1.0)


func _sync_error_banner() -> void:
	var critical := not _critical_sync_fault.is_empty()
	var halted := _simulation_halted()
	_refresh_toolbar_availability()
	_chrome.set_command_disabled("sim.run", halted)
	_chrome.set_command_disabled("sim.step", halted)
	_error_banner.visible = halted
	if not halted:
		return
	_error_banner.theme_type_variation = &"CriticalCard" if critical else &"DangerCard"
	_error_label.theme_type_variation = &"" if critical else &"DangerLabel"
	if critical:
		_error_label.add_theme_color_override("font_color", Color.WHITE)
	else:
		_error_label.remove_theme_color_override("font_color")
	_error_label.text = "[CRITICAL] " + _critical_sync_fault if critical else "HALTED: " + bridge.last_error()


func _refresh_client_language() -> void:
	_strings.language = _command_palette.display_language
	_strings.refresh()
	_chrome.refresh_language()
	_launcher.set_language(_strings.language)
	_hud.refresh_language()
	_panels.refresh_language()
	_map_overlay.refresh_language()
	_inspector.refresh_language()
	_refresh_labels()


func _apply_theme() -> void:
	var mode: String = _client_config.values["ui"]["theme"]
	if mode != _theme_mode:
		_theme_mode = mode
		theme = ClientTheme.build(mode)
		_chrome.refresh_theme()
	_launcher.theme = theme
	_loading_overlay.color = Color(get_theme_color("surface", "Movara"), 0.76)
	if _preferences_dialog != null:
		_preferences_dialog.refresh_theme()


func _apply_client_settings() -> void:
	_apply_theme()
	_command_palette.display_language = _client_config.values["ui"]["language"]
	_strings.language = _command_palette.display_language
	_hud.apply_layout()
	var cockpit: Dictionary = _client_config.values["cockpit"]
	if _should_defer_ego_visual():
		_scene_3d.ego_vehicle.ego_model = String(cockpit["ego_model"])
		_hud.bind_model_calibration(_panels.model_calibration())
		_panels.select_model(_scene_3d.ego_vehicle.ego_model)
		_panels.refresh_controls()
	else:
		await _select_ego_model(String(cockpit["ego_model"]), false)
	_scene_3d.ego_vehicle.set_headlight_mode(cockpit["headlight_mode"])
	_scene_3d.ego_vehicle.apply_cluster_settings(cockpit["cluster"])
	_scene_3d.ego_vehicle.set_steering_wheel_hidden(cockpit["hide_steering_wheel"])
	_apply_audio_settings()
	_panels.apply_preferences()
	_chrome.set_command_checked("preferences.flat_2d_mode", _flat_2d_only())
	_refresh_titlebar_preferences()
	_update_driver_projection()
	_apply_graphics_settings()
	_apply_map_layers()
	_refresh_cockpit_interaction()
	_apply_environment_controls(not map_data.is_empty())
	_refresh_client_language()
	_launcher.apply_preferences(_client_config.values["connection"], _flat_2d_only())
	_send_traffic_params(true)
	_send_traffic_heterogeneity()
	_send_signal_controller()


func _apply_audio_settings() -> void:
	var audio: Dictionary = _client_config.values["audio"]
	if _driving_audio != null:
		_driving_audio.configure(audio["enabled"], audio["master_volume"])
	_chrome.set_command_checked("preferences.mute_audio", not bool(audio["enabled"]))


func _on_window_changed() -> void:
	_chrome.save_window_geometry(_client_config.values["window"])
	_schedule_settings_save()


func _save_client_settings() -> void:
	if not _chrome.native_enabled or not _settings_ready:
		return
	var error := _client_config.save_settings()
	if error != OK:
		_report_settings_error("Could not save client settings", error)


func _toggle_cockpit_option(key: String) -> void:
	if _in_driver_view():
		_panels.toggle_cockpit_option(key)


func _on_cockpit_option_changed(key: String) -> void:
	if key == "hide_steering_wheel":
		_scene_3d.ego_vehicle.set_steering_wheel_hidden(_client_config.values["cockpit"][key])
	_refresh_cockpit_interaction()


func _toggle_overlay(key: String) -> void:
	if _in_driver_view() and _client_config.values["cockpit"]["immersive_driving"]:
		_panels.toggle_cockpit_option(key)
	else:
		var ui: Dictionary = _client_config.values["ui"]
		ui[key] = not bool(ui[key])
		_refresh_cockpit_interaction()
		_schedule_settings_save()


func _refresh_cockpit_interaction() -> void:
	var driving := _in_driver_view()
	_panels.refresh_view(is_3d_view, driving)
	_hud.refresh_view(driving)
	_refresh_toolbar_availability()
	var cockpit: Dictionary = _client_config.values["cockpit"]
	var keys := {"cockpit.steering_wheel": "hide_steering_wheel", "cockpit.side_mirrors": "virtual_side_mirrors", "view.windshield_hud": "windshield_hud"}
	for id: String in keys:
		_chrome.set_command_disabled(id, not driving)
		_chrome.set_command_checked(id, cockpit[keys[id]])
	_chrome.set_command_checked("view.telemetry", _hud.telemetry_visible())
	_chrome.set_command_checked("view.key_hints", _hud.key_hints_visible())


func _on_editor_camera_changed() -> void:
	_scene_3d.ego_vehicle.apply_cluster_settings(_client_config.values["cockpit"]["cluster"])
	_hud.apply_calibration()
	_update_driver_projection()
	_hud.refresh_physical_mirror_markers()
	_panels.refresh_controls()
	_schedule_settings_save()


func _reset_cockpit_calibration() -> void:
	_client_config.reset_model_calibration(_scene_3d.ego_vehicle.ego_model)
	_hud.bind_model_calibration(_panels.model_calibration())
	_panels.refresh_controls()
	_schedule_settings_save()


func _set_hud_layout_editing(enabled: bool) -> void:
	if _hud == null or enabled == _hud.editing():
		return
	if enabled:
		_panels.hide_dropdowns()
	_hud.set_editing(enabled)
	_refresh_toolbar_availability()


func _on_environment_changed(preset: bool) -> void:
	if preset:
		_sync_environment_preset(true)
	else:
		_apply_environment_controls(true)


func _update_titlebar_height() -> void:
	var height := _chrome.get_combined_minimum_size().y
	_titlebar_space.custom_minimum_size.y = height
	_chrome.set_titlebar_height(height)


func _update_titlebar() -> void:
	var ui: Dictionary = _client_config.values["ui"]
	var auto_hide: bool = _ui_interaction_mode >= UiInteractionMode.MENU_AND_TOOLBAR and (ui["auto_hide_titlebar"] or (is_3d_view and ui["auto_hide_titlebar_in_3d"]))
	_titlebar_space.visible = not auto_hide
	_chrome.update_auto_hide(auto_hide, _panels.has_open_dropdown())


func _toggle_titlebar_option(key: String) -> void:
	var ui: Dictionary = _client_config.values["ui"]
	ui[key] = not ui[key]
	_refresh_titlebar_preferences()
	_schedule_settings_save()


func _refresh_titlebar_preferences() -> void:
	for key in ["auto_hide_titlebar", "auto_hide_titlebar_in_3d"]:
		_chrome.set_command_checked("preferences." + key, _client_config.values["ui"][key])
	_update_titlebar()


func _can_free_look() -> bool:
	return _viewport_input_enabled() and is_3d_view and not map_orbit_mode and not snapshot_data.is_empty() and not (
		_hud.editing() or _hud.contact_details_visible() or _command_palette.visible or _preferences_dialog.visible
		or _launcher.visible or _loading_overlay.visible or _chrome.menu_open())


func _end_free_look() -> void:
	if _free_look_dragging:
		_free_look_dragging = false
		_scene_3d.set_free_look_dragging(false)
		Input.mouse_mode = Input.MOUSE_MODE_VISIBLE


func _unhandled_input(event: InputEvent) -> void:
	if not _viewport_input_enabled():
		get_viewport().set_input_as_handled()
		return
	var in_vehicle_3d := is_3d_view and not map_orbit_mode and not snapshot_data.is_empty() and not (
		_hud.editing() or _hud.contact_details_visible() or _command_palette.visible or _preferences_dialog.visible
		or _launcher.visible or _loading_overlay.visible or _chrome.menu_open())
	if event is InputEventMouseButton and event.pressed and event.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
		if in_vehicle_3d:
			var direction := 1.0 if event.button_index == MOUSE_BUTTON_WHEEL_UP else -1.0
			var steps: float = direction * (float(event.factor) if float(event.factor) > 0.0 else 1.0)
			var res := _scene_3d.scroll_vehicle_camera(steps)
			get_viewport().set_input_as_handled()
			match String(res.get("action", "none")):
				"enter_first_person":
					await _change_view(View.FIRST_PERSON, _scene_3d.target_entity_id)
				"exit_chase":
					await _change_view(View.CHASE, _scene_3d.target_entity_id)
				"enter_free_map":
					_scene_3d.prepare_map_from_target(_scene_3d.target_entity_id, true)
					_scene_3d.zoom_map(float(res.get("map_steps", 0.0)))
					await _change_view(View.SCENE_OVERVIEW)
			return
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
		if event.pressed and in_vehicle_3d and _scene_3d.is_chase():
			_chase_lmb_press = event.position
			get_viewport().set_input_as_handled()
			return
		if not event.pressed and _chase_lmb_press.is_finite():
			_chase_lmb_press = Vector2.INF
	if event is InputEventMouseMotion and _chase_lmb_press.is_finite():
		if not in_vehicle_3d or not _scene_3d.is_chase():
			_chase_lmb_press = Vector2.INF
		elif event.position.distance_squared_to(_chase_lmb_press) >= MapGesture.DRAG_DISTANCE_SQUARED:
			_chase_lmb_press = Vector2.INF
			_scene_3d.prepare_map_from_target(_scene_3d.target_entity_id, false)
			_change_view(View.SCENE_OVERVIEW)
			_map_gesture.begin_pan(event.position)
			_scene_3d.begin_map_pan()
			_scene_3d.pan_map(event.relative)
			get_viewport().set_input_as_handled()
			return
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_RIGHT and event.pressed and _can_free_look():
		_free_look_dragging = true
		_scene_3d.set_free_look_dragging(true)
		Input.mouse_mode = Input.MOUSE_MODE_CAPTURED
		get_viewport().set_input_as_handled()


func _input(event: InputEvent) -> void:
	if _ui_interaction_mode == UiInteractionMode.LOCKED_ALL:
		if _editor == null and event is InputEventKey and not (_launcher.visible and not _launcher.is_pending()):
			get_viewport().set_input_as_handled()
		return
	if event is InputEventKey and event.pressed and not event.echo and event.keycode == KEY_HOME:
		if _map_overlay != null and not _command_palette.visible and _can_return_to_ego() and not event.ctrl_pressed and not event.alt_pressed and not event.meta_pressed:
			_command_palette.execute_shortcut(KEY_HOME)
			get_viewport().set_input_as_handled()
			return
	if _free_look_dragging:
		if not _can_free_look():
			_end_free_look()
		elif event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_RIGHT and not event.pressed:
			_end_free_look()
			get_viewport().set_input_as_handled()
			return
		elif event is InputEventMouseMotion:
			_scene_3d.drag_free_look(event.screen_relative)
			get_viewport().set_input_as_handled()
			return
	if _preferences_dialog != null and _preferences_dialog.visible and event.is_action_pressed("ui_cancel"):
		_preferences_dialog.close_dialog()
		get_viewport().set_input_as_handled()
		return
	if _hud != null and _hud.editing() and event.is_action_pressed("ui_cancel"):
		_set_hud_layout_editing(false)
		get_viewport().set_input_as_handled()
		return
	if event is InputEventKey and event.pressed and not event.echo and event.ctrl_pressed and not event.alt_pressed:
		if (event.keycode == KEY_K and not event.shift_pressed) or (event.keycode == KEY_P and event.shift_pressed):
			_command_palette.execute_command("ui.commands")
			get_viewport().set_input_as_handled()
			return
	if event is InputEventKey and event.pressed and not event.echo and event.keycode in [KEY_ESCAPE, KEY_BRACKETLEFT, KEY_BRACKETRIGHT]:
		if (_map_overlay != null and not event.is_command_or_control_pressed() and not event.alt_pressed
				and _map_workspace_available() and _map_overlay.lane_card.handle_key(event.keycode)):
			get_viewport().set_input_as_handled()
			return
	if _panels != null and _panels.is_inside_tree() and _panels.handle_panel_input(event):
		get_viewport().set_input_as_handled()
		return
	if _running_draft() and event.is_action_pressed("ui_cancel") and not _command_palette.visible and not _chrome.menu_open():
		_return_to_draft()
		get_viewport().set_input_as_handled()


func get_ui_interaction_mode() -> UiInteractionMode:
	return _ui_interaction_mode


func set_ui_interaction_mode(mode: UiInteractionMode) -> void:
	_ui_interaction_mode = mode
	_chrome.set_ui_interaction_mode(mode)
	var locked := mode == UiInteractionMode.LOCKED_ALL
	_command_palette.execution_enabled = not locked
	if locked:
		_command_palette.close()
		if _preferences_dialog != null:
			_preferences_dialog.close_dialog()
	var viewport_enabled := _viewport_input_enabled()
	if not viewport_enabled:
		_set_hud_layout_editing(false)
	_viewport_3d.gui_disable_input = not viewport_enabled
	if not viewport_enabled:
		_map_overlay.set_return_visible(false)
	for control: Control in [_tactical_2d, _viewport_display, _map_overlay, _hud]:
		control.mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_ENABLED if viewport_enabled else Control.MOUSE_BEHAVIOR_DISABLED
		control.focus_behavior_recursive = Control.FOCUS_BEHAVIOR_ENABLED if viewport_enabled else Control.FOCUS_BEHAVIOR_DISABLED
	var launcher_interactive := _launcher.visible and not _launcher.is_pending()
	_launcher.mouse_behavior_recursive = Control.MOUSE_BEHAVIOR_ENABLED if launcher_interactive else Control.MOUSE_BEHAVIOR_DISABLED
	_launcher.focus_behavior_recursive = Control.FOCUS_BEHAVIOR_ENABLED if launcher_interactive else Control.FOCUS_BEHAVIOR_DISABLED
	_panels.set_panel_access(mode >= UiInteractionMode.MENU_AND_TOOLBAR)
	_refresh_toolbar_availability()
	_update_titlebar()


func _viewport_input_enabled() -> bool:
	return _ui_interaction_mode == UiInteractionMode.FULL_INTERACTIVE


func _refresh_toolbar_availability() -> void:
	if _launcher == null or _loading_overlay == null or not _panels.is_inside_tree():
		return
	if _free_look_dragging and not _can_free_look():
		_end_free_look()
	var toolbar_enabled := _ui_interaction_mode >= UiInteractionMode.MENU_AND_TOOLBAR
	var viewport_enabled := _viewport_input_enabled()
	if not viewport_enabled or _command_palette.visible or _preferences_dialog.visible or _hud.editing():
		_map_overlay.dismiss_cards()
		_reset_map_gesture()
	var ready := not map_data.is_empty()
	var trial := _running_draft()
	_chrome._return.visible = trial and viewport_enabled
	for id in ["file.editor", "file.launcher", BUILT_IN_MAP, "backend.toggle"]:
		var disabled: bool = trial or (id == "file.editor" and bridge.is_remote()) or (id == "backend.toggle" and not _critical_sync_fault.is_empty())
		_command_palette.set_command_disabled(id, disabled)
		_chrome.set_command_disabled(id, disabled)
	var halted := _simulation_halted()
	_chrome.refresh_toolbar(ready, is_3d_view, halted, not _can_switch_driver(), not _scene_available())
	var native := not bridge.is_remote() and bridge.has_method("get_native_inspection_json")
	_map_overlay.entity_card.driver_view_enabled = _scene_available()
	_map_overlay.entity_card.inspection_enabled = native and bridge.is_opendrive_mode() and _client_config.values.connection.last_traffic_model == "MovaraNative"
	if not _map_overlay.entity_card.inspection_enabled or not viewport_enabled:
		_inspector.hide()
	_panels.set_runtime_state(ready and toolbar_enabled, halted, not snapshot_data.get("active_contacts", []).is_empty(),
		bridge.is_opendrive_mode(), bridge.has_method("set_traffic_params") or bridge.has_method("set_traffic_model_params"),
		bridge.has_method("set_traffic_heterogeneity"), bridge.has_method("set_traffic_params"),
		not bridge.is_remote() and bridge.has_method("set_pedestrian_model"),
		native and bridge.has_method("set_native_config"))
	_panels.set_interactive(toolbar_enabled and not _hud.editing() and not _command_palette.visible and not _preferences_dialog.visible)
	_scene_3d.ego_vehicle.set_cockpit_rendering_allowed(toolbar_enabled and _in_driver_view() and not _launcher.visible and not _loading_overlay.visible)


func _refresh_labels() -> void:
	var critical := not _critical_sync_fault.is_empty()
	_refresh_toolbar_availability()
	_chrome.refresh_modes(is_running, is_3d_view, map_orbit_mode, is_manual_ego)
	_chrome.set_command_disabled("contact.clear", critical or snapshot_data.get("active_contacts", []).is_empty())
	_hud.update_status(snapshot_data, bridge, ego_entity_id, _simulation_halted(), is_3d_view, map_orbit_mode)


func _should_defer_ego_visual() -> bool:
	return _flat_2d_only() or map_data.is_empty() or (_launcher != null and _launcher.visible)


func _ensure_ego_visual_loaded() -> void:
	if _flat_2d_only():
		return
	await _launch_stage("Preparing ego cockpit…", "正在准备主车座舱…", 95.0, "ego")
	await _select_ego_model(String(_client_config.values["cockpit"]["ego_model"]), false)


func _select_ego_model(id: String, save: bool) -> void:
	var vehicle := _scene_3d.ego_vehicle
	var changed := id != vehicle.ego_model or vehicle._vehicle_rig.is_empty()
	if changed:
		vehicle.defer_visual = false
	var show_loading := changed and _chrome.native_enabled and vehicle.cockpit_models().has(id)
	var prepared := true
	if show_loading:
		_set_loading(true, _strings.text("Loading cockpit model…", "正在加载座舱车型…"))
		await get_tree().process_frame
		await get_tree().process_frame
		prepared = await vehicle.prepare_ego_model(id)
	var loaded := not changed or (prepared and vehicle.set_ego_model(id))
	if show_loading:
		_set_loading(false)
	if not loaded:
		_push_sim_event(_strings.text("Could not load vehicle model: ", "无法加载座舱车型：") + id, "warn")
	else:
		if changed:
			_hud.refresh_view(_in_driver_view())
		if save:
			_schedule_settings_save()
	_client_config.values["cockpit"]["ego_model"] = vehicle.ego_model
	_hud.bind_model_calibration(_panels.model_calibration())
	_panels.select_model(vehicle.ego_model)
	_panels.refresh_controls()


func _run_headless_verification() -> void:
	print("SLICE3_VERIFY_START")
	if not await _init_local():
		printerr("FAIL: init_local failed: ", _launch_error)
		get_tree().quit(1)
		return

	# 1. Verify 25 consecutive 2D <-> 3D switches in both running and paused states have diff == 0
	for i in range(25):
		if i % 2 == 0:
			var step_out := bridge.step()
			if step_out.is_empty():
				printerr("FAIL: step failed at switch ", i)
				get_tree().quit(1)
				return
		var before_json := bridge.get_snapshot_json()
		var expected_3d := not is_3d_view
		await _change_view(View.SCENE_OVERVIEW if expected_3d else View.DIGITAL_MAP)
		if is_3d_view != expected_3d:
			printerr("FAIL: view did not switch at iteration ", i)
			get_tree().quit(1)
			return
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
	for name_str in ["Town10HD_Opt", "ScenarioBasic", "TunnelAndBridge", "USCityBlockBidirectional"]:
		var folder := "assets/maps" if name_str == "Town10HD_Opt" else ".local/maps"
		var entry := ScenePackage.source(ScenePackage.project_root().path_join(folder).path_join(name_str))
		if not FileAccess.file_exists(entry.source) and folder == ".local/maps":
			print("SKIP: ", name_str)
			continue
		var package := ScenePackage.open(entry)
		if not package.ok or not bridge.load_opendrive_map(package.path, 16, FIXED_DT, DEFAULT_SEED):
			printerr("FAIL: map import: ", name_str, ": ", bridge.last_error() if package.ok else package.error)
			get_tree().quit(1)
			return
		var net: Dictionary = JSON.parse_string(bridge.get_opendrive_network_json())
		_tactical_2d.set_opendrive_network(net)
		_scene_3d.set_signal_network(bridge, net)
		var imported := await ScenePackage.load_visual(package, get_tree())
		var res := _scene_3d.mount_imported_scene(imported)
		if not bool(res.get("ok", false)):
			printerr("FAIL: scene import failed for ", name_str, ": ", res)
			get_tree().quit(1)
			return
		var colliders := int(res.get("collider_meshes", 0))
		if name_str == "Town10HD_Opt" and (res.signal_bulbs != 51 or net.name != name_str):
			printerr("FAIL: semantic scene lost its signal heads or network name")
			get_tree().quit(1)
			return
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
		print("PASS: %s (Movara scene, road_colliders=%d, flipped_fixed=%s, active_vehicles=%d)" % [
			name_str, colliders, str(res.get("flipped_fixed", false)), snapshot_data.get("entities", []).size()
		])
	print("OPENDRIVE_VERIFY_OK")
	get_tree().quit(0)
