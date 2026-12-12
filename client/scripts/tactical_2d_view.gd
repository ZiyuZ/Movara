extends Control
class_name Tactical2DView

signal pedestrian_clicked(entity_id: int, target_core: Vector2)
signal map_clicked(pointer: Vector2, activate: bool)
signal map_pointer_moved(pointer: Vector2)
signal network_changed
signal map_panned
signal map_projection_changed


const RoadMapLayer := preload("res://scripts/road_map_layer.gd")
const EGO_COLOR := Color(0.051, 0.580, 0.533, 1.0)
const CYCLIST_COLOR := Color("#7c3aed")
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
var camera_yaw: float = 0.0
const MapGesture := preload("res://scripts/map_gesture.gd")
var _gesture := MapGesture.new()
var _roads := RoadMapLayer.new()
const LaneIndex := preload("res://scripts/map_lane_index.gd")
const LevelShader := preload("res://scripts/map_level.gdshader")
var _lane_index: LaneIndex
var _level_material := ShaderMaterial.new()
var _level_focus := {}
var _highlight := {}
var _focus_a := Vector4.ZERO
var _focus_b := Vector4.ZERO
var _fade: Tween
var _route := PackedVector2Array()
var _lane_guides_visible := false
var _prev_by_id: Dictionary = {}
var _focus_tween: Tween
var _north_tween: Tween


func lane_index() -> LaneIndex:
	if _lane_index == null:
		_lane_index = LaneIndex.new()
		_lane_index.build(opendrive_network)
	return _lane_index


func _reset_lanes() -> void:
	network_changed.emit()
	if _fade:
		_fade.kill()
	material = null
	_level_focus = {}
	_focus_a = Vector4.ZERO
	_focus_b = Vector4.ZERO
	_highlight.clear()
	_route.clear()
	_lane_index = null


func vehicle_lane(entity: Dictionary) -> Dictionary:
	if opendrive_network.is_empty() or entity.kind == "Pedestrian" or not entity.pose.position.has("z"):
		return {}
	var pose := _interp_pose_2d(entity)
	var z := float(entity.pose.position.z)
	if _prev_by_id.has(int(entity.id)):
		z = lerpf(_prev_by_id[int(entity.id)].pose.position.z, z, interp_alpha)
	return lane_index().vehicle(pose[0], z, pose[1])


func show_lane(hit: Dictionary, path: Array = []) -> void:
	_route.clear()
	for id in path:
		for point in lane_index().lanes[id].polyline:
			_route.append(Vector2(point.x, point.y))
	var changed: bool = _level_focus.get("index", -1) != hit.get("index", -1)
	_level_focus = hit
	if not hit.is_empty():
		if changed:
			# On rapid reversal start from the current blend, including a half-faded layer.
			if not is_zero_approx(_focus_b.w) and absf(_focus_b.z - hit.z) < absf(_focus_a.z - hit.z):
				var swap := _focus_a
				_focus_a = _focus_b
				_focus_b = swap
			elif absf(_focus_a.z - hit.z) > LaneIndex.SAME_LEVEL_M:
				_focus_b = _focus_a
				_focus_a.w = 0.0
		_focus_a = Vector4(hit.p.x, hit.p.y, hit.z, _focus_a.w)
		_level_material.set_shader_parameter("focus_a", _focus_a)
	queue_redraw()
	if not changed:
		return
	if _fade:
		_fade.kill()
	var selected: ArrayMesh
	if not hit.is_empty():
		selected = lane_index().mesh(hit.index)
		if not _highlight.has(selected):
			_highlight[selected] = 0.0
		material = _level_material
	var from := _highlight.duplicate()
	var start_a := _focus_a.w
	var start_b := _focus_b.w
	_fade = create_tween().set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
	_fade.tween_method(func(t: float) -> void:
		for mesh in from:
			_highlight[mesh] = lerpf(from[mesh], 1.0 if mesh == selected else 0.0, t)
		_focus_a.w = lerpf(start_a, 1.0 if selected else 0.0, t)
		_focus_b.w = lerpf(start_b, 0.0, t)
		_level_material.set_shader_parameter("focus_a", _focus_a)
		_level_material.set_shader_parameter("focus_b", _focus_b)
		queue_redraw(), 0.0, 1.0, 0.16)
	_fade.tween_callback(func() -> void:
		_highlight.clear()
		if selected:
			_highlight[selected] = 1.0
		else:
			material = null
		queue_redraw())


