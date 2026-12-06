extends PanelContainer

signal follow_requested
signal drive_requested

const UiStrings := preload("res://scripts/ui/ui_strings.gd")

var _strings: UiStrings
var _heading: Label
var _id: Label
var _speed: Label
var _state: Label
var _follow: Button
var _drive: Button


func build(strings: UiStrings, close_icon: Texture2D) -> void:
	_strings = strings
	theme_type_variation = &"SettingsCard"
	custom_minimum_size.x = 236
	hide()
	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation", 7)
	add_child(column)
	var header := HBoxContainer.new()
	column.add_child(header)
	_heading = Label.new()
	_heading.theme_type_variation = &"AccentLabel"
	_heading.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_child(_heading)
	var close := UiStrings.button("", hide)
	close.icon = close_icon
	_strings.tooltip(close, "Close", "关闭")
	header.add_child(close)
	_id = Label.new()
	column.add_child(_id)
	_speed = Label.new()
	column.add_child(_speed)
	_state = Label.new()
	column.add_child(_state)
	column.add_child(HSeparator.new())
	_follow = UiStrings.button("", func() -> void: follow_requested.emit())
	column.add_child(_follow)
	_drive = UiStrings.button("", func() -> void: drive_requested.emit())
	_strings.label(_drive, "Driver View", "驾驶视角")
	column.add_child(_drive)


func sync_state(entity: Dictionary, following: bool) -> void:
	var kind: String = entity["kind"]
	var speed := float(entity.get("speed", 0.0))
	var id := int(entity["id"])
	var status: Variant = entity.get("motion_status")
	_id.text = _strings.text("Entity ID  %s", "实体 ID  %s") % str(id)
	if kind == "Pedestrian":
		_heading.text = _strings.text("Pedestrian", "行人")
		_speed.text = _strings.text("Speed  %.1f m/s", "速度  %.1f 米/秒") % speed
		_state.text = _pedestrian_state(entity.get("pedestrian_behavior"))
	else:
		if kind == "Cyclist":
			_heading.text = _strings.text("Cyclist", "两轮车")
		else:
			_heading.text = _strings.text("Ego Vehicle", "主车") if kind == "EgoVehicle" else _strings.text("Traffic Vehicle", "背景车")
		_speed.text = _strings.text("Speed  %.1f km/h", "速度  %.1f 公里/小时") % (speed * 3.6)
		_state.text = _strings.text("Waiting", "停等") if speed < 0.1 else _strings.text("Driving", "行驶")
	if status is Dictionary and status.has("AccidentStopped"):
		_state.text = _strings.text("Collision Lock", "碰撞锁")
	_follow.text = _strings.text("Stop Following", "停止跟随") if following else _strings.text("Follow", "跟随视角")
	_drive.visible = kind == "EgoVehicle"


func _pedestrian_state(behavior: Variant) -> String:
	if behavior is Dictionary:
		if behavior.has("WaitingAtCrosswalk"):
			return _strings.text("Waiting to Cross", "等灯")
		if behavior.has("Crossing") or behavior.has("Jaywalking"):
			return _strings.text("Crossing", "过街")
	if behavior == null:
		return _strings.text("Behavior Unavailable", "行为状态不可用")
	return _strings.text("Walking on Sidewalk", "人行道行走")
