extends "res://scripts/editor/editor_dialog.gd"
## The caller keeps the active draft until confirmation. No command is replayed.

const Project := preload("res://scripts/editor/road_project.gd")
const Strings := preload("res://scripts/ui/ui_strings.gd")
const Canvas := preload("res://scripts/editor/road_canvas.gd")

var candidate := {}
var _before := {}
var _map := Canvas.new()
var _original := CheckButton.new()
var _summary := Label.new()
var _changes := ItemList.new()
var _values := RichTextLabel.new()


func setup(strings: Strings) -> void:
	title = strings.text("Review scene edits", "预览工程修改")
	ok_button_text = strings.text("Apply edits", "应用修改")
	cancel_button_text = strings.text("Cancel", "取消")
	var panel := VBoxContainer.new()
	panel.add_theme_constant_override("separation", 12)
	add_child(panel)
	var header := HBoxContainer.new()
	panel.add_child(header)
	_summary.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_child(_summary)
	_original.text = strings.text("Show original", "查看原稿")
	_original.toggled.connect(_compare)
	header.add_child(_original)
	var body := HBoxContainer.new()
	body.add_theme_constant_override("separation", 12)
	body.size_flags_vertical = Control.SIZE_EXPAND_FILL
	panel.add_child(body)
	_map.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_map.inspecting = true
	_map.resized.connect(_map.fit_roads)
	body.add_child(_map)
	_changes.custom_minimum_size.x = 270
	_changes.add_theme_constant_override("v_separation", 8)
	_changes.item_selected.connect(_focus_change)
	body.add_child(_changes)
	_values.custom_minimum_size.y = 80
	_values.selection_enabled = true
	panel.add_child(_values)
	var note := Label.new()
	note.theme_type_variation = &"MutedLabel"
	note.text = strings.text("Undo all edits in one step. Press F5 to test.", "修改可一次撤销。按 F5 试跑。")
	panel.add_child(note)


func present(project: Project, data: Dictionary, strings: Strings) -> void:
	var text := get_theme_color("text", "Movara")
	var panel := DialogTheme.box(get_theme_color("surface", "Movara"), get_theme_color("border", "Movara"), 10)
	_values.add_theme_stylebox_override("normal", panel)
	_values.add_theme_color_override("default_color", text)
	_changes.add_theme_stylebox_override("panel", panel)
	_changes.add_theme_color_override("font_color", text)
	_changes.add_theme_color_override("font_selected_color", get_theme_color("accent", "Movara"))
	var selected := DialogTheme.box(get_theme_color("accent_fill", "Movara"), Color.TRANSPARENT, 4)
	for state in ["selected", "selected_focus", "hovered_selected", "hovered_selected_focus"]:
		_changes.add_theme_stylebox_override(state, selected)
	_changes.add_theme_stylebox_override("hovered", DialogTheme.box(get_theme_color("hover", "Movara"), Color.TRANSPARENT, 4))
	candidate = data
	_before = {"roads": project.roads, "models": project.models, "details": project.details, "grid": project.grid}
	_original.set_pressed_no_signal(false)
	_changes.clear()
	_values.text = strings.text("Select a change to inspect it", "选中一条变更查看详情")
	var counts := {"add": 0, "set": 0, "delete": 0}
	var signs := {"add": "+", "set": "~", "delete": "−"}
	for item: Dictionary in data.changes:
		counts[item.action] += 1
		var fields := ", ".join(item.get("fields", []))
		var line := "%s  %s  %s   %s" % [signs[item.action], item.kind, str(item.id), fields]
		var index := _changes.add_item(line)
		_changes.set_item_tooltip(index, line)
	_summary.text = strings.text("%d added    %d changed    %d deleted", "新增 %d    修改 %d    删除 %d") % [counts.add, counts.set, counts.delete]
	get_ok_button().disabled = data.changes.is_empty()
	_map.chinese = strings.language == "zh"
	_compare(false)
	_popup_sized(Vector2i(940, 620))


func _compare(original: bool) -> void:
	var data := _before if original else candidate
	_map.grid = data.grid
	_map.models = data.models
	_map.details = data.details
	_map.set_model(data.roads, 0)
	_map.fit_roads()
	var selected := _changes.get_selected_items()
	if not selected.is_empty():
		_locate(data, candidate.changes[selected[0]])


func _focus_change(index: int) -> void:
	var change: Dictionary = candidate.changes[index]
	var lines := PackedStringArray()
	for field: String in change.get("fields", []):
		var diff: Dictionary = change["values"][field]
		lines.append("%s   %s   →   %s" % [field, JSON.stringify(diff.before), JSON.stringify(diff.after)])
	if lines.is_empty():
		var source := _before if change.action == "delete" else candidate
		var items: Array = source.get(change.kind, source.details.get(change.kind, []))
		for record: Dictionary in items:
			if record.id == change.id:
				lines.append(JSON.stringify(record))
				break
	_values.text = "\n".join(lines)
	_values.scroll_to_line(0)
	_original.set_pressed_no_signal(change.action == "delete")
	_compare(_original.button_pressed)


func _locate(data: Dictionary, change: Dictionary) -> void:
	if change.kind in ["project", "scene"]:
		return
	var items: Array = data.get(change.kind, data.details.get(change.kind, []))
	for item: Dictionary in items:
		if item.id != change.id:
			continue
		if change.kind == "roads":
			_map.set_model(data.roads, item.id)
			_map._center = (_map._point(item.start) + _map._point(item.end)) * 0.5
		elif item.has("position"):
			_map._center = _map._point(item.position)
			_map._zoom = 5
		else:
			var bounds := Rect2(_map._point(item.footprint[0]), Vector2.ZERO)
			for p: Array in item.footprint:
				bounds = bounds.expand(_map._point(p))
			_map._center = bounds.get_center()
			_map._zoom = minf(5, minf(_map.size.x / bounds.size.x, _map.size.y / bounds.size.y) * 0.75)
		_map.queue_redraw()
		return
