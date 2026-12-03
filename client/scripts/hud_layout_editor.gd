extends Control

signal component_changed(id: String)
signal reset_requested
signal finished

const HANDLE_SIZE := 8.0
const CORNERS := [Vector2(-1, -1), Vector2(1, -1), Vector2(-1, 1), Vector2(1, 1)]
const SNAP_DISTANCE := 8.0
const ACCENT := Color("#0b827b")
const INK := Color("#243a50")

var active := false
var _components: Dictionary = {}
var _layout: Dictionary = {}
var _default_y_offsets: Dictionary = {}
var _selected := ""
var _dragging := false
var _drag_anchor := Vector2.ZERO
var _drag_rect := Rect2()
var _corner := Vector2.ZERO
var _language := "en"
var _inspector: PanelContainer
var _inspector_content: VBoxContainer
var _mode_bar: PanelContainer
var _mode_label: Label
var _reset_button: Button
var _done_button: Button


func _ready() -> void:
	z_index = 32
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_mode_bar = _make_card()
	_mode_bar.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	_mode_bar.offset_left = 8.0
	_mode_bar.offset_right = 8.0
	_mode_bar.offset_top = 8.0
	_mode_bar.offset_bottom = 8.0
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 8)
	_mode_bar.add_child(row)
	_mode_label = Label.new()
	_mode_label.add_theme_color_override("font_color", INK)
	_mode_label.add_theme_font_size_override("font_size", 13)
	row.add_child(_mode_label)
	_reset_button = _add_button(row, "", func() -> void: reset_requested.emit())
	_done_button = _add_button(row, "", func() -> void: finished.emit())
	_inspector = _make_card()
	_inspector_content = VBoxContainer.new()
	_inspector_content.custom_minimum_size.x = 198.0
	_inspector.add_child(_inspector_content)
	_inspector.resized.connect(_position_inspector)
	resized.connect(apply_layout)
	set_language(_language)
	set_editing(false)


func register_component(id: String, control: Control, spec: Array, defaults: Dictionary) -> void:
	_components[id] = {"control": control, "spec": spec, "defaults": defaults}
	control.set_anchors_and_offsets_preset(Control.PRESET_TOP_LEFT)
	control.minimum_size_changed.connect(_apply_component.bind(id))
	control.visibility_changed.connect(_on_component_visibility_changed.bind(id))


func set_layout(layout: Dictionary) -> void:
	_layout = layout
	apply_layout()
	_rebuild_inspector()


func set_language(language: String) -> void:
	_language = language
	_mode_label.text = _text("HUD Layout Edit Mode", "界面布局编辑模式")
	_reset_button.text = _text("Reset Layout", "重置布局")
	_done_button.text = _text("Done", "完成")
	_rebuild_inspector()


func set_editing(enabled: bool) -> void:
	active = enabled
	_dragging = false
	_selected = ""
	_inspector.hide()
	mouse_filter = Control.MOUSE_FILTER_STOP if enabled else Control.MOUSE_FILTER_IGNORE
	visible = enabled
	apply_layout()


func set_default_y_offset(id: String, offset: float) -> void:
	if is_equal_approx(float(_default_y_offsets.get(id, 0.0)), offset):
		return
	_default_y_offsets[id] = offset
	if not active and not _layout.is_empty() and not _layout[id]["custom_position"]:
		_apply_component(id)


func apply_layout() -> void:
	for id in _components:
		_apply_component(id)
	_reposition_chrome()


func _apply_component(id: String) -> void:
	if not _layout.has(id):
		return
	var settings: Dictionary = _layout[id]
	var control: Control = _components[id]["control"]
	var dimensions := Vector2(settings["width"], settings["height"]).min(size)
	dimensions = dimensions.max(control.get_combined_minimum_size())
	var anchor := Vector2(settings["anchor_x"], settings["anchor_y"])
	var offset := Vector2(settings["offset_x"], settings["offset_y"])
	if not settings["custom_position"]:
		offset.y += float(_default_y_offsets.get(id, 0.0))
	control.size = dimensions
	control.position = ((size - control.size) * anchor + offset).clamp(Vector2.ZERO, (size - control.size).max(Vector2.ZERO))
	_reposition_chrome()


func _on_component_visibility_changed(id: String) -> void:
	var control: Control = _components[id]["control"]
	if _selected == id and not control.visible:
		_select("")
	_reposition_chrome()


