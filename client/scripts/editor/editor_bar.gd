extends HBoxContainer
## The workspace owns commands and state. The application provides the title bar slot.

const Palette := preload("res://scripts/command_palette.gd")
var menus := {}
var _items := {}
var _actions := {}


func apply_theme(value: Theme) -> void:
	theme = value
	for popup: PopupMenu in menus.values():
		popup.theme = value


func menu(key: String, caption: String) -> void:
	var button := MenuButton.new()
	button.text = caption
	button.theme_type_variation = &"TitleMenu"
	button.focus_mode = Control.FOCUS_NONE
	button.switch_on_hover = true
	button.set_disable_shortcuts(true)
	add_child(button)
	var popup := button.get_popup()
	popup.theme = theme
	popup.index_pressed.connect(func(index: int) -> void:
		var action: Callable = _actions[popup.get_item_metadata(index)]
		action.call())
	menus[key] = popup


func action(section: String, id: String, caption: String, callback: Callable, shortcut := 0, check := false) -> void:
	var popup: PopupMenu = menus[section]
	var index := popup.item_count
	if check:
		popup.add_check_item(caption, -1, shortcut)
	else:
		popup.add_item(caption, -1, shortcut)
	popup.set_item_metadata(index, id)
	_items[id] = [popup, index]
	_actions[id] = callback


func available(id: String, enabled: bool) -> void:
	var item: Array = _items[id]
	item[0].set_item_disabled(item[1], not enabled)


func checked(id: String, value: bool) -> void:
	var item: Array = _items[id]
	item[0].set_item_checked(item[1], value)


func open() -> bool:
	for popup: PopupMenu in menus.values():
		if popup.visible:
			return true
	return false


# Simple line icons share the same stroke and view box as the application controls.
const PATHS := [
	"M8 3 4 21 M16 3 20 21 M12 4v3m0 4v3m0 4v2",
	"M12 2 5 12h3l-4 5h16l-4-5h3L12 2Zm0 15v5",
	"M4 21V3h10v18m0-13h6v13M2 21h20M8 7h2m-2 4h2m-2 4h2",
	"M12 21V4m-4 4 4-4 4 4M3 12h18m-3-3 3 3-3 3M6 9l-3 3 3 3",
]


static func tools(parent: Control, titles: Array, callback: Callable) -> Array[Button]:
	var column := VBoxContainer.new()
	var group := ButtonGroup.new()
	column.add_theme_constant_override("separation", 5)
	parent.add_child(column)
	var result: Array[Button] = []
	for i in titles.size():
		var button := Button.new()
		if i < PATHS.size():
			var svg := '<svg width="24" height="24" xmlns="http://www.w3.org/2000/svg"><path fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="%s"/></svg>' % PATHS[i]
			var image := Image.new()
			image.load_svg_from_string(svg)
			button.icon = ImageTexture.create_from_image(image)
		else:
			button.icon = Palette.load_lucide_icon("eye", Color.WHITE, 22)
		button.vertical_icon_alignment = VERTICAL_ALIGNMENT_TOP
		button.icon_alignment = HORIZONTAL_ALIGNMENT_CENTER
		button.theme_type_variation = &"PanelIconButton"
		button.text = titles[i]
		button.add_theme_font_size_override("font_size", 13)
		button.custom_minimum_size = Vector2(76, 58)
		button.toggle_mode = true
		button.button_group = group
		button.focus_mode = Control.FOCUS_NONE
		button.pressed.connect(callback.bind(i))
		column.add_child(button)
		result.append(button)
	return result
