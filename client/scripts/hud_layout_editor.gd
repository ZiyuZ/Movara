extends Control

signal component_changed(id: String)
signal reset_requested
signal cockpit_reset_requested
signal finished
signal camera_changed
signal center_mirror_dragged(delta: Vector2)

const ClientConfig := preload("res://scripts/client_config.gd")

const HANDLE_SIZE := 8.0
const CORNERS := [Vector2(-1, -1), Vector2(1, -1), Vector2(-1, 1), Vector2(1, 1)]
const SNAP_DISTANCE := 14.0
const EDGE_PADDING := 14.0
const DOCK_DURATION := 0.12
const ACCENT := Color("#0b827b")
const PHYSICAL_MIRROR_COLOR := Color("#ffbf5a")
const PHYSICAL_MIRROR_IDS := ["mirror_left", "mirror_center", "mirror_right", "cluster"]

var active := false
var _components: Dictionary = {}
var _layout: Dictionary = {}
var _camera_settings: Dictionary = {}
var _camera_properties: Dictionary = {}
var _camera_open := false
var _inspector_dragging := false
var _camera_page := 0
var _camera_button: Button
var _dragging_center := false
var _dock_button: Button
var _physical_markers: Dictionary = {}
var _dock_tweens: Dictionary = {}
var _dock_targets: Dictionary = {}
var _guides := Vector2(-1.0, -1.0)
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
	_mode_label.add_theme_font_size_override("font_size", 13)
	row.add_child(_mode_label)
	_camera_button = _add_button(row, "", _open_camera_inspector.bind(0))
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
	control.minimum_size_changed.connect(apply_layout)
	control.visibility_changed.connect(_on_component_visibility_changed.bind(id))
	control.item_rect_changed.connect(_reposition_chrome)


func set_layout(layout: Dictionary) -> void:
	_layout = layout
	apply_layout()
	_rebuild_inspector()


func set_language(language: String) -> void:
	_language = language
	_mode_label.text = _text("HUD Layout Edit Mode", "界面布局编辑模式")
	_reset_button.text = _text("Reset Layout", "重置布局")
	_done_button.text = _text("Done", "完成")
	_camera_button.text = _text("Camera", "相机")
	_rebuild_inspector()


func set_editing(enabled: bool) -> void:
	active = enabled
	_dragging_center = false
	_dragging = false
	_guides = Vector2(-1.0, -1.0)
	_selected = ""
	_camera_open = false
	_inspector.hide()
	mouse_filter = Control.MOUSE_FILTER_STOP if enabled else Control.MOUSE_FILTER_IGNORE
	visible = enabled
	apply_layout()


var _model_calibration: Dictionary = {}


func set_camera_settings(settings: Dictionary, properties: Dictionary, model_calibration: Dictionary) -> void:
	_model_calibration = model_calibration
	_camera_settings = settings
	_camera_properties = properties
	_rebuild_inspector()


func apply_layout(animate: bool = false) -> void:
	for id in _components:
		_apply_component(id, animate)
	_reposition_chrome()


func _apply_component(id: String, animate: bool) -> void:
	if not _layout.has(id):
		return
	var settings: Dictionary = _layout[id]
	var control: Control = _components[id]["control"]
	var requested := Vector2(settings["width"], settings["height"]).min(size)
	var dimensions := _layout_size(id)
	var anchor := Vector2(settings["anchor_x"], settings["anchor_y"])
	var offset := Vector2(settings["offset_x"], settings["offset_y"])
	if settings["auto_dock"]:
		var defaults: Dictionary = _components[id]["defaults"]
		anchor = Vector2(defaults["anchor_x"], defaults["anchor_y"])
		offset = Vector2(defaults["offset_x"], defaults["offset_y"])
	control.size = dimensions
	var target := (size - control.size) * anchor + offset
	if id == "windshield_hud":
		target = (size - requested) * anchor + offset - (control.size - requested) * 0.5
	if settings["auto_dock"] and settings.has("dock_direction"):
		target = _dock_position(id, dimensions, settings["dock_direction"])
	target = target.clamp(Vector2.ZERO, (size - control.size).max(Vector2.ZERO))
	var tween: Tween = _dock_tweens.get(id)
	if tween != null and tween.is_running() and target.is_equal_approx(_dock_targets[id]):
		return
	if tween != null and tween.is_running():
		tween.kill()
	if animate and settings["auto_dock"] and control.visible and DisplayServer.get_name() != "headless" and not control.position.is_equal_approx(target):
		_dock_targets[id] = target
		tween = create_tween().set_trans(Tween.TRANS_QUAD).set_ease(Tween.EASE_OUT)
		_dock_tweens[id] = tween
		tween.tween_property(control, "position", target, DOCK_DURATION)
	else:
		control.position = target