func _draw_selection(basis: Transform2D) -> void:
	for mesh in _highlight:
		if mesh.get_surface_count() > 0:
			draw_mesh(mesh, null, basis, Color(1, 1, 1, _highlight[mesh]))
	if _route.size() > 1:
		draw_polyline(basis * _route, Color("#5df8ce"), 3.0, true)
	if _level_focus.is_empty():
		return
	var p := core_to_screen(_level_focus.p)
	var forward := basis.basis_xform(_level_focus.direction).normalized()
	var side := forward.orthogonal()
	var arrow := PackedVector2Array([p - 4 * forward - 6 * side, p + 4 * forward, p - 4 * forward + 6 * side])
	draw_polyline(arrow, Color("#174859"), 5.0, true)
	draw_polyline(arrow, Color.WHITE, 2.5, true)


var details := {}
var show_details := true


func _ready() -> void:
	_level_material.shader = LevelShader
	clip_contents = true
	mouse_exited.connect(func() -> void: map_pointer_moved.emit(Vector2.INF))
	visibility_changed.connect(func() -> void:
		if not visible:
			reset_gestures())


func _notification(what: int) -> void:
	if what == NOTIFICATION_WM_WINDOW_FOCUS_OUT:
		reset_gestures()


func reset_gestures() -> void:
	_gesture.reset()


func has_active_gesture() -> bool:
	return _gesture.active()


func focus_junction(junction: Dictionary) -> void:
	cancel_focus()
	_focus_tween = create_tween().set_parallel().set_trans(Tween.TRANS_CUBIC).set_ease(Tween.EASE_OUT)
	_focus_tween.tween_property(self, "camera_center_core", Vector2(junction["x"], junction["y"]), 0.40)
	_focus_tween.tween_property(self, "pixels_per_meter", 5.6, 0.40)
	_focus_tween.tween_method(func(_v: float) -> void:
		map_projection_changed.emit()
		queue_redraw(), 0.0, 1.0, 0.40)


func reset_north() -> void:
	if _north_tween != null:
		_north_tween.kill()
	_north_tween = create_tween().set_trans(Tween.TRANS_CUBIC).set_ease(Tween.EASE_OUT)
	_north_tween.tween_property(self, "camera_yaw", 0.0, 0.35)
	_north_tween.parallel().tween_method(func(_v: float) -> void:
		map_projection_changed.emit()
		queue_redraw(), 0.0, 1.0, 0.35)


func cancel_focus() -> void:
	if _focus_tween != null:
		_focus_tween.kill()
		_focus_tween = null
	if _north_tween != null:
		_north_tween.kill()
		_north_tween = null


func project_junction(junction: Dictionary) -> Vector2:
	return core_to_screen(Vector2(junction["x"], junction["y"]))


func project_entity(entity: Dictionary) -> Rect2:
	var pose := _interp_pose_2d(entity)
	var position_core: Vector2 = pose[0]
	var center := core_to_screen(position_core)
	var footprint: Dictionary = entity["footprint"]
	if footprint.has("Rectangle"):
		var rect: Dictionary = footprint["Rectangle"]
		var yaw: float = pose[1]
		var fwd_px := core_to_screen(position_core + Vector2(cos(yaw), sin(yaw))) - center
		var side_px := fwd_px.orthogonal()
		var half := (fwd_px.abs() * float(rect["length"]) + side_px.abs() * float(rect["width"])) * 0.5
		half = half.max(Vector2(6, 6))
		return Rect2(center - half, half * 2)
	var radius := maxf(7.0, float(footprint.get("Circle", {}).get("radius", 0.35)) * pixels_per_meter)
	return Rect2(center - Vector2.ONE * radius, Vector2.ONE * radius * 2)


# The projected AABB is only a broad-phase hit. Test the same interpolated
# orientation as the body so the road beside a diagonal vehicle stays clickable.
func contains_entity(entity: Dictionary, pointer: Vector2) -> bool:
	var footprint: Dictionary = entity.footprint
	var pose := _interp_pose_2d(entity)
	var offset := screen_to_core(pointer) - Vector2(pose[0])
	var min_radius := 6.0 / pixels_per_meter
	if footprint.has("Rectangle"):
		var rect: Dictionary = footprint.Rectangle
		var local := offset.rotated(-float(pose[1])).abs()
		return local.x <= maxf(min_radius, rect.length * 0.5) and local.y <= maxf(min_radius, rect.width * 0.5)
	return offset.length() <= maxf(7.0 / pixels_per_meter, footprint.get("Circle", {}).get("radius", 0.35))


