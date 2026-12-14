extends VBoxContainer

signal closed
signal navigation_changed
signal run_ready(session: Session, package: Dictionary)

const Session := preload("res://scripts/client_session.gd")

const ClientTheme := preload("res://scripts/ui/ui_theme.gd")

const Package := preload("res://scripts/scene_package.gd")
const LaneCard := preload("res://scripts/ui/map_lane_card.gd")
const TrialView := preload("res://scripts/editor/trial_view.gd")
const Project := preload("res://scripts/editor/road_project.gd")
const Canvas := preload("res://scripts/editor/road_canvas.gd")
const Trial := preload("res://scripts/editor/road_trial.gd")
const Strings := preload("res://scripts/ui/ui_strings.gd")
const Palette := preload("res://scripts/command_palette.gd")

var strings := Strings.new()
var project := Project.new()
var canvas := Canvas.new()
var trial := Trial.new()
var _map := Tactical2DView.new()
var _card := LaneCard.new()
var _street: Button
var _lighting := OptionButton.new()
var _street_active := false
const EditorBar := preload("res://scripts/editor/editor_bar.gd")
var header := HBoxContainer.new()
var _commands := EditorBar.new()
var _rail := PanelContainer.new()
var _buttons: Array[Button]
var _layer := 0
var _property_panel := PanelContainer.new()
var _road_title := Label.new()
var _edits := preload("res://scripts/editor/edit_preview.gd").new()
var _remove: Button
var _title := Label.new()
var _status := Label.new()
var _tools := HBoxContainer.new()
var _playback: HBoxContainer
var _properties := VBoxContainer.new()
var _run: Button
var _pause: Button
var _switch: Button
var _preview: TrialView
var _lanes := {}
var _inspector := preload("res://scripts/editor/street_inspector.gd").new()
var _detail_tools: HBoxContainer
var _height := OptionButton.new()
var _ramps := OptionButton.new()
var _straight: Button
var library := preload("res://scripts/scene_library.gd").new()
var entry := {}
const AppDialog := preload("res://scripts/ui/app_dialog.gd")
var _naming := AppDialog.new()
var _name := LineEdit.new()
var _import := FileDialog.new()
var _report := AppDialog.new()
var _draft := []
var _models := preload("res://scripts/editor/model_dialog.gd").new()
var _discard := AppDialog.new()
var _after_discard: Callable