func _draw() -> void:
	if not active:
		return
	for id in _components:
		var control: Control = _components[id]["control"]
		if not control.visible:
			continue
		var rect := control.get_rect()
		if id != _selected:
			draw_rect(rect, Color("#91e2da"), false, 1.0)
			continue
		draw_rect(rect, ACCENT, false, 2.0)
		var handle := StyleBoxFlat.new()
		handle.bg_color = ACCENT
		handle.border_color = Color.WHITE
		handle.set_border_width_all(1)
		handle.set_corner_radius_all(2)
		for corner in CORNERS:
			draw_style_box(handle, Rect2(_corner_point(rect, corner) - Vector2.ONE * 4.0, Vector2.ONE * HANDLE_SIZE))


func _gui_input(event: InputEvent) -> void:
	if not active:
		return
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
		if event.pressed:
			_start_pointer_edit(event.position)
		else:
			_dragging = false
		accept_event()
	elif event is InputEventMouseMotion:
		if _dragging:
			_update_pointer_edit(event.position)
		else:
			var corner := _handle_at(event.position)
			mouse_default_cursor_shape = (Control.CURSOR_FDIAGSIZE if corner.x == corner.y else Control.CURSOR_BDIAGSIZE) if corner != Vector2.ZERO else (Control.CURSOR_MOVE if not _component_at(event.position).is_empty() else Control.CURSOR_ARROW)
		accept_event()


func _start_pointer_edit(point: Vector2) -> void:
	_corner = _handle_at(point)
	if _corner == Vector2.ZERO:
		_select(_component_at(point))
	if _selected.is_empty():
		return
	var control: Control = _components[_selected]["control"]
	_dragging = true
	_drag_anchor = point
	_drag_rect = control.get_rect()


func _update_pointer_edit(point: Vector2) -> void:
	if _selected.is_empty():
		return
	var delta := point - _drag_anchor
	var rect := _drag_rect
	var settings: Dictionary = _layout[_selected]
	var anchor := Vector2(settings["anchor_x"], settings["anchor_y"])
	if _corner == Vector2.ZERO:
		rect.position = (rect.position + delta).clamp(Vector2.ZERO, (size - rect.size).max(Vector2.ZERO))
		for axis in 2:
			for edge in [0.0, 0.5, 1.0]:
				var aligned := (size[axis] - rect.size[axis]) * float(edge)
				if absf(rect.position[axis] - aligned) <= SNAP_DISTANCE:
					rect.position[axis] = aligned
					anchor[axis] = edge
					break
	else:
		var spec: Array = _components[_selected]["spec"]
		var control: Control = _components[_selected]["control"]
		var minimum: Vector2 = spec[4].max(control.get_combined_minimum_size())
		var maximum: Vector2 = spec[5]
		var fixed := _corner_point(_drag_rect, -_corner)
		var available := Vector2(fixed.x if _corner.x < 0.0 else size.x - fixed.x, fixed.y if _corner.y < 0.0 else size.y - fixed.y)
		maximum = maximum.min(available).max(Vector2.ZERO)
		rect.size = (_drag_rect.size + delta * _corner).clamp(minimum.min(maximum), maximum)
		rect.position = fixed - rect.size * (Vector2.ONE - _corner) * 0.5
		settings["width"] = rect.size.x
		settings["height"] = rect.size.y
	var offset := rect.position - (size - rect.size) * anchor
	settings.merge({"anchor_x": anchor.x, "anchor_y": anchor.y, "offset_x": offset.x, "offset_y": offset.y, "custom_position": true}, true)
	_apply_component(_selected)
	component_changed.emit(_selected)


func _component_at(point: Vector2) -> String:
	var hit_id := ""
	var smallest := INF
	for id in _components:
		var control: Control = _components[id]["control"]
		var rect := control.get_rect()
		if control.visible and rect.has_point(point) and rect.get_area() < smallest:
			hit_id = id
			smallest = rect.get_area()
	return hit_id


func _corner_point(rect: Rect2, corner: Vector2) -> Vector2:
	return rect.get_center() + rect.size * corner * 0.5


func _handle_at(point: Vector2) -> Vector2:
	if _selected.is_empty():
		return Vector2.ZERO
	var control: Control = _components[_selected]["control"]
	for corner in CORNERS:
		var center := _corner_point(control.get_rect(), corner)
		if Rect2(center - Vector2.ONE * 7.0, Vector2.ONE * 14.0).has_point(point):
			return corner
	return Vector2.ZERO


func _select(id: String) -> void:
	if id == _selected:
		return
	_selected = id
	_dragging = false
	_rebuild_inspector()
	_reposition_chrome()


