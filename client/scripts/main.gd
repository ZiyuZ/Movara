extends Control

const LauncherOverlay := preload("res://scripts/launcher_overlay.gd")
const ClientConfig := preload("res://scripts/client_config.gd")
const CommandPalette := preload("res://scripts/command_palette.gd")
const SimEventFeed := preload("res://scripts/sim_event_feed.gd")
const HudLayoutEditor := preload("res://scripts/hud_layout_editor.gd")
const DrivingAudio := preload("res://scripts/driving_audio.gd")
const DropdownButton := preload("res://scripts/ui_dropdown_button.gd")
const MIRROR_LAYOUT_IDS := ["mirror_left", "mirror_right", "mirror_center"]

const FIXED_DT := 0.02
const DRIVER_TAKEOVER_HOLD := 0.15
const DEFAULT_SEED := 2026
const EGO_SYNC_DRIFT_LIMIT_M := 1.5
const WINDOW_RESIZE_MARGIN := 6.0
const BUILT_IN_MAP := "map.built_in_ring"
const TRAFFIC_DEFAULTS := ClientConfig.TRAFFIC_DEFAULTS
const TRAFFIC_FIELDS := ["time_headway_s", "min_gap_m", "max_accel", "comfort_decel"]
const TRAFFIC_MODELS := {
	"IdmStandard": ["IDM", "IDM"],
	"IdmCautious": ["IDM Cautious", "保守 IDM"],
	"IdmAggressive": ["IDM Aggressive", "激进 IDM"],
	"Krauss": ["Krauss (SUMO)", "Krauss (SUMO)"],
	"Gipps": ["Gipps (1981)", "Gipps (1981)"],
}
const LAUNCHER_TRAFFIC_MODELS := {
	"IdmStandard": ["IDM", "IDM"],
	"Krauss": ["Krauss (SUMO)", "Krauss (SUMO)"],
	"Gipps": ["Gipps (1981)", "Gipps (1981)"],
}

var bridge: MovaraBridge
var map_data: Dictionary = {}
var prev_snapshot_data: Dictionary = {}
var snapshot_data: Dictionary = {}
var ego_entity_id: int = -1

var is_running: bool = true
var is_3d_view: bool = false
var is_driver_cam: bool = false
var is_manual_ego: bool = false
var _brake_hold := 0.0
var _steering_hold := 0.0
var _driving_audio: DrivingAudio
var _headlight_button: Button
var _step_accum: float = 0.0
var _critical_sync_fault: String = ""

var _tactical_2d: Tactical2DView
var _viewport_3d: SubViewport
var _viewport_display: TextureRect
var _scene_3d: Scene3DView

var _command_palette: CommandPalette
var _launcher: LauncherOverlay
var _active_remote_address := ""
var _quit_pending := false
var _hide_wheel_toggle: CheckButton
var _side_mirrors_toggle: CheckButton
var _windshield_hud_toggle: CheckButton
var _windshield_hud: Control
var _hud_content: VBoxContainer
var _hud_layout_editor: HudLayoutEditor
var _hud_speed: Label
var _hud_status: Label
var _hud_left_indicator: Label
var _hud_right_indicator: Label
var _mirror_panels: Array[PanelContainer] = []
var _calibration_toggle: Button
var _calibration_scroll: ScrollContainer
var _client_config := ClientConfig.new()
var _settings_timer: Timer
var _settings_ready := false
var _settings_load_error: Error
var _using_core_environment_params := false
var _core_sandstorm_supported := true
var _sliders: Dictionary = {}
var _slider_labels: Dictionary = {}
var _menu_items: Dictionary = {}
var _localized_controls: Dictionary = {}
var _localized_tooltips: Dictionary = {}
var _file_menu: PopupMenu
var _window_icons: Dictionary[String, Texture2D] = {}
var _toolbar_icons: Dictionary[String, Texture2D] = {}
var _window_chrome: bool
var _btn_maximize: Button
var _windowed_rect: Rect2i
var _resize_handles: Array[Control] = []

var _btn_view: Button
var _btn_play: Button
var _btn_mode: Button
const SUN_PRESETS: Array[String] = ["Morning", "Noon", "Golden", "Dusk", "Night"]
const WEATHER_PRESETS: Array[String] = ClientConfig.WEATHER_PRESETS

var _sun_index: int = 1
var _weather_index: int = 0
var _active_contact_keys: Dictionary = {}
var _contact_overlay: CenterContainer
var _contact_details: Label
var _contact_clear_btn: Button
var _detail_contact_key: String
var _btn_env: DropdownButton
var _env_panel: PanelContainer
var _cockpit_panel: PanelContainer
var _traffic_panel: PanelContainer
var _btn_cockpit: DropdownButton
var _btn_traffic: DropdownButton
var _ego_model_picker: OptionButton
var _cockpit_controls: Array[Control] = []
var _driver_view_toggle: CheckButton
var _immersive_toggle: CheckButton
var _hint_toggle: CheckButton
var _bubble_toggle: CheckButton
var _traffic_status: Label
var _traffic_keep_clear: CheckButton
var _traffic_family_buttons: Dictionary = {}
var _hint_panel: PanelContainer
var _env_summary: Label
var _sun_buttons: Array[Button] = []
var _weather_buttons: Array[Button] = []
var _contact_border: Panel
var _event_feed: SimEventFeed
var _available_maps: Array[Dictionary] = []
var _status_label: Label
var _telemetry_panel: PanelContainer
var _telemetry_toggle: CheckButton
var _telemetry_fps: int = -1
var _top_bar: PanelContainer
var _search_slot: Control
var _command_search_button: Button
var _hint_label: Label
var _error_banner: PanelContainer
var _error_label: Label
var _error_style: StyleBoxFlat
var _critical_error_style: StyleBoxFlat
var _notice_banner: PanelContainer
var _notice_label: Label
var _loading_overlay: ColorRect
var _loading_label: Label
var _loading_bar: ProgressBar


func _ready() -> void:
	_window_chrome = DisplayServer.get_name() != "headless"
	_settings_load_error = _client_config.load_settings()
	_settings_ready = _settings_load_error in [OK, ERR_FILE_NOT_FOUND]
	if _window_chrome:
		DisplayServer.window_set_min_size(Vector2i(1120, 680))
		DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_BORDERLESS, true)
		var window: Dictionary = _client_config.values["window"]
		DisplayServer.window_set_size(Vector2i(int(window["width"]), int(window["height"])))
		get_tree().auto_accept_quit = false
		get_window().close_requested.connect(_quit_client)
	bridge = MovaraBridge.new()
	_command_palette = CommandPalette.new()
	_register_commands()
	_load_client_icons()
	_build_ui()
	add_child(_command_palette)
	if _window_chrome:
		_driving_audio = DrivingAudio.new()
		add_child(_driving_audio)
	_settings_timer = Timer.new()
	_settings_timer.one_shot = true
	_settings_timer.wait_time = 0.45
	_settings_timer.timeout.connect(_save_client_settings)
	add_child(_settings_timer)
	_apply_client_settings()
	if _window_chrome:
		if _settings_load_error == ERR_FILE_NOT_FOUND:
			_save_client_settings()
		elif _settings_load_error != OK:
			_report_settings_error("Could not read client settings", _settings_load_error)
		if _client_config.values["window"]["maximized"]:
			_toggle_window_maximized.call_deferred()
		resized.connect(_schedule_settings_save)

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
		var error := _connect_remote(remote_addr)
		if not error.is_empty():
			_show_remote_error(error)
	elif _window_chrome and _client_config.values["connection"]["show_launcher"]:
		is_running = false
		_open_startup_launcher()
	else:
		_start_saved_local()


func _build_ui() -> void:
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	theme = _build_light_theme()
	var root_vbox := VBoxContainer.new()
	root_vbox.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	root_vbox.add_theme_constant_override("separation", 0)
	add_child(root_vbox)

	# Top light control bar (always on top)
	var top_bar := PanelContainer.new()
	_top_bar = top_bar
	top_bar.z_index = 10
	var bar_style := StyleBoxFlat.new()
	bar_style.bg_color = Color(0.973, 0.980, 0.988, 1.0)
	bar_style.border_width_bottom = 1
	bar_style.border_color = Color(0.80, 0.84, 0.89, 1.0)
	bar_style.content_margin_left = 12
	bar_style.content_margin_right = 12
	bar_style.content_margin_top = 8
	bar_style.content_margin_bottom = 8
	top_bar.add_theme_stylebox_override("panel", bar_style)
	root_vbox.add_child(top_bar)

	var hbox := HBoxContainer.new()
	hbox.add_theme_constant_override("separation", 6)
	top_bar.add_child(hbox)
	if _window_chrome:
		hbox.mouse_filter = Control.MOUSE_FILTER_PASS
		top_bar.gui_input.connect(_on_titlebar_input)

	var brand_bytes := FileAccess.get_file_as_bytes("res://assets/icons/movara.svg")
	if not brand_bytes.is_empty():
		if DisplayServer.get_name() != "headless":
			var win_img := Image.new()
			if win_img.load_svg_from_buffer(brand_bytes, 128.0 / 1254.0) == OK:
				DisplayServer.set_icon(win_img)
		var bar_img := Image.new()
		if bar_img.load_svg_from_buffer(brand_bytes, 44.0 / 1254.0) == OK:
			var brand_icon := TextureRect.new()
			brand_icon.texture = ImageTexture.create_from_image(bar_img)
			brand_icon.custom_minimum_size = Vector2(22, 22)
			brand_icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
			brand_icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
			brand_icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
			brand_icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
			hbox.add_child(brand_icon)
	var brand := Label.new()
	brand.text = "MOVARA"
	brand.mouse_filter = Control.MOUSE_FILTER_IGNORE
	brand.add_theme_color_override("font_color", Color(0.059, 0.463, 0.431, 1.0))
	brand.add_theme_font_size_override("font_size", 15)
	hbox.add_child(brand)

	_populate_maps()
	_build_titlebar_menus(hbox)
	_search_slot = Control.new()
	_search_slot.mouse_filter = Control.MOUSE_FILTER_PASS
	_search_slot.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_search_slot.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_search_slot.custom_minimum_size.x = 36
	hbox.add_child(_search_slot)
	_command_search_button = _make_button("Search commands…   Ctrl+K", _command_palette.execute_command.bind("ui.commands"),
		"Command Palette (Ctrl+K or Ctrl+Shift+P)")
	_command_search_button.theme_type_variation = &"ToolbarButton"
	_command_search_button.icon = _toolbar_icons.get("search")
	_search_slot.add_child(_command_search_button)

	_btn_play = _make_button("Pause", _command_palette.execute_command.bind("sim.run"), "Run / Pause (Space)")
	_btn_view = _make_button("2D", _command_palette.execute_command.bind("view.toggle"), "Switch 2D / 3D (Tab)")
	_btn_view.icon = _toolbar_icons.get("layers")
	_btn_mode = _make_button("Auto", _command_palette.execute_command.bind("control.toggle"), "Switch Auto / Jolt (M)")
	_btn_mode.icon = _toolbar_icons.get("car")
	_btn_env = _make_toolbar_dropdown("Env", "环境", "sun", "environment.controls")
	_localize_tooltip(_btn_env, "Environment and cockpit controls", "环境与座舱控制")
	_localize_tooltip(_btn_play, "Run / Pause (Space)", "运行 / 暂停（空格）")
	_localize_tooltip(_btn_view, "Switch 2D / 3D (Tab)", "切换二维 / 三维（Tab）")
	_localize_tooltip(_btn_mode, "Switch Auto / Jolt (M)", "切换自动 / 手动（M）")
	_localize_tooltip(_command_search_button, "Command Palette (Ctrl+K or Ctrl+Shift+P)", "命令面板（Ctrl+K 或 Ctrl+Shift+P）")
	_btn_cockpit = _make_toolbar_dropdown("Cockpit", "座舱", "eye", "cockpit.controls")
	_btn_traffic = _make_toolbar_dropdown("Traffic", "交通流", "sliders-horizontal", "traffic.controls")
	var toolbar_buttons := [_btn_play, _btn_view, _btn_mode, _btn_env, _btn_cockpit, _btn_traffic]
	var toolbar_widths := [80, 56, 72, 0, 0, 0]
	for index in toolbar_buttons.size():
		var button: Button = toolbar_buttons[index]
		button.theme_type_variation = &"ToolbarButton"
		button.custom_minimum_size.x = toolbar_widths[index]
		hbox.add_child(button)

	resized.connect(_layout_titlebar_width)
	_layout_titlebar_width()

	if _window_chrome:
		_build_window_controls(hbox)
		_build_window_border()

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

	_viewport_3d = SubViewport.new()
	_viewport_3d.handle_input_locally = false
	_viewport_3d.msaa_3d = Viewport.MSAA_4X
	_viewport_3d.use_taa = true
	_viewport_3d.screen_space_aa = Viewport.SCREEN_SPACE_AA_DISABLED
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
	stage.resized.connect(_update_driver_projection)

	_scene_3d = Scene3DView.new()
	_viewport_3d.add_child(_scene_3d)
	_build_mirror_panels(stage)
	_build_telemetry_panel(stage)
	_build_windshield_hud(stage)

	# Viewport red alert border for active contact lock (never alters 3D vehicle paint)
	_contact_border = Panel.new()
	_contact_border.z_index = 12
	_contact_border.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_contact_border.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	var border_style := StyleBoxFlat.new()
	border_style.bg_color = Color(0.92, 0.16, 0.16, 0.04)
	border_style.border_width_left = 5
	border_style.border_width_top = 5
	border_style.border_width_right = 5
	border_style.border_width_bottom = 5
	border_style.border_color = Color(0.90, 0.20, 0.22, 0.85)
	_contact_border.add_theme_stylebox_override("panel", border_style)
	_contact_border.visible = false
	stage.add_child(_contact_border)

	# Bottom-left fading simulation event bubble feed (AutoCAD / HUD style)
	_event_feed = SimEventFeed.new()
	_event_feed.z_index = 14
	_event_feed.anchor_left = 0.0
	_event_feed.anchor_right = 0.0
	_event_feed.anchor_top = 1.0
	_event_feed.anchor_bottom = 1.0
	_event_feed.grow_vertical = Control.GROW_DIRECTION_BEGIN
	_event_feed.offset_left = 14
	_event_feed.offset_bottom = -14
	_event_feed.offset_top = -240
	_event_feed.offset_right = 380
	stage.add_child(_event_feed)
	_build_contact_card(stage)
	_build_environment_panel()
	_build_cockpit_panel()
	_build_traffic_panel()
	for panel in _settings_panels():
		var trigger := _panel_anchor(panel) as DropdownButton
		panel.visibility_changed.connect(func() -> void: trigger.set_expanded(panel.visible))

	# Floating notice overlay (never pushes or shrinks the main viewport)
	_notice_banner = PanelContainer.new()
	_notice_banner.z_index = 15
	_notice_banner.anchor_left = 0.5
	_notice_banner.anchor_right = 0.5
	_notice_banner.anchor_top = 0.0
	_notice_banner.anchor_bottom = 0.0
	_notice_banner.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_notice_banner.offset_top = 12
	var notice_style := StyleBoxFlat.new()
	notice_style.bg_color = Color(0.996, 0.965, 0.855, 0.96)
	notice_style.border_width_left = 1
	notice_style.border_width_right = 1
	notice_style.border_width_top = 1
	notice_style.border_width_bottom = 1
	notice_style.border_color = Color(0.92, 0.65, 0.12, 1.0)
	notice_style.corner_radius_top_left = 6
	notice_style.corner_radius_top_right = 6
	notice_style.corner_radius_bottom_left = 6
	notice_style.corner_radius_bottom_right = 6
	notice_style.content_margin_left = 14
	notice_style.content_margin_right = 10
	notice_style.content_margin_top = 6
	notice_style.content_margin_bottom = 6
	_notice_banner.add_theme_stylebox_override("panel", notice_style)
	_notice_banner.visible = false
	stage.add_child(_notice_banner)

	var notice_row := HBoxContainer.new()
	notice_row.add_theme_constant_override("separation", 10)
	_notice_banner.add_child(notice_row)
	_notice_label = Label.new()
	_notice_label.add_theme_color_override("font_color", Color(0.471, 0.208, 0.059, 1.0))
	_notice_label.add_theme_font_size_override("font_size", 12)
	notice_row.add_child(_notice_label)
	notice_row.add_child(_make_button("Dismiss", func() -> void: _notice_banner.visible = false))

	# Floating hard-abort error overlay (never shrinks the main viewport)
	_error_banner = PanelContainer.new()
	_error_banner.z_index = 16
	_error_banner.anchor_left = 0.5
	_error_banner.anchor_right = 0.5
	_error_banner.anchor_top = 0.0
	_error_banner.anchor_bottom = 0.0
	_error_banner.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_error_banner.offset_top = 12
	var err_style := StyleBoxFlat.new()
	err_style.bg_color = Color(0.996, 0.90, 0.90, 0.97)
	err_style.border_width_left = 1
	err_style.border_width_right = 1
	err_style.border_width_top = 1
	err_style.border_width_bottom = 1
	err_style.border_color = Color(0.90, 0.26, 0.26, 1.0)
	err_style.corner_radius_top_left = 6
	err_style.corner_radius_top_right = 6
	err_style.corner_radius_bottom_left = 6
	err_style.corner_radius_bottom_right = 6
	err_style.content_margin_left = 14
	err_style.content_margin_right = 10
	err_style.content_margin_top = 6
	err_style.content_margin_bottom = 6
	_error_style = err_style
	_critical_error_style = err_style.duplicate() as StyleBoxFlat
	_critical_error_style.bg_color = Color("#a51d2e")
	_critical_error_style.border_color = Color("#761522")
	_error_banner.add_theme_stylebox_override("panel", _error_style)
	_error_banner.visible = false
	stage.add_child(_error_banner)

	var err_row := HBoxContainer.new()
	err_row.add_theme_constant_override("separation", 10)
	_error_banner.add_child(err_row)
	_error_label = Label.new()
	_error_label.add_theme_color_override("font_color", Color(0.600, 0.106, 0.106, 1.0))
	_error_label.add_theme_font_size_override("font_size", 12)
	err_row.add_child(_error_label)
	err_row.add_child(_make_button("Reset", _command_palette.execute_command.bind("sim.reset")))

	# Bottom-right subtle hotkey hint (light frosted pill)
	_hint_panel = PanelContainer.new()
	var hint_panel := _hint_panel
	var hint_style := StyleBoxFlat.new()
	hint_style.bg_color = Color(0.973, 0.980, 0.988, 0.90)
	hint_style.border_width_left = 1
	hint_style.border_width_right = 1
	hint_style.border_width_top = 1
	hint_style.border_width_bottom = 1
	hint_style.border_color = Color(0.80, 0.84, 0.89, 1.0)
	hint_style.corner_radius_top_left = 6
	hint_style.corner_radius_top_right = 6
	hint_style.corner_radius_bottom_left = 6
	hint_style.corner_radius_bottom_right = 6
	hint_style.content_margin_left = 10
	hint_style.content_margin_right = 10
	hint_style.content_margin_top = 6
	hint_style.content_margin_bottom = 6
	hint_panel.add_theme_stylebox_override("panel", hint_style)
	hint_panel.anchor_left = 1.0
	hint_panel.anchor_right = 1.0
	hint_panel.anchor_top = 1.0
	hint_panel.anchor_bottom = 1.0
	hint_panel.grow_horizontal = Control.GROW_DIRECTION_BEGIN
	hint_panel.grow_vertical = Control.GROW_DIRECTION_BEGIN
	hint_panel.offset_right = -14
	hint_panel.offset_bottom = -12
	stage.add_child(hint_panel)

	_hint_label = Label.new()
	_hint_label.clip_text = true
	_hint_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_hint_label.add_theme_color_override("font_color", Color(0.24, 0.31, 0.40, 1.0))
	_hint_label.add_theme_font_size_override("font_size", 12)
	hint_panel.add_child(_hint_label)

	# Map loading progress overlay (light modal card)
	_loading_overlay = ColorRect.new()
	_loading_overlay.color = Color(0.945, 0.961, 0.976, 0.72)
	_loading_overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_loading_overlay.visible = false
	_loading_overlay.z_index = 20
	stage.add_child(_loading_overlay)

	var center_box := CenterContainer.new()
	center_box.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_loading_overlay.add_child(center_box)

	var card := PanelContainer.new()
	var card_style := StyleBoxFlat.new()
	card_style.bg_color = Color(1.0, 1.0, 1.0, 0.98)
	card_style.border_width_left = 1
	card_style.border_width_right = 1
	card_style.border_width_top = 1
	card_style.border_width_bottom = 1
	card_style.border_color = Color(0.78, 0.83, 0.88, 1.0)
	card_style.corner_radius_top_left = 8
	card_style.corner_radius_top_right = 8
	card_style.corner_radius_bottom_left = 8
	card_style.corner_radius_bottom_right = 8
	card_style.content_margin_left = 22
	card_style.content_margin_right = 22
	card_style.content_margin_top = 16
	card_style.content_margin_bottom = 16
	card.add_theme_stylebox_override("panel", card_style)
	card.custom_minimum_size = Vector2(360, 0)
	center_box.add_child(card)

	var card_vbox := VBoxContainer.new()
	card_vbox.add_theme_constant_override("separation", 10)
	card.add_child(card_vbox)

	_loading_label = Label.new()
	_loading_label.text = "Loading map..."
	_loading_label.add_theme_color_override("font_color", Color(0.06, 0.09, 0.16, 1.0))
	_loading_label.add_theme_font_size_override("font_size", 14)
	card_vbox.add_child(_loading_label)

	_loading_bar = ProgressBar.new()
	_loading_bar.min_value = 0.0
	_loading_bar.max_value = 100.0
	_loading_bar.value = 0.0
	_loading_bar.show_percentage = false
	_loading_bar.indeterminate = true
	_loading_bar.custom_minimum_size = Vector2(316, 10)
	card_vbox.add_child(_loading_bar)

	_build_launcher(stage)
	_build_hud_layout_editor(stage)
	_refresh_labels()


