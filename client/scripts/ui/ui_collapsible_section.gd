extends VBoxContainer
class_name UiCollapsibleSection

var content: VBoxContainer
var _header: Button
var _title := ""


func configure(title: String, expanded: bool = true) -> void:
	_header = Button.new()
	_header.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_header.toggle_mode = true
	_header.button_pressed = expanded
	add_child(_header)
	content = VBoxContainer.new()
	add_child(content)
	_header.toggled.connect(_update_header)
	set_title(title)


func set_title(title: String) -> void:
	_title = title
	_update_header(_header.button_pressed)


func _update_header(expanded: bool) -> void:
	_header.text = ("▾  " if expanded else "▸  ") + _title
	content.visible = expanded
