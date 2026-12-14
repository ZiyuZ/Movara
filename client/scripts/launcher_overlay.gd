extends Control

signal local_requested(map_id: String, preset: String)
signal remote_requested(address: String)
signal launch_option_changed(key: String, value: Variant)
signal import_finished
signal end_requested
signal language_requested
signal return_requested
signal editor_requested(entry: Dictionary)

const Library := preload("res://scripts/scene_library.gd")
var library := Library.new()
var _list := ItemList.new()
var _selected := -1
var _preview := preload("res://scripts/scene_preview.gd").new()
var _details: VBoxContainer
var _summary: Label
var _empty: VBoxContainer
var _local := HBoxContainer.new()
var _remote: VBoxContainer
var _tabs := HBoxContainer.new()
var _edit: Button
const AppDialog := preload("res://scripts/ui/app_dialog.gd")
var _files := FileDialog.new()
var _export := FileDialog.new()
var _rename := AppDialog.new()
var _name := LineEdit.new()
var _convert := AppDialog.new()
var _cancel: Button
var _cancelled := false
var _draft := []
var _allow_editor := true
var _end: Button
var _confirm_end := AppDialog.new()
var _confirm_remove := AppDialog.new()
var _trash := AppDialog.new()
var _removed := ItemList.new()
var _trash_button: Button
var _samples := MenuButton.new()
var _existing := AppDialog.new()
var _sources := ItemList.new()

const PALETTE := preload("res://scripts/command_palette.gd")
const UiProgressBar := preload("res://scripts/ui/ui_progress_bar.gd")
var _background: ColorRect
var _icons: Array[TextureRect] = []

