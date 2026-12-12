extends VBoxContainer

signal closed

const ClientTheme := preload("res://scripts/ui/ui_theme.gd")

const Package := preload("res://scripts/scene_package.gd")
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
var _title := Label.new()
var _status := Label.new()
var _tools: HBoxContainer
var _playback: HBoxContainer
var _properties: HBoxContainer
var _undo: Button
var _redo: Button
var _run: Button
var _pause: Button
var _switch: Button
var _preview: TrialView
var _lanes := {}
var _files := FileDialog.new()
var _discard := ConfirmationDialog.new()
var _after_discard: Callable


func _ready() -> void:
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	add_theme_constant_override("separation", 0)
	theme = ClientTheme.build("dark")
	var header := _bar()
	_button(header, strings.text("Back", "返回"), request_close)
	_title.size_flags_horizontal = SIZE_EXPAND_FILL
	_title.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_title.theme_type_variation = &"AccentLabel"
	header.add_child(_title)
	_tools = _row(header)
	_button(_tools, strings.text("Open", "打开"), _open, "Ctrl+O")
	_button(_tools, strings.text("Save", "保存"), _save, "Ctrl+S")
	_button(_tools, strings.text("Save as", "另存为"), _save_as, "Ctrl+Shift+S")
	_tools.add_child(VSeparator.new())
	_undo = _button(_tools, strings.text("Undo", "撤销"), _history.bind(false), "Ctrl+Z")
	_redo = _button(_tools, strings.text("Redo", "重做"), _history.bind(true), "Ctrl+Y")
	_button(_tools, strings.text("Fit", "全图"), canvas.fit_roads, "Home")
	_run = _button(_tools, strings.text("Test run", "试跑"), _start, "F5")
	_run.theme_type_variation = &"PrimaryButton"
	_run.icon = Palette.load_lucide_icon("play", Color.WHITE)
	_playback = _row(header)
	_switch = _button(_playback, "", _switch_view, "Tab")
	_pause = _button(_playback, "", _toggle_pause, "Space")
	_button(_playback, strings.text("Return to editing", "返回编辑"), _stop, "Esc").theme_type_variation = &"PrimaryButton"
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
	canvas.road_selected.connect(func(id: int) -> void:
		project.selection = id
		_refresh())
	canvas.hint_changed.connect(_message)
	stage.add_child(_map)
	_map.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	_map.hide()
	add_child(trial)
	trial.started.connect(_started)
	trial.failed.connect(_stop)
	trial.discarded.connect(func() -> void: _run.disabled = project.roads.is_empty())
	trial.frame.connect(_present)

	var footer := _bar()
	_status.size_flags_horizontal = SIZE_EXPAND_FILL
	_status.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	footer.add_child(_status)
	_properties = _row(footer)
	for key: String in ["forward", "reverse"]:
		var label := Label.new()
		label.text = strings.text("Forward", "正向") if key == "forward" else strings.text("Reverse", "反向")
		_properties.add_child(label)
		var picker := OptionButton.new()
		for n in range(1, 5):
			picker.add_item(str(n))
		picker.item_selected.connect(_set_lanes.bind(key))
		_properties.add_child(picker)
		_lanes[key] = picker
	_button(_properties, strings.text("Delete", "删除"), _delete, "Del")

	_files.access = FileDialog.ACCESS_FILESYSTEM
	var examples := Package.project_root().path_join("assets/examples")
	if DirAccess.dir_exists_absolute(examples):
		_files.current_dir = examples
	_files.filters = PackedStringArray(["*.movara.json ; Movara"])
	_files.file_selected.connect(_file_selected)
	add_child(_files)
	_discard.dialog_text = strings.text("Discard unsaved road changes?", "放弃未保存的道路更改？")
	_discard.ok_button_text = strings.text("Discard", "放弃")
	_discard.confirmed.connect(func() -> void: _after_discard.call())
	add_child(_discard)
	_refresh()


