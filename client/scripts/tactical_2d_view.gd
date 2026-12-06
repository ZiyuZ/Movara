extends Control
class_name Tactical2DView

signal pedestrian_clicked(entity_id: int, target_core: Vector2)

const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const JunctionSignalCard := preload("res://scripts/ui/junction_signal_card.gd")
const BADGE_SIZE := Vector2(108, 26)

const BG_COLOR := Color(0.945, 0.961, 0.976, 1.0)
const GRID_COLOR := Color(0.84, 0.88, 0.92, 0.85)
const ROAD_COLOR := Color(0.28, 0.33, 0.40, 1.0)
const SIDEWALK_COLOR := Color(0.79, 0.83, 0.88, 1.0)
const LANE_MARK_COLOR := Color(0.88, 0.91, 0.95, 0.78)
const CROSSWALK_COLOR := Color(0.97, 0.98, 0.99, 0.94)
const EGO_COLOR := Color(0.051, 0.580, 0.533, 1.0)
const NPC_COLOR := Color(0.145, 0.388, 0.922, 1.0)
const PED_WALK_COLOR := Color(0.063, 0.725, 0.506, 1.0)
const PED_WAIT_COLOR := Color(0.851, 0.467, 0.024, 1.0)
const PED_JAYWALK_COLOR := Color(0.882, 0.114, 0.282, 1.0)
const STOPPED_COLOR := Color(0.863, 0.149, 0.149, 1.0)

var map_data: Dictionary = {}
var opendrive_network: Dictionary = {}
var prev_snapshot_data: Dictionary = {}
var snapshot_data: Dictionary = {}
var interp_alpha: float = 1.0
var pixels_per_meter: float = 5.6
var camera_center_core: Vector2 = Vector2.ZERO
var _dragging: bool = false
var _last_mouse: Vector2 = Vector2.ZERO
var _prev_by_id: Dictionary = {}
var junction_card: JunctionSignalCard
var _junctions: Array = []
var _hovered_junction := -1
var _junction_badge_style := StyleBoxFlat.new()
var _highlight_badge_style := StyleBoxFlat.new()


func _ready() -> void:
	clip_contents = true
	for style in [_junction_badge_style, _highlight_badge_style]:
		style.set_corner_radius_all(7)
		style.set_border_width_all(1)
	theme_changed.connect(_update_badge_theme)
	_update_badge_theme()
	resized.connect(_refresh_junction_card)
	mouse_exited.connect(_set_hovered_junction.bind(-1))


func build_junction_card(strings: UiStrings, close_icon: Texture2D) -> void:
	junction_card = JunctionSignalCard.new()
	add_child(junction_card)
	junction_card.build(strings, close_icon)
	junction_card.visibility_changed.connect(queue_redraw)


func _update_badge_theme() -> void:
	_junction_badge_style.bg_color = get_theme_color("card", "Movara")
	_junction_badge_style.border_color = get_theme_color("border", "Movara")
	_highlight_badge_style.bg_color = get_theme_color("panel", "Movara")
	_highlight_badge_style.border_color = get_theme_color("accent", "Movara")
	queue_redraw()


func set_map_data(data: Dictionary) -> void:
	_clear_junctions()
	map_data = data
	opendrive_network = {}
	camera_center_core = Vector2.ZERO
	pixels_per_meter = 5.6
	queue_redraw()


func set_opendrive_network(net: Dictionary) -> void:
	_clear_junctions()
	opendrive_network = net
	map_data = {}
	if not net.is_empty() and net.has("bounds_min") and net.has("bounds_max"):
		var mn: Dictionary = net["bounds_min"]
		var mx: Dictionary = net["bounds_max"]
		var cx := 0.5 * (float(mn["x"]) + float(mx["x"]))
		var cy := 0.5 * (float(mn["y"]) + float(mx["y"]))
		var span_x := maxf(float(mx["x"]) - float(mn["x"]), 20.0)
		var span_y := maxf(float(mx["y"]) - float(mn["y"]), 20.0)
		camera_center_core = Vector2(cx, cy)
		var view_w := maxf(size.x, 960.0)
		var view_h := maxf(size.y, 540.0)
		pixels_per_meter = clampf(minf(view_w * 0.85 / span_x, view_h * 0.85 / span_y), 0.4, 24.0)
	queue_redraw()


