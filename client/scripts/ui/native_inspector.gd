extends "res://scripts/ui/ui_floating_panel.gd"

signal focus_requested(id: int)

const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const STOP_REASONS := {
	"signal": ["Signal", "信号灯"], "junction_queue": ["Queue", "排队"],
	"blocked_exit": ["Blocked exit", "出口堵塞"], "departure_delay": ["Start delay", "起步等待"],
	"pedestrian": ["Pedestrian", "行人"], "conflict": ["Conflict", "通行冲突"],
	"hazard": ["Hazard", "路障"], "sign": ["Sign", "标志"],
	"lane_change": ["Lane change", "换道"], "external_ego": ["Manual ego", "手动主车"],
}

var vehicle_id := -1
var target_id := -1
var occluder_id := -1
var perception: Dictionary = {}
var _strings: UiStrings
var _cars: OptionButton
var _targets: OptionButton
var _focus: Button
var _impact: Button
var _pressure: ProgressBar
var _scroll: ScrollContainer
var _body: VBoxContainer
var _values: Dictionary[String, Label] = {}
var _pinned_target := -1
var _tick := -1
var _next_ms := 0
var _last_locked := false
var _effective_range := 0.0
var _config_tick := -1


static func eligible(entity: Dictionary) -> bool:
	return entity.kind in ["EgoVehicle", "BackgroundVehicle"] and entity.control_mode == "CoreRuleCruise"


func build(strings: UiStrings, close_icon: Texture2D) -> void:
	_strings = strings
	hide()
	configure("", null, null, close_icon, {"show_pin": false, "accent_heading": true})
	pinned = true
	custom_minimum_size.x = 344
	z_index = 8
	_strings.label(heading, "Vehicle diagnostics", "车辆诊断")
	var top := HBoxContainer.new()
	content.add_child(top)
	_cars = _picker(top)
	_cars.get_popup().popup_hide.connect(invalidate)
	_cars.item_selected.connect(func(index: int) -> void: inspect(_cars.get_item_metadata(index)))
	_focus = UiStrings.button("", func() -> void: focus_requested.emit(vehicle_id))
	_strings.label(_focus, "Focus", "聚焦")
	top.add_child(_focus)
	_scroll = ScrollContainer.new()
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	content.add_child(_scroll)
	_body = VBoxContainer.new()
	_body.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_body.add_theme_constant_override("separation", 4)
	_scroll.add_child(_body)
	_impact = UiStrings.button("", invalidate)
	_impact.toggle_mode = true
	_impact.add_theme_font_size_override("font_size", 14)
	_strings.tooltip(_impact, "Locking contact, other ID and pre-impact speed. Observations are from step start. Click to switch to or from live data.", "显示首次锁车的碰撞时刻、对方编号和碰撞前速度。观测取自该步开始时。点击切换碰撞当步与实时数据。")
	_impact.hide()
	_body.add_child(_impact)
	_pair("state", "speed")
	_metric("leader", "Leader · gap", "前车 · 净距")
	_metric("stop", "Stop point", "停车目标")
	_metric("distance", "Available / full stop", "可用距离 / 制停距离")
	_strings.tooltip(_values.distance, "Distance after safety margin / full braking from step start, including pressure build-up and excluding reaction delay.", "扣除安全余量后的距离 / 步初全力制停距离，含建压，不含反应延迟。")
	_body.add_child(HSeparator.new())
	_pair("brake", "episode")
	_values.episode.add_theme_font_size_override("font_size", 14)
	var card := PanelContainer.new()
	card.theme_type_variation = &"HintCard"
	_body.add_child(card)
	var metrics := HBoxContainer.new()
	card.add_child(metrics)
	for spec in [["required", "Required", "所需"], ["requested", "Request", "请求"], ["limit", "Limit", "上限"], ["actual", "Applied", "实际"]]:
		var column := VBoxContainer.new()
		column.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		metrics.add_child(column)
		var title := Label.new()
		title.theme_type_variation = &"MutedLabel"
		title.add_theme_font_size_override("font_size", 14)
		title.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		_strings.label(title, spec[1], spec[2])
		column.add_child(title)
		_value(column, spec[0], HORIZONTAL_ALIGNMENT_CENTER)
	_metric("fraction", "Brake pressure", "制动压力")
	_values.fraction.size_flags_horizontal = Control.SIZE_FILL
	_values.fraction.custom_minimum_size.x = 65
	_pressure = ProgressBar.new()
	_pressure.show_percentage = false
	_pressure.max_value = 1.0
	_pressure.step = 0.001
	_pressure.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_pressure.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var row := _values.fraction.get_parent()
	row.add_child(_pressure)
	row.move_child(_pressure, 1)
	_metric("times", "Request / onset / stop", "请求 / 起效 / 停稳")
	_strings.tooltip(_values.times, "Simulation times in seconds for this braking episode.", "本段制动对应的仿真时刻，单位为秒。")
	_body.add_child(HSeparator.new())
	_pair("sight", "range")
	_strings.tooltip(_values.range, "Configured range and horizontal field of view. Fog can shorten the range. Changes take effect on the next step.", "配置的探测距离和水平视场角。雾会缩短有效距离，参数调整从下一步生效。")
	_metric("reaction", "Sampling / reaction", "采样周期 / 反应延迟")
	_metric("counts", "Visible / available", "可见 / 决策可用")
	_strings.tooltip(_values.counts_label, "Visible at step start / available for decisions. Delayed samples and remembered targets can remain available after leaving sight.", "步初几何可见数 / 决策可用数。可用观测包括延迟到达的采样和短时记忆，目标离开视野后仍可能参与决策。")
	_metric("sample", "Decision sample", "决策采样时刻")
	_targets = _picker(_body)
	_targets.get_popup().popup_hide.connect(invalidate)
	_targets.add_theme_font_size_override("font_size", 14)
	_strings.tooltip(_targets, "Auto selects the collision partner, braking target or leader. Select an ID to track its visibility.", "自动选择碰撞对象、制动目标或前车。选择其他编号可跟踪其可见性。")
	_targets.item_selected.connect(func(index: int) -> void:
		_pinned_target = _targets.get_item_metadata(index)
		invalidate())
	_metric("detected", "First seen / sampled", "首次可见 / 采样")
	_values.brake.theme_type_variation = &"AccentLabel"
	_values.sight.theme_type_variation = &"AccentLabel"
	_strings.label(_values.brake, "Deceleration · m/s²", "减速度 · m/s²")
	_body.minimum_size_changed.connect(_fit)
	get_parent().resized.connect(_fit)
	refresh_language()


