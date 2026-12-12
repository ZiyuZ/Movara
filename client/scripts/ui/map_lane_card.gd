extends "res://scripts/ui/ui_floating_panel.gd"
## Read-only lane inspection. Keep the committed hit separate from hover and vehicle focus.
const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const View := preload("res://scripts/tactical_2d_view.gd")
const MARKS := {"solid": "实线", "broken": "虚线", "solid solid": "双实线",
	"broken broken": "双虚线", "solid broken": "实虚线", "broken solid": "虚实线",
	"none": "无", "curb": "路缘"}
var groups := []
var selected := {}
var locked := false
var _level := 0
var _view: View
var _strings: UiStrings
var _vehicle := false
var _path := []
var _upstream := false
var _lock_button: Button
var _scroll := ScrollContainer.new()
var _body := VBoxContainer.new()


func build(view: View, strings: UiStrings, close_icon: Texture2D) -> void:
	_view = view
	_strings = strings
	custom_minimum_size.x = 252
	z_as_relative = false
	z_index = 12
	hide()
	configure("", null, null, close_icon, {"show_pin": false, "show_separator": false,
		"accent_heading": true, "separation": 6})
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	content.add_child(_scroll)
	_body.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_body.add_theme_constant_override("separation", 6)
	_scroll.add_child(_body)
	view.resized.connect(_fit)
	close_requested.connect(clear)
	refresh_language()


func refresh_language() -> void:
	set_language(_strings.language)
	if not selected.is_empty():
		_rebuild()


func clear() -> void:
	groups.clear()
	selected = {}
	locked = false
	_vehicle = false
	_path = []
	hide()
	_view.show_lane({})


func pick(pointer: Vector2) -> void:
	_vehicle = false
	var candidates := _view.lane_index().levels(_view.screen_to_core(pointer))
	if locked:
		for i in candidates.size():
			for hit in candidates[i]:
				if hit.lane.key.road_id == selected.lane.key.road_id:
					groups = candidates
					_commit(i, hit)
					return
		_restore()
		show()
		_lock_button.modulate.a = 0.5
		_lock_button.create_tween().tween_property(_lock_button, "modulate:a", 1.0, 0.2)
		return
	if candidates.is_empty():
		clear()
		return
	groups = candidates
	_commit(0, groups[0][0])


func _commit(level: int, hit: Dictionary) -> void:
	_level = level
	selected = hit
	_upstream = false
	_path = []
	_restore()
	_rebuild()
	show()
	place()


func place() -> void:
	if selected.is_empty() or _vehicle:
		return
	var anchor := _view.core_to_screen(selected.p)
	var in_view := Rect2(Vector2.ZERO, _view.size).has_point(anchor)
	visible = in_view or locked
	if visible:
		place_card(anchor, _view.size, 24.0)


func focus_vehicle(entity: Dictionary) -> String:
	if not _vehicle:
		_vehicle = true
		hide()
	var hit := _view.vehicle_lane(entity)
	_view.show_lane(hit)
	return "" if hit.is_empty() else _lane_name(hit.lane)


func release_vehicle() -> void:
	if _vehicle:
		_vehicle = false
		if locked:
			_restore()
			place()
		else:
			clear()


func handle_key(key: Key) -> bool:
	if _vehicle or selected.is_empty():
		return false
	if key == KEY_ESCAPE:
		clear()
		return true
	if key not in [KEY_BRACKETLEFT, KEY_BRACKETRIGHT] or groups.size() < 2 or locked or not visible:
		return false
	var level := clampi(_level + (1 if key == KEY_BRACKETLEFT else -1), 0, groups.size() - 1)
	if level != _level:
		_commit(level, groups[level][0])
	return true


func _restore() -> void:
	if not _vehicle:
		_view.show_lane(selected, _path)


func _toggle_lock() -> void:
	locked = not locked
	_rebuild()


func _direction(upstream: bool) -> void:
	_upstream = upstream
	_path = []
	_restore()
	_rebuild()


func _toggle_path(path: Array) -> void:
	_path = [] if _path == path else path
	_restore()
	_rebuild()


func _lane_name(lane: Dictionary) -> String:
	return _strings.text("Road %s  ·  Lane %d", "道路 %s  ·  车道 %d") % [lane.key.road_id, lane.key.lane_id]


func _button(title: String, callback: Callable, active: bool, preview: Callable) -> Button:
	var button := UiStrings.button(title, callback)
	button.toggle_mode = true
	button.set_pressed_no_signal(active)
	button.alignment = HORIZONTAL_ALIGNMENT_LEFT
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	if preview.is_valid():
		button.mouse_entered.connect(preview)
		button.mouse_exited.connect(_restore)
	_body.add_child(button)
	return button