func _ready() -> void:
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	add_theme_constant_override("separation", 0)
	add_child(header)
	header.mouse_filter = Control.MOUSE_FILTER_PASS
	header.add_theme_constant_override("separation", 6)
	header.size_flags_horizontal = SIZE_EXPAND_FILL
	header.add_child(_commands)
	_commands.apply_theme(theme)
	theme_changed.connect(func() -> void: _commands.apply_theme(theme))
	_build_menus()
	_title.size_flags_horizontal = SIZE_EXPAND_FILL
	_title.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_title.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_title.mouse_filter = MOUSE_FILTER_IGNORE
	header.add_child(_title)
	header.add_child(_tools)
	_run = _button(_tools, strings.text("Run", "运行"), _start, "F5")
	_run.theme_type_variation = &"PrimaryButton"
	_run.icon = Palette.load_lucide_icon("play", Color.WHITE)
	_playback = _row(header)
	_switch = _button(_playback, "", _switch_view, "Tab")
	_street = _button(_playback, "", _toggle_street, "V")
	_lighting.add_item(strings.text("Daylight", "日间"))
	_lighting.add_item(strings.text("Sunset", "黄昏"))
	_lighting.add_item(strings.text("Overcast", "阴天"))
	_lighting.tooltip_text = strings.text("Preview lighting only", "仅调整预览光照")
	_lighting.item_selected.connect(func(index: int) -> void: _preview.set_lighting(index))
	_playback.add_child(_lighting)
	_lighting.hide()
	_pause = _button(_playback, "", _toggle_pause, "Space")
	_playback.hide()

	var stage := Control.new()
	stage.size_flags_vertical = SIZE_EXPAND_FILL
	add_child(stage)
	canvas.chinese = strings.language == "zh"
	stage.add_child(canvas)
	canvas.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	canvas.road_drawn.connect(func(a: Vector2, b: Vector2) -> void:
		project.add(a, b)
		_refresh())
	canvas.road_moved.connect(func(id: int, a: Vector2, b: Vector2) -> void:
		project.change(id, {"start": [a.x, a.y], "end": [b.x, b.y]})
		_refresh())
	canvas.detail_edited.connect(_edit_detail)
	canvas.bend_changed.connect(func(id: int, bend: float) -> void:
		project.change(id, {"bend": bend})
		_refresh())
	canvas.model_selected.connect(func(index: int) -> void: _models.open_project(project, index))
	canvas.model_moved.connect(func(index: int, target: Vector2) -> void:
		project.edit_model(index, {"position": [target.x, target.y, project.models[index].position[2]]})
		_refresh())
	canvas.road_selected.connect(func(id: int) -> void:
		project.selection = id
		_refresh())
	canvas.hint_changed.connect(_message)
	stage.add_child(_map)
	_map.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	_map.hide()
	_map.add_child(_card)
	_card.build(_map, strings, Palette.load_lucide_icon("x", ClientTheme.DARK.text))
	_card.z_as_relative = true
	_map.map_clicked.connect(func(point: Vector2, _double: bool) -> void: _card.pick(point))
	_map.map_projection_changed.connect(_card.place)
	_map.resized.connect(_card.place)
	add_child(trial)
	trial.started.connect(_started)
	trial.failed.connect(_stop)
	trial.discarded.connect(func() -> void: _run.disabled = project.roads.is_empty())
	trial.frame.connect(_present)

	_rail.theme_type_variation = &"FloatingCard"
	_rail.position = Vector2(16, 16)
	stage.add_child(_rail)
	_buttons = EditorBar.tools(_rail, [strings.text("Roads", "道路"), strings.text("Trees", "树木"),
			strings.text("Buildings", "建筑"), strings.text("Turns", "转向"), strings.text("Sight", "视线")], _set_layer)
	_buttons[0].button_pressed = true
	_property_panel.theme_type_variation = &"FloatingCard"
	_property_panel.custom_minimum_size.x = 194
	stage.add_child(_property_panel)
	_property_panel.set_anchors_and_offsets_preset(PRESET_TOP_RIGHT)
	_property_panel.grow_horizontal = GROW_DIRECTION_BEGIN
	_property_panel.offset_right = -16
	_property_panel.offset_left = -210
	_property_panel.offset_top = 16
	_property_panel.add_child(_properties)
	_properties.add_theme_constant_override("separation", 9)
	_properties.minimum_size_changed.connect(_property_panel.reset_size)
	_road_title.theme_type_variation = &"AccentLabel"
	_properties.add_child(_road_title)
	var footer := _bar()
	_status.size_flags_horizontal = SIZE_EXPAND_FILL
	_status.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_status.add_theme_font_size_override("font_size", 13)
	_status.custom_minimum_size.y = 22
	add_child(_inspector)
	_inspector.setup(canvas, strings, _status, footer)
	_inspector.changed.connect(_refresh)
	_detail_tools = _row(footer)
	_button(_detail_tools, "−", _resize_detail.bind(-1))
	_button(_detail_tools, "+", _resize_detail.bind(1))
	_button(_detail_tools, strings.text("Delete", "删除"), _delete, "Del")
	footer.add_child(_status)
	for key: String in ["forward", "reverse"]:
		var label := Label.new()
		label.text = strings.text("Forward", "正向") if key == "forward" else strings.text("Reverse", "反向")
		var row := _row(_properties)
		label.size_flags_horizontal = SIZE_EXPAND_FILL
		row.add_child(label)
		var picker := OptionButton.new()
		for n in range(1, 5):
			picker.add_item(str(n))
		picker.item_selected.connect(_set_lanes.bind(key))
		row.add_child(picker)
		_lanes[key] = picker
	_height.add_item(strings.text("Ground", "地面"), 0)
	for level in range(5, 51):
		_height.add_item(strings.text("Bridge", "高架") + "  %d m" % level, level)
	_height.item_selected.connect(_set_height)
	_properties.add_child(_height)
	_ramps.tooltip_text = strings.text("Length of each approach ramp", "每端引坡长度")
	_ramps.item_selected.connect(func(index: int) -> void:
		project.change(project.selection, {"ramp_length": _ramps.get_item_metadata(index)})
		_refresh())
	_properties.add_child(_ramps)
	_straight = _button(_properties, strings.text("Straighten", "拉直"), func() -> void:
		project.change(project.selection, {"bend": 0})
		_refresh())
	_remove = _button(_properties, strings.text("Delete", "删除"), _delete, "Del")

	for dialog in [_naming, _discard, _report]:
		dialog.cancel_button_text = strings.text("Cancel", "取消")
	_naming.ok_button_text = strings.text("Save", "保存")
	_report.ok_button_text = strings.text("Import", "导入")
	_discard.title = strings.text("Unsaved changes", "尚未保存")
	_discard.destructive = true
	_naming.title = strings.text("Save to scene library", "保存到场景库")
	_name.custom_minimum_size.x = 320
	_naming.add_child(_name)
	_naming.confirmed.connect(func() -> void: _save_library(_name.text.strip_edges(), {}))
	add_child(_naming)
	_import.use_native_dialog = true
	_import.access = FileDialog.ACCESS_FILESYSTEM
	_import.file_mode = FileDialog.FILE_MODE_OPEN_FILE
	_import.filters = PackedStringArray(["*.xodr,*.glb,*.edits.json ; OpenDRIVE / GLB / Movara edits"])
	_import.file_selected.connect(_import_asset)
	add_child(_import)
	_report.title = strings.text("Import editable copy", "导入可编辑副本")
	_report.confirmed.connect(_accept_import)
	add_child(_report)
	add_child(_edits)
	_edits.setup(strings)
	_edits.confirmed.connect(_apply_edits)
	add_child(_models)
	_models.setup(strings)
	_models.changed.connect(_refresh)
	_discard.dialog_text = strings.text("Discard unsaved changes?", "放弃未保存的更改？")
	_discard.ok_button_text = strings.text("Discard", "放弃")
	_discard.confirmed.connect(func() -> void: _after_discard.call())
	add_child(_discard)
	_refresh()


