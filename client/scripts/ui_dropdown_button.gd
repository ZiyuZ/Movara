extends Button
class_name UiDropdownButton

var caption: Label
var _row: HBoxContainer
var _expanded_style: StyleBoxFlat


func configure(icon_texture: Texture2D, chevron_texture: Texture2D) -> void:
	focus_mode = Control.FOCUS_NONE
	_row = HBoxContainer.new()
	_row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_row.add_theme_constant_override("separation", 4)
	add_child(_row)
	_row.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_row.offset_left = 6.0
	_row.offset_right = -6.0
	_add_icon(icon_texture)
	caption = Label.new()
	caption.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	caption.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	caption.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	caption.mouse_filter = Control.MOUSE_FILTER_IGNORE
	caption.add_theme_font_size_override("font_size", 14)
	caption.add_theme_color_override("font_color", Color("#1e293b"))
	_row.add_child(caption)
	_add_icon(chevron_texture)


func _add_icon(texture: Texture2D) -> void:
	var image := TextureRect.new()
	image.texture = texture
	image.mouse_filter = Control.MOUSE_FILTER_IGNORE
	image.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_row.add_child(image)


func content_width() -> float:
	return _row.get_combined_minimum_size().x + 12.0


func set_expanded(expanded: bool) -> void:
	if expanded:
		if _expanded_style == null:
			_expanded_style = get_theme_stylebox("normal").duplicate() as StyleBoxFlat
			_expanded_style.bg_color = Color("#d7eeeb")
			_expanded_style.border_color = Color("#79b6b0")
		for state in ["normal", "hover", "pressed"]:
			add_theme_stylebox_override(state, _expanded_style)
	else:
		for state in ["normal", "hover", "pressed"]:
			remove_theme_stylebox_override(state)


func set_available(available: bool) -> void:
	disabled = not available
	_row.modulate.a = 1.0 if available else 0.5