var _language := "en"
var _localized: Dictionary = {}
var _maps: Array[Dictionary] = []
var _models: Dictionary = {}
var _model: OptionButton
var _host: LineEdit
var _port: LineEdit
var _launch: Button
var _initial_view: OptionButton
var _initial_state: OptionButton
var _connect: Button
var _back: Button
var _editor: Button
var _local_status: Label
var _remote_status: Label
var _model_note: Label
var _form: PanelContainer
var _loading_card: PanelContainer
var _loading_stage: Label
var _launch_progress: UiProgressBar
var _transition: Tween
var _busy := false
var _flat_2d_only := false
var _pending_action := ""
var _error_message := ""
var _stage_progress := UiProgressBar.new()
var _reported_progress := false
var _active_stage := ""
var _launch_est_s := 0.0
var _stage_weights: Dictionary = {}
var _stage_start_ratio := 0.0
var _stage_end_ratio := 1.0
var _stage_est_s := 0.0
var _stage_start_ms := 0


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_STOP
	z_index = 40
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_background = ColorRect.new()
	_background.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(_background)
	_background.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var center := CenterContainer.new()
	center.mouse_filter = Control.MOUSE_FILTER_PASS
	var scroll := ScrollContainer.new()
	add_child(scroll)
	scroll.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	center.size_flags_horizontal = SIZE_EXPAND_FILL
	center.size_flags_vertical = SIZE_EXPAND_FILL
	scroll.add_child(center)

	var card := PanelContainer.new()
	card.custom_minimum_size.x = 820
	resized.connect(func() -> void: card.custom_minimum_size.x = clampf(size.x - 64, 780, 1000))
	card.theme_type_variation = &"LauncherCard"
	center.add_child(card)
	_form = card
	_build_loading_card(center)

	var content := VBoxContainer.new()
	content.add_theme_constant_override("separation", 16)
	card.add_child(content)
	var heading := HBoxContainer.new()
	heading.add_theme_constant_override("separation", 12)
	content.add_child(heading)
	var brand_svg := FileAccess.get_file_as_bytes("res://assets/icons/movara.svg")
	if not brand_svg.is_empty():
		var img := Image.new()
		if img.load_svg_from_buffer(brand_svg, 48.0 / 1254.0) == OK:
			var logo := TextureRect.new()
			logo.texture = ImageTexture.create_from_image(img)
			logo.custom_minimum_size = Vector2(44, 44)
			logo.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
			logo.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
			logo.size_flags_vertical = Control.SIZE_SHRINK_CENTER
			logo.mouse_filter = Control.MOUSE_FILTER_IGNORE
			heading.add_child(logo)
	var header := VBoxContainer.new()
	header.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_theme_constant_override("separation", 3)
	heading.add_child(header)
	_label(header, "Scene library", "场景库", 24).theme_type_variation = &"AccentLabel"
	heading.add_child(_tabs)
	var group := ButtonGroup.new()
	for i in 2:
		var tab := _action(_tabs, "Local" if i == 0 else "Remote", "本地" if i == 0 else "远程", _switch_page.bind(i))
		tab.toggle_mode = true
		tab.button_group = group
	var language := Button.new()
	language.text = "EN / 中文"
	language.pressed.connect(func() -> void: language_requested.emit())
	heading.add_child(language)

	_local.add_theme_constant_override("separation", 16)
	content.add_child(_local)
	var left := _mode(_local, "layers", "Scenes", "我的场景")
	left.custom_minimum_size.x = 225
	left.get_parent().custom_minimum_size.x = 260
	left.get_parent().size_flags_stretch_ratio = 0.56
	_list.size_flags_vertical = SIZE_EXPAND_FILL
	_list.custom_minimum_size.y = 178
	_list.item_selected.connect(_select)
	left.add_child(_list)
	_primary(left, "Import scene", "导入场景").pressed.connect(_browse)
	_action(left, "Import existing maps…", "导入已有地图…", _choose_maps)
	_localize(_samples, "Examples  ▾", "示例场景  ▾")
	_samples.flat = false
	left.add_child(_samples)
	_samples.get_popup().id_pressed.connect(_open_sample)
	_sample_titles()
	_trash_button = _action(left, "Recently deleted…", "最近删除…", _browse_trash)
	_editor = _action(left, "New blank scene", "新建空白场景", _blank)
	_empty = _mode(_local, "globe", "Your library is empty", "场景库为空")
	_label(_empty, "Import a scene to edit or run it here.", "导入后，在这里选择场景进行编辑或运行。", 15)
	_label(_empty, "OpenDRIVE  ·  .xodr     /     Movara  ·  .movara.json", "OpenDRIVE  ·  .xodr     /     Movara  ·  .movara.json", 13, true)
	_details = _mode(_local, "globe", "Scene preview", "场景预览")
	_preview.custom_minimum_size.y = 168
	_preview.clip_contents = true
	_details.add_child(_preview)
	_summary = Label.new()
	_summary.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_details.add_child(_summary)
	var manage := HBoxContainer.new()
	_details.add_child(manage)
	_action(manage, "Rename", "重命名", _ask_name)
	_action(manage, "Duplicate", "复制", _duplicate_scene)
	_action(manage, "Export", "导出场景", func() -> void: _export.popup_centered_ratio(0.7))
	_action(manage, "Delete…", "删除…", _ask_remove)
	_label(_details, "Traffic model", "交通流模型", 12, true)
	_model = _picker(_details)
	_model_note = _label(_details, "Draw roads before running this scene.", "请先在编辑器中绘制道路。", 12, true)
	var options := HBoxContainer.new()
	_details.add_child(options)
	_initial_view = _add_launch_option(options, "Initial View", "初始视角", "startup_view")
	_initial_state = _add_launch_option(options, "Startup State", "启动状态", "start_paused")
	var actions := HBoxContainer.new()
	_details.add_child(actions)
	_edit = _action(actions, "Edit", "编辑场景", _edit_scene)
	_edit.size_flags_horizontal = SIZE_EXPAND_FILL
	_launch = _primary(actions, "Run scene", "运行场景")
	_launch.size_flags_horizontal = SIZE_EXPAND_FILL
	_launch.pressed.connect(func() -> void: local_requested.emit(selected_id(), _model_id()))
	_local_status = _status_label(content)
	var remote := _mode(content, "server", "Remote Core", "远端核心")
	_remote = remote
	_label(remote, "Server IP", "服务器 IP", 12, true)
	_host = LineEdit.new()
	_host.placeholder_text = "127.0.0.1"
	_host.custom_minimum_size.y = 34
	remote.add_child(_host)
	_label(remote, "Port", "端口", 12, true)
	_port = LineEdit.new()
	_port.placeholder_text = "17890"
	_port.custom_minimum_size.y = 34
	remote.add_child(_port)
	var spacer := Control.new()
	spacer.size_flags_vertical = Control.SIZE_EXPAND_FILL
	remote.add_child(spacer)
	_remote_status = _status_label(remote)
	_connect = _primary(remote, "Connect Remote", "连接远端核心")
	_connect.pressed.connect(_request_remote)
	_host.text_submitted.connect(func(_text: String) -> void: _request_remote())
	_port.text_submitted.connect(func(_text: String) -> void: _request_remote())

	var footer := HBoxContainer.new()
	footer.alignment = BoxContainer.ALIGNMENT_END
	content.add_child(footer)
	_setup_dialogs()
	_switch_page(0)
	_end = _action(footer, "End simulation…", "结束仿真…", func() -> void: _confirm_end.popup_centered())
	_back = Button.new()
	_back.focus_mode = Control.FOCUS_NONE
	_localize(_back, "Return to simulation", "返回仿真")
	_back.pressed.connect(func() -> void: return_requested.emit())
	footer.add_child(_back)
	_refresh_colors()
	hide()