func _on_component_visibility_changed(id: String) -> void:
	var control: Control = _components[id]["control"]
	if _selected == id and not control.visible:
		_select("")
	apply_layout(true)


func _dock_position(id: String, dimensions: Vector2, direction: String) -> Vector2:
	var target := _default_position(id, dimensions)
	var left := id == "event_feed"
	var mirror := _docked_mirror("mirror_left" if left else "mirror_right")
	if not mirror.has_area():
		return target
	if direction == "beside":
		var inset := mirror.end.x + 10.0 if left else mirror.position.x - dimensions.x - 10.0
		var beside := Rect2(Vector2(inset, target.y), dimensions)
		var opposite_mirror := _docked_mirror("mirror_right" if left else "mirror_left")
		if inset >= EDGE_PADDING and beside.end.x <= size.x - EDGE_PADDING:
			if not opposite_mirror.has_area() or not beside.intersects(opposite_mirror.grow(9.0)):
				if left or not _overlaps_left_dock(beside):
					return beside.position
	target.y = mirror.position.y - dimensions.y - 10.0
	return target


func _layout_size(id: String) -> Vector2:
	var settings: Dictionary = _layout[id]
	var control: Control = _components[id]["control"]
	return Vector2(settings["width"], settings["height"]).min(size).max(control.get_combined_minimum_size())


func _default_position(id: String, dimensions: Vector2) -> Vector2:
	var defaults: Dictionary = _components[id]["defaults"]
	return (size - dimensions) * Vector2(defaults["anchor_x"], defaults["anchor_y"]) + Vector2(defaults["offset_x"], defaults["offset_y"])


func _docked_mirror(id: String) -> Rect2:
	var control: Control = _components[id]["control"]
	if not control.visible or not _layout[id]["auto_dock"]:
		return Rect2()
	var dimensions := _layout_size(id)
	var point := _default_position(id, dimensions).clamp(Vector2.ZERO, (size - dimensions).max(Vector2.ZERO))
	return Rect2(point, dimensions)


func _overlaps_left_dock(beside: Rect2) -> bool:
	var feed: Control = _components["event_feed"]["control"]
	if not feed.visible or not _layout["event_feed"]["auto_dock"]:
		return false
	var dimensions := _layout_size("event_feed")
	var point := _dock_position("event_feed", dimensions, _layout["event_feed"]["dock_direction"])
	return beside.intersects(Rect2(point, dimensions).grow(9.0))


func set_physical_mirror_markers(markers: Dictionary) -> void:
	if _physical_markers == markers:
		return
	_physical_markers = markers
	_reposition_chrome()


func _draw() -> void:
	if not active:
		return
	if _guides.x >= 0.0:
		draw_dashed_line(Vector2(_guides.x, 0.0), Vector2(_guides.x, size.y), Color("#88eee2"), 1.0, 5.0)
	if _guides.y >= 0.0:
		draw_dashed_line(Vector2(0.0, _guides.y), Vector2(size.x, _guides.y), Color("#88eee2"), 1.0, 5.0)
	for id in _physical_markers:
		var selected := _camera_open and _camera_page == PHYSICAL_MIRROR_IDS.find(id) + 1
		draw_rect(_physical_markers[id], ACCENT if id == "cluster" else PHYSICAL_MIRROR_COLOR, false, 2.0 if selected else 1.0)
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
			if _dragging_center:
				_dragging_center = false
				_rebuild_inspector()
			_dragging = false
			_guides = Vector2(-1.0, -1.0)
			_reposition_chrome()
		accept_event()
	elif event is InputEventMouseMotion:
		if _dragging_center:
			center_mirror_dragged.emit(event.position - _drag_anchor)
			_drag_anchor = event.position
		elif _dragging:
			_update_pointer_edit(event.position)
		else:
			var corner := _handle_at(event.position)
			mouse_default_cursor_shape = (Control.CURSOR_FDIAGSIZE if corner.x == corner.y else Control.CURSOR_BDIAGSIZE) if corner != Vector2.ZERO else (Control.CURSOR_MOVE if not _component_at(event.position).is_empty() else Control.CURSOR_ARROW)
		accept_event()