func _line(title: String, value: String) -> void:
	var row := HBoxContainer.new()
	var label := Label.new()
	label.text = title
	label.theme_type_variation = &"MutedLabel"
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(label)
	var field := Label.new()
	field.text = value
	row.add_child(field)
	_body.add_child(row)


func _mark(kind: String) -> String:
	return _strings.text(kind.capitalize(), MARKS.get(kind, kind)) if not kind.is_empty() else "—"


func _rebuild() -> void:
	for child in _body.get_children():
		_body.remove_child(child)
		child.queue_free()
	var lane: Dictionary = selected.lane
	var index := _view.lane_index()
	heading.text = _lane_name(lane)
	if groups.size() > 1:
		for i in groups.size():
			var hit: Dictionary = selected if i == _level else groups[i][0]
			var name := _strings.text("Level %d", "第 %d 层") % (groups.size() - i)
			if groups.size() == 2:
				name = _strings.text("Upper", "上层") if i == 0 else _strings.text("Lower", "下层")
			var title := _strings.text("%s   Road %s    %.1f m", "%s   道路 %s    %.1f m") % [name, hit.lane.key.road_id, hit.z]
			var button := _button(title, _commit.bind(i, hit), i == _level, _view.show_lane.bind(hit))
			button.disabled = locked and i != _level
			if button.disabled:
				button.mouse_filter = Control.MOUSE_FILTER_IGNORE
	# Same-grade connectors are alternatives within a level, never extra decks.
	if groups[_level].size() > 1:
		for hit in groups[_level]:
			if not locked or hit.lane.key.road_id == lane.key.road_id:
				_button(_lane_name(hit.lane), _commit.bind(_level, hit), hit.index == selected.index,
					_view.show_lane.bind(hit))
	var marks := index.boundary_marks(selected)
	_line(_strings.text("Left / right", "左 / 右标线"), _mark(marks[0]) + " / " + _mark(marks[1]))
	var end: Dictionary = index.runs[selected.index][-1]
	if end.get("signal_group") != null:
		var axis := _strings.text("N–S", "南北") if end.signal_group == "NorthSouth" else _strings.text("E–W", "东西")
		if end.left_turn_only:
			axis += _strings.text(" left", "左转")
		_line(_strings.text("Signal", "信号组"), "%s · %s" % [end.signal_junction_id, axis])
	_paths(index)
	if groups.size() > 1 or locked:
		_lock_button = _button(_strings.text("Unlock level", "解锁当前层") if locked else
			_strings.text("Lock level", "锁定当前层"), _toggle_lock, locked, Callable())
		_lock_button.alignment = HORIZONTAL_ALIGNMENT_CENTER
	_fit()


func _fit() -> void:
	var fixed := get_combined_minimum_size().y - _scroll.get_combined_minimum_size().y
	var desired := _body.get_combined_minimum_size()
	var height := minf(desired.y, maxf(64, _view.size.y - fixed - 24))
	var gutter := _scroll.get_v_scroll_bar().get_combined_minimum_size().x if height < desired.y else 0.0
	_scroll.custom_minimum_size = Vector2(desired.x + gutter, height)
	reset_size()


func _paths(index: View.LaneIndex) -> void:
	var outgoing := index.paths_from(selected.index)
	var incoming := index.paths_from(selected.index, true)
	if outgoing.is_empty() and incoming.is_empty():
		return
	if outgoing.is_empty() or incoming.is_empty():
		_upstream = outgoing.is_empty()
	var tabs := HBoxContainer.new()
	_body.add_child(tabs)
	for upstream: bool in [false, true]:
		var title := _strings.text("Upstream", "上游") if upstream else _strings.text("Downstream", "下游")
		var count := incoming.size() if upstream else outgoing.size()
		var tab := UiStrings.button("%s  %d" % [title, count], _direction.bind(upstream))
		tab.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		tab.toggle_mode = true
		tab.disabled = count == 0
		tab.set_pressed_no_signal(_upstream == upstream)
		tabs.add_child(tab)
	var paths := incoming if _upstream else outgoing
	for path in paths:
		var exit_lane: Dictionary = index.lanes[path[-1]]
		var a: Array = index.lanes[path[0]].polyline
		var b: Array = exit_lane.polyline
		var approach := Vector2(a[-1].x - a[-2].x, a[-1].y - a[-2].y)
		var leave := Vector2(b[1].x - b[0].x, b[1].y - b[0].y)
		var angle := rad_to_deg(approach.angle_to(leave))
		var turn := "↑" if absf(angle) < 35 else ("←" if angle > 0 else "→")
		if absf(angle) > 145:
			turn = "↶"
		_button(turn + "   " + _lane_name(index.lanes[path[0]] if _upstream else exit_lane), _toggle_path.bind(path), path == _path,
			_view.show_lane.bind(selected, path))