func _build_loading_card(center: CenterContainer) -> void:
	_loading_card = PanelContainer.new()
	_loading_card.theme_type_variation = &"LauncherCard"
	_loading_card.custom_minimum_size.x = 375
	center.add_child(_loading_card)
	var content := VBoxContainer.new()
	content.add_theme_constant_override("separation", 16)
	_loading_card.add_child(content)
	_label(content, "MOVARA", "MOVARA", 25).theme_type_variation = &"AccentLabel"
	var overall := VBoxContainer.new()
	overall.add_theme_constant_override("separation", 6)
	content.add_child(overall)
	_label(overall, "Overall progress", "启动总进度", 16)
	_launch_progress = UiProgressBar.new()
	overall.add_child(_launch_progress)

	var stage := VBoxContainer.new()
	stage.add_theme_constant_override("separation", 6)
	content.add_child(stage)
	_loading_stage = Label.new()
	_loading_stage.add_theme_font_size_override("font_size", 14)
	_loading_stage.theme_type_variation = &"MutedLabel"
	stage.add_child(_loading_stage)
	_stage_progress.custom_minimum_size.y = 6
	stage.add_child(_stage_progress)
	_cancel = _action(content, "Cancel import", "取消导入", cancel_import)
	_loading_card.hide()


func is_pending() -> bool:
	return _busy


func _restore_form(animate: bool) -> void:
	if _transition != null:
		_transition.kill()
	set_process(false)
	_stage_progress.set_active(false)
	_launch_est_s = 0.0
	_stage_weights = {}
	_stage_start_ratio = 0.0
	_stage_end_ratio = 1.0
	_stage_est_s = 0.0
	if _launch_progress != null:
		_launch_progress.set_active(false)
	_loading_card.hide()
	_form.show()
	_form.modulate.a = 1.0
	if animate:
		_form.modulate.a = 0.0
		_transition = create_tween()
		_transition.tween_property(_form, "modulate:a", 1.0, 0.22)


func _add_launch_option(parent: HBoxContainer, title: String, chinese: String, key: String) -> OptionButton:
	var column := VBoxContainer.new()
	column.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	parent.add_child(column)
	_label(column, title, chinese, 12, true)
	var option := OptionButton.new()
	option.add_item("")
	option.add_item("")
	if key == "startup_view":
		option.add_item("")
	option.item_selected.connect(func(index: int) -> void:
		if key == "startup_view":
			var value := "map" if index == 0 else ("driving" if index == 1 else "flat_2d")
			_flat_2d_only = value == "flat_2d"
			launch_option_changed.emit(key, value)
		else:
			launch_option_changed.emit(key, index == 1))
	column.add_child(option)
	return option


func configure(models: Dictionary) -> void:
	_models = models
	for model in _models:
		_model.add_item(String(_models[model][0]))
	reload()
	set_language(_language)


func reload(preferred := "") -> void:
	_maps = library.entries()
	_trash_button.visible = not library.entries(true).is_empty()
	_list.clear()
	var current := -1 if _maps.is_empty() else 0
	for i in _maps.size():
		_list.add_item(_maps[i].name)
		_list.set_item_tooltip(i, _maps[i].name)
		if _maps[i].id == preferred:
			current = i
	_select(current)


