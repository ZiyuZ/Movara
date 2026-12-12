extends Control

signal local_requested(map_id: String, preset: String)
signal remote_requested(address: String)
signal launch_option_changed(key: String, value: Variant)
signal startup_changed(enabled: bool)
signal language_requested
signal return_requested
signal editor_requested

const PALETTE := preload("res://scripts/command_palette.gd")
const UiProgressBar := preload("res://scripts/ui/ui_progress_bar.gd")
var _background: ColorRect
var _icons: Array[TextureRect] = []

var _language := "en"
var _localized: Dictionary = {}
var _maps: Array[Dictionary] = []
var _models: Dictionary = {}
var _map: OptionButton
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
	add_child(center)
	center.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)

	var card := PanelContainer.new()
	card.custom_minimum_size.x = 755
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
	var brand := _label(header, "MOVARA", "MOVARA", 33)
	brand.theme_type_variation = &"AccentLabel"
	_label(header, "Multi-Agent Traffic & Driving Simulation", "多智能体交通与驾驶仿真平台", 14, true)
	var language := Button.new()
	language.text = "EN / 中文"
	language.focus_mode = Control.FOCUS_NONE
	language.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	language.pressed.connect(func() -> void: language_requested.emit())
	heading.add_child(language)

	var choices := HBoxContainer.new()
	choices.add_theme_constant_override("separation", 14)
	content.add_child(choices)
	var local := _mode(choices, "cpu", "Local Core", "本地核心")
	_label(local, "Map", "地图", 12, true)
	_map = _picker(local)
	_label(local, "Traffic model", "交通流模型", 12, true)
	_model = _picker(local)
	_model_note = _label(local, "Traffic presets apply to OpenDRIVE maps.", "交通流预设适用于 OpenDRIVE 地图。", 11, true)
	var local_spacer := Control.new()
	local_spacer.size_flags_vertical = Control.SIZE_EXPAND_FILL
	local.add_child(local_spacer)
	_local_status = _status_label(local)
	_launch = _primary(local, "Launch Local", "启动本地仿真")
	_map.item_selected.connect(_local_option_changed)
	_model.item_selected.connect(_local_option_changed)
	_launch.pressed.connect(func() -> void: local_requested.emit(_map_id(), _model_id()))

	var remote := _mode(choices, "server", "Remote Core", "远端核心")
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

	var options := HBoxContainer.new()
	options.add_theme_constant_override("separation", 16)
	content.add_child(options)
	_initial_view = _add_launch_option(options, "Initial View", "初始视角", "startup_view")
	_initial_state = _add_launch_option(options, "Startup State", "启动状态", "start_paused")
	var footer := HBoxContainer.new()
	footer.alignment = BoxContainer.ALIGNMENT_END
	content.add_child(footer)
	_editor = Button.new()
	_localize(_editor, "Road editor", "道路编辑器")
	_editor.pressed.connect(func() -> void: editor_requested.emit())
	footer.add_child(_editor)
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


func configure(maps: Array[Dictionary], models: Dictionary) -> void:
	_maps = maps
	_models = models
	for entry in _maps:
		_map.add_item(String(entry["name"]))
	for model in _models:
		_model.add_item(String(_models[model][0]))
	set_language(_language)


func set_language(language: String) -> void:
	_language = language
	for control: Control in _localized:
		var titles: Array = _localized[control]
		control.set("text", _text(titles[0], titles[1]))
	for index in _maps.size():
		_map.set_item_text(index, _text("Built-in Ring", "内置环路") if _maps[index]["source"] == "" else _maps[index]["name"])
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
	var map_index := 0
	for index in _maps.size():
		if _maps[index]["id"] == options["last_map"]:
			map_index = index
			break
	_map.select(map_index)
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
	_editor.visible = local
	_pending_action = ""
	_error_message = ""
	_busy = false
	_restore_form(false)
	apply_preferences(options, flat_2d_only)
	_back.visible = can_return
	_update_status()
	show()


func focus_remote() -> void:
	_host.grab_focus()
	_host.select_all()


func set_pending(action: String, stage_durations: Dictionary = {}) -> void:
	_busy = true
	_error_message = ""
	_pending_action = action
	_form.hide()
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
	if action == "local":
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


func _local_option_changed(_index: int) -> void:
	_refresh_controls()


func _request_remote() -> void:
	if _busy:
		return
	var host := _host.text.strip_edges()
	var port := _port.text.strip_edges()
	if host.is_empty():
		show_failure("remote", _text("Enter a server IP address.", "请输入服务器 IP 地址。"))
		_host.grab_focus()
		return
	if port.is_empty() or not port.is_valid_int():
		show_failure("remote", _text("Enter a valid numeric port.", "请输入有效的数字端口。"))
		_port.grab_focus()
		return
	remote_requested.emit("%s:%s" % [host, port])


func _refresh_controls() -> void:
	var has_network: bool = _map.selected >= 0 and _map.selected < _maps.size() and _maps[_map.selected]["source"] != ""
	_map.disabled = _busy
	_model.disabled = _busy or not has_network
	_model_note.visible = not has_network
	_host.editable = not _busy
	_port.editable = not _busy
	_initial_view.disabled = _busy
	_initial_state.disabled = _busy
	_launch.disabled = _busy or _maps.is_empty()
	_connect.disabled = _busy
	_back.disabled = _busy


func _update_status() -> void:
	_local_status.hide()
	_remote_status.hide()
	var launch_titles: Array = _localized[_launch]
	var connect_titles: Array = _localized[_connect]
	_launch.text = _text(launch_titles[0], launch_titles[1])
	_connect.text = _text(connect_titles[0], connect_titles[1])
	if not _pending_action in ["local", "remote"]:
		return
	if _busy:
		return
	var status := _local_status if _pending_action == "local" else _remote_status
	var prefix := _text("Could not start: ", "启动失败：") if _pending_action == "local" else _text("Could not connect: ", "连接失败：")
	status.text = prefix + _error_message
	status.theme_type_variation = &"DangerLabel"
	status.show()


func _map_id() -> String:
	return _maps[_map.selected]["id"] if _map.selected >= 0 else ""


func _model_id() -> String:
	return _models.keys()[_model.selected] if _model.selected >= 0 else ""


func _mode(parent: HBoxContainer, icon_name: String, title: String, title_zh: String) -> VBoxContainer:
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


func _primary(parent: VBoxContainer, english: String, chinese: String) -> Button:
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
	_background.color = get_theme_color("surface", "Movara")
	for icon in _icons:
		icon.self_modulate = get_theme_color("accent", "Movara")


func _localize(control: Control, english: String, chinese: String) -> void:
	_localized[control] = [english, chinese]
	control.set("text", _text(english, chinese))


func _text(english: String, chinese: String) -> String:
	return chinese if _language == "zh" else english
