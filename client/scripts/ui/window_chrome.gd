extends PanelContainer

const DropdownButton := preload("res://scripts/ui/ui_dropdown_button.gd")
const ClientIcons := preload("res://scripts/ui/client_icons.gd")
const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const CommandPalette := preload("res://scripts/command_palette.gd")
const WINDOW_RESIZE_MARGIN := 6.0
const TITLEBAR_REVEAL_MARGIN := 8.0

enum UiInteractionMode { LOCKED_ALL, MENU_ONLY, MENU_AND_TOOLBAR, FULL_INTERACTIVE }

signal navigate_back
signal window_changed
signal toolbar_layout_changed

var native_enabled := false
var _strings: UiStrings
var _command_palette: CommandPalette
var _window_root: Control
var _icons: Dictionary[String, Texture2D]
var _menu_items: Dictionary = {}
var _debug_button: MenuButton
var _file_menu: PopupMenu
var _title_menus: Array[PopupMenu] = []
var _menu_buttons: Array[MenuButton] = []
var _window_buttons: Array[Button] = []
var _ui_interaction_mode := UiInteractionMode.LOCKED_ALL
var _toolbar_state := [false, false, false, true, true]
var _titlebar_revealed := true
var _titlebar_slide: Tween
var _titlebar_height := 0.0
var _btn_maximize: Button
var _windowed_rect: Rect2i
var _resize_handles: Array[Control] = []
var _btn_view: Button
var _return := Button.new()
var _brand := HBoxContainer.new()
var _page := HBoxContainer.new()
var _btn_play: Button
var _btn_mode: Button
var _btn_env: DropdownButton
var _btn_cockpit: DropdownButton
var _btn_traffic: DropdownButton
var _btn_signals: DropdownButton
var _brand_label: Label
var _search_slot: Control
var _command_search_button: Button


func configure_native(root: Control, settings: Dictionary, on_close: Callable) -> void:
	_window_root = root
	native_enabled = DisplayServer.get_name() != "headless"
	if not native_enabled:
		return
	DisplayServer.window_set_min_size(Vector2i(1120, 680))
	DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_BORDERLESS, true)
	var target_size := Vector2i(int(settings["width"]), int(settings["height"]))
	# Godot already created the window using the boot override. Keep its first-frame geometry.
	var screen := DisplayServer.screen_get_usable_rect(DisplayServer.window_get_current_screen())
	_windowed_rect = Rect2i(screen.get_center() - target_size / 2, target_size)
	root.get_tree().auto_accept_quit = false
	root.get_window().close_requested.connect(on_close)