func _select(index: int) -> void:
	_selected = index
	_empty.get_parent().visible = index < 0
	_details.get_parent().visible = index >= 0
	_list.visible = index >= 0
	if index >= 0:
		_list.select(index)
		_list.ensure_current_is_visible()
	_preview.select(_maps[index] if index >= 0 else {})
	_refresh_controls()


func set_language(language: String) -> void:
	_language = language
	_sample_titles()
	for control: Control in _localized:
		var titles: Array = _localized[control]
		control.set("text", _text(titles[0], titles[1]))
	_refresh_controls()
	_files.title = _text("Import scenes", "导入场景")
	_export.title = _text("Choose export folder", "选择导出位置")
	for dialog in [_rename, _convert, _confirm_end, _confirm_remove, _trash, _existing]:
		dialog.cancel_button_text = _text("Cancel", "取消")
	_rename.ok_button_text = _text("Rename", "重命名")
	_confirm_end.ok_button_text = _text("End", "结束")
	_confirm_remove.ok_button_text = _text("Delete", "删除")
	_convert.ok_button_text = _text("Create copy", "创建副本")
	_existing.ok_button_text = _text("Import", "导入")
	_rename.title = _text("Rename scene", "重命名场景")
	_existing.title = _text("Select maps to import", "选择要导入的地图")
	_confirm_end.title = _text("End simulation", "结束仿真")
	_confirm_end.dialog_text = _text("End this local session and release its vehicles? Saved scenes stay in your library.", "结束本地仿真并释放当前车辆？已保存的场景仍保留在库中。")
	_confirm_remove.title = _text("Delete scene", "删除场景")
	_trash.title = _text("Recently deleted scenes", "最近删除的场景")
	_trash.ok_button_text = _text("Restore", "恢复")
	_convert.title = _text("Create editable copy", "创建可编辑副本")
	var index := 0
	for titles in _models.values():
		_model.set_item_text(index, _text(titles[0], titles[1]))
		index += 1
	_refresh_initial_view_items()
	_initial_state.set_item_text(0, _text("Run Immediately", "立即运行"))
	_initial_state.set_item_text(1, _text("Start Paused", "暂停启动"))
	_update_status()


func _refresh_initial_view_items() -> void:
	_initial_view.set_item_text(0, _text("Scene Overview", "实景总览"))
	_initial_view.set_item_text(1, _text("Driving View", "驾驶视角"))
	_initial_view.set_item_text(2, _text("Digital Map (Lightweight)", "电子地图（轻量）"))


func apply_preferences(options: Dictionary, flat_2d_only: bool = false) -> void:
	_flat_2d_only = flat_2d_only
	_model.select(maxi(0, _models.keys().find(options["last_traffic_model"])))
	var raw_addr := String(options.get("remote_address", "127.0.0.1:17890")).strip_edges()
	var split_idx := raw_addr.rfind(":")
	if split_idx > 0 and split_idx < raw_addr.length() - 1:
		_host.text = raw_addr.substr(0, split_idx)
		_port.text = raw_addr.substr(split_idx + 1)
	else:
		_host.text = raw_addr if not raw_addr.is_empty() else "127.0.0.1"
		_port.text = "17890"
	_refresh_initial_view_items()
	var view_pref := String(options.get("startup_view", "map"))
	if _flat_2d_only or view_pref == "flat_2d":
		_initial_view.select(2)
	elif view_pref == "driving":
		_initial_view.select(1)
	else:
		_initial_view.select(0)
	_initial_state.select(int(options["start_paused"]))
	_refresh_controls()


func present(options: Dictionary, can_return: bool, flat_2d_only: bool = false, local := true) -> void:
	_allow_editor = local
	_editor.visible = local
	reload(selected_id())
	_switch_page(0 if local else 1)
	_pending_action = ""
	_error_message = ""
	_busy = false
	_restore_form(false)
	apply_preferences(options, flat_2d_only)
	_back.visible = can_return
	_end.visible = can_return and local
	_update_status()
	show()


func focus_remote() -> void:
	_switch_page(1)
	_host.grab_focus()
	_host.select_all()