func _picker(parent: Control) -> OptionButton:
	var picker := OptionButton.new()
	picker.fit_to_longest_item = false
	picker.clip_text = true
	picker.focus_mode = Control.FOCUS_NONE
	picker.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	picker.get_popup().max_size.y = 320
	parent.add_child(picker)
	return picker


func _value(parent: Control, key: String, alignment: HorizontalAlignment) -> Label:
	var label := Label.new()
	label.horizontal_alignment = alignment
	label.mouse_filter = Control.MOUSE_FILTER_PASS
	parent.add_child(label)
	_values[key] = label
	return label


func _pair(left: String, right: String) -> void:
	var row := HBoxContainer.new()
	_body.add_child(row)
	_value(row, left, HORIZONTAL_ALIGNMENT_LEFT)
	_value(row, right, HORIZONTAL_ALIGNMENT_RIGHT).size_flags_horizontal = Control.SIZE_EXPAND_FILL


func _metric(key: String, en: String, zh: String) -> void:
	_pair(key + "_label", key)
	var label := _values[key + "_label"]
	label.theme_type_variation = &"MutedLabel"
	label.add_theme_font_size_override("font_size", 14)
	_strings.label(label, en, zh)


func _fit() -> void:
	if not visible:
		return
	var fixed := get_combined_minimum_size().y - _scroll.get_combined_minimum_size().y
	var desired := _body.get_combined_minimum_size()
	_scroll.custom_minimum_size.x = desired.x
	_scroll.custom_minimum_size.y = clampf(get_parent().size.y - fixed - 24, 60, desired.y)
	reset_size()


func refresh_language() -> void:
	set_language(_strings.language)
	invalidate()


func configuration_changed(tick: int) -> void:
	_config_tick = tick
	invalidate()