func build(palette: CommandPalette, strings: UiStrings, baseline: String, traffic: Dictionary, weather: Array[String], sun: Array[String]) -> void:
	_command_palette = palette
	_strings = strings
	_icons = ClientIcons.load_controls()
	z_index = 30
	theme_type_variation = &"TitleBar"
	var hbox := HBoxContainer.new()
	hbox.add_theme_constant_override("separation", 6)
	add_child(hbox)
	if native_enabled:
		hbox.mouse_filter = Control.MOUSE_FILTER_PASS
		gui_input.connect(_on_titlebar_input)

	hbox.add_child(_brand)
	ClientIcons.add_brand_icon(_brand, native_enabled)
	var brand := Label.new()
	_brand_label = brand
	brand.text = "MOVARA"
	brand.mouse_filter = Control.MOUSE_FILTER_IGNORE
	brand.theme_type_variation = &"AccentLabel"
	brand.add_theme_font_size_override("font_size", 15)
	_brand.add_child(brand)

	_return.theme_type_variation = &"PanelIconButton"
	_return.icon = preload("res://scripts/ui/ui_theme.gd")._svg('<path d="M20 12H4m7-7-7 7 7 7" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>', 24, 24)
	_return.custom_minimum_size.x = 38
	_return.focus_mode = Control.FOCUS_NONE
	_return.pressed.connect(navigate_back.emit)
	hbox.add_child(_return)
	_return.hide()
	_build_titlebar_menus(hbox, baseline, traffic, weather, sun)
	_page.mouse_filter = Control.MOUSE_FILTER_PASS
	_page.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_page.hide()
	hbox.add_child(_page)
	_search_slot = Control.new()
	_search_slot.mouse_filter = Control.MOUSE_FILTER_PASS
	_search_slot.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_search_slot.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_search_slot.custom_minimum_size.x = 36
	hbox.add_child(_search_slot)
	_command_search_button = UiStrings.button("Search commands…   Ctrl+K", _command_palette.execute_command.bind("ui.commands"),
		"Command Palette (Ctrl+K or Ctrl+Shift+P)")
	_command_search_button.theme_type_variation = &"ToolbarButton"
	_command_search_button.icon = _icons.get("search")
	_search_slot.add_child(_command_search_button)
	_search_slot.resized.connect(_position_search_button)

	_btn_play = UiStrings.button("Pause", _command_palette.execute_command.bind("sim.run"), "Run / Pause (Space)")
	_btn_view = UiStrings.button("Map", _command_palette.execute_command.bind("view.toggle"), "Toggle Map / Drive (Tab)")
	_btn_view.icon = _icons.get("layers")
	_btn_mode = UiStrings.button("Auto", _command_palette.execute_command.bind("control.toggle"), "Switch Auto / Jolt (M)")
	_btn_mode.icon = _icons.get("car")
	_btn_env = _make_toolbar_dropdown("Env", "环境", "sun", "environment.controls")
	_strings.tooltip(_btn_env, "Environment and cockpit controls", "环境与座舱控制")
	_strings.tooltip(_btn_play, "Run / Pause (Space)", "运行 / 暂停（空格）")
	_strings.tooltip(_btn_view, "Toggle Scene Overview / Driving View (Tab)", "切换实景总览与驾驶视角（Tab）")
	_strings.tooltip(_btn_mode, "Switch Auto / Jolt (M)", "切换自动 / 手动（M）")
	_strings.tooltip(_command_search_button, "Command Palette (Ctrl+K or Ctrl+Shift+P)", "命令面板（Ctrl+K 或 Ctrl+Shift+P）")
	_btn_cockpit = _make_toolbar_dropdown("Cockpit", "座舱", "eye", "cockpit.controls")
	_btn_traffic = _make_toolbar_dropdown("Traffic", "交通流", "sliders-horizontal", "traffic.controls")
	_btn_signals = _make_toolbar_dropdown("Signals", "信号", "sliders-horizontal", "signals.controls")
	var toolbar_buttons := [_btn_play, _btn_view, _btn_mode, _btn_env, _btn_cockpit, _btn_traffic, _btn_signals]
	var toolbar_widths := [80, 56, 72, 0, 0, 0, 0]
	for index in toolbar_buttons.size():
		var button: Button = toolbar_buttons[index]
		button.theme_type_variation = &"ToolbarButton"
		button.custom_minimum_size.x = toolbar_widths[index]
		hbox.add_child(button)

	resized.connect(_layout_titlebar_width)
	_window_root.resized.connect(_layout_titlebar_width)
	_window_root.resized.connect(func() -> void: window_changed.emit())
	_layout_titlebar_width()

	if native_enabled:
		_build_window_controls(hbox)
	set_ui_interaction_mode(_ui_interaction_mode)


func mount_header(header: Control) -> void:
	header.reparent(_page, false)


func show_page(editing: bool, returning: bool, return_label: String) -> void:
	_page.visible = editing
	_search_slot.visible = not editing
	_return.visible = editing or returning
	_return.tooltip_text = return_label
	_brand.visible = not _return.visible


func menu_open() -> bool:
	for menu in _title_menus:
		if menu.visible:
			return true
	return false


func set_titlebar_height(height: float) -> void:
	_titlebar_height = height
	_set_titlebar_offset(offset_top)


