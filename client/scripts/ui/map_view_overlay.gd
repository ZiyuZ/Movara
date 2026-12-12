extends Control

signal junction_focus_requested(junction: Dictionary)
signal follow_changed(id: int)
signal vehicle_chase_requested(entity_id: int)
signal driver_view_requested(entity_id: int)
signal return_to_ego_requested
signal reset_north_requested

const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const JunctionSignalCard := preload("res://scripts/ui/junction_signal_card.gd")
const LaneCard := preload("res://scripts/ui/map_lane_card.gd")
const EntityCard := preload("res://scripts/ui/map_entity_card.gd")
const LeftTurnSignals := preload("res://scripts/left_turn_signals.gd")
const TacticalView := preload("res://scripts/tactical_2d_view.gd")
const BADGE_SIZES := [Vector2(24, 12), Vector2(56, 22), Vector2(142, 34)]
const LAMP_COLORS := {"Red": Color("#ef4444"), "Yellow": Color("#f6b51e"), "Green": Color("#22c55e")}

var junction_card: JunctionSignalCard
var entity_card: EntityCard
var lane_card: LaneCard
var _view: TacticalView
var selected_entity := -1
var follow_id := -1
var map_active := true
var _return_to_ego: Button
var _strings: UiStrings
var _junctions: Dictionary = {}
var _entities: Dictionary = {}
var _contains_entity: Callable
var _snapshot: Dictionary = {}
var _tier := 0
var _pointer := Vector2.INF
var _badge_style := StyleBoxFlat.new()
var _active_style := StyleBoxFlat.new()
var _compass_button: Button
var _compass_dial: Control
var _compass_label: Label
var _compass_yaw := 0.0
var _compass_last_yaw := NAN
var _compass_last_top := NAN
var _compass_normal_style := StyleBoxFlat.new()
var _compass_hover_style := StyleBoxFlat.new()
var _compass_active_style := StyleBoxFlat.new()
var _compass_active_hover_style := StyleBoxFlat.new()


func build(strings: UiStrings, close_icon: Texture2D, view: TacticalView = null) -> void:
	_strings = strings
	z_index = 2
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	for style in [_badge_style, _active_style]:
		style.set_corner_radius_all(8)
		style.set_border_width_all(1)
	for style in [_compass_normal_style, _compass_hover_style, _compass_active_style, _compass_active_hover_style]:
		style.set_corner_radius_all(6)
		style.set_border_width_all(1)
		style.content_margin_left = 8
		style.content_margin_right = 8
		style.content_margin_top = 4
		style.content_margin_bottom = 4
	theme_changed.connect(_refresh_theme, CONNECT_DEFERRED)
	_refresh_theme()
	if view != null:
		_view = view
		lane_card = LaneCard.new()
		add_child(lane_card)
		lane_card.build(view, strings, close_icon)
		view.network_changed.connect(dismiss_cards)
	junction_card = JunctionSignalCard.new()
	add_child(junction_card)
	junction_card.build(strings, close_icon)
	junction_card.visibility_changed.connect(queue_redraw)
	junction_card.focus_requested.connect(_focus_selected_junction)
	entity_card = EntityCard.new()
	add_child(entity_card)
	entity_card.build(strings, close_icon)
	entity_card.visibility_changed.connect(func() -> void:
		if not entity_card.visible:
			selected_entity = -1
			queue_redraw())
	entity_card.close_requested.connect(func() -> void:
		selected_entity = -1
		if lane_card:
			lane_card.release_vehicle()
		queue_redraw())
	entity_card.follow_requested.connect(func() -> void: _activate_entity_follow(selected_entity, false))
	entity_card.drive_requested.connect(func() -> void: driver_view_requested.emit(selected_entity))
	_build_compass_button()
	_build_return_button()


func _build_return_button() -> void:
	var center := CenterContainer.new()
	center.mouse_filter = Control.MOUSE_FILTER_IGNORE
	add_child(center)
	center.set_anchors_and_offsets_preset(Control.PRESET_TOP_WIDE)
	center.offset_top = 14.0
	_return_to_ego = UiStrings.button("", func() -> void: return_to_ego_requested.emit(), "Home")
	_return_to_ego.custom_minimum_size = Vector2(156, 32)
	_strings.label(_return_to_ego, "Return to Ego · Home", "回到主车 · Home")
	for state in ["normal", "hover", "pressed"]:
		var style := StyleBoxFlat.new()
		style.set_corner_radius_all(16)
		style.content_margin_left = 14
		style.content_margin_right = 14
		style.set_border_width_all(1)
		_return_to_ego.add_theme_stylebox_override(state, style)
	center.add_child(_return_to_ego)
	_return_to_ego.hide()
	_refresh_theme()