func set_map_data(data: Dictionary) -> void:
	cancel_focus()
	_reset_lanes()
	map_data = data
	opendrive_network = {}
	_roads.build_ring(data)
	camera_center_core = Vector2.ZERO
	camera_yaw = 0.0
	pixels_per_meter = 5.6
	queue_redraw()


func set_opendrive_network(net: Dictionary) -> void:
	cancel_focus()
	_reset_lanes()
	opendrive_network = net
	_roads.build(net)
	map_data = {}
	camera_yaw = 0.0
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
		pixels_per_meter = clampf(minf(view_w * 0.85 / span_x, view_h * 0.85 / span_y), 0.08, 24.0)
	queue_redraw()


func get_map_span_m() -> float:
	if not opendrive_network.is_empty() and opendrive_network.has("bounds_min") and opendrive_network.has("bounds_max"):
		var mn: Dictionary = opendrive_network["bounds_min"]
		var mx: Dictionary = opendrive_network["bounds_max"]
		return maxf(float(mx["x"]) - float(mn["x"]), float(mx["y"]) - float(mn["y"]))
	if not map_data.is_empty():
		var cfg: Dictionary = map_data.get("config", {})
		return maxf(float(cfg.get("arm_length", 120.0)) * 2.4, 240.0)
	return 240.0


func set_lane_guides_visible(value: bool) -> void:
	_lane_guides_visible = value
	queue_redraw()


func set_snapshot_data(data: Dictionary, prev_data: Dictionary = {}, alpha: float = 1.0,
		previous_by_id: Dictionary = {}) -> void:
	snapshot_data = data
	prev_snapshot_data = prev_data
	interp_alpha = clampf(alpha, 0.0, 1.0)
	_prev_by_id = previous_by_id
	if _prev_by_id.is_empty() and not prev_data.is_empty():
		_prev_by_id = {}
		for entity in prev_data.get("entities", []):
			_prev_by_id[int(entity["id"])] = entity
	queue_redraw()


func set_interp_alpha(alpha: float) -> void:
	interp_alpha = clampf(alpha, 0.0, 1.0)
	queue_redraw()


func core_to_screen(core_pos: Vector2) -> Vector2:
	var center := size * 0.5
	var rel := core_pos - camera_center_core
	var c := cos(camera_yaw)
	var s := sin(camera_yaw)
	var rx := rel.x * c + rel.y * s
	var ry := -rel.x * s + rel.y * c
	return Vector2(center.x + rx * pixels_per_meter, center.y - ry * pixels_per_meter)


func screen_to_core(screen_pos: Vector2) -> Vector2:
	var center := size * 0.5
	var sx := (screen_pos.x - center.x) / pixels_per_meter
	var sy := -(screen_pos.y - center.y) / pixels_per_meter
	var c := cos(camera_yaw)
	var s := sin(camera_yaw)
	return Vector2(
		camera_center_core.x + sx * c - sy * s,
		camera_center_core.y + sx * s + sy * c
	)


func _gui_input(event: InputEvent) -> void:
	if event is InputEventMouseMotion:
		map_pointer_moved.emit(event.position)
	match _gesture.feed(event):
		MapGesture.Action.ZOOM:
			cancel_focus()
			var before_core := screen_to_core(event.position)
			pixels_per_meter = clampf(pixels_per_meter * pow(1.15, _gesture.zoom_steps), 0.08, 42.0)
			camera_center_core += before_core - screen_to_core(event.position)
		MapGesture.Action.ROTATE:
			cancel_focus()
			camera_yaw = wrapf(camera_yaw - _gesture.motion.x * 0.005, -PI, PI)
		MapGesture.Action.BEGIN_PAN, MapGesture.Action.PAN:
			cancel_focus()
			camera_center_core += screen_to_core(event.position - _gesture.motion) - screen_to_core(event.position)
			map_panned.emit()
		MapGesture.Action.PICK:
			if event.shift_pressed:
				_try_pick_pedestrian(event.position)
			else:
				map_clicked.emit(event.position, _gesture.double_click)
			accept_event()
			return
		_:
			if event is InputEventMouseButton:
				accept_event()
			return
	map_projection_changed.emit()
	queue_redraw()
	accept_event()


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
	draw_rect(Rect2(Vector2.ZERO, size), get_theme_color("map_bg", "Movara"), true)
	_draw_grid()
	if opendrive_network.is_empty() and map_data.is_empty():
		return
	var x_axis := Vector2.from_angle(camera_yaw) * pixels_per_meter
	var basis := Transform2D(x_axis, x_axis.orthogonal(), core_to_screen(Vector2.ZERO))
	var tier := RoadMapLayer.semantic_tier(pixels_per_meter)
	if show_details:
		preload("res://scripts/scene_preview.gd").draw_details(self, details, core_to_screen, pixels_per_meter)
	_roads.draw(self, basis, tier, _lane_guides_visible)
	_draw_selection(basis)
	if not opendrive_network.is_empty():
		if tier > 0:
			_draw_road_signals()
	elif not snapshot_data.is_empty() and snapshot_data.get("junction_signals", []).is_empty():
		_draw_signals()
	if map_data.get("ring_stop") is Dictionary and tier > 0:
		var post: Dictionary = map_data.ring_stop.position
		_draw_traffic_sign(core_to_screen(Vector2(post.x, post.y)), {"kind": "stop"})
	if not snapshot_data.is_empty():
		_draw_hazards()
		_draw_entities()


