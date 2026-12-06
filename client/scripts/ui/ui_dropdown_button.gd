extends Button
class_name UiDropdownButton

var caption: Label
var _row: HBoxContainer
var _leading_icon: TextureRect


func configure(icon_texture: Texture2D, chevron_texture: Texture2D) -> void:
	toggle_mode = true
	focus_mode = Control.FOCUS_NONE
	_row = HBoxContainer.new()
	_row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_row.add_theme_constant_override("separation", 4)
	add_child(_row)
	_row.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_row.offset_left = 6.0
	_row.offset_right = -6.0
	_leading_icon = _add_icon(icon_texture)
	caption = Label.new()
	caption.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	caption.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	caption.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	caption.mouse_filter = Control.MOUSE_FILTER_IGNORE
	caption.add_theme_font_size_override("font_size", 14)
	
	_row.add_child(caption)
	_add_icon(chevron_texture)
	_refresh_colors()


func _add_icon(texture: Texture2D) -> TextureRect:
	var image := TextureRect.new()
	image.texture = texture
	image.mouse_filter = Control.MOUSE_FILTER_IGNORE
	image.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_row.add_child(image)
	return image


func set_compact(compact: bool) -> void:
	_leading_icon.visible = not compact
	_row.offset_left = 4.0 if compact else 6.0
	_row.offset_right = -_row.offset_left


func content_width() -> float:
	return _row.get_combined_minimum_size().x + 2.0 * _row.offset_left


func set_expanded(expanded: bool) -> void:
	set_pressed_no_signal(expanded)


func set_available(available: bool) -> void:
	disabled = not available
	_refresh_colors()


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_instance_valid(_row):
		_refresh_colors()


func _refresh_colors() -> void:
	if not is_instance_valid(_row):
		return
	var color := get_theme_color("icon_disabled_color" if disabled else "icon_normal_color")
	for child in _row.get_children():
		if child is TextureRect:
			child.self_modulate = color
	caption.add_theme_color_override("font_color", color)