func invalidate() -> void:
	_tick = -1
	_next_ms = 0


func inspect(id: int) -> void:
	vehicle_id = id
	_pinned_target = -1
	_last_locked = false
	_impact.button_pressed = false
	_scroll.scroll_vertical = 0
	invalidate()
	if not is_open():
		hide()
		position = Vector2(14, 70)
		show()
		_fit()


func update_data(bridge: MovaraBridge, snapshot: Dictionary, running: bool) -> void:
	if not is_open():
		return
	var tick := int(snapshot.tick)
	if tick == _tick or (running and Time.get_ticks_msec() < _next_ms):
		return
	_tick = tick
	_next_ms = Time.get_ticks_msec() + 100
	var cars := {}
	for entity: Dictionary in snapshot.entities:
		if eligible(entity):
			cars[int(entity.id)] = entity
	if vehicle_id < 0 and not cars.is_empty():
		vehicle_id = cars.keys()[0]
	if not _cars.get_popup().visible:
		var index := 0
		for id: int in cars:
			var car := _strings.text("Ego", "主车") if cars[id].kind == "EgoVehicle" else _strings.text("Vehicle", "车辆")
			_set_option(_cars, index, id, "%s  #%d" % [car, id])
			index += 1
		_cars.item_count = index
		_cars.select(cars.keys().find(vehicle_id))
	var found := cars.has(vehicle_id)
	_focus.disabled = not found
	_body.visible = found
	if not found:
		_cars.text = _strings.text("Select a vehicle", "选择车辆") if not cars.is_empty() else _strings.text("No automatic vehicles", "无自动车辆")
		perception = {}
		target_id = -1
		occluder_id = -1
		_fit()
		return
	var selected: Dictionary = cars[vehicle_id]
	var locked: bool = selected.motion_status is Dictionary and selected.motion_status.has("AccidentStopped")
	if locked != _last_locked:
		_impact.button_pressed = locked
		_pinned_target = -1
		_last_locked = locked
	var raw: String = bridge.call("get_native_inspection_json", vehicle_id, _impact.button_pressed)
	var report: Variant = JSON.parse_string(raw)
	if not report is Dictionary:
		push_error(bridge.last_error())
		hide()
		return
	_display(report, selected)
	_fit()