func _register_commands() -> void:
	_command_palette.register_command("view.edit_layout", "View", "视图", "Edit HUD Layout", "编辑界面布局",
		["layout", "edit", "布局", "调整", "后视镜"], _toggle_hud_layout, [KEY_F2])
	_command_palette.register_command("ui.commands", "View", "视图", "Open Command Palette", "打开命令面板",
		["search", "搜索"], _toggle_command_palette)
	_command_palette.register_command("file.launcher", "File", "文件", "Open Startup Launcher",
		"打开启动引导页", ["startup", "launcher", "connection", "启动", "本地", "连接"], _open_startup_launcher)
	_command_palette.register_command("app.quit", "File", "文件", "Quit", "退出客户端", ["close"], _quit_client)
	if _window_chrome:
		_command_palette.register_command("window.minimize", "Window", "窗口", "Minimize", "最小化", [], _minimize_window)
		_command_palette.register_command("window.maximize", "Window", "窗口", "Maximize / Restore", "最大化或还原", [], _toggle_window_maximized)
	_command_palette.register_command("cockpit.controls", "Cockpit", "座舱", "Open Cockpit Controls", "打开座舱调节",
		["cockpit", "fov", "座舱", "视野"], _toggle_panel.bind("cockpit"))
	_command_palette.register_command("traffic.controls", "Traffic", "交通流", "Open Traffic Controls", "打开交通流调节",
		["traffic", "headway", "交通流", "参数"], _toggle_panel.bind("traffic"))
	_command_palette.register_command("environment.controls", "Environment", "环境", "Open Environment Controls",
		"打开环境调节", ["sliders", "天气", "光照", "滑块"], _toggle_environment_panel)
	_command_palette.register_command("cockpit.side_mirrors", "Cockpit", "座舱", "Virtual Mirrors",
		"虚拟后视镜", ["side", "rearview", "mirror", "后视镜", "外后视镜", "左右镜"], _toggle_side_mirrors)
	_command_palette.register_command("view.windshield_hud", "View", "视图", "Toggle Windshield HUD",
		"切换前挡抬头显示", ["hud", "抬头显示", "前挡"], _toggle_windshield_hud)
	_command_palette.register_command("preferences.language", "Preferences", "偏好设置", "Toggle Language (EN / 中文)",
		"切换语言（英文 / 中文）", ["language", "语言", "中文", "英文"], _toggle_command_language)
	_command_palette.register_command("preferences.open", "Preferences", "偏好设置", "Open Client Settings (JSON)",
		"打开客户端配置文件", ["配置", "配置文件", "设置", "settings", "json"], _open_client_settings)
	_command_palette.register_command("preferences.reload", "Preferences", "偏好设置", "Reload Client Settings",
		"重载客户端设置", ["reload", "重载", "刷新设置"], _reload_client_settings)
	_command_palette.register_command("hazard.cone", "Hazard", "抛洒物", "Spawn Cone Ahead (18m)", "在前方 18 米投放锥桶",
		["cone", "锥桶", "路锥"], _spawn_hazard.bind("Cone", 18.0))
	_command_palette.register_command("hazard.debris", "Hazard", "抛洒物", "Spawn Debris Ahead (22m)", "在前方 22 米投放碎片",
		["debris", "碎片", "纸箱"], _spawn_hazard.bind("Debris", 22.0))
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
	_command_palette.register_command("view.toggle", "View", "视图", "Toggle 2D / 3D", "切换二维三维",
		["switch", "视角"], _toggle_view, [KEY_TAB, KEY_V])
	_command_palette.register_command("camera.toggle", "Camera", "相机", "Toggle Chase / Driver Cockpit", "切换追尾与座舱视角",
		["camera", "first person", "第一人称", "驾驶舱"], _toggle_camera_mode, [KEY_F])
	_command_palette.register_command("cockpit.steering_wheel", "Cockpit", "座舱", "Toggle Hide Steering Wheel", "隐藏方向盘",
		["show", "wheel", "显示方向盘", "物理方向盘"], _toggle_steering_wheel)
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
		"显示/隐藏状态信息", ["telemetry", "status", "fps", "状态", "帧率"], _toggle_telemetry)
	for preset in TRAFFIC_MODELS:
		var titles: Array = TRAFFIC_MODELS[preset]
		_command_palette.register_command(_traffic_command_id(preset), "Traffic", "交通流",
			titles[0], titles[1], ["traffic", "交通流"], _set_traffic_model.bind(preset))
	var sun_titles := ["早晨", "正午", "黄金时刻", "黄昏", "夜间"]
	for index in SUN_PRESETS.size():
		var preset := SUN_PRESETS[index]
		_command_palette.register_command("sun." + preset.to_lower(), "Sun", "光照",
			preset, sun_titles[index], ["lighting", "time", "太阳", "时段"], _select_sun.bind(index))
	var weather_titles := ["晴天", "雾天", "雨天", "雪天", "沙尘暴"]
	var weather_terms := [
		PackedStringArray(["sunny", "晴", "晴朗"]), PackedStringArray(["mist", "雾", "大雾"]),
		PackedStringArray(["wet", "下雨", "降雨"]), PackedStringArray(["snowfall", "下雪", "降雪"]),
		PackedStringArray(["sandstorm", "dust", "sand", "沙尘暴", "沙尘", "黄沙"]),
	]
	for index in WEATHER_PRESETS.size():
		var preset := WEATHER_PRESETS[index]
		_command_palette.register_command("weather." + preset.to_lower(), "Weather", "天气",
			preset, weather_titles[index], weather_terms[index], _select_weather.bind(index))


func _build_titlebar_menus(bar: HBoxContainer) -> void:
	_file_menu = _make_title_menu(bar, "File", "文件")
	var maps := PopupMenu.new()
	maps.name = "Maps"
	maps.theme = theme
	_file_menu.add_child(maps)
	_file_menu.add_submenu_node_item(_text("Map", "地图"), maps)
	for entry in _available_maps:
		_add_menu_command(maps, entry["id"])
	_add_menu_command(_file_menu, "backend.toggle")
	_file_menu.add_separator()
	_add_menu_command(_file_menu, "file.launcher")
	_add_menu_command(_file_menu, "app.quit")

	var view := _make_title_menu(bar, "View", "视图")
	_add_menu_command(view, "view.toggle")
	_add_menu_command(view, "cockpit.steering_wheel", true)
	_add_menu_command(view, "cockpit.side_mirrors", true)
	_add_menu_command(view, "view.windshield_hud", true)
	_add_menu_command(view, "view.telemetry", true)
	_add_menu_command(view, "view.edit_layout", true)

	var simulation := _make_title_menu(bar, "Simulation", "仿真")
	for id in ["sim.run", "sim.reset", "control.toggle"]:
		_add_menu_command(simulation, id)
	simulation.add_separator()
	for preset in LAUNCHER_TRAFFIC_MODELS:
		_add_menu_command(simulation, _traffic_command_id(preset))

	var environment := _make_title_menu(bar, "Environment", "环境")
	for preset in WEATHER_PRESETS:
		_add_menu_command(environment, "weather." + preset.to_lower())
	environment.add_separator()
	for preset in SUN_PRESETS:
		_add_menu_command(environment, "sun." + preset.to_lower())

	var preferences := _make_title_menu(bar, "Preferences", "偏好设置")
	for id in ["preferences.open", "preferences.reload", "preferences.language"]:
		_add_menu_command(preferences, id)
	preferences.add_separator()
	_add_menu_command(preferences, "preferences.mute_audio", true)
	for id in ["preferences.volume_up", "preferences.volume_down"]:
		_add_menu_command(preferences, id)

	if OS.is_debug_build() or OS.has_feature("editor"):
		var debug_menu := _make_title_menu(bar, "Debug", "调试")
		for id in ["sim.step", "contact.clear"]:
			_add_menu_command(debug_menu, id)
		debug_menu.add_separator()
		for id in ["hazard.cone", "hazard.debris", "hazard.clear"]:
			_add_menu_command(debug_menu, id)


func _text(english: String, chinese: String) -> String:
	return chinese if _command_palette.display_language == "zh" else english


func _localize_text(control: Control, english: String, chinese: String) -> void:
	_localized_controls[control] = [english, chinese]
	control.set("text", _text(english, chinese))


func _localize_tooltip(control: Control, english: String, chinese: String) -> void:
	_localized_tooltips[control] = [english, chinese]
	control.tooltip_text = _text(english, chinese)