func set_return_visible(enabled: bool) -> void:
	_return_to_ego.visible = enabled


func set_map_active(enabled: bool) -> void:
	map_active = enabled
	_compass_button.visible = enabled
	queue_redraw()


func _focus_selected_junction() -> void:
	var entry: Dictionary = _junctions.get(junction_card.junction_id, {})
	if not entry.is_empty():
		junction_focus_requested.emit(entry["state"])


func _build_compass_button() -> void:
	_compass_button = Button.new()
	_compass_button.name = "CompassButton"
	_compass_button.z_as_relative = false
	_compass_button.z_index = 20
	_compass_button.focus_mode = Control.FOCUS_NONE
	_compass_button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_compass_button.anchor_left = 0.0
	_compass_button.anchor_right = 0.0
	_compass_button.anchor_top = 0.0
	_compass_button.anchor_bottom = 0.0
	_compass_button.grow_horizontal = Control.GROW_DIRECTION_END
	_compass_button.grow_vertical = Control.GROW_DIRECTION_END
	_compass_button.offset_left = 14.0
	_compass_button.offset_top = 14.0
	_compass_button.offset_right = 62.0
	_compass_button.offset_bottom = 44.0
	_compass_button.custom_minimum_size = Vector2(48, 30)
	_compass_button.pressed.connect(func() -> void: reset_north_requested.emit())
	add_child(_compass_button)

	var row := HBoxContainer.new()
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.alignment = BoxContainer.ALIGNMENT_CENTER
	row.add_theme_constant_override("separation", 5)
	row.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_compass_button.add_child(row)

	_compass_dial = Control.new()
	_compass_dial.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_compass_dial.custom_minimum_size = Vector2(18, 18)
	_compass_dial.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_compass_dial.draw.connect(_draw_compass_dial)
	row.add_child(_compass_dial)

	_compass_label = Label.new()
	_compass_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_compass_label.text = "N"
	_compass_label.add_theme_font_size_override("font_size", 12)
	row.add_child(_compass_label)
	_refresh_compass_style()


func refresh_language() -> void:
	if lane_card:
		lane_card.refresh_language()
	if junction_card != null:
		junction_card.refresh_language()
	if entity_card != null:
		entity_card.refresh_language()
	if _compass_button != null and _strings != null:
		_compass_button.tooltip_text = _strings.text("Reset North (Yaw 0°)", "点击回正北（偏航归零）")


func set_compass_state(yaw_rad: float, top_offset: float = 14.0) -> void:
	var wrapped := wrapf(yaw_rad, -PI, PI)
	if is_equal_approx(wrapped, _compass_last_yaw) and is_equal_approx(top_offset, _compass_last_top):
		return
	_compass_last_yaw = wrapped
	_compass_last_top = top_offset
	_compass_yaw = wrapped
	if _compass_button == null:
		return
	var deg := roundi(rad_to_deg(_compass_yaw))
	var deviated := absf(_compass_yaw) >= deg_to_rad(0.8) and deg != 0
	var target_w := 76.0 if deviated else 48.0
	_compass_label.text = ("N %+d°" % deg) if deviated else "N"
	_compass_button.custom_minimum_size = Vector2(target_w, 30.0)
	_compass_button.offset_left = 14.0
	_compass_button.offset_top = top_offset
	_compass_button.offset_right = 14.0 + target_w
	_compass_button.offset_bottom = top_offset + 30.0
	_compass_button.size = Vector2(target_w, 30.0)
	_refresh_compass_style()
	_compass_dial.queue_redraw()