func _display(report: Dictionary, car: Dictionary) -> void:
	var hit: Variant = report.impact
	_impact.visible = hit != null
	var frozen := _impact.button_pressed and hit != null
	if hit != null:
		var title := _strings.text("At impact", "碰撞当步") if frozen else _strings.text("Lock event", "锁车碰撞")
		_impact.text = "%s  %.3f s   ·   #%d   ·   %.2f m/s" % [title, hit.time_s, hit.other_id, hit.speed]
	var step: Dictionary = report.step if report.step != null and report.step.native != null else {}
	var n: Dictionary = step.get("native", {})
	var state := _strings.text("Cruising", "巡航")
	if step.is_empty():
		state = _strings.text("No decision yet", "暂无决策")
	elif n.holding_stop:
		state = _strings.text("Holding", "保持停车")
	elif step.emergency_braking:
		state = _strings.text("Emergency braking", "紧急制动")
	elif n.requested_decel_mps2 > 0 or n.brake_fraction > 0:
		state = _strings.text("Braking", "制动")
	elif car.speed < 0.1 and not frozen:
		state = _strings.text("Stopped", "停驶")
	elif step.leader_id != null:
		state = _strings.text("Following", "跟车")
	if _last_locked and not frozen:
		state = _strings.text("Collision lock", "碰撞锁")
	_values.state.text = state
	_values.state.theme_type_variation = &"DangerLabel" if _last_locked or step.get("emergency_braking", false) else &"AccentLabel"
	_values.speed.text = "%.2f m/s" % (hit.speed if frozen else car.speed)
	_values.leader.text = _with_distance(_id(step.get("leader_id")), step.get("leader_gap_m"))
	var reason: Array = STOP_REASONS.get(step.get("stop_reason"), ["—", "—"])
	_values.stop.text = _with_distance(_strings.text(reason[0], reason[1]), step.get("stop_distance_m"))
	var shortfall: bool = step.get("stop_distance_m") != null and n.get("estimated_stop_distance_m") != null and n.estimated_stop_distance_m > step.stop_distance_m
	_values.distance.theme_type_variation = &"DangerLabel" if shortfall else &""
	_values.distance.text = _two(n.get("available_distance_m"), n.get("estimated_stop_distance_m"), "m")
	_values.episode.text = "" if n.get("brake_episode_id") == null else _strings.text("Episode ", "制动段 ") + _id(n.brake_episode_id)
	_values.required.text = _num(n.get("required_decel_mps2"))
	_values.requested.text = _num(n.get("requested_decel_mps2"))
	_values.limit.text = _num(n.get("physical_limit_mps2"))
	_values.actual.text = _num(n.get("applied_decel_mps2"))
	_values.required.theme_type_variation = &"DangerLabel" if n.get("required_decel_mps2") != null and n.required_decel_mps2 > n.physical_limit_mps2 else &""
	_values.actual.theme_type_variation = &"AccentLabel"
	_pressure.value = n.get("brake_fraction", 0.0)
	_values.fraction.text = "—" if n.is_empty() else "%.1f%%" % (_pressure.value * 100)
	_values.times.text = "—" if n.get("brake_episode_id") == null else "%s / %s / %s s" % [
		_num(n.first_brake_request_s), _num(n.brake_start_s), _num(n.stop_time_s)]
	if report.get("observation_paused", false):
		perception = {}
		_values.sight.text = _strings.text("Observation paused", "观测已暂停")
		_values.range.text = ""
		for key in ["reaction", "sample", "counts", "detected"]:
			_values[key].text = "—"
		_observations([], null, null, null)
		_values.counts.text = "—"
		return
	perception = report.perception
	_effective_range = report.effective_range_m
	var period := _strings.text("Every step", "每步") if perception.sample_period_s == 0 else "%.0f ms" % (perception.sample_period_s * 1000)
	_values.reaction.text = "%s / %.0f ms" % [period, perception.reaction_delay_s * 1000]
	_values.sight.text = _strings.text("Next step", "下步配置") if _config_tick == _tick and not frozen else _strings.text("Perception", "感知")
	if frozen:
		_values.sight.text = _strings.text("Step start %.3f s", "步初观测 %.3f s") % hit.step_start_s
	_values.range.text = "%.0f m  ·  %.0f°" % [perception.range_m, rad_to_deg(perception.fov_rad)]
	if _effective_range < perception.range_m:
		_values.range.text = _strings.text("Fog %.0f / ", "雾中 %.0f / ") % _effective_range + _values.range.text
	_values.sample.text = "—" if n.get("observation_time_s") == null else "%.2f s" % n.observation_time_s
	_observations([] if step.is_empty() else report.observations, n.get("brake_target_id"), step.get("leader_id"), hit if frozen else null)
	if step.is_empty():
		_values.counts.text = "—"


func _observations(rows: Array, brake: Variant, leader: Variant, hit: Variant) -> void:
	var visible_count := 0
	var available := 0
	var targets := {}
	for row: Dictionary in rows:
		targets[int(row.id)] = row
		visible_count += int(row.visible)
		available += int(row.available)
	_values.counts.text = "%d / %d" % [visible_count, available]
	var auto: Variant = hit.other_id if hit != null else (brake if brake != null else leader)
	var auto_id := -1 if auto == null else int(auto)
	target_id = _pinned_target if targets.has(_pinned_target) else auto_id
	var target: Dictionary = targets.get(target_id, {})
	occluder_id = -1 if target.get("occluder_id") == null else int(target.occluder_id)
	_values.detected.text = _two(target.get("first_visible_s"), target.get("first_detected_s"), "s")
	_targets.disabled = targets.is_empty()
	if not _targets.get_popup().visible:
		_set_option(_targets, 0, -1, _strings.text("Auto", "自动") + "  ·  " + _target_text(targets.get(auto_id, {})))
		var index := 1
		for id: int in targets:
			_set_option(_targets, index, id, _target_text(targets[id]))
			index += 1
		_targets.item_count = index
		_targets.select(targets.keys().find(_pinned_target) + 1)