func _build_menus() -> void:
	_commands.menu("file", strings.text("File", "文件"))
	_commands.action("file", "new", strings.text("New scene", "新建场景"), confirm_discard.bind(_new_project), KEY_MASK_CTRL | KEY_N)
	_commands.action("file", "save", strings.text("Save", "保存"), _save, KEY_MASK_CTRL | KEY_S)
	_commands.action("file", "copy", strings.text("Save as…", "另存为…"), _save_as, KEY_MASK_CTRL | KEY_MASK_SHIFT | KEY_S)
	_commands.menus.file.add_separator()
	_commands.action("file", "import", strings.text("Import…", "导入…"), _choose_import)
	_commands.action("file", "close", strings.text("Close scene", "关闭场景"), request_close)
	_commands.menu("edit", strings.text("Edit", "编辑"))
	_commands.action("edit", "undo", strings.text("Undo", "撤销"), _history.bind(false), KEY_MASK_CTRL | KEY_Z)
	_commands.action("edit", "redo", strings.text("Redo", "重做"), _history.bind(true), KEY_MASK_CTRL | KEY_Y)
	_commands.action("edit", "delete", strings.text("Delete", "删除"), _delete, KEY_DELETE)
	_commands.menu("view", strings.text("View", "视图"))
	_commands.action("view", "fit", strings.text("Fit to view", "显示全图"), canvas.fit_roads, KEY_HOME)
	_commands.action("view", "background", strings.text("Buildings and trees", "建筑与树木"), _toggle_details, 0, true)
	_commands.menu("scene", strings.text("Scene", "场景"))
	_commands.action("scene", "models", strings.text("Models…", "模型…"), _edit_models)
	_commands.menus.scene.add_separator()
	_commands.action("scene", "generate", strings.text("Add buildings and trees", "自动布置建筑与树木"), _populate)
	_commands.action("scene", "one", strings.text("Along selected road", "仅在所选道路两侧布置"), _populate.bind(true))
	_commands.action("scene", "trees", strings.text("Plant trees", "自动种植行道树"), _populate.bind(false, true, false))
	_commands.action("scene", "buildings", strings.text("Add buildings", "自动布置建筑"), _populate.bind(false, false, true))