func set_pending(action: String, stage_durations: Dictionary = {}) -> void:
	_busy = true
	_error_message = ""
	_pending_action = action
	_form.hide()
	_cancel.visible = action == "import"
	_cancel.disabled = false
	_loading_card.show()
	_stage_weights.clear()
	_launch_est_s = 0.0
	for key in ["core", "network", "map_glb", "convert", "mount", "fleet", "ego"]:
		var duration = stage_durations.get(key)
		if not (duration is float or duration is int) or not is_finite(duration) or duration <= 0:
			continue
		_stage_weights[key] = {"start": _launch_est_s, "est": duration}
		_launch_est_s += duration
	_launch_progress.set_mode(UiProgressBar.Mode.DETERMINATE if _launch_est_s > 0.0 else UiProgressBar.Mode.INDETERMINATE)
	_launch_progress.set_value(0.0)
	_launch_progress.set_active(true)
	_stage_progress.set_active(true)
	set_process(_launch_est_s > 0.0)
	if action == "import":
		set_stage("Collecting scene inputs…", "正在收集场景资源…")
	elif action == "local":
		set_stage("Starting simulation core…", "正在启动仿真核心…", 0.0, "core")
	else:
		set_stage("Connecting to remote core…", "正在连接远端核心…", 0.0, "core")
	_refresh_controls()
	_update_status()


func _process(_delta: float) -> void:
	if not _busy or _stage_est_s <= 0.0 or _reported_progress:
		return
	var elapsed := float(Time.get_ticks_msec() - _stage_start_ms) / 1000.0
	_update_progress(minf(elapsed / _stage_est_s, 0.94))


func set_fleet_progress(done: int, total: int) -> void:
	if not _busy or _active_stage != "fleet":
		return
	_loading_stage.text = _text("Vehicles and pedestrians", "车辆与行人资产") + "  %d / %d" % [done, total]
	set_stage_progress(float(done) / total)


func set_stage_progress(ratio: float) -> void:
	if not _busy:
		return
	_reported_progress = true
	_stage_progress.set_mode(UiProgressBar.Mode.DETERMINATE)
	_update_progress(clampf(ratio, 0.0, 1.0))


func _update_progress(ratio: float) -> void:
	_stage_progress.set_value(ratio)
	if _stage_est_s > 0.0:
		var target := lerpf(_stage_start_ratio, _stage_end_ratio, ratio)
		_launch_progress.set_value(maxf(_launch_progress.get_value(), target))


func set_stage(english: String, chinese: String, progress: float = 0.0, stage_key: String = "") -> void:
	if not _busy:
		return
	_active_stage = stage_key
	_loading_stage.text = _text(english, chinese)
	if progress >= 99.5:
		for bar in [_launch_progress, _stage_progress]:
			bar.set_mode(UiProgressBar.Mode.DETERMINATE)
			bar.set_value(1.0)
		set_process(false)
		return
	_reported_progress = stage_key in ["convert", "fleet"]
	_stage_est_s = 0.0
	_stage_progress.set_value(0.0)
	if _stage_weights.has(stage_key):
		var span: Dictionary = _stage_weights[stage_key]
		_stage_est_s = float(span["est"])
		_stage_start_ratio = float(span["start"]) / _launch_est_s
		_stage_end_ratio = minf(0.99, (float(span["start"]) + _stage_est_s) / _launch_est_s)
		_stage_start_ms = Time.get_ticks_msec()
		_update_progress(0.0)
	_stage_progress.set_mode(UiProgressBar.Mode.DETERMINATE if _stage_est_s > 0.0 and not _reported_progress else UiProgressBar.Mode.INDETERMINATE)


func show_failure(action: String, message: String) -> void:
	_switch_page(1 if action == "remote" else 0)
	_restore_form(_busy)
	_busy = false
	_pending_action = action
	_error_message = message
	_refresh_controls()
	_update_status()


func complete() -> void:
	_restore_form(false)
	_busy = false
	_pending_action = ""
	_error_message = ""
	_refresh_controls()
	_update_status()
	hide()


func _request_remote() -> void:
	if _busy:
		return
	var host := _host.text.strip_edges()
	var port := _port.text.strip_edges()
	if host.is_empty():
		show_failure("remote", _text("Enter a server IP address.", "请输入服务器 IP 地址。"))
		_host.grab_focus()
		return
	if not port.is_valid_int() or port.to_int() < 1 or port.to_int() > 65535:
		show_failure("remote", _text("Enter a port from 1 to 65535.", "端口应为 1 到 65535。"))
		_port.grab_focus()
		return
	remote_requested.emit("%s:%s" % [host, port])


