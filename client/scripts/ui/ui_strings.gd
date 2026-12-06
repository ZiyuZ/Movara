extends RefCounted

var language := "en"
var _labels: Dictionary = {}
var _tooltips: Dictionary = {}


func text(english: String, chinese: String) -> String:
	return chinese if language == "zh" else english


func label(control: Control, english: String, chinese: String) -> void:
	_labels[control] = [english, chinese]
	control.set("text", text(english, chinese))


func tooltip(control: Control, english: String, chinese: String) -> void:
	_tooltips[control] = [english, chinese]
	control.tooltip_text = text(english, chinese)


func refresh() -> void:
	for control: Control in _labels:
		var titles: Array = _labels[control]
		control.set("text", text(titles[0], titles[1]))
	for control: Control in _tooltips:
		var titles: Array = _tooltips[control]
		control.tooltip_text = text(titles[0], titles[1])


static func button(title: String, callback: Callable, tip: String = "") -> Button:
	var control := Button.new()
	control.text = title
	control.tooltip_text = tip
	control.focus_mode = Control.FOCUS_NONE
	control.pressed.connect(callback)
	return control
