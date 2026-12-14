extends "res://scripts/editor/editor_dialog.gd"
## Only explicit overrides are stored. Geometry and lane choices come from the compiler.

const Project := preload("res://scripts/editor/road_project.gd")
const Canvas := preload("res://scripts/editor/road_canvas.gd")
const Strings := preload("res://scripts/ui/ui_strings.gd")

var _project: Project
var _revision: int
var _grid := GridContainer.new()
var _rows: Array[Dictionary] = []
var _scroll := ScrollContainer.new()
var _reset: Button


func _ready() -> void:
	super()
	_grid.columns = 4
	_grid.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_grid.add_theme_constant_override("h_separation", 10)
	_grid.add_theme_constant_override("v_separation", 8)
	_scroll.add_child(_grid)
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	add_child(_scroll)
	_reset = add_button("Reset", true)
	_reset.pressed.connect(func() -> void:
		for row in _rows:
			for button: Button in row.buttons.values():
				button.set_pressed_no_signal(true)
			_guard(row.buttons))
	confirmed.connect(_apply)


func _guard(buttons: Dictionary) -> void:
	var count := 0
	for button: Button in buttons.values():
		count += int(button.button_pressed)
	for button: Button in buttons.values():
		button.disabled = count == 1 and button.button_pressed
		button.add_theme_stylebox_override("disabled", button.get_theme_stylebox("pressed"))
		button.add_theme_color_override("font_disabled_color", get_theme_color("accent", "Movara"))


func present(project: Project, canvas: Canvas, junction: Dictionary, strings: Strings) -> void:
	_project = project
	_revision = project.revision
	title = strings.text("Allowed turns", "允许转向") + "   ·   %d × %d" % junction.roads
	_reset.text = strings.text("Restore defaults", "恢复默认")
	get_ok_button().text = strings.text("Apply", "应用")
	get_cancel_button().text = strings.text("Cancel", "取消")
	for node in _grid.get_children():
		node.free()
	_rows.clear()
	var labels := {"left": strings.text("Left", "左转"), "straight": strings.text("Straight", "直行"), "right": strings.text("Right", "右转")}
	for item: Dictionary in junction.lanes:
		var road: Dictionary = canvas._by_id[int(item.road)]
		var lane := int(item.lane)
		var cross := int(junction.roads[1] if road.id == int(junction.roads[0]) else junction.roads[0])
		var heading := canvas._axis(road) * (-1 if lane > 0 else 1)
		var bearing := roundi(heading.angle() / (PI / 4.0))
		var direction := ["→", "↗", "↑", "↖", "←", "↙", "↓", "↘"][posmod(bearing, 8)] as String
		var label := Label.new()
		label.text = strings.text("Road %d   %s   Lane %d", "道路 %d   %s   车道 %d") % [road.id, direction, absi(lane)]
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		_grid.add_child(label)
		var allowed: Array = item.options
		for rule: Dictionary in road.get("turns", []):
			if rule.cross == cross and rule.lane == lane:
				allowed = rule.allowed
		var buttons := {}
		for turn: String in labels:
			var button := Button.new()
			button.text = labels[turn]
			button.custom_minimum_size = Vector2(88, 36)
			button.add_theme_color_override("font_pressed_color", get_theme_color("accent", "Movara"))
			button.add_theme_color_override("font_hover_pressed_color", get_theme_color("accent", "Movara"))
			button.toggle_mode = true
			button.disabled = not turn in item.options
			if not button.disabled:
				buttons[turn] = button
				button.button_pressed = turn in allowed
				button.pressed.connect(_guard.bind(buttons))
			_grid.add_child(button)
		_guard(buttons)
		_rows.append({"road": road, "cross": cross, "lane": lane, "buttons": buttons})
	_scroll.scroll_vertical = 0
	_popup_sized(Vector2i(570, mini(510, 152 + _rows.size() * 44)))


func _apply() -> void:
	var edits := []
	var rules := {}
	for row in _rows:
		var id: int = row.road.id
		if not rules.has(id):
			rules[id] = row.road.get("turns", []).duplicate()
		var allowed := []
		for turn: String in row.buttons:
			if row.buttons[turn].button_pressed:
				allowed.append(turn)
		var list: Array = rules[id]
		var index := list.find_custom(func(rule: Dictionary) -> bool:
			return rule.cross == row.cross and rule.lane == row.lane)
		if allowed.size() == row.buttons.size():
			if index >= 0:
				list.remove_at(index)
		elif index < 0:
			list.append({"cross": row.cross, "lane": row.lane, "allowed": allowed})
		elif list[index].allowed.size() != allowed.size() or not allowed.all(func(turn: String) -> bool: return turn in list[index].allowed):
			list[index] = {"cross": row.cross, "lane": row.lane, "allowed": allowed}
	for road: Dictionary in _project.roads:
		if rules.has(road.id) and rules[road.id] != road.get("turns", []):
			edits.append({"kind": "roads", "id": road.id, "set": {"turns": rules[road.id]}})
	if not edits.is_empty():
		_project.apply_batch(edits, _revision)
