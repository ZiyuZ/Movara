extends "res://scripts/ui/ui_floating_panel.gd"

signal timing_requested(junction_id: int, timing: Dictionary, mode: String)
signal focus_requested
signal advance_requested(junction_id: int)

const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const MODES := {
	"Auto": ["Auto", "自动"],
	"HoldNorthSouthGreen": ["Hold NS Green", "锁定南北绿"],
	"HoldEastWestGreen": ["Hold EW Green", "锁定东西绿"],
	"HoldAllRed": ["Hold All Red", "锁定全红"],
}
const PHASING_SCHEMES := {
	"TwoPhase": ["Two-Phase", "二相位"],
	"ProtectedLeft": ["Protected Left", "保护左转"],
	"SplitApproach": ["Split Approach", "单边直左"],
}
const GREEN_PHASES := [
	"NorthSouthGreen", "NorthSouthLeftGreen",
	"EastWestGreen", "EastWestLeftGreen",
	"NorthApproachGreen", "SouthApproachGreen",
	"EastApproachGreen", "WestApproachGreen",
]
const PHASE_NAMES := {
	"NorthSouthGreen": ["NS Green", "南北绿灯"],
	"NorthSouthYellow": ["NS Yellow", "南北黄灯"],
	"AllRedToNorthSouthLeft": ["All-Red → NS Left", "全红 → 南北左转"],
	"NorthSouthLeftGreen": ["NS Left Green", "南北左转绿"],
	"NorthSouthLeftYellow": ["NS Left Yellow", "南北左转黄"],
	"AllRedToEastWest": ["All-Red → EW", "全红 → 东西"],
	"EastWestGreen": ["EW Green", "东西绿灯"],
	"EastWestYellow": ["EW Yellow", "东西黄灯"],
	"AllRedToEastWestLeft": ["All-Red → EW Left", "全红 → 东西左转"],
	"EastWestLeftGreen": ["EW Left Green", "东西左转绿"],
	"EastWestLeftYellow": ["EW Left Yellow", "东西左转黄"],
	"AllRedToNorthSouth": ["All-Red → NS", "全红 → 南北"],
	"AllRedToNorthApproach": ["All-Red → North", "全红 → 北向"],
	"NorthApproachGreen": ["North Green", "北向单放绿"],
	"NorthApproachYellow": ["North Yellow", "北向单放黄"],
	"AllRedToSouthApproach": ["All-Red → South", "全红 → 南向"],
	"SouthApproachGreen": ["South Green", "南向单放绿"],
	"SouthApproachYellow": ["South Yellow", "南向单放黄"],
	"AllRedToEastApproach": ["All-Red → East", "全红 → 东向"],
	"EastApproachGreen": ["East Green", "东向单放绿"],
	"EastApproachYellow": ["East Yellow", "东向单放黄"],
	"AllRedToWestApproach": ["All-Red → West", "全红 → 西向"],
	"WestApproachGreen": ["West Green", "西向单放绿"],
	"WestApproachYellow": ["West Yellow", "西向单放黄"],
}
const FIELDS := {
	"ns_green_s": ["NS Green (s)", "南北绿灯（秒）", 4.0, 90.0],
	"ew_green_s": ["EW Green (s)", "东西绿灯（秒）", 4.0, 90.0],
	"ns_left_green_s": ["NS Left (s)", "南北左转（秒）", 3.0, 60.0],
	"ew_left_green_s": ["EW Left (s)", "东西左转（秒）", 3.0, 60.0],
	"yellow_s": ["Yellow (s)", "黄灯（秒）", 1.0, 8.0],
	"all_red_s": ["All-Red (s)", "全红（秒）", 0.0, 5.0],
	"offset_s": ["Offset (s)", "相位差（秒）", -206.0, 206.0],
}

var junction_id := -1
var _strings: UiStrings
var _junction: Dictionary = {}
var _controller: Dictionary = {}
var _wave_offset := 0.0
var _slider_dragging := ""
var _phase: Label
var _queues: Label
var _phasing: OptionButton
var _rtor: CheckButton
var _mode: OptionButton
var _next: Button
var _sliders: Dictionary[String, HSlider] = {}
var _values: Dictionary[String, Label] = {}
var _left_rows: Array[Control] = []