func _draw_road_signals() -> void:
	# Signals (live color synced to SignalSnapshot for dynamic signals)
	var sigs: Dictionary = snapshot_data.get("signals", {})
	var ns_col := _signal_color_value(String(sigs.get("north_south", "Red")))
	var ew_col := _signal_color_value(String(sigs.get("east_west", "Red")))
	for sig in opendrive_network.get("signals", []):
		var p := core_to_screen(Vector2(float(sig["position"]["x"]), float(sig["position"]["y"])))
		if sig.get("stop_line", false) or not Rect2(Vector2.ZERO, size).grow(16).has_point(p):
			continue
		if sig.get("sign") is Dictionary and _draw_traffic_sign(p, sig["sign"]):
			continue
		var is_dyn := bool(sig.get("dynamic", false))
		var grp = sig.get("signal_group")
		if is_dyn and not snapshot_data.get("junction_signals", []).is_empty():
			continue
		if is_dyn and grp != null:
			var col := ns_col if String(grp) == "NorthSouth" else ew_col
			draw_circle(p, 5.6, Color(0.15, 0.18, 0.24, 0.9), true, -1.0, true)
			draw_circle(p, 3.8, col, true, -1.0, true)
		else:
			draw_circle(p, 2.6, Color(0.55, 0.62, 0.70, 0.65), true, -1.0, true)


func _draw_traffic_sign(p: Vector2, sign_data: Dictionary) -> bool:
	var red := Color("#c32b32")
	match sign_data.get("kind"):
		"flashing_yellow":
			var lit := fmod(float(snapshot_data.get("sim_time", 0.0)), 1.0) < 0.5
			draw_circle(p, 6.5, Color("#262932"), true, -1.0, true)
			draw_circle(p, 4.5, Color("#ffc324") if lit else Color("#785514"), true, -1.0, true)
		"stop":
			var octagon := PackedVector2Array()
			for i in range(8):
				octagon.append(p + Vector2.from_angle((i + 0.5) * TAU / 8.0) * 15.0)
			draw_colored_polygon(octagon, red)
			octagon.append(octagon[0])
			draw_polyline(octagon, Color.WHITE, 1.5, true)
			draw_string(ThemeDB.fallback_font, p + Vector2(-14, 3), "STOP", HORIZONTAL_ALIGNMENT_CENTER, 28, 9, Color.WHITE)
		"yield":
			for r in [14.0, 8.0]:
				draw_colored_polygon(PackedVector2Array([
					p + Vector2(-0.866, -0.5) * r, p + Vector2(0.866, -0.5) * r,
					p + Vector2.DOWN * r,
				]), red if r == 14.0 else Color.WHITE)
		"speed_limit":
			draw_circle(p, 14.0, red, true, -1.0, true)
			draw_circle(p, 11.0, Color.WHITE, true, -1.0, true)
			var kmh := str(roundi(float(sign_data["mps"]) * 3.6))
			draw_string(ThemeDB.fallback_font, p + Vector2(-11, 4), kmh, HORIZONTAL_ALIGNMENT_CENTER, 22, 11, Color.BLACK)
		_:
			return false
	return true