func set_snapshot_data(data: Dictionary, prev_data: Dictionary = {}, alpha: float = 1.0) -> void:
	snapshot_data = data
	_junctions = data.get("junction_signals", [])
	_refresh_junction_card()
	prev_snapshot_data = prev_data
	interp_alpha = clampf(alpha, 0.0, 1.0)
	_prev_by_id.clear()
	for e in prev_snapshot_data.get("entities", []):
		_prev_by_id[int(e["id"])] = e
	queue_redraw()


func set_interp_alpha(alpha: float) -> void:
	interp_alpha = clampf(alpha, 0.0, 1.0)
	queue_redraw()


func core_to_screen(core_pos: Vector2) -> Vector2:
	var center := size * 0.5
	var rel := core_pos - camera_center_core
	return Vector2(center.x + rel.x * pixels_per_meter, center.y - rel.y * pixels_per_meter)


func screen_to_core(screen_pos: Vector2) -> Vector2:
	var center := size * 0.5
	var rel := screen_pos - center
	return Vector2(
		camera_center_core.x + rel.x / pixels_per_meter,
		camera_center_core.y - rel.y / pixels_per_meter
	)


func _gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton:
		var mb := event as InputEventMouseButton
		if (mb.button_index == MOUSE_BUTTON_WHEEL_UP or mb.button_index == MOUSE_BUTTON_WHEEL_DOWN) and mb.pressed:
			var before_core := screen_to_core(mb.position)
			var factor := 1.15 if mb.button_index == MOUSE_BUTTON_WHEEL_UP else (1.0 / 1.15)
			pixels_per_meter = clampf(pixels_per_meter * factor, 0.3, 42.0)
			var after_core := screen_to_core(mb.position)
			camera_center_core += (before_core - after_core)
			_refresh_junction_card()
			queue_redraw()
		elif mb.button_index == MOUSE_BUTTON_RIGHT:
			_dragging = mb.pressed
			_last_mouse = mb.position
		elif mb.button_index == MOUSE_BUTTON_LEFT and mb.pressed:
			var picked := _pick_junction(mb.position)
			if picked >= 0 and junction_card != null:
				junction_card.junction_id = picked
				junction_card.show()
				junction_card.reset_size()
				_refresh_junction_card()
				queue_redraw()
				accept_event()
			else:
				if junction_card != null:
					junction_card.dismiss()
				_try_pick_pedestrian(mb.position)
	elif event is InputEventMouseMotion and not _dragging:
		_set_hovered_junction(_pick_junction(event.position))
	elif event is InputEventMouseMotion and _dragging:
		var mm := event as InputEventMouseMotion
		var delta := mm.position - _last_mouse
		_last_mouse = mm.position
		camera_center_core.x -= delta.x / pixels_per_meter
		camera_center_core.y += delta.y / pixels_per_meter
		_refresh_junction_card()
		queue_redraw()


func _clear_junctions() -> void:
	_junctions = []
	_set_hovered_junction(-1)
	if junction_card != null:
		junction_card.dismiss()


func _set_hovered_junction(id: int) -> void:
	if _hovered_junction != id:
		_hovered_junction = id
		mouse_default_cursor_shape = CURSOR_POINTING_HAND if id >= 0 else CURSOR_ARROW
		queue_redraw()


func _junction_position(junction: Dictionary) -> Vector2:
	return core_to_screen(Vector2(junction["x"], junction["y"]))