func build(strings: UiStrings, close_icon: Texture2D) -> void:
	_strings = strings
	custom_minimum_size.x = 336
	z_as_relative = false
	z_index = 12
	hide()
	configure("", null, null, close_icon, {
		"show_pin": false,
		"show_separator": false,
		"accent_heading": true,
		"separation": 8,
	})
	close_requested.connect(dismiss)
	var column := content
	_phase = Label.new()
	column.add_child(_phase)
	_queues = Label.new()
	column.add_child(_queues)
	var focus := UiStrings.button("", func() -> void: focus_requested.emit())
	_strings.label(focus, "Focus Signal", "聚焦信号灯")
	column.add_child(focus)
	column.add_child(HSeparator.new())

	var phasing_row := HBoxContainer.new()
	column.add_child(phasing_row)
	var phasing_label := Label.new()
	_strings.label(phasing_label, "Phasing", "相位方案")
	phasing_label.custom_minimum_size.x = 100
	phasing_row.add_child(phasing_label)
	_phasing = OptionButton.new()
	_phasing.name = "PhasingOption"
	_phasing.focus_mode = Control.FOCUS_NONE
	_phasing.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_phasing.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	for scheme in PHASING_SCHEMES:
		_phasing.add_item(scheme)
	_phasing.item_selected.connect(_on_phasing_selected)
	phasing_row.add_child(_phasing)

	for key: String in FIELDS:
		var spec: Array = FIELDS[key]
		var row := HBoxContainer.new()
		column.add_child(row)
		if key in ["ns_left_green_s", "ew_left_green_s"]:
			row.name = "NsLeftGreenRow" if key == "ns_left_green_s" else "EwLeftGreenRow"
			row.visible = false
			_left_rows.append(row)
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
		slider.drag_started.connect(func() -> void: _slider_dragging = key)
		slider.drag_ended.connect(_finish_drag.bind(key))
		slider.value_changed.connect(_on_value_changed.bind(key))
		row.add_child(slider)
		_sliders[key] = slider
		var value := Label.new()
		value.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		value.custom_minimum_size.x = 48
		row.add_child(value)
		_values[key] = value

	_rtor = CheckButton.new()
	_rtor.name = "RtorToggle"
	_rtor.focus_mode = Control.FOCUS_NONE
	_rtor.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_strings.label(_rtor, "Right Turn on Red", "红灯允许右转")
	_rtor.toggled.connect(_on_rtor_toggled)
	column.add_child(_rtor)

	_mode = OptionButton.new()
	_mode.focus_mode = Control.FOCUS_NONE
	_mode.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	for mode in MODES:
		_mode.add_item(mode)
	_mode.item_selected.connect(func(index: int) -> void: _submit(_junction["timing"], MODES.keys()[index]))
	column.add_child(_mode)
	var actions := HBoxContainer.new()
	column.add_child(actions)
	_next = UiStrings.button("", func() -> void: advance_requested.emit(junction_id))
	_next.name = "NextPhaseButton"
	_next.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_strings.label(_next, "Next Phase", "切换相位")
	_next.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	actions.add_child(_next)
	var reset := UiStrings.button("", _reset)
	reset.name = "ResetButton"
	reset.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_strings.label(reset, "Reset", "恢复默认")
	actions.add_child(reset)
	refresh_language()


func dismiss() -> void:
	junction_id = -1
	_slider_dragging = ""
	dismiss_animated()