func update_auto_hide(enabled: bool, keep_open: bool) -> void:
	var pointer := get_viewport().get_mouse_position()
	if native_enabled:
		pointer = Vector2(DisplayServer.mouse_get_position() - DisplayServer.window_get_position())
	var hover_limit := _titlebar_height if _titlebar_revealed else TITLEBAR_REVEAL_MARGIN
	var hover := get_viewport_rect().has_point(pointer) and pointer.y < hover_limit
	var reveal := not enabled or keep_open or hover or menu_open()
	if reveal == _titlebar_revealed:
		return
	_titlebar_revealed = reveal
	if _titlebar_slide != null:
		_titlebar_slide.kill()
	if not enabled:
		show()
		_set_titlebar_offset(0.0)
		return
	if reveal:
		show()
	_titlebar_slide = create_tween().set_trans(Tween.TRANS_QUAD).set_ease(Tween.EASE_OUT)
	_titlebar_slide.tween_method(_set_titlebar_offset, offset_top, 0.0 if reveal else -_titlebar_height, 0.15)
	if not reveal:
		_titlebar_slide.tween_callback(hide)


func _set_titlebar_offset(y: float) -> void:
	offset_top = y
	offset_bottom = y + _titlebar_height


func panel_anchors() -> Dictionary:
	return {"environment": _btn_env, "cockpit": _btn_cockpit, "traffic": _btn_traffic, "signals": _btn_signals, "debug": _debug_button}


func icon(icon_name: String) -> Texture2D:
	return _icons[icon_name]


func set_command_checked(id: String, checked: bool) -> void:
	if _menu_items.has(id):
		var item: Array = _menu_items[id]
		(item[0] as PopupMenu).set_item_checked(item[1], checked)


func refresh_theme() -> void:
	for item: Array in _menu_items.values():
		(item[0] as PopupMenu).theme = _window_root.theme


func refresh_language() -> void:
	for id in _menu_items:
		var item: Array = _menu_items[id]
		(item[0] as PopupMenu).set_item_text(item[1], _command_palette.command_title(id))
	_layout_titlebar_width()
	if native_enabled:
		_layout_window_chrome()


func set_ui_interaction_mode(mode: UiInteractionMode) -> void:
	_ui_interaction_mode = mode
	var locked := mode == UiInteractionMode.LOCKED_ALL
	_brand_label.visible = locked or _window_root.size.x >= 1400
	_command_search_button.visible = not locked
	for button in [_btn_play, _btn_view, _btn_mode, _btn_env, _btn_cockpit, _btn_traffic, _btn_signals]:
		button.visible = not locked
	for button in _menu_buttons:
		button.visible = not locked
		button.disabled = locked
		if locked:
			button.get_popup().hide()
	for button in _window_buttons:
		button.disabled = false
	for handle in _resize_handles:
		handle.mouse_filter = Control.MOUSE_FILTER_STOP
	_apply_toolbar_availability()


func get_ui_interaction_mode() -> UiInteractionMode:
	return _ui_interaction_mode


func command_search_enabled() -> bool:
	return not _command_search_button.disabled


func refresh_toolbar(ready: bool, is_3d: bool, halted: bool, control_unavailable: bool, view_unavailable: bool) -> void:
	_toolbar_state = [ready, is_3d, halted, control_unavailable, view_unavailable]
	set_command_disabled("control.toggle", control_unavailable)
	_command_palette.set_command_disabled("control.toggle", control_unavailable)
	_apply_toolbar_availability()


func _apply_toolbar_availability() -> void:
	if _btn_play == null:
		return
	var ready: bool = _toolbar_state[0] and _ui_interaction_mode >= UiInteractionMode.MENU_AND_TOOLBAR
	_btn_play.disabled = not ready or _toolbar_state[2]
	_btn_mode.disabled = not ready or _toolbar_state[3]
	_btn_view.disabled = not ready or _toolbar_state[4]
	_btn_env.set_available(ready)
	_btn_cockpit.set_available(ready and _toolbar_state[1])
	_btn_traffic.set_available(ready)
	_btn_signals.set_available(ready)
	_command_search_button.disabled = _ui_interaction_mode == UiInteractionMode.LOCKED_ALL