func _refresh_client_language() -> void:
	_hud_layout_editor.set_language(_command_palette.display_language)
	for control: Control in _localized_controls:
		var titles: Array = _localized_controls[control]
		control.set("text", _text(titles[0], titles[1]))
	for control: Control in _localized_tooltips:
		var titles: Array = _localized_tooltips[control]
		control.tooltip_text = _text(titles[0], titles[1])
	_file_menu.set_item_text(0, _text("Map", "地图"))
	_launcher.set_language(_command_palette.display_language)
	for id in _menu_items:
		var item: Array = _menu_items[id]
		(item[0] as PopupMenu).set_item_text(item[1], _command_palette.command_title(id))
	for index in SUN_PRESETS.size():
		_sun_buttons[index].text = _command_palette.command_title("sun." + SUN_PRESETS[index].to_lower())
	for index in WEATHER_PRESETS.size():
		_weather_buttons[index].text = _command_palette.command_title("weather." + WEATHER_PRESETS[index].to_lower())
	_refresh_headlight_button()
	_layout_titlebar_width()
	if _window_chrome:
		_layout_window_chrome()
	_refresh_environment_summary()
	_refresh_labels()
	_refresh_traffic_controls()
	_position_panels.call_deferred()


func _layout_titlebar_width() -> void:
	var compact := size.x < 1400.0
	(_btn_env.get_parent() as HBoxContainer).add_theme_constant_override("separation", 2 if compact else 6)
	var panel_width := 82.0 if _command_palette.display_language == "zh" else 92.0
	for button in [_btn_env, _btn_cockpit, _btn_traffic]:
		panel_width = maxf(panel_width, ceilf(button.content_width()))
	for button in [_btn_env, _btn_cockpit, _btn_traffic]:
		button.custom_minimum_size.x = panel_width
	_position_search_button.call_deferred()
	_position_panels.call_deferred()


func _position_search_button() -> void:
	if _search_slot == null or _top_bar == null or _command_search_button == null:
		return
	var available := _search_slot.size.x
	var collapsed := available < 120.0
	var width := 36.0 if collapsed else clampf(available - 8.0, 120.0, 220.0)
	_command_search_button.text = "" if collapsed else _text("Search commands…   Ctrl+K", "搜索命令… Ctrl+K")
	_command_search_button.icon_alignment = HORIZONTAL_ALIGNMENT_CENTER if collapsed else HORIZONTAL_ALIGNMENT_LEFT
	_command_search_button.custom_minimum_size.x = width
	var h := _btn_play.size.y if _btn_play.size.y > 0.0 else _btn_play.get_combined_minimum_size().y
	var center_in_slot := _top_bar.size.x * 0.5 - (_search_slot.global_position.x - _top_bar.global_position.x) - width * 0.5
	_command_search_button.size = Vector2(width, h)
	_command_search_button.position = Vector2(clampf(center_in_slot, 0.0, maxf(0.0, available - width)), (_search_slot.size.y - h) * 0.5)


func _make_title_menu(bar: HBoxContainer, title: String, title_zh: String) -> PopupMenu:
	var button := MenuButton.new()
	_localize_text(button, title, title_zh)
	button.flat = true
	button.focus_mode = Control.FOCUS_NONE
	button.switch_on_hover = true
	button.add_theme_font_size_override("font_size", 14)
	for state in ["normal", "hover", "pressed"]:
		var style := theme.get_stylebox(state, "Button").duplicate() as StyleBoxFlat
		style.content_margin_left = 3
		style.content_margin_right = 3
		button.add_theme_stylebox_override(state, style)
	bar.add_child(button)
	var popup := button.get_popup()
	popup.theme = theme
	return popup


func _add_menu_command(menu: PopupMenu, command_id: String, checkable: bool = false) -> void:
	var index := menu.item_count
	var title := _command_palette.command_title(command_id)
	if checkable:
		menu.add_check_item(title, index)
	else:
		menu.add_item(title, index)
	menu.set_item_metadata(index, command_id)
	if not menu.id_pressed.is_connected(_dispatch_menu_command.bind(menu)):
		menu.id_pressed.connect(_dispatch_menu_command.bind(menu))
	_menu_items[command_id] = [menu, index]


func _dispatch_menu_command(id: int, menu: PopupMenu) -> void:
	_command_palette.execute_command(String(menu.get_item_metadata(menu.get_item_index(id))))


func _menu_disabled(id: String, disabled: bool) -> void:
	var item: Array = _menu_items[id]
	(item[0] as PopupMenu).set_item_disabled(item[1], disabled)


func _build_launcher(stage: Control) -> void:
	_launcher = LauncherOverlay.new()
	_launcher.theme = theme
	stage.add_child(_launcher)
	_launcher.configure(_available_maps, LAUNCHER_TRAFFIC_MODELS)
	_launcher.local_requested.connect(_launch_local_from_overlay)
	_launcher.remote_requested.connect(_launch_remote_from_overlay)
	_launcher.startup_changed.connect(_set_launcher_on_startup)
	_launcher.language_requested.connect(_command_palette.execute_command.bind("preferences.language"))
	_launcher.return_requested.connect(_launcher.complete)


func _open_startup_launcher() -> void:
	if _loading_overlay.visible or _launcher.visible:
		return
	_set_hud_layout_editing(false)
	_hide_settings_panels()
	_launcher.present(_client_config.values["connection"], not map_data.is_empty())


func _set_launcher_on_startup(enabled: bool) -> void:
	_client_config.values["connection"]["show_launcher"] = enabled
	_schedule_settings_save()


func _save_local_launcher_options(map_id: String, preset: String) -> void:
	var connection: Dictionary = _client_config.values["connection"]
	connection["last_map"] = map_id
	if preset != connection["last_traffic_model"] and TRAFFIC_MODELS.has(preset):
		connection["last_traffic_model"] = preset
		_assign_traffic_values(preset)
	_schedule_settings_save()


func _start_saved_local() -> void:
	var connection: Dictionary = _client_config.values["connection"]
	await _start_local_map(connection["last_map"], connection["last_traffic_model"])


func _start_local_map(map_id: String, preset: String) -> bool:
	for entry in _available_maps:
		if entry["id"] != map_id or entry["xodr"] == "":
			continue
		if not await _load_opendrive_package(entry["name"], entry["xodr"], entry["glb"]):
			return false
		_save_local_launcher_options(map_id, preset)
		_send_traffic_params(true)
		_refresh_settings_controls()
		_send_traffic_heterogeneity()
		return true
	if not _init_local():
		return false
	_save_local_launcher_options(BUILT_IN_MAP, preset)
	_refresh_settings_controls()
	is_running = true
	_step_accum = 0.0
	_refresh_labels()
	return true


func _launch_local_from_overlay(map_id: String, preset: String) -> void:
	if _loading_overlay.visible:
		return
	_save_local_launcher_options(map_id, preset)
	_launcher.set_pending("local")
	if await _start_local_map(map_id, preset):
		_launcher.complete()
	else:
		_launcher.show_failure("local", bridge.last_error())


func _launch_remote_from_overlay(address: String) -> void:
	if _loading_overlay.visible:
		return
	_client_config.values["connection"]["remote_address"] = address
	_schedule_settings_save()
	_launcher.set_pending("remote")
	await get_tree().process_frame
	var error := _connect_remote(address)
	if not error.is_empty():
		_launcher.show_failure("remote", error)
		return
	is_running = true
	_step_accum = 0.0
	_refresh_labels()
	_launcher.complete()


func _toggle_command_palette() -> void:
	_set_hud_layout_editing(false)
	_hide_settings_panels()
	_command_palette.toggle()


func _toggle_steering_wheel() -> void:
	if not _in_driver_view():
		return
	_hide_wheel_toggle.button_pressed = not _hide_wheel_toggle.button_pressed


func _toggle_command_language() -> void:
	var language := "zh" if _command_palette.display_language == "en" else "en"
	_client_config.values["ui"]["language"] = language
	_command_palette.display_language = language
	_refresh_client_language()
	_schedule_settings_save()


func _apply_client_settings() -> void:
	var ui: Dictionary = _client_config.values["ui"]
	_command_palette.display_language = ui["language"]

	_hud_layout_editor.set_layout(_client_config.values["layout"])
	for id in ClientConfig.LAYOUT_SPECS:
		_apply_hud_component(id)
	var cockpit: Dictionary = _client_config.values["cockpit"]
	_hud_layout_editor.set_camera_settings(cockpit, ClientConfig.CAMERA_PROPERTIES)
	_select_ego_model(String(cockpit["ego_model"]), false)
	_scene_3d.ego_vehicle.set_headlight_mode(cockpit["headlight_mode"])
	_apply_audio_settings()
	_hide_wheel_toggle.set_pressed_no_signal(cockpit["hide_steering_wheel"])
	_side_mirrors_toggle.set_pressed_no_signal(cockpit["virtual_side_mirrors"])
	_windshield_hud_toggle.set_pressed_no_signal(cockpit["windshield_hud"])
	_immersive_toggle.set_pressed_no_signal(cockpit["immersive_driving"])
	_telemetry_toggle.set_pressed_no_signal(cockpit["show_telemetry"])
	_hint_toggle.set_pressed_no_signal(cockpit["show_key_hints"])
	_bubble_toggle.set_pressed_no_signal(cockpit["show_sim_bubbles"])
	_traffic_keep_clear.set_pressed_no_signal(_client_config.values["traffic"]["keep_clear"])
	_scene_3d.ego_vehicle.set_steering_wheel_hidden(_hide_wheel_toggle.button_pressed)
	_apply_cockpit_calibration()
	_update_driver_projection()
	_refresh_side_mirrors()
	_refresh_windshield_hud()
	_refresh_cockpit_interaction()
	_update_cockpit_menu_checks()
	var environment: Dictionary = _client_config.values["environment"]
	_sun_index = SUN_PRESETS.find(environment["sun_preset"])
	if _sun_index < 0:
		_sun_index = 1
		environment["sun_preset"] = SUN_PRESETS[_sun_index]
	_weather_index = maxi(0, WEATHER_PRESETS.find(environment["weather_preset"]))
	environment["weather_preset"] = WEATHER_PRESETS[_weather_index]
	_apply_environment_controls(not map_data.is_empty())
	_refresh_settings_controls()
	_refresh_client_language()
	_launcher.apply_preferences(_client_config.values["connection"])
	_send_traffic_params(true)
	_send_traffic_heterogeneity()


func _apply_audio_settings() -> void:
	var audio: Dictionary = _client_config.values["audio"]
	if _driving_audio != null:
		_driving_audio.configure(audio["enabled"], audio["master_volume"])
	var item: Array = _menu_items["preferences.mute_audio"]
	(item[0] as PopupMenu).set_item_checked(item[1], not audio["enabled"])


func _toggle_audio_mute() -> void:
	var audio: Dictionary = _client_config.values["audio"]
	audio["enabled"] = not audio["enabled"]
	_apply_audio_settings()
	_schedule_settings_save()


func _change_audio_volume(change: float) -> void:
	var audio: Dictionary = _client_config.values["audio"]
	audio["master_volume"] = clampf(snappedf(float(audio["master_volume"]) + change, 0.01), 0.0, 1.0)
	_apply_audio_settings()
	_push_sim_event(_text("Driving audio %d%%", "驾驶音效 %d%%") % roundi(float(audio["master_volume"]) * 100.0))
	_schedule_settings_save()


func _cycle_headlights() -> void:
	var cockpit: Dictionary = _client_config.values["cockpit"]
	var modes := ClientConfig.HEADLIGHT_MODES
	var index := (modes.find(cockpit["headlight_mode"]) + 1) % modes.size()
	cockpit["headlight_mode"] = modes[index]
	_scene_3d.ego_vehicle.set_headlight_mode(modes[index])
	_refresh_headlight_button()
	_schedule_settings_save()


func _refresh_headlight_button() -> void:
	var mode := String(_client_config.values["cockpit"]["headlight_mode"])
	var translated: String = {"Auto": "自动", "Off": "关闭", "Low Beam": "近光", "High Beam": "远光"}[mode]
	_headlight_button.text = _text("Headlights · ", "车灯 · ") + _text(mode, translated)
	_headlight_button.tooltip_text = _text("Cycle Headlights (L)", "切换车灯模式（L）")


func _open_client_settings() -> void:
	if not _window_chrome:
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
	_settings_timer.stop()
	var error := _client_config.load_settings()
	if error != OK:
		_settings_ready = false
		_report_settings_error("Could not reload client settings", error)
		return
	_settings_ready = true
	_apply_client_settings()
	_push_sim_event("Client settings reloaded")


func _schedule_settings_save() -> void:
	if _window_chrome and _settings_ready and _settings_timer != null:
		_settings_timer.start()


func _save_client_settings() -> void:
	if not _window_chrome or not _settings_ready:
		return
	var window: Dictionary = _client_config.values["window"]
	if DisplayServer.window_get_mode() != DisplayServer.WINDOW_MODE_MINIMIZED:
		window["maximized"] = _window_is_maximized()
		if not window["maximized"]:
			var current := DisplayServer.window_get_size()
			window["width"] = current.x
			window["height"] = current.y
		elif _windowed_rect.has_area():
			window["width"] = _windowed_rect.size.x
			window["height"] = _windowed_rect.size.y
	var error := _client_config.save_settings()
	if error != OK:
		_report_settings_error("Could not save client settings", error)


func _report_settings_error(message: String, error: Error) -> void:
	_push_sim_event("%s (%s)" % [message, error_string(error)], "warn")


func _quit_client() -> void:
	if _loading_overlay.visible:
		_quit_pending = true
		return
	_save_client_settings()
	get_tree().quit()


func _on_steering_wheel_changed(enabled: bool) -> void:
	_client_config.values["cockpit"]["hide_steering_wheel"] = enabled
	_scene_3d.ego_vehicle.set_steering_wheel_hidden(enabled)
	_update_cockpit_menu_checks()
	_schedule_settings_save()


func _toggle_side_mirrors() -> void:
	if not _in_driver_view():
		return
	_side_mirrors_toggle.button_pressed = not _side_mirrors_toggle.button_pressed


func _on_side_mirrors_changed(enabled: bool) -> void:
	_client_config.values["cockpit"]["virtual_side_mirrors"] = enabled
	_refresh_side_mirrors()
	_update_cockpit_menu_checks()
	_schedule_settings_save()


func _update_cockpit_menu_checks() -> void:
	var checks := {
		"cockpit.steering_wheel": _hide_wheel_toggle.button_pressed,
		"cockpit.side_mirrors": _side_mirrors_toggle.button_pressed,
		"view.windshield_hud": _windshield_hud_toggle.button_pressed,
		"view.telemetry": _telemetry_panel.visible,
	}
	for id in checks:
		var item: Array = _menu_items[id]
		(item[0] as PopupMenu).set_item_checked(item[1], checks[id])


func _toggle_windshield_hud() -> void:
	if not _in_driver_view():
		return
	_windshield_hud_toggle.button_pressed = not _windshield_hud_toggle.button_pressed


func _on_windshield_hud_changed(enabled: bool) -> void:
	_client_config.values["cockpit"]["windshield_hud"] = enabled
	_refresh_windshield_hud()
	_update_cockpit_menu_checks()
	_schedule_settings_save()


