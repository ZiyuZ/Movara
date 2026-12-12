extends Control

const VISIBLE_ROWS := 8
const ROW_HEIGHT := 34
const ROW_GAP := 2

class Command extends RefCounted:
	var id: String
	var category_en: String
	var category_zh: String
	var title_en: String
	var title_zh: String
	var shortcut: String
	var keywords: PackedStringArray
	var callback: Callable

	func display_title(language: String) -> String:
		if language == "zh":
			return "%s：%s" % [category_zh, title_zh]
		return "%s: %s" % [category_en, title_en]

	func matches(tokens: PackedStringArray) -> bool:
		var text := ("%s %s %s %s %s" % [category_en, title_en, category_zh, title_zh, " ".join(keywords)]).to_lower()
		for token in tokens:
			if not text.contains(token):
				return false
		return true


var display_language: String = "en":
	set(value):
		display_language = "zh" if value == "zh" else "en"
		_refresh_language()

var _commands: Dictionary[String, Command] = {}
var _shortcuts: Dictionary[int, String] = {}
var _matches: Array[Command] = []
var _rows: Array[Button] = []
var _selected: int = -1
var _card: PanelContainer
var _query: LineEdit
var _scroll: ScrollContainer
var _list: VBoxContainer
var _empty: Label


static func load_lucide_icon(name: String, color: Color, px: int = 16) -> ImageTexture:
	var path := "res://assets/icons/lucide/%s.svg" % name
	var svg := FileAccess.get_file_as_string(path)
	var image := Image.new()
	if svg.is_empty() or image.load_svg_from_string(svg.replace("currentColor", "#" + color.to_html(false)), float(px) / 24.0) != OK:
		push_error("Could not load Lucide icon: " + path)
		return null
	return ImageTexture.create_from_image(image)


func register_command(
	id: String, category_en: String, category_zh: String, title_en: String, title_zh: String,
	keywords: PackedStringArray, callback: Callable, keys: Array[int] = []
) -> void:
	if _commands.has(id):
		push_error("Command is already registered: " + id)
		return
	var command := Command.new()
	command.id = id
	command.category_en = category_en
	command.category_zh = category_zh
	command.title_en = title_en
	command.title_zh = title_zh
	command.shortcut = OS.get_keycode_string(keys[0]) if not keys.is_empty() else ""
	command.keywords = keywords
	command.callback = callback
	_commands[id] = command
	for key in keys:
		_shortcuts[key] = id


func command_title(id: String) -> String:
	var command: Command = _commands.get(id)
	if command == null:
		return id
	return command.title_zh if display_language == "zh" else command.title_en


var execution_enabled := true
var _disabled := {}


func set_command_disabled(id: String, disabled: bool) -> void:
	if disabled:
		_disabled[id] = true
	else:
		_disabled.erase(id)


func execute_command(id: String) -> bool:
	if _disabled.has(id) or (not execution_enabled and id not in ["window.minimize", "window.maximize", "app.quit", "preferences.language"]):
		return false
	var command: Command = _commands.get(id)
	if command == null or not command.callback.is_valid():
		return false
	command.callback.call()
	return true


func execute_shortcut(key: int) -> bool:
	return execute_command(_shortcuts[key]) if _shortcuts.has(key) else false


func search(query: String) -> Array[Command]:
	var tokens := query.to_lower().replace("\t", " ").split(" ", false)
	var results: Array[Command] = []
	for command in _commands.values():
		if command.matches(tokens):
			results.append(command)
	return results