func _bar() -> HBoxContainer:
	var panel := PanelContainer.new()
	panel.theme_type_variation = &"StatusCard"
	add_child(panel)
	return _row(panel)


func _row(parent: Control) -> HBoxContainer:
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 9)
	parent.add_child(row)
	return row


func _button(parent: Control, title: String, action: Callable, shortcut := "") -> Button:
	var button := Button.new()
	button.text = title
	button.tooltip_text = shortcut
	button.custom_minimum_size.y = 32
	button.pressed.connect(action)
	parent.add_child(button)
	return button


func _refresh() -> void:
	_refresh_controls()
	if not project.edit_error.is_empty():
		_message(project.edit_error)
		project.edit_error = ""


func _refresh_controls() -> void:
	canvas.grid = project.grid
	canvas.details = project.details
	canvas.models = project.models
	canvas.set_model(project.roads, project.selection)
	var title := project.path.get_file() if not project.path.is_empty() else strings.text("Untitled", "未命名")
	title = entry.get("name", title)
	_title.text = title + ("  •" if project.dirty() else "")
	_title.tooltip_text = title
	_run.disabled = project.roads.is_empty() or trial.candidate != null
	var road := project.selected()
	var drawing := _layer == 0
	_property_panel.visible = drawing and not road.is_empty()
	_detail_tools.visible = not drawing and canvas.detail_index >= 0
	_commands.available("undo", not project._undo.is_empty())
	_commands.available("redo", not project._redo.is_empty())
	_commands.available("delete", not road.is_empty() or _detail_tools.visible)
	_commands.available("background", drawing)
	_commands.checked("background", canvas.show_details)
	for id in ["generate", "trees", "buildings"]:
		_commands.available(id, not project.roads.is_empty())
	_commands.available("one", not road.is_empty() and road.get("elevation", 0) == 0)
	_commands.available("models", not project.models.is_empty())
	_status.remove_theme_color_override("font_color")
	_inspector.refresh(project, _layer)
	if canvas.inspecting:
		return
	if not drawing:
		if canvas.detail_index >= 0:
			var item: Dictionary = project.details[canvas.detail_tool][canvas.detail_index]
			_status.text = strings.text("Height %.1f m", "高度 %.1f 米") % item.height
		else:
			_status.text = strings.text("%d trees    ·    %d buildings", "%d 棵树    ·    %d 栋建筑") % [project.details.trees.size(), project.details.buildings.size()]
		return
	if road.is_empty():
		_status.text = strings.text("%d roads", "%d 条道路") % project.roads.size() if not project.roads.is_empty() else ""
	else:
		_road_title.text = strings.text("Road %d", "道路 %d") % road.id
		var linked := not project.branch_of(road.id).is_empty()
		_height.visible = not linked and not road.has("branch_of")
		var level: float = road.get("elevation", 0)
		var level_index := _height.get_item_index(int(level))
		_height.select(level_index)
		if level != floorf(level) or level_index < 0:
			_height.text = "%.2f m" % level
		_ramps.visible = _height.visible and level > 0
		if _ramps.visible:
			_ramps.clear()
			var ramp: float = road.get("ramp_length", 0)
			var lengths := [0.0, ceilf(level * 15), ceilf(level * 16), ceilf(level * 20), ceilf(level * 25)]
			if not lengths.has(ramp):
				lengths.append(ramp)
				lengths.sort()
			for length: float in lengths:
				var caption := strings.text("Flat deck", "等高桥面") if length == 0 else strings.text("Ramps %s m", "引坡 %s 米") % str(length)
				_ramps.add_item(caption)
				_ramps.set_item_metadata(_ramps.item_count - 1, length)
			_ramps.select(lengths.find(ramp))
		_straight.visible = road.get("bend", 0) != 0
		_remove.text = strings.text("Delete both", "删除两条路") if linked else strings.text("Delete", "删除")
		for key in _lanes:
			_lanes[key].select(road[key] - 1)
		var length_m := Vector2(road.start[0], road.start[1]).distance_to(Vector2(road.end[0], road.end[1]))
		_status.text = strings.text("Road %d    ·    %.1f m long    ·    %.1f m wide", "道路 %d    ·    长 %.1f 米    ·    宽 %.1f 米") % [road.id, length_m, (road.forward + road.reverse) * 3.5]