func refresh_modes(running: bool, is_3d: bool, orbit: bool, manual: bool) -> void:
	if not _toolbar_state[0]:
		_btn_play.text = _strings.text("Run", "运行")
		_btn_play.icon = _icons.get("play")
		_btn_view.text = _strings.text("View", "视图")
		_btn_mode.text = _strings.text("Auto", "自动")
		return
	_btn_view.text = _strings.text("Overview", "总览") if orbit else (_strings.text("Drive", "驾驶") if is_3d else _strings.text("Digital Map", "电子地图"))
	_btn_play.text = _strings.text("Pause", "暂停") if running else _strings.text("Run", "运行")
	_btn_play.icon = _icons.get("pause" if running else "play")
	_btn_play.theme_type_variation = &"PauseToolbarButton" if running else &"RunToolbarButton"
	_btn_mode.text = _strings.text("Manual", "手动") if manual else _strings.text("Auto", "自动")


func save_window_geometry(window: Dictionary) -> void:
	if DisplayServer.window_get_mode() == DisplayServer.WINDOW_MODE_MINIMIZED:
		return
	window["maximized"] = _window_is_maximized()
	var dimensions := _windowed_rect.size if window["maximized"] else DisplayServer.window_get_size()
	if dimensions.x > 0 and dimensions.y > 0:
		window["width"] = dimensions.x
		window["height"] = dimensions.y


func _build_titlebar_menus(bar: HBoxContainer, baseline: String, traffic: Dictionary, weather: Array[String], sun: Array[String]) -> void:
	_file_menu = _make_title_menu(bar, "File", "文件")
	_add_menu_command(_file_menu, "file.launcher")
	_add_menu_command(_file_menu, "file.editor")
	_file_menu.add_separator()
	_add_menu_command(_file_menu, baseline)
	_add_menu_command(_file_menu, "backend.toggle")
	_file_menu.add_separator()
	_add_menu_command(_file_menu, "app.quit")

	var view := _make_title_menu(bar, "View", "视图")
	_add_menu_command(view, "view.toggle")
	for id in ["view.map", "view.drive", "view.flat"]:
		_add_menu_command(view, id)
	_add_menu_command(view, "cockpit.steering_wheel", true)
	_add_menu_command(view, "cockpit.side_mirrors", true)
	_add_menu_command(view, "view.windshield_hud", true)
	_add_menu_command(view, "view.telemetry", true)
	_add_menu_command(view, "view.key_hints", true)
	_add_menu_command(view, "view.edit_layout")

	var simulation := _make_title_menu(bar, "Simulation", "仿真")
	for id in ["sim.run", "sim.reset", "control.toggle"]:
		_add_menu_command(simulation, id)
	simulation.add_separator()
	for preset in traffic:
		_add_menu_command(simulation, "traffic." + preset.trim_prefix("Idm").to_lower())

	var environment := _make_title_menu(bar, "Environment", "环境")
	for preset in weather:
		_add_menu_command(environment, "weather." + preset.to_lower())
	environment.add_separator()
	for preset in sun:
		_add_menu_command(environment, "sun." + preset.to_lower())

	var preferences := _make_title_menu(bar, "Preferences", "偏好设置")
	_add_menu_command(preferences, "preferences.graphics")
	preferences.add_separator()
	for id in ["preferences.open", "preferences.reload", "preferences.language", "preferences.theme"]:
		_add_menu_command(preferences, id)
	preferences.add_separator()
	_add_menu_command(preferences, "preferences.flat_2d_mode", true)
	_add_menu_command(preferences, "preferences.lane_guides", true)
	_add_menu_command(preferences, "preferences.scene_details", true)
	_add_menu_command(preferences, "preferences.auto_hide_titlebar", true)
	_add_menu_command(preferences, "preferences.auto_hide_titlebar_in_3d", true)
	preferences.add_separator()
	_add_menu_command(preferences, "preferences.mute_audio", true)
	for id in ["preferences.volume_up", "preferences.volume_down"]:
		_add_menu_command(preferences, id)

	if OS.is_debug_build() or OS.has_feature("editor"):
		var debug_menu := _make_title_menu(bar, "Debug", "调试")
		_debug_button = debug_menu.get_parent() as MenuButton
		_add_menu_command(debug_menu, "debug.panel", true)
		debug_menu.add_separator()
		for id in ["sim.step", "contact.clear"]:
			_add_menu_command(debug_menu, id)
		debug_menu.add_separator()
		for id in ["scenario.hazard", "hazard.clear"]:
			_add_menu_command(debug_menu, id)


