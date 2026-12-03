extends PanelContainer
class_name UiFloatingPanel

var content: VBoxContainer
var heading: Label
var close_button: Button
var _dragging := false


func _ready() -> void:
	theme_type_variation = &"FloatingCard"
	var column := VBoxContainer.new()
	add_child(column)
	var header := HBoxContainer.new()
	column.add_child(header)
	header.mouse_default_cursor_shape = Control.CURSOR_MOVE
	header.gui_input.connect(_on_header_input)
	heading = Label.new()
	heading.mouse_filter = Control.MOUSE_FILTER_IGNORE
	heading.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_child(heading)
	close_button = Button.new()
	close_button.flat = true
	close_button.pressed.connect(hide)
	header.add_child(close_button)
	column.add_child(HSeparator.new())
	content = VBoxContainer.new()
	column.add_child(content)
	var stage := get_parent() as Control
	stage.resized.connect(_clamp_position)
	resized.connect(_clamp_position)
	visibility_changed.connect(func() -> void: _dragging = false)


func _on_header_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT:
		_dragging = event.pressed
		accept_event()
	elif event is InputEventMouseMotion and _dragging:
		position += event.relative
		_clamp_position()
		accept_event()


func _clamp_position() -> void:
	position = position.clamp(Vector2.ZERO, ((get_parent() as Control).size - size).max(Vector2.ZERO))