func _start_pointer_edit(point: Vector2) -> void:
	_corner = _handle_at(point)
	if _corner == Vector2.ZERO:
		for id in _physical_markers:
			if _physical_markers[id].has_point(point):
				_open_camera_inspector(PHYSICAL_MIRROR_IDS.find(id) + 1, false)
				_dragging_center = id == "mirror_center"
				if _dragging_center:
					mouse_default_cursor_shape = Control.CURSOR_MOVE
				_drag_anchor = point
				return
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
		settings["auto_dock"] = false
		if is_instance_valid(_dock_button):
			_dock_button.disabled = false
		_guides = Vector2(-1.0, -1.0)
		rect.position = (rect.position + delta).clamp(Vector2.ZERO, (size - rect.size).max(Vector2.ZERO))
		for axis in 2:
			var pad := minf(EDGE_PADDING, maxf(0.0, (size[axis] - rect.size[axis]) * 0.5))
			var targets := [
				[0.0, pad, pad],
				[0.5, (size[axis] - rect.size[axis]) * 0.5, size[axis] * 0.5],
				[1.0, size[axis] - rect.size[axis] - pad, size[axis] - pad],
			]
			for entry in targets:
				var edge: float = entry[0]
				var aligned: float = entry[1]
				var guide: float = entry[2]
				if absf(rect.position[axis] - aligned) <= SNAP_DISTANCE:
					rect.position[axis] = aligned
					anchor[axis] = edge
					_guides[axis] = guide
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
	if not settings["auto_dock"]:
		var offset := rect.position - (size - rect.size) * anchor
		if _selected == "windshield_hud":
			var requested := Vector2(settings["width"], settings["height"]).min(size)
			offset = rect.position - (size - requested) * anchor + (rect.size - requested) * 0.5
		settings.merge({"anchor_x": anchor.x, "anchor_y": anchor.y, "offset_x": offset.x, "offset_y": offset.y}, true)
	apply_layout()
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
	if id == _selected and not _camera_open:
		return
	_camera_open = false
	_selected = id
	_dragging = false
	_rebuild_inspector()
	_reposition_chrome()


func _make_card() -> PanelContainer:
	var card := PanelContainer.new()
	card.theme_type_variation = &"FloatingCard"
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
	_inspector_dragging = false
	_dock_button = null
	for child in _inspector_content.get_children():
		_inspector_content.remove_child(child)
		child.queue_free()
	_inspector.visible = active and (_camera_open or not _selected.is_empty())
	if not _inspector.visible:
		return
	if _camera_open:
		_build_camera_inspector()
		return
	var id := _selected
	var spec: Array = _components[id]["spec"]
	var settings: Dictionary = _layout[id]
	var header := Label.new()
	header.text = _text(spec[0], spec[1])
	header.theme_type_variation = &"AccentLabel"
	_inspector_content.add_child(header)
	_add_inspector_properties(id, settings, spec[6])
	if id.begins_with("mirror_"):
		_add_button(_inspector_content, _text("Reset", "恢复默认"), _reset_component_properties.bind(id))
	elif id == "windshield_hud":
		var style := Label.new()
		style.text = _text("Style · Minimal", "样式 · 极简")
		_inspector_content.add_child(style)
	if settings.has("dock_direction"):
		var direction := OptionButton.new()
		direction.add_item(_text("Above Mirror", "后视镜上方"))
		direction.add_item(_text("Beside Mirror", "后视镜旁侧"))
		direction.select(1 if settings["dock_direction"] == "beside" else 0)
		direction.item_selected.connect(_set_dock_direction.bind(id))
		_inspector_content.add_child(direction)
	_dock_button = _add_button(_inspector_content, _text("Auto Dock", "自动停靠"), _auto_dock.bind(id))
	_dock_button.disabled = settings["auto_dock"]
	_inspector.reset_size()


func _add_inspector_properties(id: String, settings: Dictionary, properties: Dictionary) -> void:
	for key in properties:
		var property: Array = properties[key]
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
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row.add_child(label)
		var value_label := Label.new()
		value_label.text = _formatted_value(settings[key], property[6])
		row.add_child(value_label)
		var slider := HSlider.new()
		slider.name = key
		slider.min_value = property[3]
		slider.max_value = property[4]
		slider.step = property[5]
		slider.value = settings[key]
		slider.drag_started.connect(func() -> void: _inspector_dragging = true)
		slider.drag_ended.connect(func(_changed: bool) -> void:
			_inspector_dragging = false
			_position_inspector())
		slider.value_changed.connect(_set_numeric_property.bind(id, key, value_label, property[6]))
		_inspector_content.add_child(slider)


func _open_camera_inspector(page: int, toggle_current: bool = true) -> void:
	_camera_open = not (_camera_open and _camera_page == page and toggle_current)
	_camera_page = page
	_selected = ""
	_dragging = false
	_rebuild_inspector()
	_reposition_chrome()