func _message(message: String) -> void:
	_status.add_theme_color_override("font_color", get_theme_color("warning", "Movara"))
	_status.text = message


func _set_height(index: int) -> void:
	var level := _height.get_item_id(index)
	var road := project.selected()
	var patch := {"elevation": level}
	var ramp: float = road.get("ramp_length", 0)
	if level == 0:
		patch.ramp_length = 0
	elif ramp > 0:
		patch.ramp_length = maxf(ramp, level * 15)
	elif road.get("elevation", 0) == 0:
		var length := Vector2(road.start[0], road.start[1]).distance_to(Vector2(road.end[0], road.end[1]))
		if length >= level * 30:
			patch.ramp_length = minf(level * 16, length * 0.5)
	project.change(project.selection, patch)
	_refresh()


func _set_lanes(index: int, key: String) -> void:
	project.change(project.selection, {key: index + 1})
	_refresh()


func _set_layer(index: int) -> void:
	_layer = index
	_buttons[index].button_pressed = true
	canvas.detail_tool = ["", "trees", "buildings", "", ""][index]
	canvas.detail_index = -1
	if index != 0:
		canvas.show_details = true
		project.selection = 0
	_refresh()


func _edit_detail(kind: String, index: int, patch: Dictionary) -> void:
	if not patch.is_empty():
		project.edit_detail(kind, index, patch)
		if not project.edit_error.is_empty():
			_refresh()
			return
	canvas.detail_index = index if index >= 0 else project.details[kind].size() - 1
	_refresh()


func _resize_detail(step: int) -> void:
	var kind := canvas.detail_tool
	var index := canvas.detail_index
	var item: Dictionary = project.details[kind][index]
	var height := clampf(item.height + step * (1 if kind == "trees" else 3), 1.0, 200.0)
	var patch := {"height": height}
	if kind == "trees":
		patch.crown_diameter = clampf(item.crown_diameter * height / item.height, 0.5, 20.0)
	_edit_detail(kind, index, patch)


func _populate(selected := false, trees := true, buildings := true) -> void:
	var old: Dictionary = project.details
	var options := {"trees": trees, "buildings": buildings}
	if selected and project.selection:
		options.road = project.selection
	project.fill_frontage(options)
	var config := project.details
	if not project.edit_error.is_empty():
		_refresh()
		return
	canvas.show_details = true
	_refresh()
	_status.text = strings.text("Added %d trees and %d buildings", "新增 %d 棵树、%d 栋建筑") % [
		config.trees.size() - old.trees.size(), config.buildings.size() - old.buildings.size()]


func _history(redo: bool) -> void:
	canvas.detail_index = -1
	project.history(redo)
	_refresh()


func _delete() -> void:
	if canvas.inspecting:
		return
	if not canvas.detail_tool.is_empty():
		if canvas.detail_index >= 0:
			project.edit_detail(canvas.detail_tool, canvas.detail_index, {})
			canvas.detail_index = -1
			_refresh()
		return
	project.change(project.selection, {})
	_refresh()


func confirm_discard(action: Callable) -> void:
	canvas.cancel_drag()
	if project.dirty():
		_after_discard = action
		_discard.popup_centered()
	else:
		action.call()


func playing() -> bool:
	return _playback.visible


func request_close() -> void:
	if _playback.visible:
		_stop()
		return
	confirm_discard(func() -> void: closed.emit())


func _new_project() -> void:
	project = Project.new()
	entry = {}
	_set_layer(0)
	canvas.fit_roads()


