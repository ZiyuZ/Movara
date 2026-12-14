extends "res://scripts/editor/editor_dialog.gd"

signal changed

const Project := preload("res://scripts/editor/road_project.gd")
var _project: Project
var _selector := OptionButton.new()
var _fields: Array[SpinBox] = []
var _tint := ColorPickerButton.new()
var _remove: Button


func setup(strings: RefCounted) -> void:
	title = strings.text("Static models", "静态模型")
	ok_button_text = strings.text("Apply", "应用")
	cancel_button_text = strings.text("Cancel", "取消")
	var grid := GridContainer.new()
	grid.columns = 2
	grid.add_theme_constant_override("v_separation", 10)
	grid.add_theme_constant_override("h_separation", 14)
	add_child(grid)
	_label(grid, strings.text("Instance", "实例"))
	_selector.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	grid.add_child(_selector)
	_selector.item_selected.connect(_select)
	for caption in ["X (m)", "Y (m)", "Z (m)", strings.text("Yaw (°)", "朝向 (°)"), strings.text("Scale", "缩放")]:
		_label(grid, caption)
		var field := SpinBox.new()
		field.custom_minimum_size.x = 190
		field.min_value = 0.001 if _fields.size() == 4 else -1e7
		field.max_value = 1000 if _fields.size() == 4 else 1e7
		field.step = 0.001
		field.select_all_on_focus = true
		grid.add_child(field)
		_fields.append(field)
	_label(grid, strings.text("Tint", "着色"))
	_tint.edit_alpha = false
	grid.add_child(_tint)
	_remove = add_button(strings.text("Delete", "删除"), true)
	_remove.pressed.connect(_delete)
	confirmed.connect(_apply)


func _label(grid: GridContainer, caption: String) -> void:
	var label := Label.new()
	label.text = caption
	label.theme_type_variation = &"MutedLabel"
	grid.add_child(label)


func open_project(project: Project, index := -1) -> void:
	_project = project
	_remove.add_theme_color_override("font_color", get_theme_color("danger", "Movara"))
	for state in ["normal", "hover", "pressed", "focus"]:
		_tint.add_theme_stylebox_override(state, get_theme_stylebox(state, "Button"))
	_tint.get_popup().add_theme_stylebox_override("panel",
		DialogTheme.box(get_theme_color("card", "Movara"), get_theme_color("border", "Movara"), 12))
	_selector.clear()
	for item: Dictionary in project.models:
		_selector.add_item("M%d" % item.id)
	_selector.select(index if index >= 0 else project.models.size() - 1)
	_select(_selector.selected)
	popup_centered()


func _select(index: int) -> void:
	var item: Dictionary = _project.models[index]
	var values: Array = item.position + [item.yaw, item.scale]
	for i in values.size():
		_fields[i].value = values[i]
	_tint.color = Color(item.tint)


func _apply() -> void:
	for field in _fields:
		if field.get_line_edit().has_focus():
			field.apply()
	_project.edit_model(_selector.selected, {
		"position": [_fields[0].value, _fields[1].value, _fields[2].value],
		"yaw": _fields[3].value, "scale": _fields[4].value, "tint": _tint.color.to_html(false)})
	changed.emit()


func _delete() -> void:
	_project.edit_model(_selector.selected, {})
	hide()
	changed.emit()