func _build_hud_layout_editor(stage: Control) -> void:
	_hud_layout_editor = HudLayoutEditor.new()
	stage.add_child(_hud_layout_editor)
	var components: Array[Control] = [_mirror_panels[0], _mirror_panels[1], _mirror_panels[2], _windshield_hud, _telemetry_panel, _event_feed, _hint_panel]
	var ids := MIRROR_LAYOUT_IDS + ["windshield_hud", "telemetry", "event_feed", "key_hints"]
	for index in ids.size():
		var id: String = ids[index]
		_hud_layout_editor.register_component(id, components[index], ClientConfig.LAYOUT_SPECS[id], ClientConfig.layout_defaults(id))
	_hud_layout_editor.component_changed.connect(_on_hud_component_changed)
	_hud_layout_editor.reset_requested.connect(_reset_hud_layout)
	_hud_layout_editor.finished.connect(_set_hud_layout_editing.bind(false))
	_hud_layout_editor.camera_changed.connect(_on_editor_camera_changed)


func _on_editor_camera_changed() -> void:
	_apply_cockpit_calibration()
	_update_driver_projection()
	_refresh_settings_controls()
	_schedule_settings_save()


func _refresh_physical_mirror_markers() -> void:
	var physical_enabled := _in_driver_view() and not _side_mirrors_toggle.button_pressed
	var markers := {}
	if _hud_layout_editor.active and physical_enabled:
		var camera := _scene_3d.camera
		var mirrors := _scene_3d.ego_vehicle.physical_mirror_nodes()
		var viewport_rect := Rect2(Vector2.ZERO, Vector2(_viewport_3d.size))
		for index in mirrors.size():
			var glass := mirrors[index]
			if glass == null or not glass.is_visible_in_tree():
				continue
			var bounds := glass.get_aabb()
			var center := glass.global_transform * bounds.get_center()
			if camera.is_position_behind(center):
				continue
			var rect := Rect2(camera.unproject_position(center), Vector2.ZERO)
			for corner in 8:
				var point := glass.global_transform * bounds.get_endpoint(corner)
				if not camera.is_position_behind(point):
					rect = rect.expand(camera.unproject_position(point))
			rect = rect.grow(5.0).intersection(viewport_rect)
			if rect.has_area():
				markers[MIRROR_LAYOUT_IDS[index]] = rect
	_hud_layout_editor.set_physical_mirror_markers(markers, physical_enabled)


func _toggle_hud_layout() -> void:
	if _launcher.visible or _loading_overlay.visible:
		return
	_set_hud_layout_editing(not _hud_layout_editor.active)


func _set_hud_layout_editing(enabled: bool) -> void:
	if _hud_layout_editor == null or enabled == _hud_layout_editor.active:
		return
	if enabled:
		_hide_settings_panels()
	_hud_layout_editor.set_editing(enabled)
	_refresh_physical_mirror_markers()
	var item: Array = _menu_items["view.edit_layout"]
	(item[0] as PopupMenu).set_item_checked(item[1], enabled)


func _on_hud_component_changed(id: String) -> void:
	_apply_hud_component(id)
	_schedule_settings_save()


func _reset_hud_layout() -> void:
	var layout: Dictionary = _client_config.values["layout"]
	for id in ClientConfig.LAYOUT_SPECS:
		layout[id] = ClientConfig.layout_defaults(id)
		_apply_hud_component(id)
	_hud_layout_editor.set_layout(layout)
	_schedule_settings_save()


func _apply_hud_component(id: String) -> void:
	var settings: Dictionary = _client_config.values["layout"][id]
	var mirror_index := MIRROR_LAYOUT_IDS.find(id)
	if mirror_index >= 0:
		_scene_3d.ego_vehicle.set_mirror_camera_params(mirror_index, settings["yaw_deg"], settings["pitch_deg"], settings["fov_deg"])
		(_mirror_panels[mirror_index].get_child(0) as TextureRect).flip_h = settings["flip_h"]
		return
	match id:
		"windshield_hud":
			_windshield_hud.modulate.a = settings["opacity"]
			_hud_speed.visible = settings["show_speed"]
			_hud_left_indicator.visible = settings["show_turn_signals"]
			_hud_right_indicator.visible = settings["show_turn_signals"]
			_scale_windshield_hud()
			_update_windshield_hud()
		"telemetry":
			_telemetry_panel.modulate.a = settings["opacity"]
			if settings["detailed"] and float(settings["width"]) < 460.0:
				settings["width"] = 460.0
				_hud_layout_editor.apply_layout()
			_refresh_telemetry()
		"event_feed":
			_event_feed.item_lifetime = settings["lifetime_s"]
			_event_feed.fade_duration = settings["fade_s"]
			_event_feed.max_items = int(settings["max_items"])


func _scale_windshield_hud() -> void:
	var base: Vector2 = ClientConfig.LAYOUT_SPECS["windshield_hud"][3]
	var layout: Dictionary = _client_config.values["layout"]["windshield_hud"]
	var fit := Vector2(layout["width"], layout["height"]) / base
	var scale_factor := minf(fit.x, fit.y) * float(layout["scale"])
	_hud_content.size = base
	_hud_content.scale = Vector2.ONE * scale_factor
	var measured := _hud_content.size * scale_factor
	_windshield_hud.custom_minimum_size = measured
	_hud_content.position = (_windshield_hud.size - measured) * 0.5


func _build_windshield_hud(stage: Control) -> void:
	_windshield_hud = Control.new()
	_windshield_hud.z_index = 9
	_windshield_hud.mouse_filter = Control.MOUSE_FILTER_IGNORE
	stage.add_child(_windshield_hud)
	_windshield_hud.hide()
	_hud_content = VBoxContainer.new()
	_hud_content.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_hud_content.alignment = BoxContainer.ALIGNMENT_CENTER
	_hud_content.add_theme_constant_override("separation", 0)
	_windshield_hud.add_child(_hud_content)
	_windshield_hud.resized.connect(_scale_windshield_hud)
	_hud_content.minimum_size_changed.connect(_scale_windshield_hud)

	var row := HBoxContainer.new()
	row.alignment = BoxContainer.ALIGNMENT_CENTER
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_theme_constant_override("separation", 12)
	_hud_content.add_child(row)
	_hud_left_indicator = _make_hud_label(row, "◀", 15)
	_hud_speed = _make_hud_label(row, "0", 29)
	_hud_speed.custom_minimum_size.x = 62.0
	_hud_right_indicator = _make_hud_label(row, "▶", 15)
	_hud_status = _make_hud_label(_hud_content, "km/h    D    AUTO", 13)


func _make_hud_label(parent: Control, text: String, font_size: int) -> Label:
	var label := Label.new()
	label.text = text
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.add_theme_font_size_override("font_size", font_size)
	label.add_theme_color_override("font_color", Color(0.46, 1.0, 0.83, 0.85))
	label.add_theme_color_override("font_outline_color", Color(0.03, 0.17, 0.16, 0.68))
	label.add_theme_constant_override("outline_size", 2)
	parent.add_child(label)
	return label


func _refresh_windshield_hud() -> void:
	_windshield_hud.visible = is_3d_view and is_driver_cam and _windshield_hud_toggle.button_pressed
	_update_windshield_hud()


func _update_windshield_hud() -> void:
	if not _windshield_hud.visible:
		return
	# Use the same telemetry and blinker phase as the in-dash instrument screen.
	var cluster := _scene_3d.ego_vehicle._cluster
	var settings: Dictionary = _client_config.values["layout"]["windshield_hud"]
	_hud_speed.text = str(roundi(cluster.speed_kmh))
	var gear := cluster.gear + "    " if settings["show_gear"] else ""
	_hud_status.text = "%s%s%s" % ["km/h    " if settings["show_speed"] else "", gear, cluster.drive_mode]
	_hud_left_indicator.modulate.a = 1.0 if cluster.left_on else 0.0
	_hud_right_indicator.modulate.a = 1.0 if cluster.right_on else 0.0


func _build_mirror_panels(stage: Control) -> void:
	var style := StyleBoxFlat.new()
	style.bg_color = Color("#192331")
	style.border_color = Color("#8297aa")
	style.set_border_width_all(1)
	style.set_content_margin_all(2)
	style.shadow_size = 4
	style.shadow_offset = Vector2(0, 2)
	style.shadow_color = Color(0.06, 0.10, 0.18, 0.12)
	for index in MIRROR_LAYOUT_IDS.size():
		var frame := PanelContainer.new()
		frame.z_index = 9
		frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
		frame.add_theme_stylebox_override("panel", style)
		stage.add_child(frame)
		var texture := TextureRect.new()
		texture.texture = _scene_3d.ego_vehicle.mirror_texture(index)
		texture.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		texture.stretch_mode = TextureRect.STRETCH_KEEP
		texture.flip_h = true
		texture.mouse_filter = Control.MOUSE_FILTER_IGNORE
		frame.add_child(texture)
		texture.resized.connect(_resize_virtual_mirror.bind(index, texture))
		var badge := Label.new()
		badge.text = ["L", "R", "C"][index]
		badge.position = Vector2(7, 4)
		badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
		badge.add_theme_font_size_override("font_size", 12)
		badge.add_theme_color_override("font_color", Color.WHITE)
		badge.add_theme_color_override("font_outline_color", Color("#182b3d"))
		badge.add_theme_constant_override("outline_size", 5)
		texture.add_child(badge)
		frame.hide()
		_mirror_panels.append(frame)


func _refresh_side_mirrors() -> void:
	var enabled := is_3d_view and is_driver_cam and _side_mirrors_toggle.button_pressed
	for panel in _mirror_panels:
		panel.visible = enabled
	_scene_3d.ego_vehicle.set_virtual_mirrors_enabled(enabled)
	for index in _mirror_panels.size():
		_resize_virtual_mirror(index, _mirror_panels[index].get_child(0) as TextureRect)


func _resize_virtual_mirror(index: int, texture: TextureRect) -> void:
	if texture.get_parent().visible:
		_scene_3d.ego_vehicle.set_virtual_mirror_size(index, texture.size)


func _build_telemetry_panel(stage: Control) -> void:
	_telemetry_panel = PanelContainer.new()
	_telemetry_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_telemetry_panel.z_index = 10
	var panel := StyleBoxFlat.new()
	panel.bg_color = Color(0.965, 0.98, 0.995, 0.82)
	panel.border_color = Color(0.57, 0.65, 0.73, 0.65)
	panel.set_border_width_all(1)
	panel.set_corner_radius_all(6)
	panel.content_margin_left = 8
	panel.content_margin_right = 8
	panel.content_margin_top = 4
	panel.content_margin_bottom = 4
	_telemetry_panel.add_theme_stylebox_override("panel", panel)
	stage.add_child(_telemetry_panel)

	_status_label = Label.new()
	_status_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_status_label.clip_text = true
	_status_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_status_label.add_theme_font_size_override("font_size", 11)
	_status_label.add_theme_color_override("font_color", Color("#364b5d"))
	var font := SystemFont.new()
	font.font_names = PackedStringArray(["Cascadia Mono", "Consolas", "Monospace"])
	_status_label.add_theme_font_override("font", font)
	_telemetry_panel.add_child(_status_label)


func _toggle_telemetry() -> void:
	if _in_driver_view() and _immersive_toggle.button_pressed:
		_telemetry_toggle.button_pressed = not _telemetry_toggle.button_pressed
	else:
		var ui: Dictionary = _client_config.values["ui"]
		ui["show_telemetry"] = not bool(ui["show_telemetry"])
		_refresh_cockpit_interaction()
		_schedule_settings_save()


func _on_cockpit_display_changed(enabled: bool, key: String) -> void:
	_client_config.values["cockpit"][key] = enabled
	_refresh_cockpit_interaction()
	_schedule_settings_save()


func _refresh_cockpit_interaction() -> void:
	var driving := _in_driver_view()
	var immersive := driving and _immersive_toggle.button_pressed
	_btn_cockpit.set_available(is_3d_view)
	if not is_3d_view:
		_cockpit_panel.hide()
	_driver_view_toggle.set_pressed_no_signal(driving)
	for control in _cockpit_controls:
		if control is HSlider:
			control.editable = driving
			control.modulate.a = 1.0 if driving else 0.45
		elif control is BaseButton:
			control.disabled = not driving
	if not driving and _calibration_toggle.button_pressed:
		_calibration_toggle.button_pressed = false
	for toggle in [_telemetry_toggle, _hint_toggle, _bubble_toggle]:
		toggle.disabled = not immersive
	for id in ["cockpit.steering_wheel", "cockpit.side_mirrors", "view.windshield_hud"]:
		_menu_disabled(id, not driving)
	_telemetry_panel.visible = _telemetry_toggle.button_pressed if immersive else bool(_client_config.values["ui"]["show_telemetry"])
	_hint_panel.visible = not immersive or _hint_toggle.button_pressed
	_event_feed.set_regular_events_visible(not immersive or _bubble_toggle.button_pressed)
	_update_cockpit_menu_checks()
	_refresh_telemetry()


func _refresh_telemetry() -> void:
	if not _telemetry_panel.visible:
		return
	_telemetry_fps = Engine.get_frames_per_second()
	var signals: Dictionary = snapshot_data.get("signals", {})
	var vehicles := 0
	for entity in snapshot_data.get("entities", []):
		if entity["kind"] in ["EgoVehicle", "BackgroundVehicle"]:
			vehicles += 1
	_status_label.text = _text("Tick %d  %.1fs  NS:%s EW:%s  Veh:%d  %d FPS", "帧 %d  %.1f秒  南北:%s 东西:%s  车辆:%d  %d FPS") % [
		int(snapshot_data.get("tick", 0)), float(snapshot_data.get("sim_time", 0.0)),
		_signal_status_text(signals.get("north_south", "-")), _signal_status_text(signals.get("east_west", "-")),
		vehicles, _telemetry_fps,
	]
	if _client_config.values["layout"]["telemetry"]["detailed"]:
		_status_label.text += _text("  Ped:%d  Haz:%d", "  行人:%d  抛洒物:%d") % [
			snapshot_data.get("entities", []).size() - vehicles, snapshot_data.get("hazards", []).size()]


func _signal_status_text(state: String) -> String:
	if _command_palette.display_language == "zh":
		return {"Red": "红", "Yellow": "黄", "Green": "绿"}.get(state, state.left(1))
	return state.left(1)


func _traffic_command_id(preset: String) -> String:
	return "traffic." + preset.trim_prefix("Idm").to_lower()


func _assign_traffic_values(preset: String) -> void:
	var values: Array = TRAFFIC_DEFAULTS[preset]
	var parameters: Dictionary = _client_config.values["traffic"]
	for index in TRAFFIC_FIELDS.size():
		parameters[TRAFFIC_FIELDS[index]] = values[index]


func _set_traffic_model(preset: String) -> void:
	if _loading_overlay.visible:
		return
	_client_config.values["connection"]["last_traffic_model"] = preset
	_assign_traffic_values(preset)
	_refresh_settings_controls()
	if _send_traffic_params(true):
		_push_sim_event(_text("Traffic: ", "交通流：") + _command_palette.command_title(_traffic_command_id(preset)))
	_schedule_settings_save()


func _select_traffic_style(idm_preset: String) -> void:
	var connection: Dictionary = _client_config.values["connection"]
	if String(connection["last_traffic_model"]).begins_with("Idm"):
		connection["last_traffic_model"] = idm_preset
	_assign_traffic_values(idm_preset)
	_refresh_settings_controls()
	_send_traffic_params(false)
	_schedule_settings_save()