func _pick_junction(pointer: Vector2) -> int:
	var nearest := -1
	var distance := INF
	for junction: Dictionary in _junctions:
		var center := _junction_position(junction)
		var d := center.distance_squared_to(pointer)
		if d < distance and Rect2(center - BADGE_SIZE * 0.5, BADGE_SIZE).has_point(pointer):
			nearest = int(junction["junction_id"])
			distance = d
	return nearest


func _refresh_junction_card() -> void:
	if junction_card == null or junction_card.junction_id < 0:
		return
	for junction: Dictionary in _junctions:
		if int(junction["junction_id"]) != junction_card.junction_id:
			continue
		var controller: Dictionary = snapshot_data.get("signal_controller", {})
		var wave_offset := 0.0
		if controller.get("strategy") == "GreenWave":
			var axis := "y" if controller.get("progression_axis") == "Y" else "x"
			var origin := float(junction[axis])
			for entry: Dictionary in _junctions:
				origin = minf(origin, entry[axis])
			wave_offset = (float(junction[axis]) - origin) / float(controller["progression_speed_mps"])
		junction_card.sync_state(junction, controller, wave_offset)
		junction_card.place_near(_junction_position(junction), size)
		return
	junction_card.dismiss()


func _draw_junction_badges() -> void:
	var font := get_theme_default_font()
	var ink := get_theme_color("text", "Movara")
	var muted := get_theme_color("muted", "Movara")
	for junction: Dictionary in _junctions:
		var id := int(junction["junction_id"])
		var p := _junction_position(junction) - BADGE_SIZE * 0.5
		var highlighted := id == _hovered_junction or (junction_card != null and id == junction_card.junction_id)
		draw_style_box(_highlight_badge_style if highlighted else _junction_badge_style, Rect2(p, BADGE_SIZE))
		draw_circle(p + Vector2(10, 13), 4, _signal_color_value(junction["north_south"]), true, -1.0, true)
		draw_circle(p + Vector2(43, 13), 4, _signal_color_value(junction["east_west"]), true, -1.0, true)
		draw_string(font, p + Vector2(17, 17), "NS", HORIZONTAL_ALIGNMENT_LEFT, -1, 11, muted)
		draw_string(font, p + Vector2(50, 17), "EW", HORIZONTAL_ALIGNMENT_LEFT, -1, 11, muted)
		var remaining: Variant = junction["remaining_s"]
		var timer := "—" if remaining == null else "%ds" % ceili(float(remaining))
		draw_string(font, p + Vector2(71, 17), timer, HORIZONTAL_ALIGNMENT_RIGHT, 30, 12, ink)


func _try_pick_pedestrian(screen_pos: Vector2) -> void:
	var click_core := screen_to_core(screen_pos)
	var entities: Array = snapshot_data.get("entities", [])
	var best_id: int = -1
	var best_dist: float = 3.0
	for e in entities:
		if e.get("kind", "") != "Pedestrian":
			continue
		var pos: Dictionary = e["pose"]["position"]
		var p := Vector2(float(pos["x"]), float(pos["y"]))
		var d := p.distance_to(click_core)
		if d < best_dist:
			best_dist = d
			best_id = int(e["id"])
	if best_id >= 0:
		pedestrian_clicked.emit(best_id, Vector2.ZERO)


func _draw() -> void:
	draw_rect(Rect2(Vector2.ZERO, size), BG_COLOR, true)
	_draw_grid()
	if not opendrive_network.is_empty():
		_draw_opendrive_network()
	elif not map_data.is_empty():
		_draw_map()
		if not snapshot_data.is_empty() and _junctions.is_empty():
			_draw_signals()
	else:
		return
	if not snapshot_data.is_empty():
		_draw_hazards()
		_draw_entities()
		_draw_junction_badges()