func _refresh_controls() -> void:
	var has_network: bool = _selected >= 0 and _maps[_selected].can_run
	_model.disabled = _busy or not has_network
	_model_note.visible = not has_network
	_edit.visible = _allow_editor
	if _selected >= 0:
		var entry := _maps[_selected]
		var kind := _text("Editable", "可编辑") if entry.editable else "OpenDRIVE"
		_model_note.text = _text("Resolve road conflicts in the editor.", "请在编辑器中修正路网问题。") if not entry.issue.is_empty() else _text("Draw roads before running this scene.", "请先在编辑器中绘制道路。")
		_model_note.tooltip_text = entry.issue
		_model_note.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		_summary.text = "%s    ·    %s    ·    r%d" % [entry.name, kind, entry.revision]
		_edit.text = _text("Edit scene", "编辑场景") if entry.editable else _text("Extract editable copy…", "提取编辑副本…")
	_host.editable = not _busy
	_port.editable = not _busy
	_initial_view.disabled = _busy
	_initial_state.disabled = _busy
	_launch.disabled = _busy or not has_network
	_connect.disabled = _busy
	_back.disabled = _busy


func _update_status() -> void:
	_local_status.hide()
	_remote_status.hide()
	var launch_titles: Array = _localized[_launch]
	var connect_titles: Array = _localized[_connect]
	_launch.text = _text(launch_titles[0], launch_titles[1])
	_connect.text = _text(connect_titles[0], connect_titles[1])
	if not _pending_action in ["local", "remote", "import"]:
		return
	if _busy:
		return
	var status := _local_status if _pending_action != "remote" else _remote_status
	var prefix := _text("Could not start: ", "启动失败：") if _pending_action == "local" else _text("Could not connect: ", "连接失败：")
	if _pending_action == "import":
		prefix = ""
	status.text = prefix + _error_message
	status.theme_type_variation = &"DangerLabel"
	status.show()


func scenes() -> Array[Dictionary]:
	return _maps


func selected_id() -> String:
	return _maps[_selected]["id"] if _selected >= 0 else ""


func _model_id() -> String:
	return _models.keys()[_model.selected] if _model.selected >= 0 else ""


func _mode(parent: Container, icon_name: String, title: String, title_zh: String) -> VBoxContainer:
	var panel := PanelContainer.new()
	panel.custom_minimum_size.x = 340
	panel.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	panel.theme_type_variation = &"LauncherTile"
	parent.add_child(panel)
	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation", 9)
	panel.add_child(column)
	var header := HBoxContainer.new()
	header.add_theme_constant_override("separation", 8)
	column.add_child(header)
	var icon := TextureRect.new()
	icon.texture = PALETTE.load_lucide_icon(icon_name, Color.WHITE, 18)
	_icons.append(icon)
	icon.stretch_mode = TextureRect.STRETCH_KEEP_CENTERED
	icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	header.add_child(icon)
	_label(header, title, title_zh, 18)
	return column


func _primary(parent: Container, english: String, chinese: String) -> Button:
	var button := Button.new()
	button.custom_minimum_size.y = 36
	_localize(button, english, chinese)
	button.theme_type_variation = &"PrimaryButton"
	parent.add_child(button)
	return button


func _picker(parent: VBoxContainer) -> OptionButton:
	var button := OptionButton.new()
	button.fit_to_longest_item = false
	button.clip_text = true
	button.custom_minimum_size.y = 34
	parent.add_child(button)
	return button


func _status_label(parent: VBoxContainer) -> Label:
	var label := _label(parent, "", "", 12, true)
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.hide()
	return label


func _label(parent: Control, english: String, chinese: String, font_size: int, muted: bool = false) -> Label:
	var label := Label.new()
	label.add_theme_font_size_override("font_size", font_size)
	if muted:
		label.theme_type_variation = &"MutedLabel"
	_localize(label, english, chinese)
	parent.add_child(label)
	return label


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED and is_node_ready():
		_refresh_colors()


func _refresh_colors() -> void:
	_samples.get_popup().theme = theme
	_background.color = get_theme_color("surface", "Movara")
	for icon in _icons:
		icon.self_modulate = get_theme_color("accent", "Movara")


func _localize(control: Control, english: String, chinese: String) -> void:
	_localized[control] = [english, chinese]
	control.set("text", _text(english, chinese))