func _on_keep_clear_changed(enabled: bool) -> void:
	_client_config.values["traffic"]["keep_clear"] = enabled
	_send_traffic_params(false)
	_schedule_settings_save()


func _refresh_traffic_controls() -> void:
	var model := String(_client_config.values["connection"]["last_traffic_model"])
	var family := "IdmStandard" if model.begins_with("Idm") else model
	for key in _traffic_family_buttons:
		(_traffic_family_buttons[key] as Button).set_pressed_no_signal(key == family)
	if not bridge.is_opendrive_mode():
		_traffic_status.text = _text("Settings apply to OpenDRIVE maps.", "设置适用于 OpenDRIVE 地图。")
	elif not bridge.has_method("set_traffic_model_params"):
		_traffic_status.text = _text("Live parameters require an updated Core bridge.", "实时参数需要更新核心桥接。")
	elif not bridge.has_method("set_traffic_heterogeneity"):
		_traffic_status.text = _text("Heterogeneity requires an updated Core bridge.", "车流多样性需要更新核心桥接。")
	else:
		_traffic_status.text = ""


func _send_traffic_params(allow_preset_fallback: bool) -> bool:
	_refresh_traffic_controls()
	if not bridge.is_opendrive_mode() or _simulation_halted() or _loading_overlay.visible:
		return false
	var preset: String = _client_config.values["connection"]["last_traffic_model"]
	var params: Dictionary = _client_config.values["traffic"]
	var ok: bool
	if bridge.has_method("set_traffic_model_params"):
		ok = bool(bridge.call("set_traffic_model_params", preset, float(params["time_headway_s"]),
			float(params["min_gap_m"]), float(params["max_accel"]), float(params["comfort_decel"]),
			bool(params["keep_clear"])))
	elif allow_preset_fallback and bridge.has_method("set_traffic_model"):
		ok = bool(bridge.call("set_traffic_model", preset))
	else:
		return false
	if not ok:
		_traffic_status.text = _text("Traffic update failed: ", "交通流参数更新失败：") + bridge.last_error()
	return ok


func _send_traffic_heterogeneity() -> void:
	if not bridge.is_opendrive_mode() or _simulation_halted() or _loading_overlay.visible:
		return
	if not bridge.has_method("set_traffic_heterogeneity"):
		return
	var value := float(_client_config.values["traffic"]["heterogeneity"])
	if not bridge.call("set_traffic_heterogeneity", value):
		_traffic_status.text = _text("Heterogeneity update failed: ", "车流多样性更新失败：") + bridge.last_error()


func _spawn_hazard(kind: String, distance: float) -> void:
	if map_data.is_empty() or _simulation_halted() or _loading_overlay.visible:
		return
	if not bridge.has_method("spawn_hazard_ahead_of_ego"):
		_push_sim_event("Hazard placement requires an updated Core bridge", "warn")
		return
	var id := int(bridge.call("spawn_hazard_ahead_of_ego", kind, distance))
	if id < 0:
		_push_sim_event("Could not place hazard: " + bridge.last_error(), "warn")
		return
	_pull_snapshot(true)
	_render_views(0.0, 1.0)
	_push_sim_event("%s #%d placed %.0f m ahead" % [kind, id, distance])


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


func _minimize_window() -> void:
	DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_MINIMIZED)


func _load_client_icons() -> void:
	var icons := {"minimize": "minus", "maximize": "square", "restore": "copy", "close": "x"}
	for name in icons:
		# A neutral stroke lets the close button tint the same icon white on hover.
		_window_icons[name] = CommandPalette.load_lucide_icon(icons[name], Color.WHITE, 16 if name == "close" else 14)
	for name in ["search", "layers", "car", "sun", "eye", "sliders-horizontal"]:
		_toolbar_icons[name] = CommandPalette.load_lucide_icon(name, Color("#355167"), 16 if name in ["layers", "car"] else 14)
	_toolbar_icons["chevron-down"] = CommandPalette.load_lucide_icon("chevron-down", Color("#355167"), 12)
	for name in ["play", "pause"]:
		_toolbar_icons[name] = CommandPalette.load_lucide_icon(name, Color.WHITE, 16)


func _build_window_controls(bar: HBoxContainer) -> void:
	var controls := HBoxContainer.new()
	controls.add_theme_constant_override("separation", 0)
	bar.add_child(controls)
	var minimize := _make_button("", _command_palette.execute_command.bind("window.minimize"))
	minimize.icon = _window_icons.get("minimize")
	_localize_tooltip(minimize, "Minimize", "最小化")
	_btn_maximize = _make_button("", _command_palette.execute_command.bind("window.maximize"))
	_btn_maximize.icon = _window_icons.get("maximize")
	var close := _make_button("", _command_palette.execute_command.bind("app.quit"))
	close.icon = _window_icons.get("close")
	_localize_tooltip(close, "Close", "关闭")
	var base := StyleBoxFlat.new()
	base.bg_color = Color.TRANSPARENT
	base.set_corner_radius_all(6)
	var hover := base.duplicate() as StyleBoxFlat
	hover.bg_color = Color("#e4ebf4")
	var danger := hover.duplicate() as StyleBoxFlat
	danger.bg_color = Color("#e11d48")
	for button in [minimize, _btn_maximize, close]:
		button.custom_minimum_size = Vector2(36, 28)
		button.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		button.icon_alignment = HORIZONTAL_ALIGNMENT_CENTER
		button.add_theme_constant_override("icon_max_width", 16)
		button.add_theme_stylebox_override("normal", base)
		button.add_theme_stylebox_override("hover", danger if button == close else hover)
		button.add_theme_stylebox_override("pressed", danger if button == close else hover)
		button.add_theme_stylebox_override("hover_pressed", danger if button == close else hover)
		button.add_theme_color_override("icon_normal_color", Color("#1e293b"))
		for color_name in ["icon_hover_color", "icon_pressed_color", "icon_hover_pressed_color"]:
			button.add_theme_color_override(color_name, Color.WHITE if button == close else Color("#1e293b"))
		controls.add_child(button)


func _build_window_border() -> void:
	var border := Panel.new()
	border.z_index = 48
	border.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var style := StyleBoxFlat.new()
	style.bg_color = Color.TRANSPARENT
	style.border_color = Color(0.22, 0.35, 0.48, 0.25)
	style.set_border_width_all(1)
	border.add_theme_stylebox_override("panel", style)
	add_child(border)
	border.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var cursors := [
		CURSOR_FDIAGSIZE, CURSOR_VSIZE, CURSOR_BDIAGSIZE, CURSOR_HSIZE,
		CURSOR_HSIZE, CURSOR_BDIAGSIZE, CURSOR_VSIZE, CURSOR_FDIAGSIZE
	]
	for edge in DisplayServer.WINDOW_EDGE_MAX:
		var handle := Control.new()
		handle.z_index = 49
		handle.mouse_default_cursor_shape = cursors[edge]
		handle.gui_input.connect(_on_resize_input.bind(edge))
		add_child(handle)
		_resize_handles.append(handle)
	resized.connect(_layout_window_chrome)
	_layout_window_chrome()


func _layout_window_chrome() -> void:
	var mode := DisplayServer.window_get_mode()
	var maximized := _window_is_maximized()
	var can_resize := mode == DisplayServer.WINDOW_MODE_WINDOWED and not maximized
	if can_resize:
		_windowed_rect = Rect2i(DisplayServer.window_get_position(), DisplayServer.window_get_size())
	_btn_maximize.icon = _window_icons.get("restore" if maximized else "maximize")
	_btn_maximize.tooltip_text = _text("Restore", "还原") if maximized else _text("Maximize", "最大化")
	var t := WINDOW_RESIZE_MARGIN
	var w := maxf(0.0, size.x - 2.0 * t)
	var h := maxf(0.0, size.y - 2.0 * t)
	# The order matches DisplayServer.WindowResizeEdge.
	var rects := [
		Rect2(0, 0, t, t), Rect2(t, 0, w, t), Rect2(size.x - t, 0, t, t),
		Rect2(0, t, t, h), Rect2(size.x - t, t, t, h),
		Rect2(0, size.y - t, t, t), Rect2(t, size.y - t, w, t), Rect2(size.x - t, size.y - t, t, t)
	]
	for edge in _resize_handles.size():
		var handle := _resize_handles[edge]
		handle.position = rects[edge].position
		handle.size = rects[edge].size
		handle.visible = can_resize


func _on_titlebar_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		if event.double_click:
			_toggle_window_maximized()
		else:
			DisplayServer.window_start_drag()
		get_viewport().set_input_as_handled()


func _on_resize_input(event: InputEvent, edge: int) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		if DisplayServer.window_get_mode() == DisplayServer.WINDOW_MODE_WINDOWED and not _window_is_maximized():
			DisplayServer.window_start_resize(edge)
			get_viewport().set_input_as_handled()


func _window_is_maximized() -> bool:
	var mode := DisplayServer.window_get_mode()
	if mode == DisplayServer.WINDOW_MODE_MAXIMIZED or mode == DisplayServer.WINDOW_MODE_FULLSCREEN:
		return true
	# Windows can report windowed after expanding a borderless window to the work area.
	var usable := DisplayServer.screen_get_usable_rect(DisplayServer.window_get_current_screen())
	return mode == DisplayServer.WINDOW_MODE_WINDOWED and (
		usable == Rect2i(DisplayServer.window_get_position(), DisplayServer.window_get_size())
	)


func _toggle_window_maximized() -> void:
	if _window_is_maximized():
		var restore := _windowed_rect
		DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_WINDOWED)
		if _window_is_maximized() and restore.has_area():
			DisplayServer.window_set_size(restore.size)
			DisplayServer.window_set_position(restore.position)
	else:
		_windowed_rect = Rect2i(DisplayServer.window_get_position(), DisplayServer.window_get_size())
		DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_MAXIMIZED)
	_layout_window_chrome()
	_schedule_settings_save()


func _build_contact_card(stage: Control) -> void:
	_contact_overlay = CenterContainer.new()
	_contact_overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_contact_overlay.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_contact_overlay.z_index = 15
	_contact_overlay.hide()
	stage.add_child(_contact_overlay)

	var card := PanelContainer.new()
	card.custom_minimum_size.x = 370
	var style := StyleBoxFlat.new()
	style.bg_color = Color("#f8fbff")
	style.set_corner_radius_all(10)
	style.set_border_width_all(1)
	style.border_color = Color("#bbc8d6")
	style.content_margin_left = 20
	style.content_margin_right = 20
	style.content_margin_top = 16
	style.content_margin_bottom = 16
	style.shadow_color = Color(0.06, 0.10, 0.18, 0.09)
	style.shadow_size = 6
	style.shadow_offset = Vector2(0, 3)
	card.add_theme_stylebox_override("panel", style)
	_contact_overlay.add_child(card)

	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation", 14)
	card.add_child(column)
	var heading := Label.new()
	heading.text = "Contact details"
	heading.add_theme_font_size_override("font_size", 18)
	heading.add_theme_color_override("font_color", Color("#182b3d"))
	column.add_child(heading)

	_contact_details = Label.new()
	_contact_details.add_theme_color_override("font_color", Color("#243a50"))
	column.add_child(_contact_details)

	var actions := HBoxContainer.new()
	actions.alignment = BoxContainer.ALIGNMENT_END
	actions.add_theme_constant_override("separation", 8)
	column.add_child(actions)
	_contact_clear_btn = _make_button("Clear Contact (C)", _command_palette.execute_command.bind("contact.clear"))
	actions.add_child(_contact_clear_btn)
	actions.add_child(_make_button("Close", _contact_overlay.hide))


func _contact_entity(entity_id: int) -> Dictionary:
	for entity in snapshot_data.get("entities", []):
		if int(entity["id"]) == entity_id:
			return entity
	for hazard in snapshot_data.get("hazards", []):
		if int(hazard["id"]) == entity_id:
			return {"kind": hazard["kind"], "pose": hazard["pose"], "speed": 0.0}
	return {}


func _contact_party(entity_id: int, entity: Dictionary) -> String:
	var kind := String(entity.get("kind", "Entity"))
	match kind:
		"EgoVehicle":
			kind = "Ego"
		"BackgroundVehicle":
			kind = "Vehicle"
	return "%s #%d" % [kind, entity_id]


func _contact_key(contact: Dictionary) -> String:
	return "%d:%d:%d" % [int(contact.get("id", contact.get("contact_id", 0))), int(contact["first"]), int(contact["second"])]


func _announce_contact(contact: Dictionary, key: String) -> void:
	var first_id := int(contact["first"])
	var second_id := int(contact["second"])
	if _driving_audio != null and ego_entity_id in [first_id, second_id]:
		_driving_audio.play_cue(true)
	if _driving_audio != null and (first_id == ego_entity_id or second_id == ego_entity_id):
		_driving_audio.play_cue(true)
	var first := _contact_entity(first_id)
	# Older OpenDRIVE bridges report the ego ID in both fields.
	var second := _contact_entity(second_id) if first_id != second_id else {}
	var first_name := _contact_party(first_id, first)
	var second_name := _contact_party(second_id, second) if first_id != second_id else "Unknown participant"
	var first_speed := "%.1f km/h" % (absf(float(first["speed"])) * 3.6) if first.has("speed") else "Unavailable"
	var second_speed := "%.1f km/h" % (absf(float(second["speed"])) * 3.6) if second.has("speed") else "Unavailable"
	var position: Variant = contact.get("contact_point")
	var position_label := "Position (MovaraWorld)"
	var position_text := "Unavailable"
	if position is Dictionary:
		var point := bridge.core_pos_to_godot(float(position["x"]), float(position["y"]), float(position["z"]))
		position_text = "(%.2f, %.2f, %.2f) m" % [point.x, point.y, point.z]
	elif first.has("pose") and second.has("pose"):
		var a: Dictionary = first["pose"]["position"]
		var b: Dictionary = second["pose"]["position"]
		var point := bridge.core_pos_to_godot(
			(float(a["x"]) + float(b["x"])) * 0.5,
			(float(a["y"]) + float(b["y"])) * 0.5,
			(float(a["z"]) + float(b["z"])) * 0.5
		)
		position_label = "Entity midpoint (MovaraWorld)"
		position_text = "(%.2f, %.2f, %.2f) m" % [point.x, point.y, point.z]
	var summary := "%s ↔ %s" % [first_name, second_name]
	var details := "%s   %s\n%s   %s\n\nTick %d   Simulation time %.2f s\n%s   %s" % [
		first_name, first_speed, second_name, second_speed,
		int(contact.get("tick", snapshot_data.get("tick", 0))),
		float(contact.get("sim_time", snapshot_data.get("sim_time", 0.0))),
		position_label, position_text,
	]
	_event_feed.push("Contact: " + summary, "alert", "Details", _show_contact_details.bind(key, details))


func _show_contact_details(key: String, details: String) -> void:
	_detail_contact_key = key
	_contact_details.text = details
	_contact_clear_btn.disabled = _simulation_halted() or not _active_contact_keys.has(key)
	_contact_overlay.show()


func _reset_contact_ui() -> void:
	_active_contact_keys.clear()
	_contact_overlay.hide()
	_event_feed.clear()