func _draw_opendrive_network() -> void:
	# Sidewalks
	for sw in opendrive_network.get("sidewalks", []):
		var pts := PackedVector2Array()
		for p in sw:
			pts.append(core_to_screen(Vector2(float(p["x"]), float(p["y"]))))
		if pts.size() >= 2:
			draw_polyline(pts, SIDEWALK_COLOR, maxf(2.0 * pixels_per_meter, 2.0), true)

	# Driving lanes (asphalt ribbon + centerline)
	for lane in opendrive_network.get("driving_lanes", []):
		var poly: Array = lane["polyline"]
		if poly.size() < 2:
			continue
		var pts := PackedVector2Array()
		for p in poly:
			pts.append(core_to_screen(Vector2(float(p["x"]), float(p["y"]))))
		var widths: Array = lane.get("widths", [])
		var avg_w := float(widths[0]) if not widths.is_empty() else 3.5
		draw_polyline(pts, ROAD_COLOR, maxf(avg_w * pixels_per_meter, 2.5), true)
		draw_polyline(pts, LANE_MARK_COLOR, 1.0, true)

	# Crosswalks
	for cw in opendrive_network.get("crosswalks", []):
		var c := Vector2(float(cw["center"]["x"]), float(cw["center"]["y"]))
		var hdg := float(cw["heading"])
		var hl := float(cw["length"]) * 0.5
		var hw := float(cw["width"]) * 0.5
		var fwd := Vector2(cos(hdg), sin(hdg))
		var lat := Vector2(-sin(hdg), cos(hdg))
		var corners := PackedVector2Array([
			core_to_screen(c + fwd * hl + lat * hw),
			core_to_screen(c + fwd * hl - lat * hw),
			core_to_screen(c - fwd * hl - lat * hw),
			core_to_screen(c - fwd * hl + lat * hw),
		])
		draw_colored_polygon(corners, CROSSWALK_COLOR)

	# Signals (live color synced to SignalSnapshot for dynamic signals)
	var sigs: Dictionary = snapshot_data.get("signals", {})
	var ns_col := _signal_color_value(String(sigs.get("north_south", "Red")))
	var ew_col := _signal_color_value(String(sigs.get("east_west", "Red")))
	for sig in opendrive_network.get("signals", []):
		var p := core_to_screen(Vector2(float(sig["position"]["x"]), float(sig["position"]["y"])))
		var is_dyn := bool(sig.get("dynamic", false))
		var grp = sig.get("signal_group")
		if is_dyn and not _junctions.is_empty():
			continue
		if is_dyn and grp != null:
			var col := ns_col if String(grp) == "NorthSouth" else ew_col
			draw_circle(p, 5.6, Color(0.15, 0.18, 0.24, 0.9), true, -1.0, true)
			draw_circle(p, 3.8, col, true, -1.0, true)
		else:
			draw_circle(p, 2.6, Color(0.55, 0.62, 0.70, 0.65), true, -1.0, true)


func _draw_grid() -> void:
	var step_m := 10.0
	var top_left := screen_to_core(Vector2.ZERO)
	var bottom_right := screen_to_core(size)
	var x0 := floorf(top_left.x / step_m) * step_m
	var x1 := ceilf(bottom_right.x / step_m) * step_m
	var y0 := floorf(bottom_right.y / step_m) * step_m
	var y1 := ceilf(top_left.y / step_m) * step_m
	var x := x0
	while x <= x1:
		draw_line(core_to_screen(Vector2(x, y0)), core_to_screen(Vector2(x, y1)), GRID_COLOR, 1.0, true)
		x += step_m
	var y := y0
	while y <= y1:
		draw_line(core_to_screen(Vector2(x0, y)), core_to_screen(Vector2(x1, y)), GRID_COLOR, 1.0, true)
		y += step_m


func _draw_core_rect(min_pt: Vector2, max_pt: Vector2, color: Color) -> void:
	var a := core_to_screen(Vector2(min_pt.x, max_pt.y))
	var b := core_to_screen(Vector2(max_pt.x, min_pt.y))
	draw_rect(Rect2(a, b - a), color, true)