func _build_camera_inspector() -> void:
	var titles := [_text("Driver Camera", "驾驶相机"), _text("Physical Left Mirror", "实体左镜"),
		_text("Physical Center Mirror", "实体中镜"), _text("Physical Right Mirror", "实体右镜"),
		_text("Digital Cluster", "数字仪表盘")]
	var heading := Label.new()
	heading.text = titles[_camera_page]
	heading.theme_type_variation = &"AccentLabel"
	_inspector_content.add_child(heading)
	if _camera_page == 0:
		_add_inspector_properties("camera", _camera_settings.merged(_model_calibration), _camera_properties)
	elif _camera_page == PHYSICAL_MIRROR_IDS.size():
		_add_inspector_properties("cluster", _camera_settings["cluster"], ClientConfig.CLUSTER_PROPERTIES)
		_add_inspector_properties("cluster_calibration", _model_calibration["cluster"], ClientConfig.CLUSTER_CALIBRATION_PROPERTIES)
		var styles := OptionButton.new()
		styles.add_item(_text("Wide OLED", "宽屏 OLED"))
		styles.add_item(_text("Twin Dial", "双圆表盘"))
		styles.select(1 if _model_calibration["cluster"]["style"] == "twin_dial" else 0)
		styles.item_selected.connect(func(index: int) -> void:
			_set_property("twin_dial" if index == 1 else "wide_oled", "cluster_calibration", "style"))
		_inspector_content.add_child(styles)
		_add_button(_inspector_content, _text("Reset Model Calibration", "恢复本车型校准"), func() -> void: cockpit_reset_requested.emit())
	else:
		var id: String = PHYSICAL_MIRROR_IDS[_camera_page - 1]
		var properties: Dictionary = _components[id]["spec"][6].duplicate()
		properties.erase("flip_h")
		_add_inspector_properties(id, _layout[id], properties)
		if id == "mirror_center":
			_add_inspector_properties("camera", _model_calibration, ClientConfig.CENTER_MIRROR_PROPERTIES)
			_add_button(_inspector_content, _text("Reset Center Mirror", "恢复中镜默认"), _reset_center_mirror)
	_inspector.reset_size()


func _reset_center_mirror() -> void:
	for key in ClientConfig.CENTER_MIRROR_PROPERTIES:
		_model_calibration[key] = ClientConfig.CENTER_MIRROR_PROPERTIES[key][2]
	camera_changed.emit()
	_rebuild_inspector()


func _set_dock_direction(index: int, id: String) -> void:
	_layout[id]["dock_direction"] = "beside" if index == 1 else "above"
	_layout[id]["auto_dock"] = true
	if is_instance_valid(_dock_button):
		_dock_button.disabled = true
	apply_layout(true)
	component_changed.emit(id)


func _auto_dock(id: String) -> void:
	var settings: Dictionary = _layout[id]
	if settings.has("dock_direction"):
		var control: Control = _components[id]["control"]
		var above := _dock_position(id, control.size, "above")
		var beside := _dock_position(id, control.size, "beside")
		settings["dock_direction"] = "beside" if control.position.distance_squared_to(beside) < control.position.distance_squared_to(above) else "above"
	settings["auto_dock"] = true
	apply_layout(true)
	component_changed.emit(id)
	_rebuild_inspector()


func _formatted_value(value: float, unit: String) -> String:
	match unit:
		"%": return "%d%%" % roundi(value * 100.0)
		"×": return "%.2f×" % value
		"s": return "%.1f s" % value
		"°": return "%.1f°" % value
		"m": return "%+.3f m" % value
		_: return "%d%s" % [roundi(value), unit]


func _set_numeric_property(value: float, id: String, key: String, label: Label, unit: String) -> void:
	label.text = _formatted_value(value, unit)
	_set_property(value, id, key)


func _set_property(value: Variant, id: String, key: String) -> void:
	if id == "camera":
		var settings := _model_calibration if ClientConfig.COCKPIT_CALIBRATION_LIMITS.has(key) else _camera_settings
		settings[key] = value
		camera_changed.emit()
		return
	if id == "cluster" or id == "cluster_calibration":
		var settings := _model_calibration if id == "cluster_calibration" else _camera_settings
		settings["cluster"][key] = value
		camera_changed.emit()
		return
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
	if not _inspector.visible or _inspector_dragging:
		return
	var target := Rect2()
	if _camera_open:
		if _camera_page > 0:
			var phys_id: String = PHYSICAL_MIRROR_IDS[_camera_page - 1]
			if _physical_markers.has(phys_id):
				target = _physical_markers[phys_id]
		if not target.has_area():
			_inspector.position = Vector2(8.0, _mode_bar.get_rect().end.y + 8.0)
			return
	else:
		if _selected.is_empty():
			return
		target = (_components[_selected]["control"] as Control).get_rect()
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
