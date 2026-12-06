extends PanelContainer
class_name UiFloatingPanel

signal pinned_changed(pinned: bool)
signal close_requested

@export var pinned := false:
	set(value):
		if pinned == value:
			return
		pinned = value
		_dragging = false
		_refresh_pin()
		reflow()
		pinned_changed.emit(pinned)

var content: VBoxContainer
var heading: Label
var pin_button: Button
var close_button: Button
var anchor_button: Control
var _header: HBoxContainer
var _header_separator: HSeparator
var _chrome_built := false
var _dragging := false
var _chinese := false


func _ready() -> void:
	_ensure_chrome()
	var host := get_parent()
	if host is Control and not host.resized.is_connected(reflow):
		host.resized.connect(reflow)
	if not resized.is_connected(reflow):
		resized.connect(reflow)
	if not visibility_changed.is_connected(_on_visibility_changed):
		visibility_changed.connect(_on_visibility_changed)
	_refresh_pin()


func _ensure_chrome() -> void:
	if _chrome_built:
		return
	_chrome_built = true
	theme_type_variation = &"FloatingCard"
	var column := VBoxContainer.new()
	add_child(column)
	_header = HBoxContainer.new()
	column.add_child(_header)
	_header.gui_input.connect(_on_header_input)
	heading = Label.new()
	heading.mouse_filter = Control.MOUSE_FILTER_IGNORE
	heading.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_header.add_child(heading)
	pin_button = _header_button()
	pin_button.toggle_mode = true
	pin_button.toggled.connect(func(value: bool) -> void: pinned = value)
	close_button = _header_button()
	close_button.add_theme_constant_override("icon_max_width", 16)
	close_button.pressed.connect(_on_close_pressed)
	_header_separator = HSeparator.new()
	column.add_child(_header_separator)
	content = VBoxContainer.new()
	content.add_theme_constant_override("separation", 7)
	column.add_child(content)


func _on_visibility_changed() -> void:
	_dragging = false


func _on_close_pressed() -> void:
	hide()
	close_requested.emit()


func configure(title: String, anchor: Control, pin_icon: Texture2D, close_icon: Texture2D, options: Dictionary = {}) -> void:
	_ensure_chrome()
	heading.text = title
	if is_instance_valid(anchor_button) and anchor_button != anchor and anchor_button.item_rect_changed.is_connected(reflow):
		anchor_button.item_rect_changed.disconnect(reflow)
	anchor_button = anchor
	if pin_icon != null:
		pin_button.icon = pin_icon
	pin_button.add_theme_constant_override("icon_max_width", 16)
	pin_button.visible = bool(options.get("show_pin", true))
	if close_icon != null:
		close_button.icon = close_icon
	close_button.add_theme_constant_override("icon_max_width", 16)
	_header_separator.visible = bool(options.get("show_separator", true))
	heading.theme_type_variation = &"AccentLabel" if bool(options.get("accent_heading", false)) else &""
	content.add_theme_constant_override("separation", int(options.get("separation", 7)))
	if anchor_button != null and not anchor_button.item_rect_changed.is_connected(reflow):
		anchor_button.item_rect_changed.connect(reflow)


func set_language(language: String) -> void:
	_chinese = language == "zh"
	close_button.tooltip_text = "关闭" if _chinese else "Close"
	_refresh_pin()


func reflow() -> void:
	if not is_inside_tree() or not visible:
		return
	var host := get_parent() as Control
	if host == null:
		return
	if pinned or not is_instance_valid(anchor_button):
		position = position.clamp(Vector2.ZERO, (host.size - size).max(Vector2.ZERO))
		return
	var trigger := anchor_button.get_global_rect()
	var left := host.global_position.x + 8.0
	var right := maxf(left, host.global_position.x + host.size.x - size.x - 8.0)
	global_position = Vector2(clampf(trigger.end.x - size.x, left, right), trigger.end.y + 6.0)


func _header_button() -> Button:
	var button := Button.new()
	button.flat = true
	button.focus_mode = Control.FOCUS_NONE
	_header.add_child(button)
	return button


func _refresh_pin() -> void:
	if not is_instance_valid(pin_button):
		return
	pin_button.set_pressed_no_signal(pinned)
	var tint := Color("#17b7b2") if pinned else Color("#82919e")
	for state in ["icon_normal_color", "icon_hover_color", "icon_pressed_color", "icon_hover_pressed_color", "icon_focus_color"]:
		pin_button.add_theme_color_override(state, tint)
	pin_button.tooltip_text = ("取消固定" if pinned else "固定") if _chinese else ("Unpin" if pinned else "Pin")
	_header.mouse_default_cursor_shape = Control.CURSOR_MOVE if pinned else Control.CURSOR_ARROW


func _on_header_input(event: InputEvent) -> void:
	if not pinned:
		return
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
		_dragging = event.pressed
		accept_event()
	elif event is InputEventMouseMotion and _dragging:
		if (event.button_mask & MOUSE_BUTTON_MASK_LEFT) == 0:
			_dragging = false
			return
		position += event.relative
		reflow()
		accept_event()