func _draw_ring_band(radius_inner: float, radius_outer: float, color: Color, segments: int = 96) -> void:
	var center := core_to_screen(Vector2.ZERO)
	var r_in := radius_inner * pixels_per_meter
	var r_out := radius_outer * pixels_per_meter
	var mid_r := 0.5 * (r_in + r_out)
	var width := maxf(r_out - r_in, 1.0)
	draw_arc(center, mid_r, 0.0, TAU, segments, color, width, true)


func _draw_map() -> void:
	var cfg: Dictionary = map_data["config"]
	var arm_len := float(cfg["arm_length"])
	var half := float(map_data["roadway_half_width"])
	var ring_r := float(map_data.get("ring_radius", arm_len))
	var sw_w := float(cfg["sidewalk_width"])

	# Outer ring sidewalks (outer and inner curb bands)
	_draw_ring_band(ring_r - half - sw_w, ring_r + half + sw_w, SIDEWALK_COLOR, 128)
	# Center cross sidewalks
	for sw in map_data.get("sidewalks", []):
		var b: Dictionary = sw["bounds"]
		_draw_core_rect(
			Vector2(float(b["min"]["x"]), float(b["min"]["y"])),
			Vector2(float(b["max"]["x"]), float(b["max"]["y"])),
			SIDEWALK_COLOR
		)

	# Outer ring roadway + center cross roadway (forms 1 cross + 4 T-junctions)
	_draw_ring_band(ring_r - half, ring_r + half, ROAD_COLOR, 128)
	_draw_core_rect(Vector2(-half, -arm_len), Vector2(half, arm_len), ROAD_COLOR)
	_draw_core_rect(Vector2(-arm_len, -half), Vector2(arm_len, half), ROAD_COLOR)

	# Ring road dashed centerline
	var center_px := core_to_screen(Vector2.ZERO)
	var dash_count := 64
	var step_ang := TAU / float(dash_count)
	for i in range(dash_count):
		var a0 := float(i) * step_ang
		var a1 := a0 + step_ang * 0.52
		draw_arc(center_px, ring_r * pixels_per_meter, a0, a1, 4, LANE_MARK_COLOR, 1.4, true)

	# Crosswalks with zebra stripes
	for cw in map_data.get("crosswalks", []):
		var b: Dictionary = cw["bounds"]
		var mn := Vector2(float(b["min"]["x"]), float(b["min"]["y"]))
		var mx := Vector2(float(b["max"]["x"]), float(b["max"]["y"]))
		var arm: String = cw["arm"]
		var stripes := 6
		if arm == "North" or arm == "South":
			var w := (mx.x - mn.x) / float(stripes * 2 - 1)
			for i in range(stripes):
				var sx := mn.x + float(i * 2) * w
				_draw_core_rect(Vector2(sx, mn.y + 0.35), Vector2(sx + w, mx.y - 0.35), CROSSWALK_COLOR)
		else:
			var h := (mx.y - mn.y) / float(stripes * 2 - 1)
			for i in range(stripes):
				var sy := mn.y + float(i * 2) * h
				_draw_core_rect(Vector2(mn.x + 0.35, sy), Vector2(mx.x - 0.35, sy + h), CROSSWALK_COLOR)

	# Lane centerlines & stop lines
	for lane in map_data.get("lanes", []):
		var s := Vector2(float(lane["start"]["x"]), float(lane["start"]["y"]))
		var e := Vector2(float(lane["end"]["x"]), float(lane["end"]["y"]))
		draw_line(core_to_screen(s), core_to_screen(e), LANE_MARK_COLOR, 1.2, true)
		if lane.get("stop_line") != null:
			var sl := Vector2(float(lane["stop_line"]["x"]), float(lane["stop_line"]["y"]))
			var heading := float(lane["heading"])
			var lat := Vector2(-sin(heading), cos(heading)) * (float(lane["width"]) * 0.45)
			draw_line(
				core_to_screen(sl - lat),
				core_to_screen(sl + lat),
				Color(0.95, 0.95, 0.98, 0.9),
				2.4,
				true
			)


