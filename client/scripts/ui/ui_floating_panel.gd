extends PanelContainer
class_name UiFloatingPanel

signal pinned_changed(pinned: bool)
signal close_requested
signal closing_started

const PANEL_ANIM_SECONDS := 0.12
const PANEL_SLIDE_OFFSET := Vector2(0.0, -6.0)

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
var _closing := false
var _anim_tween: Tween
var _anim_offset := Vector2.ZERO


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
	pin_button.theme_type_variation = &"PanelIconButton"
	pin_button.toggle_mode = true
	pin_button.toggled.connect(func(value: bool) -> void: pinned = value)
	close_button = _header_button()
	close_button.theme_type_variation = &"PanelCloseButton"
	close_button.add_theme_constant_override("icon_max_width", 16)
	close_button.pressed.connect(_on_close_pressed)
	_header_separator = HSeparator.new()
	column.add_child(_header_separator)
	content = VBoxContainer.new()
	content.add_theme_constant_override("separation", 7)
	column.add_child(content)


func _on_visibility_changed() -> void:
	_dragging = false
	if visible:
		_closing = false
		_play_open_animation()
	else:
		_closing = false
		_reset_anim_state()


func _on_close_pressed() -> void:
	dismiss_animated()
	close_requested.emit()


func is_open() -> bool:
	return visible and not _closing


func _skip_animation() -> bool:
	return DisplayServer.get_name() == "headless" or not is_inside_tree()


func _reset_anim_state() -> void:
	if _anim_tween != null and _anim_tween.is_valid():
		_anim_tween.kill()
	_anim_tween = null
	_set_anim_offset(Vector2.ZERO)
	modulate.a = 1.0
	scale = Vector2.ONE


func _set_anim_offset(next: Vector2) -> void:
	if _anim_offset != next:
		position += next - _anim_offset
		_anim_offset = next


func _play_open_animation() -> void:
	if _skip_animation():
		_reset_anim_state()
		return
	if _anim_tween != null and _anim_tween.is_valid():
		_anim_tween.kill()
	pivot_offset = size * 0.5
	modulate.a = 0.0
	scale = Vector2(0.98, 0.98)
	_set_anim_offset(PANEL_SLIDE_OFFSET)
	_anim_tween = create_tween().set_parallel().set_trans(Tween.TRANS_CUBIC).set_ease(Tween.EASE_OUT)
	_anim_tween.tween_property(self, "modulate:a", 1.0, PANEL_ANIM_SECONDS)
	_anim_tween.tween_property(self, "scale", Vector2.ONE, PANEL_ANIM_SECONDS)
	_anim_tween.tween_method(_set_anim_offset, PANEL_SLIDE_OFFSET, Vector2.ZERO, PANEL_ANIM_SECONDS)
	_anim_tween.chain().tween_callback(func() -> void:
		_anim_tween = null
		_anim_offset = Vector2.ZERO)


func dismiss_animated() -> void:
	if not visible:
		_closing = false
		_reset_anim_state()
		return
	if _skip_animation():
		_closing = false
		_reset_anim_state()
		hide()
		return
	if _closing:
		return
	_closing = true
	_dragging = false
	closing_started.emit()
	if _anim_tween != null and _anim_tween.is_valid():
		_anim_tween.kill()
	pivot_offset = size * 0.5
	_anim_tween = create_tween().set_parallel().set_trans(Tween.TRANS_CUBIC).set_ease(Tween.EASE_IN)
	_anim_tween.tween_property(self, "modulate:a", 0.0, PANEL_ANIM_SECONDS)
	_anim_tween.tween_property(self, "scale", Vector2(0.98, 0.98), PANEL_ANIM_SECONDS)
	_anim_tween.tween_method(_set_anim_offset, _anim_offset, PANEL_SLIDE_OFFSET, PANEL_ANIM_SECONDS)
	_anim_tween.chain().tween_callback(func() -> void:
		_closing = false
		hide()
		_reset_anim_state())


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
		position = position.clamp(Vector2.ZERO, (host.size - size).max(Vector2.ZERO)) + _anim_offset
		return
	var trigger := anchor_button.get_global_rect()
	var left := host.global_position.x + 8.0
	var right := maxf(left, host.global_position.x + host.size.x - size.x - 8.0)
	global_position = Vector2(clampf(trigger.end.x - size.x, left, right), trigger.end.y + 6.0) + _anim_offset


func _header_button() -> Button:
	var button := Button.new()
	button.focus_mode = Control.FOCUS_NONE
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	button.custom_minimum_size = Vector2(24, 24)
	_header.add_child(button)
	return button


func _refresh_pin() -> void:
	if not is_instance_valid(pin_button):
		return
	pin_button.set_pressed_no_signal(pinned)
	if pinned:
		var tint := get_theme_color("accent", "Movara") if is_inside_tree() else Color("#17b7b2")
		for state in ["icon_normal_color", "icon_hover_color", "icon_pressed_color", "icon_hover_pressed_color", "icon_focus_color"]:
			pin_button.add_theme_color_override(state, tint)
	else:
		for state in ["icon_normal_color", "icon_hover_color", "icon_pressed_color", "icon_hover_pressed_color", "icon_focus_color"]:
			pin_button.remove_theme_color_override(state)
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


func place_card(anchor: Vector2, view_size: Vector2, clearance: float) -> void:
	const MARGIN := 8.0
	var dimensions := size.max(get_combined_minimum_size())
	var p := anchor + Vector2(clearance, 18)
	if p.x + dimensions.x > view_size.x - MARGIN:
		p.x = anchor.x - dimensions.x - clearance
	if p.y + dimensions.y > view_size.y - MARGIN:
		p.y = anchor.y - dimensions.y - 18
	position = p.clamp(Vector2.ONE * MARGIN, (view_size - dimensions - Vector2.ONE * MARGIN).max(Vector2.ONE * MARGIN)) + _anim_offset
