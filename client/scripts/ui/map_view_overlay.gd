extends Control

signal junction_focus_requested(junction: Dictionary)
signal follow_changed(id: int)
signal driver_view_requested

const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const JunctionSignalCard := preload("res://scripts/ui/junction_signal_card.gd")
const EntityCard := preload("res://scripts/ui/map_entity_card.gd")
const BADGE_SIZES := [Vector2(16, 8), Vector2(40, 16), Vector2(108, 26)]
const LAMP_COLORS := {"Red": Color("#ef4444"), "Yellow": Color("#f6b51e"), "Green": Color("#22c55e")}

var junction_card: JunctionSignalCard
var entity_card: EntityCard
var selected_entity := -1
var follow_id := -1
var _junctions: Dictionary = {}
var _entities: Dictionary = {}
var _snapshot: Dictionary = {}
var _tier := 0
var _pointer := Vector2.INF
var _badge_style := StyleBoxFlat.new()
var _active_style := StyleBoxFlat.new()


func build(strings: UiStrings, close_icon: Texture2D) -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	for style in [_badge_style, _active_style]:
		style.set_corner_radius_all(8)
		style.set_border_width_all(1)
	theme_changed.connect(_refresh_theme)
	_refresh_theme()
	junction_card = JunctionSignalCard.new()
	add_child(junction_card)
	junction_card.build(strings, close_icon)
	junction_card.visibility_changed.connect(queue_redraw)
	entity_card = EntityCard.new()
	entity_card.z_index = 11
	add_child(entity_card)
	entity_card.build(strings, close_icon)
	entity_card.visibility_changed.connect(func() -> void:
		if not entity_card.visible:
			selected_entity = -1
			queue_redraw())
	entity_card.follow_requested.connect(func() -> void: set_follow(-1 if follow_id == selected_entity else selected_entity))
	entity_card.drive_requested.connect(func() -> void: driver_view_requested.emit())


static func semantic_tier(pixels_per_meter: float) -> int:
	if pixels_per_meter < 2.2:
		return 0
	return 1 if pixels_per_meter < 4.2 else 2


func sync_projection(snapshot: Dictionary, tier: int, project_junction: Callable, project_entity: Callable) -> void:
	_snapshot = snapshot
	_tier = tier
	_junctions.clear()
	_entities.clear()
	for junction: Dictionary in snapshot.get("junction_signals", []):
		var anchor: Vector2 = project_junction.call(junction)
		if anchor.is_finite():
			var center := anchor if tier == 0 else anchor + (Vector2(34, -24) if tier == 1 else Vector2(60, -30))
			var dimensions: Vector2 = BADGE_SIZES[tier]
			_junctions[int(junction["junction_id"])] = {
				"state": junction, "anchor": anchor, "bounds": Rect2(center - dimensions * 0.5, dimensions),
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


func pick(pointer: Vector2) -> void:
	var hit := _hit_junction(pointer)
	if hit >= 0:
		entity_card.hide()
		junction_card.junction_id = hit
		junction_card.show()
		junction_card.reset_size()
		if _tier == 0:
			junction_focus_requested.emit(_junctions[hit]["state"])
	else:
		junction_card.dismiss()
		selected_entity = _hit_entity(pointer)
		entity_card.visible = selected_entity >= 0
		entity_card.reset_size()
	_refresh_cards()
	queue_redraw()


func dismiss_cards() -> void:
	junction_card.dismiss()
	entity_card.hide()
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
		if bounds.grow(2).has_point(pointer) and d < distance:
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
				for item: Dictionary in _snapshot["junction_signals"]:
					origin = minf(origin, item[axis])
				offset = (float(junction[axis]) - origin) / float(controller["progression_speed_mps"])
			junction_card.sync_state(junction, controller, offset)
			junction_card.place_near(entry["bounds"].get_center(), size)
	if selected_entity >= 0:
		var entry: Dictionary = _entities.get(selected_entity, {})
		if entry.is_empty() or not viewport_bounds.intersects(entry["bounds"]):
			entity_card.hide()
		else:
			entity_card.sync_state(entry["state"], follow_id == selected_entity)
			var bounds: Rect2 = entry["bounds"]
			JunctionSignalCard.place_card(entity_card, bounds.get_center(), size, bounds.size.x * 0.5 + 10.0)


func _refresh_theme() -> void:
	_badge_style.bg_color = get_theme_color("card", "Movara")
	_badge_style.border_color = get_theme_color("border", "Movara")
	_active_style.bg_color = get_theme_color("accent_fill", "Movara")
	_active_style.border_color = get_theme_color("accent", "Movara")
	queue_redraw()


func _draw() -> void:
	if junction_card == null:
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
		var left: Color = LAMP_COLORS[state["north_south"]]
		var right: Color = LAMP_COLORS[state["east_west"]]
		var center := bounds.get_center()
		if _tier == 0:
			draw_circle(center - Vector2(4, 0), 3.0, left, true, -1.0, true)
			draw_circle(center + Vector2(4, 0), 3.0, right, true, -1.0, true)
			continue
		var anchor: Vector2 = entry["anchor"]
		draw_line(anchor, Vector2(bounds.position.x + 5.0, bounds.end.y - 3.0),
			Color(_active_style.border_color if active else _badge_style.border_color, 0.8), 1.0, true)
		draw_style_box(_active_style if active else _badge_style, bounds)
		if _tier == 1:
			draw_circle(center - Vector2(8, 0), 4, left, true, -1.0, true)
			draw_circle(center + Vector2(8, 0), 4, right, true, -1.0, true)
			continue
		var p := bounds.position
		draw_circle(p + Vector2(10, 13), 4, left, true, -1.0, true)
		draw_circle(p + Vector2(43, 13), 4, right, true, -1.0, true)
		draw_string(font, p + Vector2(17, 17), "NS", HORIZONTAL_ALIGNMENT_LEFT, -1, 11, ink)
		draw_string(font, p + Vector2(50, 17), "EW", HORIZONTAL_ALIGNMENT_LEFT, -1, 11, ink)
		var remaining: Variant = state["remaining_s"]
		var timer := "—" if remaining == null else "%ds" % ceili(float(remaining))
		draw_string(font, p + Vector2(71, 17), timer, HORIZONTAL_ALIGNMENT_RIGHT, 30, 12, ink)
	if _entities.has(selected_entity):
		var bounds: Rect2 = _entities[selected_entity]["bounds"]
		var outline := bounds.grow(3)
		draw_rect(outline, Color(0.0, 0.0, 0.0, 0.68), false, 4.0)
		draw_rect(outline, get_theme_color("accent", "Movara"), false, 2.0)