func _signal_color_value(color_name: String) -> Color:
	match color_name:
		"Green":
			return Color(0.133, 0.773, 0.369, 1.0)
		"Yellow":
			return Color(0.980, 0.800, 0.082, 1.0)
		_:
			return Color(0.937, 0.267, 0.267, 1.0)


func _draw_signals() -> void:
	var sigs: Dictionary = snapshot_data.get("signals", {})
	var ns_col := _signal_color_value(String(sigs.get("north_south", "Red")))
	var ew_col := _signal_color_value(String(sigs.get("east_west", "Red")))
	for s in map_data.get("signals", []):
		var p := core_to_screen(Vector2(float(s["position"]["x"]), float(s["position"]["y"])))
		var col := ns_col if String(s["group"]) == "NorthSouth" else ew_col
		draw_circle(p, 7.0, Color(0.08, 0.1, 0.14, 1.0), true, -1.0, true)
		draw_circle(p, 4.8, col, true, -1.0, true)


func _draw_hazards() -> void:
	for hazard in snapshot_data.get("hazards", []):
		var pose: Dictionary = hazard["pose"]
		var position: Dictionary = pose["position"]
		var pos := Vector2(float(position["x"]), float(position["y"]))
		var center := core_to_screen(pos)
		var kind: String = hazard["kind"]
		if kind == "Cone":
			draw_circle(center, 5.0, Color("#ff852d"), true, -1.0, true)
			draw_circle(center, 5.0, Color("#fff5e8"), false, 1.4, true)
			draw_string(ThemeDB.fallback_font, center + Vector2(7, -4), "C",
				HORIZONTAL_ALIGNMENT_LEFT, -1.0, 11, Color("#fff5e8"))
			continue

		var fwd := Vector2.from_angle(float(pose["yaw"]))
		var lat := fwd.orthogonal()
		var half_length := maxf(float(hazard["length"]) * 0.5, 3.5 / pixels_per_meter)
		var half_width := maxf(float(hazard["width"]) * 0.5, 2.5 / pixels_per_meter)
		var points := PackedVector2Array()
		var fill: Color
		var outline: Color
		match kind:
			"Debris", "FallenCargo":
				var front := fwd * half_length
				var side := lat * half_width
				points = PackedVector2Array([
					core_to_screen(pos + front + side), core_to_screen(pos + front - side),
					core_to_screen(pos - front - side), core_to_screen(pos - front + side),
				])
				fill = Color("#e5a43a") if kind == "Debris" else Color("#aa7851")
				outline = Color("#f7d695") if kind == "Debris" else Color("#e4c3a3")
			"Pothole":
				for index in 24:
					var angle := TAU * float(index) / 24.0
					points.append(core_to_screen(pos + fwd * (cos(angle) * half_length) + lat * (sin(angle) * half_width)))
				fill = Color("#242a33bb")
				outline = Color("#232932dd")
			_:
				continue
		draw_colored_polygon(points, fill)
		points.append(points[0])
		draw_polyline(points, outline, 1.3, true)


func _interp_pose_2d(entity: Dictionary) -> Array:
	var cur_p := Vector2(float(entity["pose"]["position"]["x"]), float(entity["pose"]["position"]["y"]))
	var cur_yaw := float(entity["pose"]["yaw"])
	var id := int(entity["id"])
	if interp_alpha >= 0.999 or not _prev_by_id.has(id):
		return [cur_p, cur_yaw]
	var prev_e: Dictionary = _prev_by_id[id]
	var prev_p := Vector2(float(prev_e["pose"]["position"]["x"]), float(prev_e["pose"]["position"]["y"]))
	var prev_yaw := float(prev_e["pose"]["yaw"])
	var pos := prev_p.lerp(cur_p, interp_alpha)
	var yaw := lerp_angle(prev_yaw, cur_yaw, interp_alpha)
	return [pos, yaw]


