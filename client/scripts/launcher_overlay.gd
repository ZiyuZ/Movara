extends Control

signal local_requested(map_id: String, preset: String)
signal remote_requested(address: String)
signal launch_option_changed(key: String, value: Variant)
signal startup_changed(enabled: bool)
signal language_requested
signal return_requested

const PALETTE := preload("res://scripts/command_palette.gd")
const LoadingShimmer := preload("res://scripts/ui/loading_shimmer.gd")
var _background: ColorRect
var _icons: Array[TextureRect] = []

var _language := "en"
var _localized: Dictionary = {}
var _maps: Array[Dictionary] = []
var _models: Dictionary = {}
var _map: OptionButton
var _model: OptionButton
var _address: LineEdit
var _launch: Button
var _initial_view: OptionButton
var _initial_state: OptionButton
var _connect: Button
var _back: Button
var _startup: CheckButton
var _local_status: Label
var _remote_status: Label
var _model_note: Label
var _form: PanelContainer
var _loading_card: PanelContainer
var _loading_stage: Label
var _launch_progress: ProgressBar
var _loading_shimmer: Control
var _transition: Tween
var _busy := false
var _flat_2d_only := false
var _pending_action := ""
var _error_message := ""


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
	_local_status = _status_label(local)
	_launch = _primary(local, "Launch Local", "启动本地仿真")
	_map.item_selected.connect(_local_option_changed)
	_model.item_selected.connect(_local_option_changed)
	_launch.pressed.connect(func() -> void: local_requested.emit(_map_id(), _model_id()))

	var remote := _mode(choices, "server", "Remote Core", "远端核心")
	_label(remote, "Server address", "服务器地址", 12, true)
	_address = LineEdit.new()
	_address.placeholder_text = "127.0.0.1:17890"
	_address.custom_minimum_size.y = 34
	remote.add_child(_address)
	var spacer := Control.new()
	spacer.size_flags_vertical = Control.SIZE_EXPAND_FILL
	remote.add_child(spacer)
	_remote_status = _status_label(remote)
	_connect = _primary(remote, "Connect Remote", "连接远端核心")
	_connect.pressed.connect(_request_remote)
	_address.text_submitted.connect(func(_text: String) -> void: _request_remote())

	var options := HBoxContainer.new()
	options.add_theme_constant_override("separation", 16)
	content.add_child(options)
	_initial_view = _add_launch_option(options, "Initial View", "初始视角", "startup_view")
	_initial_state = _add_launch_option(options, "Startup State", "启动状态", "start_paused")
	content.add_child(HSeparator.new())
	var footer := HBoxContainer.new()
	content.add_child(footer)
	_startup = CheckButton.new()
	_startup.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_localize(_startup, "Show launcher on startup", "启动时显示引导页")
	_startup.toggled.connect(func(enabled: bool) -> void: startup_changed.emit(enabled))
	footer.add_child(_startup)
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
	_loading_stage = Label.new()
	content.add_child(_loading_stage)
	_launch_progress = ProgressBar.new()
	_launch_progress.custom_minimum_size.y = 9
	_launch_progress.show_percentage = false
	content.add_child(_launch_progress)
	_loading_shimmer = LoadingShimmer.attach(_launch_progress, _loading_stage)
	_loading_card.hide()


func is_pending() -> bool:
	return _busy


func set_stage(english: String, chinese: String, progress: float) -> void:
	if not _busy:
		return
	var stage_text := _text(english, chinese)
	_loading_stage.text = stage_text
	if _loading_shimmer != null:
		_loading_shimmer.clear_creep()
		_loading_shimmer.set_stage_text(stage_text, progress < 100.0)
	if _transition != null:
		_transition.kill()
	_transition = create_tween().set_trans(Tween.TRANS_QUAD).set_ease(Tween.EASE_OUT)
	var duration := 0.25 if progress >= 100.0 else 1.2
	_transition.tween_property(_launch_progress, "value", progress, duration)
	if _loading_shimmer != null and progress < 100.0:
		var ceiling := 48.0 if progress < 35.0 else (80.0 if progress < 70.0 else 97.0)
		_transition.tween_callback(func() -> void:
			if _busy and _loading_shimmer != null:
				_loading_shimmer.set_creep(progress, ceiling))