func _text(english: String, chinese: String) -> String:
	return chinese if _language == "zh" else english


func _action(parent: Control, en: String, zh: String, callback: Callable) -> Button:
	var button := Button.new()
	_localize(button, en, zh)
	button.pressed.connect(callback)
	parent.add_child(button)
	return button


func _switch_page(index: int) -> void:
	_tabs.get_child(index).button_pressed = true
	_local.visible = index == 0
	_remote.get_parent().visible = index == 1
	_local_status.visible = index == 0 and not _error_message.is_empty() and _pending_action != "remote"


func _setup_dialogs() -> void:
	_confirm_end.destructive = true
	_confirm_remove.destructive = true
	_files.use_native_dialog = true
	_export.use_native_dialog = true
	_confirm_end.confirmed.connect(func() -> void: end_requested.emit())
	add_child(_confirm_end)
	_confirm_remove.confirmed.connect(func() -> void: _set_removed(_maps[_selected], true))
	add_child(_confirm_remove)
	_removed.custom_minimum_size = Vector2(380, 250)
	_trash.add_child(_removed)
	_trash.confirmed.connect(func() -> void:
		if _removed.is_anything_selected():
			_set_removed(_removed.get_item_metadata(_removed.get_selected_items()[0]), false))
	add_child(_trash)
	_sources.select_mode = ItemList.SELECT_MULTI
	_sources.custom_minimum_size = Vector2(420, 240)
	_existing.add_child(_sources)
	add_child(_existing)
	_existing.confirmed.connect(func() -> void:
		var paths := PackedStringArray()
		for index in _sources.get_selected_items():
			paths.append(_sources.get_item_metadata(index))
		if not paths.is_empty():
			_import_sources(paths))
	_files.access = FileDialog.ACCESS_FILESYSTEM
	_files.file_mode = FileDialog.FILE_MODE_OPEN_FILES
	_files.filters = PackedStringArray(["*.movara.json,*.xodr ; Movara / OpenDRIVE"])
	_files.files_selected.connect(_import_sources)
	add_child(_files)
	_export.access = FileDialog.ACCESS_FILESYSTEM
	_export.file_mode = FileDialog.FILE_MODE_OPEN_DIR
	_export.dir_selected.connect(_export_scene)
	add_child(_export)
	_rename.add_child(_name)
	_name.custom_minimum_size.x = 300
	_rename.confirmed.connect(_rename_scene)
	add_child(_rename)
	_convert.confirmed.connect(_make_copy)
	add_child(_convert)


func _choose_maps() -> void:
	_sources.clear()
	for item in Library.Package.discover(""):
		if item.source.ends_with(".xodr"):
			var index := _sources.add_item(item.name)
			_sources.set_item_metadata(index, item.source)
			_sources.set_item_tooltip(index, item.source)
	if _sources.item_count == 0:
		show_failure("import", _text("No existing OpenDRIVE maps found.", "没有找到已有的 OpenDRIVE 地图。"))
		return
	_existing.popup_centered()


func cancel_import() -> void:
	if _pending_action == "import" and _busy:
		_cancelled = true
		_cancel.disabled = true


func _sample_titles() -> void:
	var menu := _samples.get_popup()
	menu.clear()
	menu.theme = theme
	menu.add_item(_text("Garden district", "花园街区"), 0)
	menu.add_item(_text("Market square", "市集街区"), 1)
	menu.add_item(_text("T-junction", "丁字路口"), 2)


func _open_sample(index: int) -> void:
	if _busy:
		return
	var folder := Library.Package.project_root().path_join("assets/examples")
	var project := Library.Project.new()
	var error := ""
	if index == 1:
		var source := FileAccess.get_file_as_string(folder.path_join("crossroads.edits.json"))
		var data := project.preview_batch(source)
		if data.is_empty() or not project.accept_preview(data):
			error = project.edit_error
	else:
		error = project.read(folder.path_join("district.movara.json" if index == 0 else "junction.movara.json"))
	if not error.is_empty():
		show_failure("import", error)
		return
	var result := library.save(project, _samples.get_popup().get_item_text(index))
	if not result.ok:
		show_failure("import", result.error)
		return
	reload(result.entry.id)
	if _allow_editor:
		editor_requested.emit(result.entry)