func _refresh_compass_style() -> void:
	if _compass_button == null:
		return
	var deviated := absf(_compass_yaw) >= deg_to_rad(0.8) and roundi(rad_to_deg(_compass_yaw)) != 0
	var normal := _compass_active_style if deviated else _compass_normal_style
	var hover := _compass_active_hover_style if deviated else _compass_hover_style
	_compass_button.add_theme_stylebox_override("normal", normal)
	_compass_button.add_theme_stylebox_override("hover", hover)
	_compass_button.add_theme_stylebox_override("pressed", _compass_active_hover_style)
	if _compass_label != null:
		var ink := get_theme_color("accent", "Movara") if deviated else get_theme_color("text", "Movara")
		_compass_label.add_theme_color_override("font_color", ink)
	if _strings != null:
		_compass_button.tooltip_text = _strings.text("Reset North (Yaw 0°)", "点击回正北（偏航归零）")


func _draw_compass_dial() -> void:
	var center := _compass_dial.size * 0.5
	var r := minf(center.x, center.y) - 1.5
	var deviated := absf(_compass_yaw) >= deg_to_rad(0.8) and roundi(rad_to_deg(_compass_yaw)) != 0
	var ring := get_theme_color("accent", "Movara") if deviated else get_theme_color("muted", "Movara")
	_compass_dial.draw_arc(center, r, 0.0, TAU, 24, ring, 1.3, true)
	var north_dir := Vector2.UP.rotated(_compass_yaw)
	var side := north_dir.orthogonal()
	var tip := center + north_dir * (r - 1.5)
	var tail := center - north_dir * (r * 0.55)
	_compass_dial.draw_colored_polygon(PackedVector2Array([
		tip,
		center + side * 3.2,
		center - side * 3.2,
	]), Color("#ef4444"))
	_compass_dial.draw_colored_polygon(PackedVector2Array([
		tail,
		center - side * 2.8,
		center + side * 2.8,
	]), ring)


static func semantic_tier(pixels_per_meter: float) -> int:
	return TacticalView.RoadMapLayer.semantic_tier(pixels_per_meter)


func sync_projection(snapshot: Dictionary, tier: int, project_junction: Callable, project_entity: Callable,
		contains_entity: Callable = Callable()) -> void:
	if lane_card and _contains_entity.is_valid() and not contains_entity.is_valid():
		lane_card.clear()
	_contains_entity = contains_entity
	_snapshot = snapshot
	_tier = tier
	_junctions.clear()
	_entities.clear()
	for junction: Dictionary in snapshot.get("junction_signals", []):
		var anchor: Vector2 = project_junction.call(junction)
		if anchor.is_finite():
			var center := anchor if tier == 0 else anchor + (Vector2(42, -26) if tier == 1 else Vector2(82, -34))
			var dimensions: Vector2 = BADGE_SIZES[tier]
			var turns := LeftTurnSignals.colors(junction)
			if not turns.is_empty():
				dimensions.x += (12.0 if tier == 0 else 18.0) * turns.size()
			_junctions[int(junction["junction_id"])] = {
				"state": junction, "turns": turns, "anchor": anchor, "bounds": Rect2(center - dimensions * 0.5, dimensions),
			}
	var follow_seen := false
	for entity: Dictionary in snapshot.get("entities", []):
		if entity["kind"] not in ["EgoVehicle", "BackgroundVehicle", "Pedestrian", "Cyclist"]:
			continue
		var id := int(entity["id"])
		follow_seen = follow_seen or id == follow_id
		var bounds: Rect2 = project_entity.call(entity)
		if bounds.has_area():
			_entities[id] = {"state": entity, "bounds": bounds}
	if follow_id >= 0 and not follow_seen:
		set_follow(-1)
	_refresh_cards()
	queue_redraw()


func set_pointer(pointer: Vector2) -> void:
	_pointer = pointer
	queue_redraw()


func pick(pointer: Vector2, activate: bool = false) -> void:
	var hit := _hit_junction(pointer)
	if hit >= 0:
		if lane_card:
			lane_card.clear()
		selected_entity = -1
		entity_card.dismiss_animated()
		junction_card.junction_id = hit
		junction_card.show()
		junction_card.reset_size()
		if activate:
			_focus_selected_junction()
	else:
		junction_card.dismiss()
		selected_entity = _hit_entity(pointer)
		if selected_entity >= 0:
			if not entity_card.is_open():
				entity_card.hide()
			entity_card.show()
			entity_card.reset_size()
			if activate:
				_activate_entity_follow(selected_entity, true)
		else:
			entity_card.dismiss_animated()
			if lane_card and _contains_entity.is_valid():
				lane_card.pick(pointer)
	_refresh_cards()
	queue_redraw()