func _restore_form(animate: bool) -> void:
	if _transition != null:
		_transition.kill()
	if _loading_shimmer != null:
		_loading_shimmer.set_active(false)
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
	option.item_selected.connect(func(index: int) -> void:
		if key == "startup_view":
			launch_option_changed.emit(key, "driving" if index == 1 else "map")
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
		_map.set_item_text(index, _text("Built-in Ring", "内置环路") if _maps[index]["xodr"] == "" else _maps[index]["name"])
	var index := 0
	for titles in _models.values():
		_model.set_item_text(index, _text(titles[0], titles[1]))
		index += 1
	_refresh_initial_view_items()
	_initial_state.set_item_text(0, _text("Run Immediately", "立即运行"))
	_initial_state.set_item_text(1, _text("Start Paused", "暂停启动"))
	_update_status()


func _refresh_initial_view_items() -> void:
	if _flat_2d_only:
		_initial_view.set_item_text(0, _text("Flat 2D Mode (No 3D)", "纯 2D 轻量模式（不加载 3D）"))
		_initial_view.set_item_text(1, _text("Driving View", "驾驶视角"))
		_initial_view.select(0)
	else:
		_initial_view.set_item_text(0, _text("Map Overview", "地图总览"))
		_initial_view.set_item_text(1, _text("Driving View", "驾驶视角"))


func apply_preferences(options: Dictionary, flat_2d_only: bool = false) -> void:
	_flat_2d_only = flat_2d_only
	var map_index := 0
	for index in _maps.size():
		if _maps[index]["id"] == options["last_map"]:
			map_index = index
			break
	_map.select(map_index)
	_model.select(maxi(0, _models.keys().find(options["last_traffic_model"])))
	_address.text = options["remote_address"]
	_refresh_initial_view_items()
	if not _flat_2d_only:
		_initial_view.select(1 if String(options.get("startup_view", "map")) == "driving" else 0)
	_initial_state.select(int(options["start_paused"]))
	_startup.set_pressed_no_signal(options["show_launcher"])
	_refresh_controls()


func present(options: Dictionary, can_return: bool, flat_2d_only: bool = false) -> void:
	_pending_action = ""
	_error_message = ""
	_busy = false
	_restore_form(false)
	apply_preferences(options, flat_2d_only)
	_back.visible = can_return
	_update_status()
	show()


func focus_remote() -> void:
	_address.grab_focus()
	_address.select_all()


func set_pending(action: String) -> void:
	_busy = true
	_error_message = ""
	_pending_action = action
	_form.hide()
	_loading_card.show()
	_launch_progress.value = 0.0
	if _loading_shimmer != null:
		_loading_shimmer.set_active(true)
	if action == "local":
		set_stage("Starting simulation core…", "正在启动仿真核心…", 22.0)
	else:
		set_stage("Connecting to remote core…", "正在连接远端核心…", 22.0)
	_refresh_controls()
	_update_status()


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
	var address := _address.text.strip_edges()
	if address.is_empty():
		show_failure("remote", _text("Enter a server address and port.", "请输入服务器地址与端口。"))
		_address.grab_focus()
		return
	remote_requested.emit(address)


func _refresh_controls() -> void:
	var has_xodr: bool = _map.selected >= 0 and _map.selected < _maps.size() and _maps[_map.selected]["xodr"] != ""
	_map.disabled = _busy
	_model.disabled = _busy or not has_xodr
	_model_note.visible = not has_xodr
	_address.editable = not _busy
	_startup.disabled = _busy
	_initial_view.disabled = _busy or _flat_2d_only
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
