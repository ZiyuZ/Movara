extends "res://scripts/ui/ui_floating_panel.gd"

signal follow_requested
signal drive_requested
signal inspect_requested(id: int)

const NativeInspector := preload("res://scripts/ui/native_inspector.gd")
var inspection_enabled := false
var driver_view_enabled := true
var _inspect: Button
var _entity_id := -1

const UiStrings := preload("res://scripts/ui/ui_strings.gd")

var _strings: UiStrings
var _id: Label
var _lane: Label
var _speed: Label
var _state: Label
var _follow: Button
var _drive: Button


func build(strings: UiStrings, close_icon: Texture2D) -> void:
	_strings = strings
	custom_minimum_size.x = 236
	z_as_relative = false
	z_index = 12
	hide()
	configure("", null, null, close_icon, {
		"show_pin": false,
		"show_separator": false,
		"accent_heading": true,
		"separation": 7,
	})
	set_language(_strings.language)
	var column := content
	_id = Label.new()
	column.add_child(_id)
	_lane = Label.new()
	_lane.hide()
	column.add_child(_lane)
	_speed = Label.new()
	column.add_child(_speed)
	_state = Label.new()
	column.add_child(_state)
	column.add_child(HSeparator.new())
	_follow = UiStrings.button("", func() -> void: follow_requested.emit())
	_follow.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	column.add_child(_follow)
	_drive = UiStrings.button("", func() -> void: drive_requested.emit())
	_drive.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	column.add_child(_drive)
	_inspect = UiStrings.button("", func() -> void: inspect_requested.emit(_entity_id))
	_strings.label(_inspect, "Vehicle diagnostics", "车辆诊断")
	column.add_child(_inspect)


func refresh_language() -> void:
	if _strings != null:
		set_language(_strings.language)


func sync_state(entity: Dictionary, following: bool, lane: String = "") -> void:
	_lane.text = lane
	_lane.visible = not lane.is_empty()
	var kind: String = entity["kind"]
	var speed := float(entity.get("speed", 0.0))
	var id := int(entity["id"])
	_entity_id = id
	_inspect.visible = inspection_enabled and NativeInspector.eligible(entity)
	var status: Variant = entity.get("motion_status")
	_id.text = _strings.text("Entity ID  %s", "实体 ID  %s") % str(id)
	if kind == "Pedestrian":
		heading.text = _strings.text("Pedestrian", "行人")
		_speed.text = _strings.text("Speed  %.1f m/s", "速度  %.1f 米/秒") % speed
		_state.text = _pedestrian_state(entity.get("pedestrian_behavior"))
	else:
		if kind == "Cyclist":
			heading.text = _strings.text("Cyclist", "两轮车")
		else:
			heading.text = _strings.text("Ego Vehicle", "主车") if kind == "EgoVehicle" else _strings.text("Traffic Vehicle", "背景车")
		_speed.text = _strings.text("Speed  %.1f km/h", "速度  %.1f 公里/小时") % (speed * 3.6)
		_state.text = _strings.text("Waiting", "停等") if speed < 0.1 else _strings.text("Driving", "行驶")
	if status is Dictionary and status.has("AccidentStopped"):
		_state.text = _strings.text("Collision Lock", "碰撞锁")
	_follow.text = _strings.text("Stop Following", "停止跟随") if following else _strings.text("Focus / Follow", "聚焦／跟随")
	_drive.visible = driver_view_enabled and kind in ["EgoVehicle", "BackgroundVehicle", "Cyclist"]
	_drive.text = _strings.text("Enter Cockpit", "进入座舱") if kind == "EgoVehicle" else _strings.text("Front View", "车前视角")


func _pedestrian_state(behavior: Variant) -> String:
	if behavior is Dictionary:
		if behavior.has("WaitingAtCrosswalk"):
			return _strings.text("Waiting to Cross", "等灯")
		if behavior.has("Crossing") or behavior.has("Jaywalking"):
			return _strings.text("Crossing", "过街")
	if behavior == null:
		return _strings.text("Behavior Unavailable", "行为状态不可用")
	return _strings.text("Walking on Sidewalk", "人行道行走")