func _layout_titlebar_width() -> void:
	var compact := _window_root.size.x < 1400.0
	(_btn_env.get_parent() as HBoxContainer).add_theme_constant_override("separation", 2 if compact else 6)
	_brand_label.visible = not compact or _ui_interaction_mode == UiInteractionMode.LOCKED_ALL
	_btn_play.custom_minimum_size.x = 60.0 if compact else 80.0
	_btn_view.custom_minimum_size.x = 44.0 if compact else 56.0
	_btn_mode.custom_minimum_size.x = 58.0 if compact else 72.0
	var panel_width := 52.0 if compact else (82.0 if _command_palette.display_language == "zh" else 92.0)
	for button: DropdownButton in [_btn_env, _btn_cockpit, _btn_traffic, _btn_signals]:
		button.set_compact(compact)
		button.custom_minimum_size.x = maxf(panel_width, ceilf(button.content_width()))
	_position_search_button.call_deferred()
	toolbar_layout_changed.emit()


func _position_search_button() -> void:
	if _search_slot == null or _command_search_button == null:
		return
	var available := _search_slot.size.x
	_command_search_button.custom_minimum_size.x = 0
	_command_search_button.text = _strings.text("Search commands…   Ctrl+K", "搜索命令… Ctrl+K")
	var required := _command_search_button.get_minimum_size().x
	if available < required + 8.0:
		_command_search_button.text = "Ctrl+K"
		required = _command_search_button.get_minimum_size().x
	var collapsed := available < required + 8.0
	if collapsed:
		_command_search_button.text = ""
	var width := 36.0 if collapsed else minf(available - 8.0, maxf(required, 220.0))
	_command_search_button.icon_alignment = HORIZONTAL_ALIGNMENT_CENTER if collapsed else HORIZONTAL_ALIGNMENT_LEFT
	_command_search_button.custom_minimum_size.x = width
	var h := _btn_play.size.y if _btn_play.size.y > 0.0 else _btn_play.get_combined_minimum_size().y
	var center_in_slot := size.x * 0.5 - (_search_slot.global_position.x - global_position.x) - width * 0.5
	_command_search_button.size = Vector2(width, h)
	_command_search_button.position = Vector2(clampf(center_in_slot, 0.0, maxf(0.0, available - width)), (_search_slot.size.y - h) * 0.5)


func _make_title_menu(bar: HBoxContainer, title: String, title_zh: String) -> PopupMenu:
	var button := MenuButton.new()
	_strings.label(button, title, title_zh)
	button.flat = true
	button.focus_mode = Control.FOCUS_NONE
	button.switch_on_hover = true
	button.add_theme_font_size_override("font_size", 14)
	button.theme_type_variation = &"TitleMenu"
	bar.add_child(button)
	var popup := button.get_popup()
	_title_menus.append(popup)
	_menu_buttons.append(button)
	popup.theme = _window_root.theme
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
	if _ui_interaction_mode == UiInteractionMode.LOCKED_ALL:
		return
	_command_palette.execute_command(String(menu.get_item_metadata(menu.get_item_index(id))))