func _activate_entity_follow(id: int, is_double_click: bool) -> void:
	var entry: Dictionary = _entities.get(id, {})
	var kind := String(entry.get("state", {}).get("kind", ""))
	if not is_double_click and follow_id == id:
		set_follow(-1)
	elif kind in ["EgoVehicle", "BackgroundVehicle", "Cyclist"]:
		vehicle_chase_requested.emit(id)
	else:
		set_follow(id)


func dismiss_cards() -> void:
	if lane_card:
		lane_card.clear()
	junction_card.dismiss()
	entity_card.dismiss_animated()
	selected_entity = -1
	set_pointer(Vector2.INF)


func set_follow(id: int) -> void:
	if follow_id != id:
		follow_id = id
		follow_changed.emit(id)


func _hit_junction(pointer: Vector2) -> int:
	var hit := -1
	var distance := INF
	for id in _junctions:
		var bounds: Rect2 = _junctions[id]["bounds"]
		var d := bounds.get_center().distance_squared_to(pointer)
		if bounds.grow(4).has_point(pointer) and d < distance:
			hit = id
			distance = d
	return hit


func _hit_entity(pointer: Vector2) -> int:
	var hit := -1
	var distance := INF
	for id in _entities:
		var bounds: Rect2 = _entities[id]["bounds"]
		var d := bounds.get_center().distance_squared_to(pointer)
		if bounds.has_point(pointer) and d < distance:
			if _contains_entity.is_valid() and not _contains_entity.call(_entities[id].state, pointer):
				continue
			hit = id
			distance = d
	return hit


func _refresh_cards() -> void:
	var viewport_bounds := Rect2(Vector2.ZERO, size)
	if junction_card.junction_id >= 0:
		var entry: Dictionary = _junctions.get(junction_card.junction_id, {})
		if entry.is_empty() or not viewport_bounds.intersects(entry["bounds"]):
			junction_card.dismiss()
		else:
			var junction: Dictionary = entry["state"]
			var controller: Dictionary = _snapshot.get("signal_controller", {})
			var offset := 0.0
			if controller.get("strategy") == "GreenWave":
				var axis := "y" if controller.get("progression_axis") == "Y" else "x"
				var origin := float(junction[axis])
				for item: Dictionary in _snapshot.get("junction_signals", []):
					origin = minf(origin, item[axis])
				offset = (float(junction[axis]) - origin) / float(controller["progression_speed_mps"])
			junction_card.sync_state(junction, controller, offset)
			junction_card.place_near(entry["bounds"].get_center(), size)
	if selected_entity >= 0:
		var entry: Dictionary = _entities.get(selected_entity, {})
		if entry.is_empty() or not viewport_bounds.intersects(entry["bounds"]):
			entity_card.dismiss_animated()
			selected_entity = -1
		else:
			var lane := ""
			if lane_card and _contains_entity.is_valid():
				lane = lane_card.focus_vehicle(entry.state)
			entity_card.sync_state(entry["state"], follow_id == selected_entity, lane)
			var bounds: Rect2 = entry["bounds"]
			entity_card.place_card(bounds.get_center(), size, bounds.size.x * 0.5 + 10.0)
	if lane_card and selected_entity < 0:
		lane_card.release_vehicle()
		lane_card.place()


func _refresh_theme() -> void:
	_badge_style.bg_color = get_theme_color("card", "Movara")
	_badge_style.border_color = get_theme_color("border", "Movara")
	_active_style.bg_color = get_theme_color("accent_fill", "Movara")
	_active_style.border_color = get_theme_color("accent", "Movara")
	_compass_normal_style.bg_color = get_theme_color("card", "Movara")
	_compass_normal_style.border_color = get_theme_color("border", "Movara")
	var hover_tint := get_theme_color("hover", "Movara")
	var accent := get_theme_color("accent", "Movara")
	var accent_fill := get_theme_color("accent_fill", "Movara")
	_compass_hover_style.bg_color = hover_tint
	_compass_hover_style.border_color = get_theme_color("border", "Movara").lerp(accent, 0.45)
	_compass_active_style.bg_color = accent_fill
	_compass_active_style.border_color = accent
	_compass_active_hover_style.bg_color = accent_fill.lerp(accent, 0.14)
	_compass_active_hover_style.border_color = accent
	if _return_to_ego != null:
		for state in ["normal", "hover", "pressed"]:
			var style := _return_to_ego.get_theme_stylebox(state) as StyleBoxFlat
			style.bg_color = accent_fill if state == "normal" else accent_fill.lerp(accent, 0.18)
			style.border_color = accent
	_refresh_compass_style()
	if _compass_dial != null:
		_compass_dial.queue_redraw()
	queue_redraw()


