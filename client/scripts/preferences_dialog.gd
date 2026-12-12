extends Control

const ClientConfig := preload("res://scripts/client_config.gd")
const UiStrings := preload("res://scripts/ui/ui_strings.gd")

signal graphics_settings_changed(quality_preset: String, shadow_quality: String)
signal lane_guides_changed(enabled: bool)
signal settings_changed
signal closed

var _client_config: ClientConfig
var _strings: UiStrings
var _backdrop: ColorRect
var _card: PanelContainer
var _quality_picker: OptionButton
var _shadow_picker: OptionButton
var _signal_arrow_picker: OptionButton
var _lane_guides: CheckButton


func build(config: ClientConfig, strings: UiStrings, close_icon: Texture2D = null) -> void:
	_client_config = config
	_strings = strings
	z_index = 38
	mouse_filter = Control.MOUSE_FILTER_STOP
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	_backdrop = ColorRect.new()
	_backdrop.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_backdrop.mouse_filter = Control.MOUSE_FILTER_STOP
	_backdrop.gui_input.connect(_on_backdrop_input)
	add_child(_backdrop)

	var center := CenterContainer.new()
	center.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	center.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(center)

	_card = PanelContainer.new()
	_card.theme_type_variation = &"SettingsCard"
	_card.custom_minimum_size.x = 460.0
	_card.mouse_filter = Control.MOUSE_FILTER_STOP
	center.add_child(_card)

	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation", 12)
	_card.add_child(column)

	var header := HBoxContainer.new()
	header.add_theme_constant_override("separation", 8)
	column.add_child(header)

	var title := Label.new()
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	title.add_theme_font_size_override("font_size", 16)
	_strings.label(title, "Preferences", "偏好设置")
	header.add_child(title)

	var close_button := UiStrings.button("", close_dialog)
	close_button.theme_type_variation = &"PanelCloseButton"
	close_button.add_theme_constant_override("icon_max_width", 16)
	if close_icon != null:
		close_button.icon = close_icon
	else:
		close_button.text = "×"
	_strings.tooltip(close_button, "Close", "关闭")
	header.add_child(close_button)

	column.add_child(HSeparator.new())

	var section_title := Label.new()
	section_title.theme_type_variation = &"AccentLabel"
	section_title.add_theme_font_size_override("font_size", 13)
	_strings.label(section_title, "Display & Graphics", "显示与图形")
	column.add_child(section_title)

	_quality_picker = _add_picker_row(column, "Graphics Quality", "画质预设")
	_strings.options(_quality_picker, ClientConfig.QUALITY_PRESETS, UiStrings.GRAPHICS_QUALITY_LABELS)
	_quality_picker.item_selected.connect(_on_quality_selected)

	_shadow_picker = _add_picker_row(column, "Shadow Quality", "阴影质量")
	_strings.options(_shadow_picker, ClientConfig.SHADOW_QUALITIES, UiStrings.SHADOW_QUALITY_LABELS)
	_shadow_picker.item_selected.connect(_on_shadow_selected)

	_signal_arrow_picker = _add_picker_row(column, "Protected Left Style", "保护左转灯型")
	_strings.options(_signal_arrow_picker, ClientConfig.SIGNAL_ARROW_STYLES, UiStrings.SIGNAL_ARROW_STYLE_LABELS)
	_signal_arrow_picker.item_selected.connect(_on_signal_arrow_selected)

	_lane_guides = CheckButton.new()
	_lane_guides.focus_mode = Control.FOCUS_NONE
	_strings.label(_lane_guides, "Digital Map Lane Centerlines", "电子地图车道中心线")
	_lane_guides.toggled.connect(lane_guides_changed.emit)
	column.add_child(_lane_guides)

	var note := Label.new()
	note.theme_type_variation = &"MutedLabel"
	note.add_theme_font_size_override("font_size", 12)
	note.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_strings.label(
		note,
		"Display settings take effect immediately.",
		"显示设置即时生效。"
	)
	column.add_child(note)

	column.add_child(HSeparator.new())

	var footer := HBoxContainer.new()
	footer.add_theme_constant_override("separation", 8)
	column.add_child(footer)

	var reset_button := UiStrings.button("Reset Defaults", _reset_graphics_defaults)
	_strings.label(reset_button, "Reset Defaults", "恢复默认")
	footer.add_child(reset_button)

	var spacer := Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	footer.add_child(spacer)

	var done_button := UiStrings.button("Done", close_dialog)
	done_button.theme_type_variation = &"PrimaryButton"
	_strings.label(done_button, "Done", "完成")
	footer.add_child(done_button)

	refresh_theme()
	apply_preferences()
	hide()