func _draw_entities() -> void:
	for e in snapshot_data.get("entities", []):
		var kind: String = e["kind"]
		var stopped := typeof(e["motion_status"]) == TYPE_DICTIONARY
		var interp := _interp_pose_2d(e)
		var pos: Vector2 = interp[0]
		var yaw: float = interp[1]
		var fp: Dictionary = e["footprint"]

		if fp.has("Rectangle"):
			var rect: Dictionary = fp["Rectangle"]
			var hl := float(rect["length"]) * 0.5
			var hw := float(rect["width"]) * 0.5
			var fwd := Vector2(cos(yaw), sin(yaw))
			var lat := Vector2(-sin(yaw), cos(yaw))
			var corners := PackedVector2Array([
				core_to_screen(pos + fwd * hl + lat * hw),
				core_to_screen(pos + fwd * hl - lat * hw),
				core_to_screen(pos - fwd * hl - lat * hw),
				core_to_screen(pos - fwd * hl + lat * hw),
			])
			var fill := STOPPED_COLOR if stopped else (EGO_COLOR if kind == "EgoVehicle" else NPC_COLOR)
			draw_colored_polygon(corners, fill)
			var outline := PackedVector2Array([corners[0], corners[1], corners[2], corners[3], corners[0]])
			draw_polyline(outline, Color(0.95, 0.98, 1.0, 0.88), 1.4, true)
			draw_line(
				core_to_screen(pos),
				core_to_screen(pos + fwd * (hl + 0.8)),
				Color(0.98, 0.99, 1.0, 0.95),
				2.0,
				true
			)
			# Brake light bar on rear edge
			if bool(e.get("brake_light", false)):
				draw_line(
					core_to_screen(pos - fwd * hl + lat * (hw * 0.72)),
					core_to_screen(pos - fwd * hl - lat * (hw * 0.72)),
					Color(1.0, 0.14, 0.14, 1.0),
					3.0,
					true
				)
			# Flashing left/right turn blinkers (0.9s cycle)
			var blink_on := fmod(float(Time.get_ticks_msec()) * 0.001, 0.9) < 0.45
			if blink_on:
				var amber := Color(1.0, 0.68, 0.06, 1.0)
				if bool(e.get("left_blinker", false)):
					draw_circle(core_to_screen(pos + fwd * hl + lat * hw), 3.0, amber, true, -1.0, true)
					draw_circle(core_to_screen(pos - fwd * hl + lat * hw), 3.0, amber, true, -1.0, true)
				if bool(e.get("right_blinker", false)):
					draw_circle(core_to_screen(pos + fwd * hl - lat * hw), 3.0, amber, true, -1.0, true)
					draw_circle(core_to_screen(pos - fwd * hl - lat * hw), 3.0, amber, true, -1.0, true)
		elif fp.has("Circle"):
			var r := maxf(float(fp["Circle"]["radius"]) * pixels_per_meter, 4.2)
			var col := PED_WALK_COLOR
			if stopped:
				col = STOPPED_COLOR
			else:
				var beh = e.get("pedestrian_behavior")
				if typeof(beh) == TYPE_DICTIONARY:
					if beh.has("Jaywalking"):
						col = PED_JAYWALK_COLOR
					elif beh.has("WaitingAtCrosswalk"):
						col = PED_WAIT_COLOR
			var center_px := core_to_screen(pos)
			draw_circle(center_px, r, col, true, -1.0, true)
			var fwd := Vector2(cos(yaw), sin(yaw))
			draw_line(center_px, core_to_screen(pos + fwd * 0.8), Color(1, 1, 1, 0.85), 1.4, true)