func _edit_models() -> void:
	if project.models.is_empty():
		_choose_import()
	else:
		_models.open_project(project)


func _choose_import() -> void:
	_import.current_file = ""
	_import.popup_centered_ratio(0.7)


func _apply_edits() -> void:
	var frame := project.roads.is_empty()
	if project.accept_preview(_edits.candidate):
		canvas.show_details = true
		_set_layer(0)
		if frame:
			canvas.fit_roads()
	else:
		_refresh()


func _import_asset(path: String) -> void:
	if path.to_lower().ends_with(".edits.json"):
		var file := FileAccess.open(path, FileAccess.READ)
		if not file:
			_message(error_string(FileAccess.get_open_error()))
			return
		var data := project.preview_batch(file.get_as_text())
		if data.is_empty():
			_refresh()
			return
		_edits.present(project, data, strings)
		return
	if path.get_extension().to_lower() == "glb":
		var error := project.import_model(path, canvas._center)
		if not error.is_empty():
			_message(error)
			return
		_refresh()
		_models.open_project(project)
		return
	var compiler := MovaraSceneCompiler.new()
	var raw := compiler.import_draft(path)
	if raw.is_empty():
		_message(compiler.last_error())
		return
	var report: Dictionary = JSON.parse_string(raw)
	_draft = report.roads
	_report.get_ok_button().disabled = _draft.is_empty()
	_report.dialog_text = strings.text(
		"Append %d independent roads (lines or arcs). Skipped %d.\n3.5 m lanes, flat ground. Connections, signs and signals are omitted.",
		"追加 %d 条独立道路（直线或圆弧），跳过 %d 条。\n车道宽 3.5 米，地面平坦。省略连接、标志和信号灯。") % [_draft.size(), report.skipped.size()]
	if not report.skipped.is_empty():
		_report.dialog_text += "\n" + "\n".join(report.skipped.slice(0, 8))
	_report.reset_size()
	_report.popup_centered()


func _accept_import() -> void:
	project.import_roads(_draft)
	_refresh()
	canvas.fit_roads()


func _toggle_details() -> void:
	canvas.show_details = not canvas.show_details
	_commands.checked("background", canvas.show_details)
	canvas.queue_redraw()


func _save() -> void:
	if entry.is_empty():
		_save_as()
	else:
		_save_library(entry.name, entry)


func _save_as() -> void:
	_name.text = entry.name + strings.text(" copy", " 副本") if not entry.is_empty() else strings.text("Untitled", "未命名")
	_naming.popup_centered()
	_name.grab_focus()
	_name.select_all()


func _save_library(title: String, previous: Dictionary) -> void:
	if title.is_empty():
		_message(strings.text("Enter a scene name.", "请输入场景名。"))
		return
	var result := library.save(project, title, previous)
	if not result.ok:
		_message(result.error)
		return
	entry = result.entry
	_refresh()
	_status.text = strings.text("Saved to library", "已保存到场景库") + "   ·   r%d" % entry.revision


func _read(path: String, scene := {}) -> void:
	var error := project.read(path)
	if not error.is_empty():
		_message(error)
		return
	entry = scene
	_set_layer(0)
	canvas.fit_roads()


func _start() -> void:
	if _run.disabled:
		return
	canvas.cancel_drag()
	_tools.hide()
	_property_panel.hide()
	_commands.hide()
	_rail.hide()
	_playback.show()
	navigation_changed.emit()
	_inspector.heights.hide()
	_detail_tools.hide()
	_switch.hide()
	_street.hide()
	_pause.hide()
	canvas.mouse_filter = MOUSE_FILTER_IGNORE
	canvas.release_focus()
	_status.text = strings.text("Building road network…", "正在编译路网…")
	trial.build(project)