func _make_card() -> PanelContainer:
	var card := PanelContainer.new()
	var box := StyleBoxFlat.new()
	box.bg_color = Color("#f8fbff")
	box.border_color = Color("#c6d4de")
	box.set_border_width_all(1)
	box.set_corner_radius_all(6)
	box.shadow_size = 4
	box.shadow_offset = Vector2(0, 2)
	box.shadow_color = Color(0.08, 0.13, 0.20, 0.12)
	box.set_content_margin_all(9)
	card.add_theme_stylebox_override("panel", box)
	add_child(card)
	return card


func _add_button(parent: Control, title: String, action: Callable) -> Button:
	var button := Button.new()
	button.text = title
	button.pressed.connect(action)
	parent.add_child(button)
	return button


func _text(english: String, chinese: String) -> String:
	return chinese if _language == "zh" else english


func _rebuild_inspector() -> void:
	for child in _inspector_content.get_children():
		_inspector_content.remove_child(child)
		child.queue_free()
	_inspector.visible = active and not _selected.is_empty()
	if not _inspector.visible:
		return
	var id := _selected
	var spec: Array = _components[id]["spec"]
	var settings: Dictionary = _layout[id]
	var header := Label.new()
	header.text = _text(spec[0], spec[1])
	header.add_theme_color_override("font_color", ACCENT)
	_inspector_content.add_child(header)
	for key in spec[6]:
		var property: Array = spec[6][key]
		if property.size() == 3:
			var toggle := CheckButton.new()
			toggle.text = _text(property[0], property[1])
			toggle.button_pressed = settings[key]
			toggle.toggled.connect(_set_property.bind(id, key))
			_inspector_content.add_child(toggle)
			continue
		var row := HBoxContainer.new()
		_inspector_content.add_child(row)
		var label := Label.new()
		label.text = _text(property[0], property[1])
		label.add_theme_color_override("font_color", INK)
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row.add_child(label)
		var value_label := Label.new()
		value_label.text = _formatted_value(settings[key], property[6])
		value_label.add_theme_color_override("font_color", INK)
		row.add_child(value_label)
		var slider := HSlider.new()
		slider.name = key
		slider.min_value = property[3]
		slider.max_value = property[4]
		slider.step = property[5]
		slider.value = settings[key]
		slider.value_changed.connect(_set_numeric_property.bind(id, key, value_label, property[6]))
		_inspector_content.add_child(slider)
	if id.begins_with("mirror_"):
		_add_button(_inspector_content, _text("Reset", "恢复默认"), _reset_component_properties.bind(id))
	elif id == "windshield_hud":
		var style := Label.new()
		style.text = _text("Style · Minimal", "样式 · 极简")
		style.add_theme_color_override("font_color", INK)
		_inspector_content.add_child(style)
	_inspector.reset_size()


func _formatted_value(value: float, unit: String) -> String:
	match unit:
		"%": return "%d%%" % roundi(value * 100.0)
		"×": return "%.2f×" % value
		"s": return "%.1f s" % value
		_: return "%d%s" % [roundi(value), unit]


func _set_numeric_property(value: float, id: String, key: String, label: Label, unit: String) -> void:
	label.text = _formatted_value(value, unit)
	_set_property(value, id, key)


func _set_property(value: Variant, id: String, key: String) -> void:
	_layout[id][key] = value
	component_changed.emit(id)


func _reset_component_properties(id: String) -> void:
	for key in _components[id]["spec"][6]:
		_layout[id][key] = _components[id]["defaults"][key]
	component_changed.emit(id)
	_rebuild_inspector()


func _reposition_chrome() -> void:
	if active:
		queue_redraw()
		_position_inspector()


func _position_inspector() -> void:
	if not _inspector.visible or _selected.is_empty():
		return
	var control: Control = _components[_selected]["control"]
	var target := control.get_rect()
	var card_size := _inspector.size
	var positions := [Vector2(target.end.x + 12.0, target.position.y), Vector2(target.position.x - card_size.x - 12.0, target.position.y),
		Vector2(target.position.x, target.end.y + 12.0), Vector2(target.position.x, target.position.y - card_size.y - 12.0)]
	var best := Vector2.ZERO
	var overlap := INF
	for candidate: Vector2 in positions:
		var point := candidate.clamp(Vector2(8, 8), (size - card_size - Vector2(8, 8)).max(Vector2(8, 8)))
		var card := Rect2(point, card_size)
		var intersection := card.intersection(target.grow(5.0)).get_area() + card.intersection(_mode_bar.get_rect()).get_area()
		if intersection < overlap:
			best = point
			overlap = intersection
	_inspector.position = best