func _browse() -> void:
	_files.current_file = ""
	_files.popup_centered_ratio(0.74)


func _blank() -> void:
	editor_requested.emit({})


func _import_sources(paths: PackedStringArray, title := "") -> void:
	if _busy:
		return
	_cancelled = false
	set_pending("import")
	var selected := selected_id()
	var issues := []
	for path in paths:
		set_stage("Copying " + path.get_file(), "正在收集资源  " + path.get_file())
		var worker := Thread.new()
		var error := worker.start(library.stage_source.bind(path))
		if error != OK:
			issues.append(error_string(error))
			break
		while worker.is_alive():
			await get_tree().process_frame
		var stage: Dictionary = worker.wait_to_finish()
		set_stage("Checking road network…", "正在校验路网…")
		await get_tree().process_frame
		if _cancelled:
			library.cancel(stage)
			break
		var result := await library.import_async(stage, title, get_tree(), func() -> bool: return _cancelled)
		if _cancelled:
			break
		if result.ok:
			selected = result.entry.id
		else:
			issues.append(path.get_file() + "  ·  " + result.error)
	_restore_form(false)
	_busy = false
	_pending_action = ""
	reload(selected)
	if not issues.is_empty():
		show_failure("import", "\n".join(issues))
	import_finished.emit()


func _ask_name() -> void:
	_name.text = _maps[_selected].name
	_rename.popup_centered()
	_name.grab_focus()
	_name.select_all()


func _rename_scene() -> void:
	var error := library.rename_scene(_maps[_selected], _name.text)
	if error != OK:
		show_failure("import", error_string(error))
	else:
		reload(selected_id())


func _duplicate_scene() -> void:
	var entry := _maps[_selected]
	_import_sources(PackedStringArray([entry.source]), entry.name + _text(" copy", " 副本"))


func _export_scene(parent: String) -> void:
	var result := library.export_scene(_maps[_selected], parent)
	if not result.ok:
		show_failure("import", result.error)
	else:
		_local_status.theme_type_variation = &"AccentLabel"
		_local_status.text = _text("Exported to ", "已导出到 ") + result.path
		_local_status.show()


func _edit_scene() -> void:
	var entry := _maps[_selected]
	if entry.editable:
		editor_requested.emit(entry)
		return
	var compiler := MovaraSceneCompiler.new()
	var raw := compiler.import_draft(entry.source)
	if raw.is_empty():
		show_failure("import", compiler.last_error())
		return
	var report: Dictionary = JSON.parse_string(raw)
	_draft = report.roads
	_convert.dialog_text = _text(
		"Extract %d roads (lines or arcs), skipping %d. Flat 3.5 m lanes only.\nConnections, signals, signs and models are omitted.\nThe original scene stays in the library.",
		"可提取 %d 条独立道路（直线或圆弧），跳过 %d 条。仅保留平坦的 3.5 米车道。\n省略连接、信号、标志和模型。完整场景仍保留在库中。") % [_draft.size(), report.skipped.size()]
	_convert.get_ok_button().disabled = _draft.is_empty()
	_convert.popup_centered()


func _make_copy() -> void:
	var project := Library.Project.new()
	project.import_roads(_draft)
	if not project.edit_error.is_empty():
		show_failure("import", project.edit_error)
		return
	var result := library.save(project, _maps[_selected].name + _text(" draft", " 编辑副本"))
	if result.ok:
		reload(result.entry.id)
		editor_requested.emit(result.entry)
	else:
		show_failure("import", result.error)


func _ask_remove() -> void:
	_confirm_remove.dialog_text = _text("Move “%s” and its revisions to Recently deleted?", "将“%s”及其所有修订移到最近删除？") % _maps[_selected].name
	_confirm_remove.popup_centered()


func _set_removed(entry: Dictionary, removed: bool) -> void:
	var error := library.set_removed(entry, removed)
	if error != OK:
		show_failure("import", error_string(error))
	else:
		reload("" if removed else entry.id)


func _browse_trash() -> void:
	_removed.clear()
	for entry in library.entries(true):
		var index := _removed.add_item("%s    ·    r%d" % [entry.name, entry.revision])
		_removed.set_item_metadata(index, entry)
	if _removed.item_count > 0:
		_removed.select(0)
		_trash.popup_centered()