func _started() -> void:
	if run_ready.has_connections():
		var settings := {"config": project.details.duplicate(), "files": project.files}
		settings.config.models = project.models
		Package.apply_road_settings(settings.config, project.roads)
		var ready := trial.session
		trial.session = null
		run_ready.emit(ready, {"draft_network": ready.map, "settings": settings, "info": {"name": _title.text}})
		return
	canvas.hide()
	_map.show()
	_map.details = canvas.details if canvas.show_details else {}
	_map.set_opendrive_network(trial.session.map)
	_switch.text = strings.text("3D view", "三维视图")
	_switch.show()
	_street.show()
	_street.text = strings.text("Street view", "街景")
	_pause.show()
	_pause.text = strings.text("Pause", "暂停")
	_status.remove_theme_color_override("font_color")


func _switch_view() -> void:
	if _preview == null:
		var config := project.details.duplicate()
		Package.apply_road_settings(config, project.roads)
		var extras := Package.Models.instantiate(project.models, project.files)
		if extras.has("error"):
			if not trial.paused:
				_toggle_pause()
			_message(extras.error)
			return
		_preview = TrialView.new()
		_map.get_parent().add_child(_preview)
		_preview.build(trial.session.map, config, extras.root)
		_lighting.select(0)
	_card.clear()
	_map.visible = not _map.visible
	_street.text = strings.text("Orbit", "环视") if _street_active and not _map.visible else strings.text("Street view", "街景")
	_preview.visible = not _map.visible
	_lighting.visible = _preview.visible
	_switch.text = strings.text("3D view", "三维视图") if _map.visible else strings.text("Digital map", "电子地图")
	_present()


func _toggle_street() -> void:
	if _map.visible:
		_switch_view()
		if _map.visible or _street_active:
			return
	_street_active = not _street_active
	if _street_active:
		_preview.street_view(trial.session.map)
	else:
		_preview.orbit_view()
	_street.text = strings.text("Orbit", "环视") if _street_active else strings.text("Street view", "街景")
	_present()


func _present() -> void:
	if not trial.session:
		return
	var snapshot := trial.session.snapshot
	if _map.visible:
		_map.set_snapshot_data(snapshot)
	else:
		_preview.present(snapshot, trial.session.bridge)
	_status.text = strings.text("%.2f s    ·    %d vehicles", "%.2f 秒    ·    %d 辆车") % [snapshot.sim_time, snapshot.entities.size()]


func _toggle_pause() -> void:
	trial.paused = not trial.paused
	_pause.text = strings.text("Resume", "继续") if trial.paused else strings.text("Pause", "暂停")


func _stop(error := "") -> void:
	trial.cancel()
	_card.clear()
	_street_active = false
	_lighting.hide()
	if _preview != null:
		_preview.queue_free()
		_preview = null
	_map.set_snapshot_data({})
	_map.set_opendrive_network({})
	_map.hide()
	_playback.hide()
	navigation_changed.emit()
	canvas.mouse_filter = MOUSE_FILTER_STOP
	canvas.show()
	_tools.show()
	_commands.show()
	_rail.show()
	_refresh()
	if not error.is_empty():
		_message(error)


func _input(event: InputEvent) -> void:
	if not visible or _commands.open() or not event is InputEventKey or not event.pressed or event.echo or _naming.visible or _discard.visible or _import.visible or _report.visible or _models.visible or _edits.visible or _inspector.turns.visible:
		return
	if _playback.visible:
		if event.keycode == KEY_ESCAPE:
			_stop()
		elif event.keycode == KEY_V and trial.session:
			_toggle_street()
		elif event.keycode == KEY_TAB and trial.session:
			_switch_view()
		elif event.keycode == KEY_SPACE and trial.session:
			_toggle_pause()
		else:
			return
	elif event.is_command_or_control_pressed():
		match event.keycode:
			KEY_Z: _history(event.shift_pressed)
			KEY_Y: _history(true)
			KEY_N: confirm_discard(_new_project)
			KEY_S:
				if event.shift_pressed:
					_save_as()
				else:
					_save()
			_: return
	else:
		match event.keycode:
			KEY_DELETE: _delete()
			KEY_HOME: canvas.fit_roads()
			KEY_F5: _start()
			KEY_ESCAPE:
				if not canvas.cancel_drag() and _layer != 0:
					_set_layer(0)
			_: return
	get_viewport().set_input_as_handled()