func _draw() -> void:
	if junction_card == null or not map_active:
		return
	var hovered := _hit_junction(_pointer)
	var font := get_theme_default_font()
	var ink := get_theme_color("text", "Movara")
	for id in _junctions:
		var entry: Dictionary = _junctions[id]
		var bounds: Rect2 = entry["bounds"]
		if not Rect2(Vector2.ZERO, size).intersects(bounds):
			continue
		var active: bool = id == hovered or id == junction_card.junction_id
		var state: Dictionary = entry["state"]
		var left: Color = LAMP_COLORS.get(String(state.get("north_south", "Red")), LAMP_COLORS["Red"])
		var right: Color = LAMP_COLORS.get(String(state.get("east_west", "Red")), LAMP_COLORS["Red"])
		var base_width: float = BADGE_SIZES[_tier].x
		var center := Vector2(bounds.position.x + base_width * 0.5, bounds.get_center().y)
		var turns: Dictionary = entry["turns"]
		if _tier > 0:
			var anchor: Vector2 = entry["anchor"]
			draw_line(anchor, Vector2(bounds.position.x + 6.0, bounds.end.y - 3.0),
				Color(_active_style.border_color if active else _badge_style.border_color, 0.8), 1.2, true)
		draw_style_box(_active_style if active else _badge_style, bounds)
		var spacing := 12.0 if _tier == 0 else 18.0
		var x := bounds.position.x + base_width + spacing * 0.5
		for turn: String in turns:
			var position := Vector2(x, center.y - (5 if _tier == 2 else 0))
			TacticalView.draw_left_arrow(self, position, 3.5 if _tier == 0 else 5.0,
				LAMP_COLORS.get(turns[turn], LAMP_COLORS["Red"]))
			if _tier == 2:
				var label := {"NorthSouth": "NS", "EastWest": "EW"}.get(turn, turn.left(1)) as String
				draw_string(font, Vector2(x - spacing * 0.5, center.y + 11), label,
					HORIZONTAL_ALIGNMENT_CENTER, spacing, 9, ink)
			x += spacing
		if _tier == 0:
			draw_circle(center - Vector2(5, 0), 3.6, left, true, -1.0, true)
			draw_circle(center + Vector2(5, 0), 3.6, right, true, -1.0, true)
			continue
		if _tier == 1:
			draw_circle(center - Vector2(11, 0), 5.5, left, true, -1.0, true)
			draw_circle(center + Vector2(11, 0), 5.5, right, true, -1.0, true)
			continue
		var p := bounds.position
		draw_circle(p + Vector2(13, 17), 6.0, left, true, -1.0, true)
		draw_circle(p + Vector2(58, 17), 6.0, right, true, -1.0, true)
		draw_string(font, p + Vector2(22, 22), "NS", HORIZONTAL_ALIGNMENT_LEFT, -1, 13, ink)
		draw_string(font, p + Vector2(67, 22), "EW", HORIZONTAL_ALIGNMENT_LEFT, -1, 13, ink)
		var remaining: Variant = state["remaining_s"]
		var timer := "—" if remaining == null else "%ds" % ceili(float(remaining))
		draw_string(font, p + Vector2(96, 22), timer, HORIZONTAL_ALIGNMENT_RIGHT, 38, 14, ink)
	if _entities.has(selected_entity):
		var state: Dictionary = _entities[selected_entity].state
		if _view and _contains_entity.is_valid() and state.footprint.has("Rectangle"):
			var corners := _view.entity_outline(state)
			draw_polyline(corners, Color(0.0, 0.0, 0.0, 0.68), 4.0, true)
			draw_polyline(corners, Color.WHITE, 2.0, true)
			return
		var bounds: Rect2 = _entities[selected_entity]["bounds"]
		var outline := bounds.grow(3)
		draw_rect(outline, Color(0.0, 0.0, 0.0, 0.68), false, 4.0)
		draw_rect(outline, get_theme_color("accent", "Movara"), false, 2.0)