func _build_light_theme() -> Theme:
	var t := Theme.new()
	var normal := StyleBoxFlat.new()
	normal.bg_color = Color(1.0, 1.0, 1.0, 1.0)
	normal.border_width_left = 1
	normal.border_width_right = 1
	normal.border_width_top = 1
	normal.border_width_bottom = 1
	normal.border_color = Color(0.79, 0.84, 0.89, 1.0)
	normal.set_corner_radius_all(6)
	normal.content_margin_left = 10
	normal.content_margin_right = 10
	normal.content_margin_top = 4
	normal.content_margin_bottom = 4

	var hover := normal.duplicate() as StyleBoxFlat
	hover.bg_color = Color(0.92, 0.95, 0.97, 1.0)
	hover.border_color = Color(0.09, 0.49, 0.47, 0.7)

	var pressed := normal.duplicate() as StyleBoxFlat
	pressed.bg_color = Color(0.86, 0.93, 0.92, 1.0)

	var disabled := normal.duplicate() as StyleBoxFlat
	disabled.bg_color = Color(0.95, 0.96, 0.98, 1.0)
	disabled.border_color = Color(0.86, 0.89, 0.93, 1.0)

	for cls in ["Button", "OptionButton", "MenuButton"]:
		t.set_stylebox("normal", cls, normal)
		t.set_stylebox("hover", cls, hover)
		t.set_stylebox("pressed", cls, pressed)
		t.set_stylebox("disabled", cls, disabled)
		t.set_color("font_color", cls, Color(0.09, 0.14, 0.21, 1.0))
		t.set_color("font_hover_color", cls, Color(0.05, 0.09, 0.15, 1.0))
		t.set_color("font_pressed_color", cls, Color(0.06, 0.46, 0.43, 1.0))
		t.set_color("font_hover_pressed_color", cls, Color(0.06, 0.46, 0.43, 1.0))
		t.set_color("font_focus_color", cls, Color(0.09, 0.14, 0.21, 1.0))
		t.set_color("font_disabled_color", cls, Color(0.58, 0.64, 0.72, 1.0))

	t.set_type_variation(&"ToolbarButton", &"Button")
	for state in ["normal", "hover", "pressed", "hover_pressed", "disabled"]:
		var style: StyleBoxFlat = t.get_stylebox("pressed" if state == "hover_pressed" else state, "Button").duplicate()
		style.content_margin_left = 6
		style.content_margin_right = 6
		t.set_stylebox(state, "ToolbarButton", style)
	_add_run_button_theme(t, &"PauseToolbarButton", Color("#fee2e2"), Color("#fca5a5"), Color("#b91c1c"), Color("#dc2626"))
	_add_run_button_theme(t, &"RunToolbarButton", Color("#ccfbf1"), Color("#5eead4"), Color("#0f766e"), Color("#0d9488"))

	var toggle_hover := normal.duplicate() as StyleBoxFlat
	toggle_hover.bg_color = Color("#eef2f6")
	var toggle_pressed := normal.duplicate() as StyleBoxFlat
	toggle_pressed.bg_color = Color("#e0f0ed")
	t.set_stylebox("normal", "CheckButton", normal)
	t.set_stylebox("hover", "CheckButton", toggle_hover)
	t.set_stylebox("pressed", "CheckButton", toggle_pressed)
	t.set_stylebox("hover_pressed", "CheckButton", toggle_hover)
	t.set_stylebox("disabled", "CheckButton", disabled)
	for variant in ["font_color", "font_hover_color", "font_pressed_color", "font_hover_pressed_color", "font_focus_color"]:
		t.set_color(variant, "CheckButton", Color("#1e293b"))
	t.set_color("font_disabled_color", "CheckButton", Color("#8292a4"))
	for checked in [true, false]:
		var icon_name := "checked" if checked else "unchecked"
		t.set_icon(icon_name, "CheckButton", _make_switch_icon(checked, false))
		t.set_icon(icon_name + "_disabled", "CheckButton", _make_switch_icon(checked, true))

	var popup := StyleBoxFlat.new()
	popup.bg_color = Color(0.985, 0.990, 0.996, 0.98)
	popup.set_border_width_all(1)
	popup.border_color = Color(0.82, 0.86, 0.91, 1.0)
	popup.set_corner_radius_all(6)
	popup.set_content_margin_all(5.0)
	popup.shadow_size = 6
	popup.shadow_offset = Vector2(0, 3)
	popup.shadow_color = Color(0.06, 0.10, 0.18, 0.09)
	t.set_stylebox("panel", "PopupMenu", popup)
	var popup_hover := StyleBoxFlat.new()
	popup_hover.bg_color = Color(0.88, 0.95, 0.98, 1.0)
	popup_hover.set_corner_radius_all(4)
	t.set_stylebox("hover", "PopupMenu", popup_hover)
	var separator := StyleBoxLine.new()
	separator.color = Color("#dce5ed")
	t.set_stylebox("separator", "PopupMenu", separator)
	t.set_color("font_color", "PopupMenu", Color(0.12, 0.17, 0.24))
	t.set_color("font_hover_color", "PopupMenu", Color(0.06, 0.10, 0.16))
	t.set_color("font_disabled_color", "PopupMenu", Color(0.55, 0.61, 0.69))
	t.set_color("font_accelerator_color", "PopupMenu", Color(0.42, 0.49, 0.58))
	t.set_color("font_separator_color", "PopupMenu", Color(0.42, 0.49, 0.58))

	var pb_bg := StyleBoxFlat.new()
	pb_bg.bg_color = Color(0.89, 0.92, 0.95, 1.0)
	pb_bg.corner_radius_top_left = 4
	pb_bg.corner_radius_top_right = 4
	pb_bg.corner_radius_bottom_left = 4
	pb_bg.corner_radius_bottom_right = 4
	var pb_fill := StyleBoxFlat.new()
	pb_fill.bg_color = Color(0.09, 0.49, 0.47, 1.0)
	pb_fill.corner_radius_top_left = 4
	pb_fill.corner_radius_top_right = 4
	pb_fill.corner_radius_bottom_left = 4
	pb_fill.corner_radius_bottom_right = 4
	t.set_stylebox("background", "ProgressBar", pb_bg)
	t.set_stylebox("fill", "ProgressBar", pb_fill)
	t.set_color("font_color", "ProgressBar", Color(0.09, 0.14, 0.21, 1.0))
	return t


func _add_run_button_theme(target: Theme, variation: StringName, background: Color, border: Color, foreground: Color, active: Color) -> void:
	target.set_type_variation(variation, &"ToolbarButton")
	var normal: StyleBoxFlat = target.get_stylebox("normal", "ToolbarButton").duplicate()
	normal.bg_color = background
	normal.border_color = border
	target.set_stylebox("normal", variation, normal)
	target.set_color("font_color", variation, foreground)
	target.set_color("icon_normal_color", variation, foreground)

	var highlighted := normal.duplicate() as StyleBoxFlat
	highlighted.bg_color = active
	highlighted.border_color = active
	for state in ["hover", "pressed", "hover_pressed"]:
		target.set_stylebox(state, variation, highlighted)
		target.set_color("font_%s_color" % state, variation, Color.WHITE)
		target.set_color("icon_%s_color" % state, variation, Color.WHITE)


func _make_switch_icon(checked: bool, disabled: bool) -> ImageTexture:
	var track := "#16847a" if checked else "#b9c5d1"
	if disabled:
		track = "#9eb8b7" if checked else "#d4dde6"
	var knob := 26 if checked else 10
	var svg := '<svg xmlns="http://www.w3.org/2000/svg" width="36" height="20" viewBox="0 0 36 20">' + (
		'<rect x="1" y="1" width="34" height="18" rx="9" fill="%s"/>' % track
	) + ('<circle cx="%d" cy="10.8" r="7" fill="#0f2930" opacity=".16"/>' % knob
	) + ('<circle cx="%d" cy="10" r="6.8" fill="#ffffff"/></svg>' % knob)
	var image := Image.new()
	if image.load_svg_from_string(svg) != OK:
		push_error("Could not load CheckButton switch icon")
		return null
	return ImageTexture.create_from_image(image)


func _make_button(label: String, callback: Callable, tip: String = "") -> Button:
	var btn := Button.new()
	btn.text = label
	btn.tooltip_text = tip
	btn.focus_mode = Control.FOCUS_NONE
	btn.pressed.connect(callback)
	return btn


func _make_toolbar_dropdown(english: String, chinese: String, icon_name: String, command: String) -> DropdownButton:
	var button := DropdownButton.new()
	button.configure(_toolbar_icons[icon_name], _toolbar_icons["chevron-down"])
	_localize_text(button.caption, english, chinese)
	button.pressed.connect(_command_palette.execute_command.bind(command))
	return button


func _populate_maps() -> void:
	_available_maps.clear()
	_available_maps.append({"id": BUILT_IN_MAP, "name": "Built-in Ring", "xodr": "", "glb": ""})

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
						"id": "map.%s.%s" % [rel.get_base_dir().trim_prefix("."), sub.to_snake_case()],
						"name": sub,
						"xodr": xodr_path,
						"glb": glb_path,
					})
			sub = dir.get_next()
		dir.list_dir_end()
	for index in _available_maps.size():
		var name_text := String(_available_maps[index]["name"])
		var title_zh := "内置环路" if String(_available_maps[index]["xodr"]).is_empty() else name_text
		_command_palette.register_command(_map_command_id(index), "Map", "地图", name_text, title_zh,
			["switch", "scenario", "切换", "场景"], _on_map_selected.bind(index))


func _map_command_id(index: int) -> String:
	return _available_maps[index]["id"]


func _on_map_selected(index: int) -> void:
	if index < 0 or index >= _available_maps.size():
		return
	if not _critical_sync_fault.is_empty() or _loading_overlay.visible:
		return
	await _start_local_map(_map_command_id(index), _client_config.values["connection"]["last_traffic_model"])


func _set_loading(active: bool, text: String = "", indeterminate: bool = true) -> void:
	if _loading_overlay == null:
		return
	_loading_overlay.visible = active
	if active:
		_set_hud_layout_editing(false)
		_loading_label.text = text
		_loading_bar.indeterminate = indeterminate
	elif _quit_pending:
		_quit_client.call_deferred()


func _load_opendrive_package(map_name: String, xodr_path: String, glb_path: String) -> bool:
	_notice_banner.visible = false
	var was_running := is_running
	is_running = false
	_set_loading(true, "1/3 · Parsing OpenDRIVE (%s)..." % map_name, true)
	await get_tree().process_frame

	if not bridge.load_opendrive_map(xodr_path, 24, FIXED_DT, DEFAULT_SEED):
		_set_loading(false)
		is_running = was_running
		_notice_label.text = "Failed to load OpenDRIVE `%s`: %s" % [map_name, bridge.last_error()]
		_notice_banner.visible = true
		return false

	_critical_sync_fault = ""
	snapshot_data = {}
	prev_snapshot_data = {}
	_reset_contact_ui()
	_scene_3d.clear_entities()
	_active_remote_address = ""
	ego_entity_id = bridge.get_ego_entity_id()
	is_manual_ego = false
	_scene_3d.ego_vehicle.set_manual_enabled(false)
	map_data = {"opendrive": map_name}
	var net: Dictionary = JSON.parse_string(bridge.get_opendrive_network_json())
	_tactical_2d.set_opendrive_network(net)

	var glb_mb := 0.0
	if FileAccess.file_exists(glb_path):
		var fa := FileAccess.open(glb_path, FileAccess.READ)
		if fa != null:
			glb_mb = float(fa.get_length()) / (1024.0 * 1024.0)
			fa.close()

	var size_tag := "%.1f MB" % glb_mb if glb_mb > 0.0 else "3D asset"
	_set_loading(true, "2/3 · Loading %s (%s · 0.0s)..." % [map_name, size_tag], true)
	await get_tree().process_frame

	var worker := Thread.new()
	var start_ms := Time.get_ticks_msec()
	worker.start(_scene_3d.parse_glb_to_state.bind(glb_path))
	while worker.is_alive():
		var elapsed_s := float(Time.get_ticks_msec() - start_ms) / 1000.0
		_set_loading(true, "2/3 · Loading %s (%s · %.1fs)..." % [map_name, size_tag, elapsed_s], true)
		await get_tree().process_frame
	var parsed: Dictionary = worker.wait_to_finish()

	_set_loading(true, "3/3 · Building road colliders (%s)..." % map_name, true)
	await get_tree().process_frame

	var load_res := _scene_3d.mount_parsed_glb(parsed)
	if not bool(load_res.get("ok", false)):
		_notice_label.text = "3D scene notice (%s): %s" % [map_name, String(load_res.get("error", ""))]
		_notice_banner.visible = true

	prev_snapshot_data = {}
	_sync_environment_preset()
	_render_views(0.0, 1.0)
	_set_loading(false)
	is_running = true
	_sync_error_banner()
	_refresh_labels()
	return true


func _init_local() -> bool:
	_notice_banner.visible = false
	if not bridge.init_local(FIXED_DT, DEFAULT_SEED):
		_sync_error_banner()
		return false
	_active_remote_address = ""
	_on_backend_ready()
	return true


func _connect_remote(addr: String) -> String:
	if bridge.is_remote() and addr == _active_remote_address:
		return ""
	# Preserve the active session if the new connection or its handshake fails.
	var candidate := MovaraBridge.new()
	if not candidate.connect_remote(addr, "godot-client", "Controller"):
		return candidate.last_error()
	bridge = candidate
	_active_remote_address = addr
	_notice_banner.visible = false
	_on_backend_ready()
	return ""


func _show_remote_error(error: String) -> void:
	_notice_label.text = _text("Remote connect failed: ", "远端连接失败：") + error
	_notice_banner.visible = true


func _on_backend_ready() -> void:
	_critical_sync_fault = ""
	ego_entity_id = bridge.get_ego_entity_id()
	is_manual_ego = false
	_scene_3d.ego_vehicle.set_manual_enabled(false)
	map_data = JSON.parse_string(bridge.get_map_json())
	_tactical_2d.set_map_data(map_data)
	_scene_3d.build_from_map(bridge, map_data)
	_reset_contact_ui()
	prev_snapshot_data = {}
	_sync_environment_preset()
	_render_views(0.0, 1.0)
	_sync_error_banner()
	_refresh_labels()


func _unhandled_key_input(event: InputEvent) -> void:
	if _command_palette.visible or _launcher.visible or not event is InputEventKey or not event.pressed or event.echo:
		return
	if _hud_layout_editor.active and event.keycode != KEY_F2:
		return
	if not event.ctrl_pressed and not event.alt_pressed and not event.meta_pressed:
		if _command_palette.execute_shortcut(event.keycode):
			get_viewport().set_input_as_handled()


func _physics_process(delta: float) -> void:
	if _scene_3d != null and _scene_3d.ego_vehicle != null:
		_scene_3d.ego_vehicle.set_simulation_paused(not is_running or _simulation_halted())
	if bridge == null or map_data.is_empty() or _simulation_halted():
		_update_takeover_intent(0.0, false, false)
		_sync_error_banner()
		return

	var accepts_controls := not (_command_palette.visible or _launcher.visible or _hud_layout_editor.active or _loading_overlay.visible)
	var can_take_over := is_running and accepts_controls and not is_manual_ego and not _scene_3d.ego_vehicle.locked_by_contact
	if can_take_over:
		var left := Input.is_key_pressed(KEY_A) or Input.is_key_pressed(KEY_LEFT)
		var right := Input.is_key_pressed(KEY_D) or Input.is_key_pressed(KEY_RIGHT)
		_update_takeover_intent(delta, Input.is_key_pressed(KEY_S) or Input.is_key_pressed(KEY_DOWN), left != right)
	else:
		_update_takeover_intent(0.0, false, false)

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

	_step_accum += delta
	var stepped := false
	while _step_accum >= FIXED_DT:
		_step_accum -= FIXED_DT
		prev_snapshot_data = snapshot_data
		if not _advance_core_step():
			break
		stepped = true
	if stepped:
		_refresh_labels()