static func _set_option(picker: OptionButton, index: int, id: int, title: String) -> void:
	if index == picker.item_count:
		picker.add_item(title)
	elif picker.get_item_text(index) != title:
		picker.set_item_text(index, title)
	if picker.get_item_metadata(index) != id:
		picker.set_item_metadata(index, id)


func _target_text(row: Dictionary) -> String:
	if row.is_empty():
		return _strings.text("No tracked object", "未跟踪实体")
	var state := _strings.text("Visible", "可见") if row.visible else _strings.text("Out of sight", "不可见")
	if row.occluder_id != null:
		state = _strings.text("Blocked by ", "遮挡者 ") + _id(row.occluder_id)
	if row.remembered:
		state += _strings.text(" · memory", " · 记忆可用")
	elif row.available:
		state += _strings.text(" · available", " · 可用")
	return "%s  %s" % [_id(row.id), state]


static func _num(value: Variant) -> String:
	return "—" if value == null else "%.2f" % value


static func _id(value: Variant) -> String:
	return "—" if value == null else "#%d" % value


static func _two(a: Variant, b: Variant, unit: String) -> String:
	return "—" if a == null and b == null else "%s / %s %s" % [_num(a), _num(b), unit]


static func _with_distance(name: String, distance: Variant) -> String:
	return name if distance == null else "%s  ·  %.2f m" % [name, distance]


# A plan-view guide only. The core tests individual bodies in three dimensions.
func draw_map(canvas: Control, view: Tactical2DView) -> void:
	if not is_open() or perception.is_empty() or not view.is_visible_in_tree():
		return
	var points := {}
	for entity: Dictionary in view.snapshot_data.get("entities", []):
		var id := int(entity.id)
		if id in [vehicle_id, target_id, occluder_id]:
			points[id] = view.project_entity(entity).get_center()
			if id == vehicle_id and not _impact.button_pressed:
				var center: Vector2 = points[id]
				var radius := _effective_range * view.pixels_per_meter
				var angle := view.camera_yaw - float(entity.pose.yaw)
				var half := float(perception.fov_rad) * 0.5
				var tint := get_theme_color("accent", "Movara")
				if is_equal_approx(half, PI):
					canvas.draw_circle(center, radius, Color(tint, 0.06), true, -1.0, true)
				else:
					var fan := PackedVector2Array([center])
					var segments := maxi(2, ceili(64 * half / PI))
					for i in segments + 1:
						fan.append(center + Vector2.from_angle(angle - half + i * 2 * half / segments) * radius)
					canvas.draw_colored_polygon(fan, Color(tint, 0.08))
					canvas.draw_polyline(PackedVector2Array([fan[1], center, fan[-1]]), Color(tint, 0.7), 1.5, true)
				canvas.draw_arc(center, radius, angle - half, angle + half, 80, Color(tint, 0.7), 1.5, true)
	for hazard: Dictionary in view.snapshot_data.get("hazards", []):
		if int(hazard.id) in [target_id, occluder_id]:
			points[int(hazard.id)] = view.core_to_screen(Vector2(hazard.pose.position.x, hazard.pose.position.y))
	if not points.has(vehicle_id):
		return
	if points.has(target_id):
		canvas.draw_dashed_line(points[vehicle_id], points[target_id], get_theme_color("muted", "Movara"), 1.5)
	for id: int in points:
		var color := "accent" if id == vehicle_id else ("warning" if id == target_id else "danger")
		var pos: Vector2 = points[id]
		var radius := maxf(14, view.pixels_per_meter * 2.6) if id == vehicle_id else 11.0
		canvas.draw_circle(pos, radius, get_theme_color("card", "Movara"), false, 4.0, true)
		canvas.draw_circle(pos, radius, get_theme_color(color, "Movara"), false, 2.0, true)
		var origin := pos + Vector2(0, radius + 16) if id == occluder_id else pos - Vector2(0, radius + 5)
		var font := get_theme_default_font()
		var text := _id(id)
		canvas.draw_string_outline(font, origin, text, HORIZONTAL_ALIGNMENT_LEFT, -1, 13, 4, get_theme_color("card", "Movara"))
		canvas.draw_string(font, origin, text, HORIZONTAL_ALIGNMENT_LEFT, -1, 13, get_theme_color(color, "Movara"))
