extends RefCounted

const GRAPHICS_QUALITY_LABELS := {
	"low": ["Low", "低"],
	"medium": ["Medium (Recommended)", "中（推荐）"],
	"high": ["High", "高"],
	"ultra": ["Ultra", "超高"],
}
const SHADOW_QUALITY_LABELS := {
	"off": ["Off", "关闭"],
	"low": ["Low", "低"],
	"medium": ["Medium", "中"],
	"high": ["High", "高"],
}
const SIGNAL_ARROW_STYLE_LABELS := {
	"auto": ["Auto (By Left-Turn Lane)", "自动（按左转专用道）"],
	"left_and_circle": ["Left Arrow + Circle", "左箭头 + 圆形灯"],
	"left_and_straight": ["Left Arrow + Straight Arrow", "左箭头 + 上箭头"],
}

var language := "en"
var _labels: Dictionary = {}
var _tooltips: Dictionary = {}
var _options: Dictionary = {}


func text(english: String, chinese: String) -> String:
	return chinese if language == "zh" else english


func label(control: Control, english: String, chinese: String) -> void:
	_labels[control] = [english, chinese]
	control.set("text", text(english, chinese))


func tooltip(control: Control, english: String, chinese: String) -> void:
	_tooltips[control] = [english, chinese]
	control.tooltip_text = text(english, chinese)


func options(picker: OptionButton, keys: Array[String], labels: Dictionary) -> void:
	_options[picker] = [keys, labels]
	if picker.item_count != keys.size():
		picker.clear()
		for key in keys:
			picker.add_item("")
			picker.set_item_metadata(picker.item_count - 1, key)
	_refresh_options(picker, keys, labels)


func refresh() -> void:
	for control: Control in _labels:
		if is_instance_valid(control):
			var titles: Array = _labels[control]
			control.set("text", text(titles[0], titles[1]))
	for control: Control in _tooltips:
		if is_instance_valid(control):
			var titles: Array = _tooltips[control]
			control.tooltip_text = text(titles[0], titles[1])
	for picker: OptionButton in _options:
		if is_instance_valid(picker):
			var spec: Array = _options[picker]
			_refresh_options(picker, spec[0], spec[1])


func _refresh_options(picker: OptionButton, keys: Array[String], labels: Dictionary) -> void:
	for index in keys.size():
		var pair: Array = labels[keys[index]]
		picker.set_item_text(index, text(pair[0], pair[1]))


static func button(title: String, callback: Callable, tip: String = "") -> Button:
	var control := Button.new()
	control.text = title
	control.tooltip_text = tip
	control.focus_mode = Control.FOCUS_NONE
	control.pressed.connect(callback)
	return control