func _ready() -> void:
	z_index = 40
	mouse_filter = Control.MOUSE_FILTER_STOP
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_card = PanelContainer.new()
	_card.custom_minimum_size.x = 520.0
	_card.mouse_filter = Control.MOUSE_FILTER_STOP
	_card.set_anchor(SIDE_LEFT, 0.5)
	_card.set_anchor(SIDE_RIGHT, 0.5)
	_card.offset_left = -260.0
	_card.offset_right = 260.0
	_card.offset_top = 72.0
	_card.theme_type_variation = &"CommandCard"
	add_child(_card)

	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation", 8)
	_card.add_child(column)
	_query = LineEdit.new()
	_query.placeholder_text = "Search commands"
	_query.clear_button_enabled = true
	_query.text_changed.connect(_rebuild_results)
	column.add_child(_query)

	_scroll = ScrollContainer.new()
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	column.add_child(_scroll)
	_list = VBoxContainer.new()
	_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_list.add_theme_constant_override("separation", ROW_GAP)
	_scroll.add_child(_list)

	_empty = Label.new()
	_empty.text = "No matching commands"
	_empty.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_empty.custom_minimum_size.y = ROW_HEIGHT
	_empty.theme_type_variation = &"MutedLabel"
	column.add_child(_empty)
	_refresh_language()
	hide()


func _refresh_language() -> void:
	if _query == null or _empty == null:
		return
	_query.placeholder_text = "搜索命令" if display_language == "zh" else "Search commands"
	_empty.text = "没有匹配的命令" if display_language == "zh" else "No matching commands"
	for index in _rows.size():
		_rows[index].text = _matches[index].display_title(display_language)


func toggle() -> void:
	if visible:
		close()
		return
	show()
	_query.clear()
	_rebuild_results("")
	_query.grab_focus()


func close() -> void:
	_query.release_focus()
	hide()


func _gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed and not _card.get_rect().has_point(event.position):
		close()
		accept_event()


func _input(event: InputEvent) -> void:
	if not is_visible_in_tree() or not event is InputEventKey or not event.pressed or _query.has_ime_text():
		return
	match event.keycode:
		KEY_ESCAPE:
			close()
		KEY_UP, KEY_DOWN:
			if not _rows.is_empty():
				_select(posmod(_selected + (-1 if event.keycode == KEY_UP else 1), _rows.size()), true)
		KEY_ENTER, KEY_KP_ENTER:
			if not event.echo and _selected >= 0:
				_execute_and_close(_matches[_selected].id)
		_:
			return
	get_viewport().set_input_as_handled()


func _rebuild_results(query: String) -> void:
	_matches = search(query)
	for row in _rows:
		_list.remove_child(row)
		row.queue_free()
	_rows.clear()

	for command in _matches:
		var row := Button.new()
		row.text = command.display_title(display_language)
		row.disabled = _disabled.has(command.id)
		row.alignment = HORIZONTAL_ALIGNMENT_LEFT
		row.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		row.focus_mode = Control.FOCUS_NONE
		row.custom_minimum_size.y = ROW_HEIGHT
		row.add_theme_font_size_override("font_size", 14)
		row.theme_type_variation = &"CommandRow"
		row.pressed.connect(_execute_and_close.bind(command.id))
		_list.add_child(row)
		_rows.append(row)
		if not command.shortcut.is_empty():
			var badge := Label.new()
			badge.text = command.shortcut
			badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
			badge.add_theme_font_size_override("font_size", 11)
			badge.theme_type_variation = &"ShortcutLabel"
			row.add_child(badge)
			badge.set_anchors_and_offsets_preset(Control.PRESET_CENTER_RIGHT)
			badge.offset_left -= 10
			badge.offset_right -= 10

	var visible_rows := mini(_rows.size(), VISIBLE_ROWS)
	_scroll.visible = visible_rows > 0
	_scroll.custom_minimum_size.y = visible_rows * ROW_HEIGHT + maxi(0, visible_rows - 1) * ROW_GAP
	_scroll.scroll_vertical = 0
	_empty.visible = visible_rows == 0
	_selected = -1
	if visible_rows > 0:
		_select(0, false)
	_card.reset_size()


func _select(index: int, scroll_to_row: bool) -> void:
	if _selected >= 0:
		_rows[_selected].theme_type_variation = &"CommandRow"
	_selected = index
	var row := _rows[index]
	row.theme_type_variation = &"CommandSelected"
	if scroll_to_row:
		_scroll.ensure_control_visible(row)


func _execute_and_close(id: String) -> void:
	close()
	execute_command(id)