func _process(delta: float) -> void:
	if _driving_audio != null and _driving_audio.playing:
		var cluster := _scene_3d.ego_vehicle._cluster
		var weather: Dictionary = _client_config.values["environment"]
		_driving_audio.update_driving(cluster.speed_kmh / 3.6,
			is_running and not _launcher.visible and not _loading_overlay.visible and not map_data.is_empty(),
			cluster.left_on or cluster.right_on, weather["weather_preset"], weather["precip_intensity"])
	if _telemetry_panel.visible and _telemetry_fps != Engine.get_frames_per_second():
		_refresh_telemetry()
	if bridge == null or not _critical_sync_fault.is_empty() or snapshot_data.is_empty() or (_loading_overlay != null and _loading_overlay.visible):
		return
	var alpha := clampf(_step_accum / FIXED_DT, 0.0, 1.0) if is_running else 1.0
	_render_views(delta, alpha)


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
	if _pull_snapshot(false, true):
		return true
	is_running = false
	_refresh_labels()
	return false


func _pull_snapshot(reset_prev: bool, verify_manual_pose: bool = false) -> bool:
	var raw := bridge.get_snapshot_json()
	var parsed: Variant = JSON.parse_string(raw) if not raw.is_empty() else null
	if not parsed is Dictionary:
		if verify_manual_pose and is_manual_ego:
			_halt_for_sync_fault("Core/Godot sync fault (invalid Core snapshot)")
		else:
			_sync_error_banner()
		return false
	for entity in parsed.get("entities", []):
		if entity.get("kind") == "EgoVehicle":
			ego_entity_id = int(entity["id"])
	if verify_manual_pose and is_manual_ego and not _check_ego_sync(parsed):
		return false
	snapshot_data = parsed
	_scene_3d.sync_environment(snapshot_data.get("environment", {}) if _using_core_environment_params else {})
	if _env_panel.visible:
		_refresh_environment_summary()
	if reset_prev or prev_snapshot_data.is_empty():
		prev_snapshot_data = snapshot_data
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


func _render_views(delta: float, alpha: float) -> void:
	_tactical_2d.set_snapshot_data(snapshot_data, prev_snapshot_data, alpha)
	_scene_3d.sync_snapshot(bridge, snapshot_data, delta, prev_snapshot_data, alpha)
	_update_windshield_hud()
	if _hud_layout_editor.active:
		_refresh_physical_mirror_markers()


func _in_driver_view() -> bool:
	return is_3d_view and is_driver_cam


func _update_driver_projection() -> void:
	if _viewport_display == null or _scene_3d == null:
		return
	var vertical_fov := float(_client_config.values["cockpit"]["vertical_fov_deg"])
	_scene_3d.set_driver_fov(vertical_fov)
	_viewport_display.visible = is_3d_view
	_viewport_3d.render_target_update_mode = SubViewport.UPDATE_ALWAYS if is_3d_view else SubViewport.UPDATE_DISABLED
	var stage_size := (_viewport_3d.get_parent() as Control).size
	_viewport_3d.size = Vector2i(maxi(2, roundi(stage_size.x)), maxi(2, roundi(stage_size.y)))
	if _slider_labels.has("vertical_fov_deg"):
		_update_slider_label("vertical_fov_deg", vertical_fov)


func _toggle_view() -> void:
	is_3d_view = not is_3d_view
	_apply_view_mode()


func _toggle_camera_mode() -> void:
	is_3d_view = true
	_set_driver_view(not is_driver_cam)


func _set_driver_view(enabled: bool) -> void:
	is_driver_cam = enabled
	_apply_view_mode()


func _apply_view_mode() -> void:
	_tactical_2d.visible = not is_3d_view
	_scene_3d.set_driver_cockpit_mode(_in_driver_view())
	_update_driver_projection()
	_refresh_cockpit_interaction()
	_refresh_side_mirrors()
	_refresh_windshield_hud()
	_refresh_labels()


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
	prev_snapshot_data = snapshot_data
	if _advance_core_step():
		prev_snapshot_data = snapshot_data
		_render_views(FIXED_DT, 1.0)
	_refresh_labels()


func _do_reset() -> void:
	if map_data.is_empty() or _loading_overlay.visible:
		return
	if bridge.reset():
		_critical_sync_fault = ""
		is_manual_ego = false
		_reset_contact_ui()
		_scene_3d.clear_entities()
		_scene_3d.ego_vehicle.set_manual_enabled(false)
		is_running = true
		_step_accum = 0.0
		_sync_environment_preset()
		_send_traffic_params(true)
		_send_traffic_heterogeneity()
		_render_views(0.0, 1.0)
		_push_sim_event("Scenario reset", "info")
	_sync_error_banner()
	_refresh_labels()


func _push_sim_event(text: String, level: String = "info") -> void:
	if _event_feed != null:
		_event_feed.push(text, level)


func _get_ego_godot_velocity() -> Vector3:
	for e in snapshot_data.get("entities", []):
		if String(e.get("kind", "")) == "EgoVehicle":
			var velocity: Variant = e.get("linear_velocity")
			if velocity is Dictionary:
				return bridge.core_pos_to_godot(float(velocity["x"]), float(velocity["y"]), float(velocity["z"]))
			var spd := float(e.get("speed", 0.0))
			return _scene_3d.ego_vehicle.global_transform.basis.x.normalized() * spd
	return Vector3.ZERO


func _update_takeover_intent(delta: float, brake_pressed: bool, steering_pressed: bool) -> void:
	var previous := maxf(_brake_hold, _steering_hold)
	_brake_hold = _brake_hold + delta if brake_pressed else 0.0
	_steering_hold = _steering_hold + delta if steering_pressed else 0.0
	if previous < DRIVER_TAKEOVER_HOLD and maxf(_brake_hold, _steering_hold) >= DRIVER_TAKEOVER_HOLD:
		_toggle_ego_mode(true)


func _shift_ego_gear(direction: int) -> void:
	if ego_entity_id < 0 or _simulation_halted() or _loading_overlay.visible:
		return
	if not is_manual_ego:
		_push_sim_event(_text("Switch to Jolt to change gear", "切换至 Jolt 手动驾驶后可换挡"))
		return
	var vehicle := _scene_3d.ego_vehicle
	if vehicle.locked_by_contact:
		return
	if not vehicle.shift_gear(direction):
		_push_sim_event(_text("Slow below 1.0 m/s to select P or R", "低于 1.0 米/秒后可挂入 P 或 R 挡"), "alert")
	_update_windshield_hud()


func _toggle_ego_mode(driver_takeover: bool = false) -> void:
	if ego_entity_id < 0 or _simulation_halted() or _loading_overlay.visible:
		return
	var next_manual := not is_manual_ego
	var mode_str := "ExternalPhysics" if next_manual else "CoreRuleCruise"
	if bridge.set_ego_control_mode(ego_entity_id, mode_str):
		is_manual_ego = next_manual
		var vehicle := _scene_3d.ego_vehicle
		if next_manual and bridge.is_opendrive_mode():
			var pos := vehicle.global_position
			pos.y = maxf(pos.y, _scene_3d.snap_to_road_y(pos) + 0.04)
			vehicle.global_position = pos
		var init_vel := _get_ego_godot_velocity() if is_manual_ego else Vector3.ZERO
		vehicle.set_simulation_paused(not is_running or _simulation_halted())
		vehicle.set_manual_enabled(is_manual_ego, init_vel)
		if _driving_audio != null and is_manual_ego:
			_driving_audio.play_cue(false)
		if driver_takeover:
			_push_sim_event(_text("Driver takeover (Jolt Manual)", "驾驶员已接管（Jolt 手动）"), "alert")
		else:
			_push_sim_event(_text("Control: Jolt Manual", "驾驶控制：Jolt 手动") if is_manual_ego else _text("Control: Auto Cruise", "驾驶控制：自动巡航"))
		_refresh_labels()
	else:
		_notice_label.text = bridge.last_error()
		_notice_banner.visible = true
		_sync_error_banner()


func _do_clear_contact() -> void:
	if map_data.is_empty() or _simulation_halted():
		return
	var contacts: Array = snapshot_data.get("active_contacts", [])
	for c in contacts:
		bridge.clear_contact(int(c["first"]))
	if not contacts.is_empty():
		_contact_overlay.hide()
		_push_sim_event("Contact cleared — vehicle unlocked", "info")
	_pull_snapshot(true)
	_render_views(0.0, 1.0)
	_sync_error_banner()
	_refresh_labels()


func _make_settings_panel() -> VBoxContainer:
	var panel := PanelContainer.new()
	panel.z_index = 24
	var style := StyleBoxFlat.new()
	style.bg_color = Color("#f8fbff")
	style.set_corner_radius_all(6)
	style.set_border_width_all(1)
	style.border_color = Color(0.06, 0.10, 0.18, 0.12)
	style.shadow_size = 6
	style.shadow_offset = Vector2(0, 2)
	style.shadow_color = Color(0.06, 0.10, 0.18, 0.08)
	style.set_content_margin_all(12)
	panel.add_theme_stylebox_override("panel", style)
	add_child(panel)
	panel.hide()
	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation", 7)
	panel.add_child(column)
	return column


func _build_environment_panel() -> void:
	var column := _make_settings_panel()
	_env_panel = column.get_parent() as PanelContainer
	_sun_buttons = _add_environment_options(column, "Sun / Time", "光照时段", SUN_PRESETS, _sun_index, "sun")
	_weather_buttons = _add_environment_options(column, "Weather", "天气", WEATHER_PRESETS, _weather_index, "weather")
	column.add_child(HSeparator.new())
	_add_settings_slider(column, "Sun Elevation", "太阳高度", "sun_elevation_deg", -15.0, 80.0, 1.0)
	_add_settings_slider(column, "Fog Density", "雾浓度", "fog_visibility_m", 0.0, 100.0, 1.0)
	_add_settings_slider(column, "Rain / Snow / Dust", "雨雪／沙尘强度", "precip_intensity", 0.0, 1.0, 0.01)
	_add_settings_slider(column, "Cloud Cover", "云量", "cloud_cover", 0.0, 1.0, 0.01)
	_env_summary = _make_panel_label(column)
	resized.connect(_position_panels)


func _build_cockpit_panel() -> void:
	var column := _make_settings_panel()
	_cockpit_panel = column.get_parent() as PanelContainer
	_cockpit_panel.custom_minimum_size.x = 380
	_driver_view_toggle = _add_panel_toggle(column, "Driver Cockpit", "座舱视角", _set_driver_view)
	var model_row := HBoxContainer.new()
	column.add_child(model_row)
	var model_label := _make_panel_label(model_row)
	_localize_text(model_label, "Vehicle Model", "座舱车型")
	_ego_model_picker = OptionButton.new()
	_ego_model_picker.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	model_row.add_child(_ego_model_picker)
	var models := _scene_3d.ego_vehicle.cockpit_models()
	for id in models:
		_ego_model_picker.add_item(models[id])
		_ego_model_picker.set_item_metadata(_ego_model_picker.item_count - 1, id)
	_ego_model_picker.disabled = models.is_empty()
	_ego_model_picker.item_selected.connect(func(index: int) -> void:
		_select_ego_model(String(_ego_model_picker.get_item_metadata(index)), true))
	column.add_child(HSeparator.new())
	_add_settings_slider(column, "Vertical FOV", "竖直视野", "vertical_fov_deg", 45.0, 90.0, 1.0, "cockpit")
	column.add_child(HSeparator.new())
	_hide_wheel_toggle = _add_panel_toggle(column, "Hide Steering Wheel", "隐藏方向盘", _on_steering_wheel_changed)
	_side_mirrors_toggle = _add_panel_toggle(column, "Virtual Mirrors", "虚拟后视镜", _on_side_mirrors_changed)
	_windshield_hud_toggle = _add_panel_toggle(column, "Windshield HUD", "前挡抬头显示", _on_windshield_hud_changed)
	_headlight_button = _make_button("Headlights", _command_palette.execute_command.bind("ego.headlights"))
	column.add_child(_headlight_button)
	column.add_child(HSeparator.new())
	_immersive_toggle = _add_panel_toggle(column, "Immersive Driving", "沉浸驾驶", _on_cockpit_display_changed.bind("immersive_driving"))
	_telemetry_toggle = _add_panel_toggle(column, "Show Telemetry", "显示状态数据", _on_cockpit_display_changed.bind("show_telemetry"))
	_hint_toggle = _add_panel_toggle(column, "Show Key Hints", "显示操作提示", _on_cockpit_display_changed.bind("show_key_hints"))
	_bubble_toggle = _add_panel_toggle(column, "Show Sim Bubbles", "显示仿真通知", _on_cockpit_display_changed.bind("show_sim_bubbles"))
	for control in [_hide_wheel_toggle, _side_mirrors_toggle, _windshield_hud_toggle, _immersive_toggle,
		_telemetry_toggle, _hint_toggle, _bubble_toggle]:
		_cockpit_controls.append(control)
	column.add_child(HSeparator.new())
	var edit_layout := _make_button("Edit HUD Layout", _command_palette.execute_command.bind("view.edit_layout"))
	_localize_text(edit_layout, "Edit HUD Layout", "编辑界面布局")
	column.add_child(edit_layout)
	_calibration_toggle = Button.new()
	_calibration_toggle.toggle_mode = true
	_calibration_toggle.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_localize_text(_calibration_toggle, "Calibration ▸", "位置校准 ▸")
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
		_add_settings_slider(calibration, row[1], row[2], row[0], limits.x, limits.y, 0.01, "cockpit")
	var reset := _make_button("Reset Calibration", _reset_cockpit_calibration)
	_localize_text(reset, "Reset Calibration", "重置校准")
	calibration.add_child(reset)


func _select_ego_model(id: String, save: bool) -> void:
	var vehicle := _scene_3d.ego_vehicle
	var changed := id != vehicle.ego_model
	if changed and not vehicle.set_ego_model(id):
		_push_sim_event(_text("Could not load vehicle model: ", "无法加载座舱车型：") + id, "warn")
	else:
		if changed:
			_apply_cockpit_calibration()
			_refresh_side_mirrors()
		if save:
			_schedule_settings_save()
	_client_config.values["cockpit"]["ego_model"] = vehicle.ego_model
	for index in _ego_model_picker.item_count:
		if _ego_model_picker.get_item_metadata(index) == vehicle.ego_model:
			_ego_model_picker.select(index)
			break


func _set_calibration_expanded(expanded: bool) -> void:
	_calibration_scroll.visible = expanded
	var arrow := " ▾" if expanded else " ▸"
	_localize_text(_calibration_toggle, "Calibration" + arrow, "位置校准" + arrow)
	_cockpit_panel.reset_size()
	_position_panels.call_deferred()


