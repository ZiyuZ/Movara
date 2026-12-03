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
var _normal_row: StyleBoxFlat
var _hover_row: StyleBoxFlat
var _selected_row: StyleBoxFlat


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


func execute_command(id: String) -> bool:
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
	z_index = 32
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
	var frame := StyleBoxFlat.new()
	frame.bg_color = Color("#f8fbff")
	frame.set_corner_radius_all(6)
	frame.set_border_width_all(1)
	frame.border_color = Color("#d5dfe9")
	frame.shadow_color = Color(0.06, 0.10, 0.18, 0.10)
	frame.shadow_offset = Vector2(0, 3)
	frame.shadow_size = 8
	frame.content_margin_left = 10
	frame.content_margin_right = 10
	frame.content_margin_top = 10
	frame.content_margin_bottom = 10
	_card.add_theme_stylebox_override("panel", frame)
	add_child(_card)

	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation", 8)
	_card.add_child(column)
	_query = LineEdit.new()
	_query.placeholder_text = "Search commands"
	_query.clear_button_enabled = true
	_query.add_theme_color_override("font_color", Color("#162c41"))
	_query.add_theme_color_override("caret_color", Color("#12665e"))
	_query.add_theme_color_override("font_placeholder_color", Color("#61758a"))
	var field := StyleBoxFlat.new()
	field.bg_color = Color.WHITE
	field.border_color = Color("#c1d3dc")
	field.set_border_width_all(1)
	field.set_corner_radius_all(6)
	field.content_margin_left = 10
	field.content_margin_right = 10
	field.content_margin_top = 7
	field.content_margin_bottom = 7
	var focused := field.duplicate() as StyleBoxFlat
	focused.border_color = Color("#38988d")
	_query.add_theme_stylebox_override("normal", field)
	_query.add_theme_stylebox_override("focus", focused)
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
	_empty.add_theme_color_override("font_color", Color("#61758a"))
	column.add_child(_empty)
	_refresh_language()
	_normal_row = _row_style(Color.TRANSPARENT, Color.TRANSPARENT)
	_hover_row = _row_style(Color("#eaf2f8"), Color.TRANSPARENT)
	_selected_row = _row_style(Color("#d8eeeb"), Color("#329589"))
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


func _row_style(background: Color, marker: Color) -> StyleBoxFlat:
	var style := StyleBoxFlat.new()
	style.bg_color = background
	style.set_corner_radius_all(6)
	style.border_width_left = 3
	style.border_color = marker
	style.content_margin_left = 12
	style.content_margin_right = 12
	return style


func _rebuild_results(query: String) -> void:
	_matches = search(query)
	for row in _rows:
		_list.remove_child(row)
		row.queue_free()
	_rows.clear()

	for command in _matches:
		var row := Button.new()
		row.text = command.display_title(display_language)
		row.alignment = HORIZONTAL_ALIGNMENT_LEFT
		row.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		row.focus_mode = Control.FOCUS_NONE
		row.custom_minimum_size.y = ROW_HEIGHT
		row.add_theme_font_size_override("font_size", 14)
		row.add_theme_color_override("font_color", Color("#20384f"))
		row.add_theme_color_override("font_hover_color", Color("#12392f"))
		row.add_theme_stylebox_override("normal", _normal_row)
		row.add_theme_stylebox_override("hover", _hover_row)
		row.add_theme_stylebox_override("pressed", _selected_row)
		row.pressed.connect(_execute_and_close.bind(command.id))
		_list.add_child(row)
		_rows.append(row)
		if not command.shortcut.is_empty():
			var badge := Label.new()
			badge.text = command.shortcut
			badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
			badge.add_theme_font_size_override("font_size", 11)
			badge.add_theme_color_override("font_color", Color("#64788a"))
			var badge_style := StyleBoxFlat.new()
			badge_style.bg_color = Color("#edf2f6")
			badge_style.set_corner_radius_all(4)
			badge_style.content_margin_left = 5
			badge_style.content_margin_right = 5
			badge.add_theme_stylebox_override("normal", badge_style)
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
		_rows[_selected].add_theme_stylebox_override("normal", _normal_row)
		_rows[_selected].add_theme_stylebox_override("hover", _hover_row)
	_selected = index
	var row := _rows[index]
	row.add_theme_stylebox_override("normal", _selected_row)
	row.add_theme_stylebox_override("hover", _selected_row)
	if scroll_to_row:
		_scroll.ensure_control_visible(row)


func _execute_and_close(id: String) -> void:
	close()
	execute_command(id)