func set_command_disabled(id: String, disabled: bool) -> void:
	var item: Array = _menu_items[id]
	(item[0] as PopupMenu).set_item_disabled(item[1], disabled)


func minimize_window() -> void:
	DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_MINIMIZED)


func _build_window_controls(bar: HBoxContainer) -> void:
	var controls := HBoxContainer.new()
	controls.add_theme_constant_override("separation", 0)
	bar.add_child(controls)
	var minimize := UiStrings.button("", _command_palette.execute_command.bind("window.minimize"))
	minimize.icon = _icons.get("minimize")
	_strings.tooltip(minimize, "Minimize", "最小化")
	_btn_maximize = UiStrings.button("", _command_palette.execute_command.bind("window.maximize"))
	_btn_maximize.icon = _icons.get("maximize")
	var close := UiStrings.button("", _command_palette.execute_command.bind("app.quit"))
	close.icon = _icons.get("close")
	_strings.tooltip(close, "Close", "关闭")
	for button in [minimize, _btn_maximize, close]:
		button.custom_minimum_size = Vector2(36, 28)
		button.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		button.icon_alignment = HORIZONTAL_ALIGNMENT_CENTER
		button.add_theme_constant_override("icon_max_width", 16)
		button.theme_type_variation = &"WindowCloseButton" if button == close else &"WindowButton"
		controls.add_child(button)
		_window_buttons.append(button)


func install_resize_handles() -> void:
	if not native_enabled:
		return
	var border := Panel.new()
	border.z_index = 48
	border.mouse_filter = Control.MOUSE_FILTER_IGNORE
	border.theme_type_variation = &"WindowOutline"
	_window_root.add_child(border)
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
		_window_root.add_child(handle)
		_resize_handles.append(handle)
	_window_root.resized.connect(_layout_window_chrome)
	_layout_window_chrome()


func _layout_window_chrome() -> void:
	var mode := DisplayServer.window_get_mode()
	var maximized := _window_is_maximized()
	var can_resize := mode == DisplayServer.WINDOW_MODE_WINDOWED and not maximized
	if can_resize:
		_windowed_rect = Rect2i(DisplayServer.window_get_position(), DisplayServer.window_get_size())
	_btn_maximize.icon = _icons.get("restore" if maximized else "maximize")
	_btn_maximize.tooltip_text = _strings.text("Restore", "还原") if maximized else _strings.text("Maximize", "最大化")
	var window_size := _window_root.size
	var t := WINDOW_RESIZE_MARGIN
	var w := maxf(0.0, window_size.x - 2.0 * t)
	var h := maxf(0.0, window_size.y - 2.0 * t)
	# The order matches DisplayServer.WindowResizeEdge.
	var rects := [
		Rect2(0, 0, t, t), Rect2(t, 0, w, t), Rect2(window_size.x - t, 0, t, t),
		Rect2(0, t, t, h), Rect2(window_size.x - t, t, t, h),
		Rect2(0, window_size.y - t, t, t), Rect2(t, window_size.y - t, w, t), Rect2(window_size.x - t, window_size.y - t, t, t)
	]
	for edge in _resize_handles.size():
		var handle := _resize_handles[edge]
		handle.position = rects[edge].position
		handle.size = rects[edge].size
		handle.visible = can_resize


func _on_titlebar_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		if event.double_click:
			toggle_window_maximized()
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


func toggle_window_maximized() -> void:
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
	window_changed.emit()


func _make_toolbar_dropdown(english: String, chinese: String, icon_name: String, command: String) -> DropdownButton:
	var button := DropdownButton.new()
	button.theme_type_variation = &"ToolbarButton"
	button.configure(_icons[icon_name], _icons["chevron-down"])
	_strings.label(button.caption, english, chinese)
	button.pressed.connect(_command_palette.execute_command.bind(command))
	return button