func refresh_language() -> void:
	set_language(_strings.language)
	var scheme_index := 0
	for titles in PHASING_SCHEMES.values():
		_phasing.set_item_text(scheme_index, _strings.text(titles[0], titles[1]))
		scheme_index += 1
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
	var timing: Dictionary = junction.get("timing", {})
	var scheme := String(timing.get("phasing_scheme", junction.get("phasing_scheme", "TwoPhase")))
	var scheme_idx := PHASING_SCHEMES.keys().find(scheme)
	if scheme_idx >= 0:
		_phasing.select(scheme_idx)
	var show_left := scheme == "ProtectedLeft"
	var layout_changed := false
	for row in _left_rows:
		if row.visible != show_left:
			row.visible = show_left
			layout_changed = true
	if layout_changed:
		reset_size()
	_rtor.set_pressed_no_signal(bool(timing.get("right_turn_on_red", true)))
	var mode := String(junction.get("override_mode", "Auto"))
	var mode_idx := MODES.keys().find(mode)
	if mode_idx >= 0:
		_mode.select(mode_idx)
	_next.disabled = mode == "HoldAllRed" or String(junction.get("phase", "")) not in GREEN_PHASES
	for key in FIELDS:
		if _slider_dragging == key:
			continue
		var fallback := 8.0 if key in ["ns_left_green_s", "ew_left_green_s"] else 0.0
		var value := float(timing.get(key, fallback))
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
	var anim: Variant = card.get("_anim_offset")
	var anim_offset: Vector2 = anim if anim is Vector2 else Vector2.ZERO
	card.position = p.clamp(Vector2.ONE * MARGIN, (view_size - dimensions - Vector2.ONE * MARGIN).max(Vector2.ONE * MARGIN)) + anim_offset


func _refresh_readout() -> void:
	heading.text = _strings.text("Junction %d", "路口 %d") % junction_id
	var phase: String = _junction["phase"]
	var names: Array = PHASE_NAMES.get(phase, [phase, phase])
	var remaining: Variant = _junction["remaining_s"]
	if remaining == null and _junction["override_mode"] == "HoldAllRed":
		names = ["All-Red", "全红"]
	var timer := _strings.text("Held", "已锁定") if remaining == null else "%.1f s" % float(remaining)
	_phase.text = "%s  ·  %s" % [_strings.text(names[0], names[1]), timer]
	var timing: Dictionary = _junction.get("timing", {})
	if String(timing.get("phasing_scheme", "TwoPhase")) == "ProtectedLeft":
		_queues.text = _strings.text("NS %d (L %d)    EW %d (L %d)", "南北 %d (左 %d)    东西 %d (左 %d)") % [
			_junction.get("ns_queue", 0), _junction.get("ns_left_queue", 0),
			_junction.get("ew_queue", 0), _junction.get("ew_left_queue", 0),
		]
	else:
		_queues.text = _strings.text("NS Queue %d    EW Queue %d", "南北排队 %d    东西排队 %d") % [
			_junction.get("ns_queue", 0), _junction.get("ew_queue", 0),
		]


func _on_value_changed(value: float, key: String) -> void:
	_values[key].text = "%.1f" % value
	if _slider_dragging.is_empty():
		_commit_value(key, value)


func _finish_drag(changed: bool, key: String) -> void:
	if _slider_dragging != key:
		return
	_slider_dragging = ""
	if changed:
		_commit_value(key, _sliders[key].value)


func _commit_value(key: String, value: float) -> void:
	var timing: Dictionary = _junction["timing"].duplicate()
	timing[key] = value
	_submit(timing, _junction["override_mode"])


func _submit(timing: Dictionary, mode: String) -> void:
	if junction_id >= 0:
		timing_requested.emit(junction_id, timing, mode)


func _on_phasing_selected(index: int) -> void:
	var scheme: String = PHASING_SCHEMES.keys()[index]
	var show_left := scheme == "ProtectedLeft"
	for row in _left_rows:
		row.visible = show_left
	reset_size()
	var timing: Dictionary = _junction.get("timing", {}).duplicate()
	timing["phasing_scheme"] = scheme
	_submit(timing, String(_junction.get("override_mode", "Auto")))


func _on_rtor_toggled(enabled: bool) -> void:
	var timing: Dictionary = _junction.get("timing", {}).duplicate()
	timing["right_turn_on_red"] = enabled
	_submit(timing, String(_junction.get("override_mode", "Auto")))


func _reset() -> void:
	_submit({
		"ns_green_s": 14.0, "ew_green_s": 14.0,
		"ns_left_green_s": 8.0, "ew_left_green_s": 8.0,
		"yellow_s": _controller.get("yellow_s", 3.0), "all_red_s": _controller.get("all_red_s", 1.0),
		"offset_s": 0.0,
		"phasing_scheme": "TwoPhase",
		"right_turn_on_red": true,
	}, "Auto")