func _draw_grid() -> void:
	var grid_color := get_theme_color("map_grid", "Movara")
	var step_m := 10.0
	while step_m * pixels_per_meter < 26.0:
		step_m *= 5.0
	var corners: Array[Vector2] = [
		screen_to_core(Vector2.ZERO),
		screen_to_core(Vector2(size.x, 0.0)),
		screen_to_core(Vector2(0.0, size.y)),
		screen_to_core(size),
	]
	var min_c: Vector2 = corners[0]
	var max_c: Vector2 = corners[0]
	for corner: Vector2 in corners:
		min_c = min_c.min(corner)
		max_c = max_c.max(corner)
	var x0 := floorf(min_c.x / step_m) * step_m
	var x1 := ceilf(max_c.x / step_m) * step_m
	var y0 := floorf(min_c.y / step_m) * step_m
	var y1 := ceilf(max_c.y / step_m) * step_m
	var x := x0
	while x <= x1:
		draw_line(core_to_screen(Vector2(x, y0)), core_to_screen(Vector2(x, y1)), grid_color, 1.0, true)
		x += step_m
	var y := y0
	while y <= y1:
		draw_line(core_to_screen(Vector2(x0, y)), core_to_screen(Vector2(x1, y)), grid_color, 1.0, true)
		y += step_m


static func draw_left_arrow(canvas: CanvasItem, center: Vector2, radius: float, color: Color) -> void:
	var tip := center - Vector2(radius, 0)
	var width := maxf(1.3, radius * 0.38)
	canvas.draw_line(tip, center + Vector2(radius, 0), color, width, true)
	canvas.draw_polyline(PackedVector2Array([
		center + Vector2(-radius * 0.15, -radius * 0.72), tip,
		center + Vector2(-radius * 0.15, radius * 0.72),
	]), color, width, true)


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


func _draw_cyclist(pos: Vector2, yaw: float, footprint: Dictionary, stopped: bool) -> void:
	var center := core_to_screen(pos)
	var direction := (core_to_screen(pos + Vector2(cos(yaw), sin(yaw))) - center).normalized()
	var length := float(footprint.get("Rectangle", {}).get("length", 1.8))
	var half := maxf(length * pixels_per_meter * 0.40, 4.0)
	var heading := direction * half
	var ink := STOPPED_COLOR if stopped else CYCLIST_COLOR
	draw_line(center - heading, center + heading, Color.WHITE, 5.0, true)
	draw_line(center - heading, center + heading, ink, 3.0, true)
	draw_circle(center - heading, 2.5, ink, true, -1.0, true)
	draw_circle(center + heading, 2.5, ink, true, -1.0, true)
	var handlebar := direction.orthogonal() * 3.0
	draw_line(center + heading * 0.62 - handlebar, center + heading * 0.62 + handlebar, ink, 2.0, true)


# Match the local deck fade, keeping vehicles on other levels visible and pickable.
static func _deck_fade(focus: Vector4, pos: Vector2, z: float) -> float:
	var distance := pos.distance_to(Vector2(focus.x, focus.y))
	return (1.0 - smoothstep(24, 65, distance)) * smoothstep(1.5, 3.0, absf(z - focus.z)) * focus.w


func entity_outline(entity: Dictionary) -> PackedVector2Array:
	var rect: Dictionary = entity.footprint.Rectangle
	var pose := _interp_pose_2d(entity)
	var center := core_to_screen(pose[0])
	var forward := Vector2.from_angle(camera_yaw - float(pose[1]))
	var along := forward * (float(rect.length) * pixels_per_meter * 0.5 + 4.0)
	var side := forward.orthogonal() * (float(rect.width) * pixels_per_meter * 0.5 + 4.0)
	return PackedVector2Array([center + along + side, center + along - side, center - along - side,
		center - along + side, center + along + side])


func _draw_entities() -> void:
	for e in snapshot_data.get("entities", []):
		var kind: String = e["kind"]
		var stopped := typeof(e["motion_status"]) == TYPE_DICTIONARY
		var interp := _interp_pose_2d(e)
		var pos: Vector2 = interp[0]
		var yaw: float = interp[1]
		var fp: Dictionary = e["footprint"]

		if kind == "Cyclist":
			_draw_cyclist(pos, yaw, fp, stopped)
		elif fp.has("Rectangle"):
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
			var opacity := 1.0
			if material and e.pose.position.has("z"):
				var z := float(e.pose.position.z)
				opacity -= 0.72 * (_deck_fade(_focus_a, pos, z) + _deck_fade(_focus_b, pos, z))
			draw_colored_polygon(corners, Color(fill, opacity))
			var outline := PackedVector2Array([corners[0], corners[1], corners[2], corners[3], corners[0]])
			draw_polyline(outline, Color(0.95, 0.98, 1.0, 0.88 * opacity), 1.4, true)
			draw_line(
				core_to_screen(pos),
				core_to_screen(pos + fwd * (hl + 0.8)),
				Color(0.98, 0.99, 1.0, 0.95 * opacity),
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