func _bar() -> HBoxContainer:
	var panel := PanelContainer.new()
	panel.add_theme_stylebox_override("panel", ClientTheme.box(ClientTheme.DARK.card, Color.TRANSPARENT, 10, 0))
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
	canvas.set_model(project.roads, project.selection)
	var title := project.path.get_file() if not project.path.is_empty() else strings.text("Untitled", "未命名")
	_title.text = strings.text("Road editor", "道路编辑器") + "   /   " + title + (" *" if project.dirty() else "")
	_title.tooltip_text = project.path
	_undo.disabled = project._undo.is_empty()
	_redo.disabled = project._redo.is_empty()
	_run.disabled = project.roads.is_empty() or trial.candidate != null
	var road := project.selected()
	_properties.visible = not road.is_empty()
	_status.remove_theme_color_override("font_color")
	if road.is_empty():
		_status.text = strings.text("Drag to draw   ·   Right-drag to pan   ·   Scroll to zoom", "左拖画路   ·   右拖平移   ·   滚轮缩放")
	else:
		for key in _lanes:
			_lanes[key].select(road[key] - 1)
		var length_m := Vector2(road.start[0], road.start[1]).distance_to(Vector2(road.end[0], road.end[1]))
		_status.text = strings.text("Road %d    ·    %.1f m long    ·    %.1f m wide", "道路 %d    ·    长 %.1f 米    ·    宽 %.1f 米") % [road.id, length_m, (road.forward + road.reverse) * 3.5]


func _message(message: String) -> void:
	_status.add_theme_color_override("font_color", ClientTheme.DARK.warning)
	_status.text = message


func _set_lanes(index: int, key: String) -> void:
	project.change(project.selection, {key: index + 1})
	_refresh()


func _history(redo: bool) -> void:
	project.history(redo)
	_refresh()


func _delete() -> void:
	project.change(project.selection, {})
	_refresh()


func confirm_discard(action: Callable) -> void:
	canvas.cancel_drag()
	if project.dirty():
		_after_discard = action
		_discard.popup_centered()
	else:
		action.call()


func request_close() -> void:
	if _playback.visible:
		_stop()
		return
	confirm_discard(func() -> void: closed.emit())


func _open() -> void:
	_files.file_mode = FileDialog.FILE_MODE_OPEN_FILE
	_files.current_file = ""
	_files.popup_centered_ratio(0.7)


func _save() -> void:
	if project.path.is_empty():
		_save_as()
	else:
		_store(project.path)


func _save_as() -> void:
	_files.file_mode = FileDialog.FILE_MODE_SAVE_FILE
	_files.current_file = project.path.get_file() if project.path else "roads.movara.json"
	_files.popup_centered_ratio(0.7)


func _file_selected(path: String) -> void:
	if _files.file_mode == FileDialog.FILE_MODE_SAVE_FILE:
		_store(path)
	else:
		confirm_discard(_read.bind(path))


func _store(path: String) -> void:
	var error := project.save(path)
	if error.is_empty():
		_refresh()
	else:
		_message(error)


func _read(path: String) -> void:
	var error := project.read(path)
	if not error.is_empty():
		_message(error)
		return
	_refresh()
	canvas.fit_roads()


func _start() -> void:
	if _run.disabled:
		return
	canvas.cancel_drag()
	_tools.hide()
	_properties.hide()
	_playback.show()
	_switch.hide()
	_pause.hide()
	canvas.mouse_filter = MOUSE_FILTER_IGNORE
	canvas.release_focus()
	_status.text = strings.text("Building road network…", "正在编译路网…")
	trial.build(project)


func _started() -> void:
	canvas.hide()
	_map.show()
	_map.set_opendrive_network(trial.session.map)
	_switch.text = strings.text("3D view", "三维视图")
	_switch.show()
	_pause.show()
	_pause.text = strings.text("Pause", "暂停")
	_status.remove_theme_color_override("font_color")


func _switch_view() -> void:
	if _preview == null:
		var settings := Package.scene_settings(project.path)
		if not settings.ok:
			if not trial.paused:
				_toggle_pause()
			_message(settings.error)
			return
		_preview = TrialView.new()
		_map.get_parent().add_child(_preview)
		_preview.build(trial.session.map, settings.config)
	_map.visible = not _map.visible
	_preview.visible = not _map.visible
	_switch.text = strings.text("3D view", "三维视图") if _map.visible else strings.text("Digital map", "电子地图")
	_present()


func _present() -> void:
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
	if _preview != null:
		_preview.queue_free()
		_preview = null
	_map.set_snapshot_data({})
	_map.set_opendrive_network({})
	_map.hide()
	_playback.hide()
	canvas.mouse_filter = MOUSE_FILTER_STOP
	canvas.show()
	_tools.show()
	_refresh()
	if not error.is_empty():
		_message(error)


func _input(event: InputEvent) -> void:
	if not event is InputEventKey or not event.pressed or event.echo or _files.visible or _discard.visible:
		return
	if _playback.visible:
		if event.keycode == KEY_ESCAPE:
			_stop()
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
			KEY_O: _open()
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
			KEY_ESCAPE: canvas.cancel_drag()
			_: return
	get_viewport().set_input_as_handled()