func _apply_cockpit_calibration() -> void:
	var cockpit: Dictionary = _client_config.values["cockpit"]
	_scene_3d.set_cockpit_calibration(
		Vector3(cockpit["seat_offset_x"], cockpit["seat_offset_y"], cockpit["seat_offset_z"]),
		Vector3(cockpit["center_mirror_x"], cockpit["center_mirror_y"], cockpit["center_mirror_z"]),
		cockpit["center_mirror_scale"]
	)


func _reset_cockpit_calibration() -> void:
	for key in ClientConfig.COCKPIT_CALIBRATION_LIMITS:
		_client_config.values["cockpit"][key] = ClientConfig.DEFAULTS["cockpit"][key]
	_refresh_settings_controls()
	_apply_cockpit_calibration()
	_schedule_settings_save()


func _build_traffic_panel() -> void:
	var column := _make_settings_panel()
	_traffic_panel = column.get_parent() as PanelContainer
	_traffic_panel.custom_minimum_size.x = 365
	var model_row := HBoxContainer.new()
	column.add_child(model_row)
	for preset in ["IdmStandard", "Krauss", "Gipps"]:
		var title: String = "IDM" if preset == "IdmStandard" else preset
		var button := _make_button(title, _command_palette.execute_command.bind(_traffic_command_id(preset)))
		button.toggle_mode = true
		button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		model_row.add_child(button)
		_traffic_family_buttons[preset] = button

	var style_row := HBoxContainer.new()
	column.add_child(style_row)
	var styles := ["IdmCautious", "IdmStandard", "IdmAggressive"]
	var english := ["Cautious", "Standard", "Aggressive"]
	var chinese := ["保守", "标准", "激进"]
	for index in styles.size():
		var button := _make_button(english[index], _select_traffic_style.bind(styles[index]))
		_localize_text(button, english[index], chinese[index])
		button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		style_row.add_child(button)
	column.add_child(HSeparator.new())
	_add_settings_slider(column, "Time Headway T (s)", "车头时距 T (秒)", "time_headway_s", 0.4, 4.0, 0.1, "traffic")
	_add_settings_slider(column, "Min Gap s₀ (m)", "最小净距 s₀ (米)", "min_gap_m", 0.8, 8.0, 0.1, "traffic")
	_add_settings_slider(column, "Max Accel a", "最大加速度 a", "max_accel", 0.5, 6.0, 0.1, "traffic")
	_add_settings_slider(column, "Comfort Decel b", "舒适减速度 b", "comfort_decel", 1.0, 8.0, 0.1, "traffic")
	_add_settings_slider(column, "Heterogeneity", "车流多样性", "heterogeneity", 0.0, 1.0, 0.01, "traffic")
	_traffic_keep_clear = _add_panel_toggle(column, "Junction Keep-Clear", "保持路口畅通", _on_keep_clear_changed)
	_traffic_status = _make_panel_label(column)
	_traffic_status.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART


func _add_panel_toggle(column: VBoxContainer, english: String, chinese: String, callback: Callable) -> CheckButton:
	var button := CheckButton.new()
	_localize_text(button, english, chinese)
	button.focus_mode = Control.FOCUS_NONE
	button.toggled.connect(callback)
	column.add_child(button)
	return button


func _make_panel_label(column: Container) -> Label:
	var label := Label.new()
	label.add_theme_font_size_override("font_size", 12)
	label.add_theme_color_override("font_color", Color("#596e81"))
	column.add_child(label)
	return label


func _add_settings_slider(column: VBoxContainer, title: String, title_zh: String, key: String, minimum: float, maximum: float, step: float, section: String = "environment") -> void:
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 10)
	column.add_child(row)
	var label := Label.new()
	_localize_text(label, title, title_zh)
	label.custom_minimum_size.x = 143
	label.add_theme_font_size_override("font_size", 13)
	label.add_theme_color_override("font_color", Color("#243a50"))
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
	if section == "cockpit":
		_cockpit_controls.append(slider)
	row.add_child(slider)
	_sliders[key] = slider
	var value := Label.new()
	value.custom_minimum_size.x = 112 if key == "vertical_fov_deg" else 42
	value.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	value.add_theme_font_size_override("font_size", 13)
	value.add_theme_color_override("font_color", Color("#476479"))
	row.add_child(value)
	_slider_labels[key] = value


func _on_settings_slider_changed(value: float, key: String, section: String) -> void:
	_client_config.values[section][key] = lerpf(2000.0, 30.0, value / 100.0) if key == "fog_visibility_m" else value
	match section:
		"cockpit":
			if key == "vertical_fov_deg":
				_update_driver_projection()
			else:
				_apply_cockpit_calibration()
		"traffic":
			if key == "heterogeneity":
				_refresh_traffic_controls()
				_send_traffic_heterogeneity()
			else:
				_send_traffic_params(false)
		_:
			_apply_environment_controls(true)
			_refresh_environment_summary()
	_update_slider_label(key, value)
	_schedule_settings_save()


func _update_slider_label(key: String, value: float) -> void:
	var label: Label = _slider_labels[key]
	match key:
		"sun_elevation_deg":
			label.text = "%d°" % roundi(value)
		"vertical_fov_deg":
			var aspect := float(_viewport_3d.size.x) / float(_viewport_3d.size.y)
			var horizontal_fov := rad_to_deg(2.0 * atan(tan(deg_to_rad(value) * 0.5) * aspect))
			label.text = "V: %d° · H: %d°" % [roundi(value), roundi(horizontal_fov)]
		"fog_visibility_m":
			label.text = "%d%%" % roundi(value)
		"precip_intensity", "cloud_cover", "heterogeneity":
			label.text = "%d%%" % roundi(value * 100.0)
		"center_mirror_scale":
			label.text = "%.2f×" % value
		_:
			label.text = "%+.2f m" % value if ClientConfig.COCKPIT_CALIBRATION_LIMITS.has(key) else "%.1f" % value


func _refresh_settings_controls() -> void:
	for key in _sliders:
		var slider: HSlider = _sliders[key]
		var value := float(_client_config.values[slider.get_meta("settings_section")][key])
		if key == "fog_visibility_m":
			value = inverse_lerp(2000.0, 30.0, value) * 100.0
		slider.set_value_no_signal(value)
		_update_slider_label(key, slider.value)
	for index in _sun_buttons.size():
		_sun_buttons[index].set_pressed_no_signal(index == _sun_index)
	for index in _weather_buttons.size():
		_weather_buttons[index].set_pressed_no_signal(index == _weather_index)
	_refresh_environment_summary()
	_refresh_traffic_controls()


func _add_environment_options(
	column: VBoxContainer,
	title: String,
	title_zh: String,
	options: Array[String],
	selected: int,
	command_group: String
) -> Array[Button]:
	var label := Label.new()
	_localize_text(label, title, title_zh)
	label.add_theme_font_size_override("font_size", 13)
	label.add_theme_color_override("font_color", Color("#243a50"))
	column.add_child(label)
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 4)
	column.add_child(row)
	var group := ButtonGroup.new()
	var active := StyleBoxFlat.new()
	active.bg_color = Color("#d7eeeb")
	active.border_color = Color("#79b6b0")
	active.set_border_width_all(1)
	active.set_corner_radius_all(6)
	var buttons: Array[Button] = []
	for index in options.size():
		var command_id := command_group + "." + options[index].to_lower()
		var button := _make_button(_command_palette.command_title(command_id), _command_palette.execute_command.bind(command_id))
		button.custom_minimum_size.x = 74
		button.toggle_mode = true
		button.button_group = group
		button.button_pressed = index == selected
		button.add_theme_stylebox_override("pressed", active)
		button.add_theme_stylebox_override("hover_pressed", active)
		row.add_child(button)
		buttons.append(button)
	return buttons


func _settings_panels() -> Array[PanelContainer]:
	return [_env_panel, _cockpit_panel, _traffic_panel]


func _panel_anchor(panel: PanelContainer) -> Control:
	if panel == _env_panel:
		return _btn_env
	if panel == _cockpit_panel:
		return _btn_cockpit
	return _btn_traffic


func _hide_settings_panels() -> void:
	for panel in _settings_panels():
		panel.hide()


func _toggle_environment_panel() -> void:
	_toggle_panel("environment")


func _toggle_panel(kind: String) -> void:
	var target := _env_panel
	if kind == "cockpit":
		if not is_3d_view:
			return
		target = _cockpit_panel
	elif kind == "traffic":
		target = _traffic_panel
	var open := not target.visible
	_hide_settings_panels()
	if open:
		target.show()
		target.reset_size()
		_refresh_cockpit_interaction()
		_refresh_traffic_controls()
		_position_panels.call_deferred()


func _position_panels() -> void:
	if _env_panel == null or _traffic_panel == null:
		return
	for panel in _settings_panels():
		if not panel.visible:
			continue
		var trigger := _panel_anchor(panel).get_global_rect()
		var y := trigger.end.y + 6.0
		if panel == _cockpit_panel and _calibration_scroll.visible:
			var fixed_height := panel.get_combined_minimum_size().y - _calibration_scroll.get_combined_minimum_size().y
			var content_height := (_calibration_scroll.get_child(0) as Control).get_combined_minimum_size().y
			var scroll_height := clampf(size.y - y - fixed_height - 8.0, 48.0, content_height)
			if not is_equal_approx(_calibration_scroll.custom_minimum_size.y, scroll_height):
				_calibration_scroll.custom_minimum_size.y = scroll_height
				panel.reset_size()
		panel.global_position = Vector2(
			clampf(trigger.end.x - panel.size.x, 8.0, maxf(8.0, size.x - panel.size.x - 8.0)),
			y
		)


func _input(event: InputEvent) -> void:
	if _hud_layout_editor != null and _hud_layout_editor.active and event.is_action_pressed("ui_cancel"):
		_set_hud_layout_editing(false)
		get_viewport().set_input_as_handled()
		return
	if event is InputEventKey and event.pressed and not event.echo and event.ctrl_pressed and not event.alt_pressed:
		if (event.keycode == KEY_K and not event.shift_pressed) or (event.keycode == KEY_P and event.shift_pressed):
			_command_palette.execute_command("ui.commands")
			get_viewport().set_input_as_handled()
			return
	for panel in _settings_panels():
		if panel == null or not panel.visible:
			continue
		if event is InputEventMouseButton and event.pressed:
			if not panel.get_global_rect().has_point(event.position) and not _panel_anchor(panel).get_global_rect().has_point(event.position):
				panel.hide()
		elif event.is_action_pressed("ui_cancel"):
			panel.hide()
			get_viewport().set_input_as_handled()


func _select_sun(index: int) -> void:
	_sun_index = index
	var environment: Dictionary = _client_config.values["environment"]
	environment["sun_preset"] = SUN_PRESETS[index]
	environment["sun_elevation_deg"] = [22.0, 56.0, 13.0, 6.0, -12.0][index]
	if _weather_index == 0:
		environment["fog_visibility_m"] = 1200.0 if SUN_PRESETS[index] == "Night" else 2000.0
		environment["cloud_cover"] = 0.25 if SUN_PRESETS[index] == "Night" else 0.15
	_sync_environment_preset()
	_refresh_settings_controls()
	_schedule_settings_save()


func _select_weather(index: int) -> void:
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
	_sync_environment_preset()
	_refresh_settings_controls()
	_schedule_settings_save()


func _refresh_environment_summary() -> void:
	var visibility := float(_client_config.values["environment"]["fog_visibility_m"])
	var grip := _scene_3d.ego_vehicle.surface_friction_scale
	_env_summary.text = _text("Grip μ: %.2f · Visibility: %.0f m", "附着 μ %.2f · 能见度 %.0f 米") % [grip, visibility]


func _sync_environment_preset() -> void:
	_apply_environment_controls(true)
	if map_data.is_empty() or not _critical_sync_fault.is_empty() or bridge.is_remote():
		return
	if not bridge.has_method("set_environment_params") and bridge.has_method("set_environment_preset"):
		var weather := WEATHER_PRESETS[_weather_index]
		if weather == "Sandstorm":
			weather = "Fog"
		if not bool(bridge.call("set_environment_preset", weather, SUN_PRESETS[_sun_index])):
			_notice_label.text = "Environment preset failed: " + bridge.last_error()
			_notice_banner.show()
	_pull_snapshot(true)


func _apply_environment_controls(send_to_core: bool) -> void:
	var environment: Dictionary = _client_config.values["environment"]
	_scene_3d.set_environment_controls(environment)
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
	if not applied:
		_notice_label.text = "Environment update failed: " + bridge.last_error()
		_notice_banner.show()


func _send_environment_params(environment: Dictionary, weather: String) -> bool:
	var intensity: float = environment["precip_intensity"]
	var azimuth: float = [-68.0, 35.0, 118.0, 138.0, 160.0][_sun_index]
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
		var error := _connect_remote(_client_config.values["connection"]["remote_address"])
		if not error.is_empty():
			_show_remote_error(error)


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
	_btn_play.disabled = halted
	_menu_disabled("sim.run", halted)
	_menu_disabled("sim.step", halted)
	_error_banner.visible = halted
	if not halted:
		return
	_error_banner.add_theme_stylebox_override("panel", _critical_error_style if critical else _error_style)
	_error_label.add_theme_color_override("font_color", Color.WHITE if critical else Color("#991b1b"))
	_error_label.text = "[CRITICAL] " + _critical_sync_fault if critical else "HALTED: " + bridge.last_error()


func _refresh_labels() -> void:
	_btn_view.text = "3D" if is_3d_view else "2D"
	_btn_play.text = _text("Pause", "暂停") if is_running else _text("Run", "运行")
	_btn_play.icon = _toolbar_icons.get("pause" if is_running else "play")
	_btn_play.theme_type_variation = &"PauseToolbarButton" if is_running else &"RunToolbarButton"
	_btn_mode.text = _text("Jolt", "手动") if is_manual_ego else _text("Auto", "自动")
	var critical := not _critical_sync_fault.is_empty()
	_btn_mode.disabled = critical
	_menu_disabled("control.toggle", critical)
	_menu_disabled("backend.toggle", critical)

	var contacts: Array = snapshot_data.get("active_contacts", [])
	var has_contact := not contacts.is_empty()
	_menu_disabled("contact.clear", critical or not has_contact)
	if _contact_border != null:
		_contact_border.visible = has_contact
	var current_keys: Dictionary = {}
	for contact in contacts:
		var key := _contact_key(contact)
		current_keys[key] = true
		if not _active_contact_keys.has(key):
			_announce_contact(contact, key)
	_active_contact_keys = current_keys
	_contact_clear_btn.disabled = critical or not current_keys.has(_detail_contact_key)

	_refresh_telemetry()

	if is_3d_view:
		_hint_label.text = _text("Tab 2D/3D · F Cam · M Auto/Jolt · WASD Drive · Z/X Gear · L Lights · Space Run · R Reset",
			"Tab 二维／三维 · F 视角 · M 自动／手动 · WASD 驾驶 · Z/X 换挡 · L 车灯 · 空格运行 · R 重置")
	else:
		_hint_label.text = "Wheel Zoom · RMB Pan · Tab 2D/3D · F Driver · Space Run · R Reset"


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
		print("PASS: %s (.xodr + .glb loaded, road_colliders=%d, flipped_fixed=%s, active_vehicles=%d)" % [
			name_str, colliders, str(res.get("flipped_fixed", false)), snapshot_data.get("entities", []).size()
		])
	print("OPENDRIVE_VERIFY_OK")
	get_tree().quit(0)
