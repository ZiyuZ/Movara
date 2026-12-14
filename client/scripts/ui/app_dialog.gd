extends ConfirmationDialog
## Keep native modal input and button signals, with a shared application frame.

const DialogTheme := preload("res://scripts/ui/ui_theme.gd")
var destructive := false
var _heading := Label.new()
var _shade := CanvasLayer.new()
var _previous_focus: Control


func _ready() -> void:
	borderless = true
	unresizable = true
	transparent = true
	transparent_bg = true
	exclusive = true
	min_size.x = 384
	add_theme_constant_override("buttons_separation", 22)
	var header := CanvasLayer.new()
	add_child(header)
	var row := HBoxContainer.new()
	header.add_child(row)
	row.set_anchors_and_offsets_preset(Control.PRESET_TOP_WIDE)
	row.offset_left = 22
	row.offset_right = -14
	row.offset_top = 14
	row.offset_bottom = 46
	_heading.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_heading.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_heading.add_theme_font_size_override("font_size", 20)
	row.add_child(_heading)
	var close := Button.new()
	close.text = "×"
	close.add_theme_font_size_override("font_size", 21)
	close.theme_type_variation = &"PanelCloseButton"
	close.custom_minimum_size = Vector2(34, 34)
	close.focus_mode = Control.FOCUS_NONE
	close.pressed.connect(func() -> void: get_cancel_button().pressed.emit())
	row.add_child(close)
	for child in get_children():
		if child is LineEdit:
			register_text_enter(child)
	_shade.layer = 100
	var dim := ColorRect.new()
	dim.color = Color("#09162870")
	_shade.add_child(dim)
	dim.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_shade.hide()
	about_to_popup.connect(_prepare)
	visibility_changed.connect(_visibility)
	_style()


func _style() -> void:
	if not has_theme_color("panel", "Movara"):
		theme = DialogTheme.build("light")
	# CanvasLayer breaks the theme chain between the window and its heading.
	var source: Node = self
	while source != null:
		if (source is Control or source is Window) and source.theme != null:
			_heading.get_parent().theme = source.theme
			break
		source = source.get_parent()
	var panel := DialogTheme.box(get_theme_color("panel", "Movara"), get_theme_color("border", "Movara"), 22, 12)
	panel.content_margin_top = 64
	add_theme_stylebox_override("panel", panel)
	for item in get_children():
		if item is ItemList:
			item.add_theme_stylebox_override("panel", DialogTheme.box(get_theme_color("surface", "Movara"), get_theme_color("border", "Movara")))
			item.add_theme_color_override("font_color", get_theme_color("text", "Movara"))
			item.add_theme_color_override("font_selected_color", get_theme_color("accent", "Movara"))
			item.add_theme_stylebox_override("selected", DialogTheme.box(get_theme_color("accent_fill", "Movara"), Color.TRANSPARENT, 4))
	var action := get_ok_button()
	action.theme_type_variation = &"PrimaryButton"
	action.add_theme_color_override("font_focus_color", Color.WHITE)
	if destructive:
		for state in ["hover", "pressed", "hover_pressed"]:
			action.add_theme_stylebox_override(state, DialogTheme.box(Color("#921c31"), Color.TRANSPARENT, 4))
	for button: Button in [get_cancel_button(), action]:
		button.remove_theme_stylebox_override("normal")
		var normal := button.get_theme_stylebox("normal").duplicate() as StyleBoxFlat
		if button == action and destructive:
			normal = DialogTheme.box(Color("#af253a"), Color.TRANSPARENT, 4)
		normal.content_margin_left = 22
		normal.content_margin_right = 22
		button.add_theme_stylebox_override("normal", normal)


func _prepare() -> void:
	_style()
	_heading.text = title
	_layout_actions.call_deferred()
	_previous_focus = get_parent().get_viewport().gui_get_focus_owner()
	if not _shade.is_inside_tree():
		get_parent().add_child(_shade)
	_shade.show()
	if destructive or get_ok_button().disabled:
		get_cancel_button().grab_focus.call_deferred()


func _layout_actions() -> void:
	var footer := get_ok_button().get_parent() as HBoxContainer
	footer.add_theme_constant_override("separation", 10)
	# Keep one stretch spacer between secondary actions and the confirmation pair.
	var stretch := false
	for child in footer.get_children():
		if child is Button:
			if child != get_ok_button() and child != get_cancel_button():
				footer.move_child(child, 0)
		else:
			child.visible = not stretch
			stretch = true


func _visibility() -> void:
	if not visible:
		_shade.hide()
		if is_instance_valid(_previous_focus) and _previous_focus.is_visible_in_tree():
			_previous_focus.grab_focus.call_deferred()


# Scrollable panes have no intrinsic height when the window wraps its contents.
func _popup_sized(preferred: Vector2i) -> void:
	var available := Vector2i(get_parent().get_viewport().get_visible_rect().size) - Vector2i(48, 48)
	min_size = preferred.min(available.max(Vector2i(384, 320)))
	popup_centered(min_size)


func _exit_tree() -> void:
	if is_instance_valid(_shade):
		_shade.queue_free()
