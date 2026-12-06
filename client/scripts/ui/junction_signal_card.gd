extends PanelContainer

signal timing_requested(junction_id: int, timing: Dictionary, mode: String)
signal advance_requested(junction_id: int)

const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const MODES := {
	"Auto": ["Auto", "自动"],
	"HoldNorthSouthGreen": ["Hold NS Green", "锁定南北绿"],
	"HoldEastWestGreen": ["Hold EW Green", "锁定东西绿"],
	"HoldAllRed": ["Hold All Red", "锁定全红"],
}
const PHASE_NAMES := {
	"NorthSouthGreen": ["NS Green", "南北绿灯"],
	"NorthSouthYellow": ["NS Yellow", "南北黄灯"],
	"AllRedToEastWest": ["All-Red → EW", "全红 → 东西"],
	"EastWestGreen": ["EW Green", "东西绿灯"],
	"EastWestYellow": ["EW Yellow", "东西黄灯"],
	"AllRedToNorthSouth": ["All-Red → NS", "全红 → 南北"],
}
const FIELDS := {
	"ns_green_s": ["NS Green (s)", "南北绿灯（秒）", 4.0, 90.0],
	"ew_green_s": ["EW Green (s)", "东西绿灯（秒）", 4.0, 90.0],
	"yellow_s": ["Yellow (s)", "黄灯（秒）", 1.0, 8.0],
	"all_red_s": ["All-Red (s)", "全红（秒）", 0.0, 5.0],
	"offset_s": ["Offset (s)", "相位差（秒）", -206.0, 206.0],
}

var junction_id := -1
var _strings: UiStrings
var _junction: Dictionary = {}
var _controller: Dictionary = {}
var _wave_offset := 0.0
var _dragging := ""
var _heading: Label
var _phase: Label
var _queues: Label
var _mode: OptionButton
var _next: Button
var _sliders: Dictionary[String, HSlider] = {}
var _values: Dictionary[String, Label] = {}


func build(strings: UiStrings, close_icon: Texture2D) -> void:
	_strings = strings
	custom_minimum_size.x = 336
	theme_type_variation = &"SettingsCard"
	z_index = 11
	hide()
	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation", 8)
	add_child(column)
	var header := HBoxContainer.new()
	column.add_child(header)
	_heading = Label.new()
	_heading.theme_type_variation = &"AccentLabel"
	_heading.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_child(_heading)
	var close := UiStrings.button("", dismiss)
	close.icon = close_icon
	_strings.tooltip(close, "Close", "关闭")
	header.add_child(close)
	_phase = Label.new()
	column.add_child(_phase)
	_queues = Label.new()
	column.add_child(_queues)
	column.add_child(HSeparator.new())

	for key: String in FIELDS:
		var spec: Array = FIELDS[key]
		var row := HBoxContainer.new()
		column.add_child(row)
		var label := Label.new()
		_strings.label(label, spec[0], spec[1])
		label.custom_minimum_size.x = 100
		row.add_child(label)
		var slider := HSlider.new()
		slider.min_value = spec[2]
		slider.max_value = spec[3]
		slider.step = 0.1
		slider.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		slider.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		slider.drag_started.connect(func() -> void: _dragging = key)
		slider.drag_ended.connect(_finish_drag.bind(key))
		slider.value_changed.connect(_on_value_changed.bind(key))
		row.add_child(slider)
		_sliders[key] = slider
		var value := Label.new()
		value.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		value.custom_minimum_size.x = 48
		row.add_child(value)
		_values[key] = value

	_mode = OptionButton.new()
	for mode in MODES:
		_mode.add_item(mode)
	_mode.item_selected.connect(func(index: int) -> void: _submit(_junction["timing"], MODES.keys()[index]))
	column.add_child(_mode)
	var actions := HBoxContainer.new()
	column.add_child(actions)
	_next = UiStrings.button("", func() -> void: advance_requested.emit(junction_id))
	_strings.label(_next, "Next Phase", "切换相位")
	_next.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	actions.add_child(_next)
	var reset := UiStrings.button("", _reset)
	_strings.label(reset, "Reset", "恢复默认")
	actions.add_child(reset)
	refresh_language()


func dismiss() -> void:
	junction_id = -1
	_dragging = ""
	hide()


func refresh_language() -> void:
	var index := 0
	for titles in MODES.values():
		_mode.set_item_text(index, _strings.text(titles[0], titles[1]))
		index += 1
	if junction_id >= 0:
		_refresh_readout()


func sync_state(junction: Dictionary, controller: Dictionary, wave_offset: float) -> void:
	_junction = junction
	_controller = controller
	_wave_offset = wave_offset
	_refresh_readout()
	var mode: String = junction["override_mode"]
	_mode.select(MODES.keys().find(mode))
	_next.disabled = mode == "HoldAllRed" or junction["phase"] not in ["NorthSouthGreen", "EastWestGreen"]
	for key in FIELDS:
		if _dragging == key:
			continue
		var value := float(junction["timing"][key])
		if key == "offset_s":
			value -= _wave_offset
		_sliders[key].set_value_no_signal(value)
		_values[key].text = "%.1f" % value


func place_near(anchor: Vector2, view_size: Vector2) -> void:
	place_card(self, anchor, view_size, 58.0)


static func place_card(card: Control, anchor: Vector2, view_size: Vector2, clearance: float) -> void:
	const MARGIN := 8.0
	var dimensions := card.size.max(card.get_combined_minimum_size())
	var p := anchor + Vector2(clearance, 18)
	if p.x + dimensions.x > view_size.x - MARGIN:
		p.x = anchor.x - dimensions.x - clearance
	if p.y + dimensions.y > view_size.y - MARGIN:
		p.y = anchor.y - dimensions.y - 18
	card.position = p.clamp(Vector2.ONE * MARGIN, (view_size - dimensions - Vector2.ONE * MARGIN).max(Vector2.ONE * MARGIN))


func _refresh_readout() -> void:
	_heading.text = _strings.text("Junction %d", "路口 %d") % junction_id
	var phase: String = _junction["phase"]
	var names: Array = PHASE_NAMES.get(phase, [phase, phase])
	var remaining: Variant = _junction["remaining_s"]
	if remaining == null and _junction["override_mode"] == "HoldAllRed":
		names = ["All-Red", "全红"]
	var timer := _strings.text("Held", "已锁定") if remaining == null else "%.1f s" % float(remaining)
	_phase.text = "%s  ·  %s" % [_strings.text(names[0], names[1]), timer]
	_queues.text = _strings.text("NS Queue %d    EW Queue %d", "南北排队 %d    东西排队 %d") % [_junction["ns_queue"], _junction["ew_queue"]]


func _on_value_changed(value: float, key: String) -> void:
	_values[key].text = "%.1f" % value
	if _dragging.is_empty():
		_commit_value(key, value)


func _finish_drag(changed: bool, key: String) -> void:
	if _dragging != key:
		return
	_dragging = ""
	if changed:
		_commit_value(key, _sliders[key].value)


func _commit_value(key: String, value: float) -> void:
	var timing: Dictionary = _junction["timing"].duplicate()
	timing[key] = value
	_submit(timing, _junction["override_mode"])


func _submit(timing: Dictionary, mode: String) -> void:
	if junction_id >= 0:
		timing_requested.emit(junction_id, timing, mode)


func _reset() -> void:
	_submit({
		"ns_green_s": 14.0, "ew_green_s": 14.0,
		"yellow_s": _controller.get("yellow_s", 3.0), "all_red_s": _controller.get("all_red_s", 1.0),
		"offset_s": 0.0,
	}, "Auto")