func open_dialog() -> void:
	apply_preferences()
	refresh_theme()
	show()


func close_dialog() -> void:
	if visible:
		hide()
		closed.emit()


func apply_preferences() -> void:
	if _client_config == null:
		return
	var graphics: Dictionary = _client_config.values["graphics"]
	_lane_guides.set_pressed_no_signal(_client_config.values.ui.lane_guides)
	_sync_pickers(
		String(graphics.get("quality_preset", "medium")),
		String(graphics.get("shadow_quality", "medium")),
		String(graphics.get("signal_arrow_style", "auto"))
	)


func refresh_theme() -> void:
	if _backdrop == null:
		return
	var surface := get_theme_color("surface", "Movara") if has_theme_color("surface", "Movara") else Color(0.08, 0.1, 0.14)
	_backdrop.color = Color(surface * 0.45, 0.52)


func select_quality_preset(preset: String, notify: bool = true) -> void:
	var resolved := preset if preset in ClientConfig.QUALITY_PRESETS else "medium"
	var linked_shadow := String(ClientConfig.QUALITY_DEFAULT_SHADOWS.get(resolved, "medium"))
	var graphics: Dictionary = _client_config.values["graphics"]
	graphics["quality_preset"] = resolved
	graphics["shadow_quality"] = linked_shadow
	_sync_pickers(resolved, linked_shadow, String(graphics.get("signal_arrow_style", "auto")))
	if notify:
		graphics_settings_changed.emit(resolved, linked_shadow)
		settings_changed.emit()


func select_shadow_quality(shadow: String, notify: bool = true) -> void:
	var resolved := shadow if shadow in ClientConfig.SHADOW_QUALITIES else "medium"
	var graphics: Dictionary = _client_config.values["graphics"]
	graphics["shadow_quality"] = resolved
	var quality := String(graphics.get("quality_preset", "medium"))
	_sync_pickers(quality, resolved, String(graphics.get("signal_arrow_style", "auto")))
	if notify:
		graphics_settings_changed.emit(quality, resolved)
		settings_changed.emit()


func select_signal_arrow_style(style: String, notify: bool = true) -> void:
	var resolved := style if style in ClientConfig.SIGNAL_ARROW_STYLES else "auto"
	var graphics: Dictionary = _client_config.values["graphics"]
	graphics["signal_arrow_style"] = resolved
	_sync_pickers(String(graphics.get("quality_preset", "medium")), String(graphics.get("shadow_quality", "medium")), resolved)
	if notify:
		graphics_settings_changed.emit(String(graphics.get("quality_preset", "medium")), String(graphics.get("shadow_quality", "medium")))
		settings_changed.emit()


func _add_picker_row(parent: VBoxContainer, english: String, chinese: String) -> OptionButton:
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 12)
	parent.add_child(row)
	var label := Label.new()
	label.custom_minimum_size.x = 148.0
	label.add_theme_font_size_override("font_size", 13)
	_strings.label(label, english, chinese)
	row.add_child(label)
	var picker := OptionButton.new()
	picker.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	picker.custom_minimum_size.y = 32.0
	picker.focus_mode = Control.FOCUS_NONE
	row.add_child(picker)
	return picker


func _sync_pickers(quality: String, shadow: String, arrow_style: String = "auto") -> void:
	if _quality_picker != null:
		_quality_picker.select(maxi(0, ClientConfig.QUALITY_PRESETS.find(quality)))
	if _shadow_picker != null:
		_shadow_picker.select(maxi(0, ClientConfig.SHADOW_QUALITIES.find(shadow)))
	if _signal_arrow_picker != null:
		_signal_arrow_picker.select(maxi(0, ClientConfig.SIGNAL_ARROW_STYLES.find(arrow_style)))


func _on_quality_selected(index: int) -> void:
	if index >= 0 and index < ClientConfig.QUALITY_PRESETS.size():
		select_quality_preset(ClientConfig.QUALITY_PRESETS[index], true)


func _on_shadow_selected(index: int) -> void:
	if index >= 0 and index < ClientConfig.SHADOW_QUALITIES.size():
		select_shadow_quality(ClientConfig.SHADOW_QUALITIES[index], true)


func _on_signal_arrow_selected(index: int) -> void:
	if index >= 0 and index < ClientConfig.SIGNAL_ARROW_STYLES.size():
		select_signal_arrow_style(ClientConfig.SIGNAL_ARROW_STYLES[index], true)


func _reset_graphics_defaults() -> void:
	_lane_guides.button_pressed = false
	select_signal_arrow_style("auto", false)
	select_quality_preset("medium", true)


func _on_backdrop_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		close_dialog()
		accept_event()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		refresh_theme()
