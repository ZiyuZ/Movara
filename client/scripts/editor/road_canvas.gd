extends Control
## Straight road draft in metres. Only completed edits leave the canvas.

signal inspected(point: Vector2)

signal detail_edited(kind: String, index: int, patch: Dictionary)
signal model_moved(index: int, target: Vector2)
signal model_selected(index: int)
signal road_drawn(a: Vector2, b: Vector2)
signal road_moved(id: int, a: Vector2, b: Vector2)
signal bend_changed(id: int, amount: float)
signal road_selected(id: int)
signal hint_changed(message: String)

enum Drag { NONE, PAN, DRAW, START, END, MODEL, BEND, MOVE, DETAIL }
const LANE := 3.5
const DEFAULT_ZOOM := 7.0
const FLIP_Y := Vector2(1, -1)
const ACCENT := Color("79e0ce")
const INK := Color("101823")
const MARK := Color("e8eff9")
const ERROR := Color("ff9eaa")

var grid := true
var _bend := 0.0
var models: Array = []
var _moving_model := -1
var roads: Array = []
var selected_id := 0
var chinese := false
var _center := Vector2.ZERO
var _zoom := DEFAULT_ZOOM
var _drag := Drag.NONE
var _press := Vector2.ZERO
var _a := Vector2.ZERO
var _b := Vector2.ZERO
var _offset := Vector2.ZERO
var _by_id := {}
var _branches := {}
var _press_road := 0
var _parent := {}
var _normal := Vector2.ZERO


var inspecting := false
var detail_tool := ""
var detail_index := -1
var details := {}
var show_details := true


func _ready() -> void:
	clip_contents = true
	focus_mode = FOCUS_CLICK
	mouse_default_cursor_shape = CURSOR_CROSS
	focus_exited.connect(cancel_drag)
	resized.connect(queue_redraw)


func set_model(items: Array, selection: int) -> void:
	cancel_drag()
	roads = items
	selected_id = selection
	_by_id.clear()
	_branches.clear()
	for road: Dictionary in roads:
		_by_id[road.id] = road
		if road.has("branch_of"):
			_branches[road.branch_of] = road
	queue_redraw()


func fit_roads() -> void:
	cancel_drag()
	if size.x <= 0 or size.y <= 0:
		if not resized.is_connected(fit_roads):
			resized.connect(fit_roads, CONNECT_ONE_SHOT)
		return
	_center = Vector2.ZERO
	_zoom = DEFAULT_ZOOM
	if not roads.is_empty() or not models.is_empty():
		var first := _point(roads[0].start) if not roads.is_empty() else _point(models[0].position)
		var bounds := Rect2(first, Vector2.ZERO)
		for item: Dictionary in models:
			bounds = bounds.expand(_point(item.position) - Vector2.ONE * 4).expand(_point(item.position) + Vector2.ONE * 4)
		for road: Dictionary in roads:
			var a := _point(road.start)
			var b := _point(road.end)
			var right := (b - a).normalized().orthogonal() * LANE
			for p: Vector2 in _path(a, b, road.get("bend", 0.0)):
				bounds = bounds.expand(p + right * road.forward).expand(p - right * road.reverse)
		_center = bounds.get_center()
		var scale_xy := (size * 0.76) / bounds.size
		_zoom = clampf(minf(scale_xy.x, scale_xy.y), 0.01, 36.0)
	queue_redraw()


func cancel_drag() -> bool:
	if _drag == Drag.NONE:
		return false
	_drag = Drag.NONE
	_moving_model = -1
	_parent = {}
	mouse_default_cursor_shape = CURSOR_CROSS
	queue_redraw()
	return true


func _point(pair: Array) -> Vector2:
	return Vector2(pair[0], pair[1])


func _screen(p: Vector2) -> Vector2:
	return size * 0.5 + (p - _center) * FLIP_Y * _zoom


func _world(p: Vector2) -> Vector2:
	return _center + (p - size * 0.5) * FLIP_Y / _zoom


func _selected() -> Dictionary:
	return _by_id.get(selected_id, {})


func _axis(road: Dictionary) -> Vector2:
	return (_point(road.end) - _point(road.start)).normalized()


func _independent(road: Dictionary) -> bool:
	return not road.is_empty() and not road.has("branch_of") and not _branches.has(road.id)


static func _midpoint(a: Vector2, b: Vector2, bend: float) -> Vector2:
	var direction := (b - a).normalized()
	return a.lerp(b, 0.5) + Vector2(-direction.y, direction.x) * bend


static func _path(a: Vector2, b: Vector2, bend: float) -> PackedVector2Array:
	var length := a.distance_to(b)
	if length < 0.001 or absf(bend) < 0.001:
		return PackedVector2Array([a, b])
	var angle := 2.0 * atan(2.0 * bend / length)
	var curvature := -8.0 * bend / (length * length + 4.0 * bend * bend)
	var start_angle := (b - a).angle() + angle
	var count := clampi(ceili(absf(angle) * 64), 12, 96)
	var points := PackedVector2Array([a])
	for i in range(1, count):
		var half := -angle * i / count
		points.append(a + Vector2.from_angle(start_angle + half) * (2.0 * sin(half) / curvature))
	points.append(b)
	return points


func _bend_handle(a: Vector2, b: Vector2, bend: float) -> Vector2:
	var p := _screen(_midpoint(a, b, bend))
	if bend == 0:
		p += (b - a).normalized().orthogonal() * FLIP_Y * (LANE * _zoom * _selected().forward + 17)
	return p


func _handle(p: Vector2, road: Dictionary) -> Drag:
	if road.is_empty():
		return Drag.NONE
	var start := p.distance_to(_screen(_point(road.start)))
	var end := p.distance_to(_screen(_point(road.end)))
	if minf(start, end) > 12.0:
		var mid := _bend_handle(_point(road.start), _point(road.end), road.get("bend", 0))
		if _independent(road) and p.distance_to(mid) <= 9:
			return Drag.BEND
		return Drag.NONE
	return Drag.START if start < end else Drag.END


func _pick(p: Vector2) -> int:
	for i in range(roads.size() - 1, -1, -1):
		var road: Dictionary = roads[i]
		var points := _path(_point(road.start), _point(road.end), road.get("bend", 0))
		for j in range(1, points.size()):
			var a := _screen(points[j - 1])
			var b := _screen(points[j])
			var axis := (b - a).normalized()
			var along := (p - a).dot(axis)
			var across := axis.cross(p - a)
			if along >= -4 and along <= a.distance_to(b) + 4:
				if across >= -road.reverse * LANE * _zoom - 4 and across <= road.forward * LANE * _zoom + 4:
					return road.id
	return 0


func _gui_input(event: InputEvent) -> void:
	if event.is_action_pressed("ui_cancel") and cancel_drag():
		accept_event()
	elif event is InputEventMouseMotion:
		match _drag:
			Drag.NONE:
				if inspecting:
					mouse_default_cursor_shape = CURSOR_CROSS
				elif not detail_tool.is_empty():
					mouse_default_cursor_shape = CURSOR_MOVE if _detail_hit(event.position) >= 0 else CURSOR_CROSS
				elif _model_hit(event.position) >= 0:
					mouse_default_cursor_shape = CURSOR_MOVE
				elif _handle(event.position, _selected()) != Drag.NONE and not _branches.has(selected_id):
					mouse_default_cursor_shape = CURSOR_MOVE
				else:
					mouse_default_cursor_shape = CURSOR_POINTING_HAND if _pick(event.position) else CURSOR_CROSS
			Drag.PAN:
				_center -= event.relative * FLIP_Y / _zoom
				queue_redraw()
			_:
				_preview(event.position)
	elif event is InputEventMouseButton:
		var p: Vector2 = event.position
		if event.button_index in [MOUSE_BUTTON_RIGHT, MOUSE_BUTTON_MIDDLE]:
			if event.pressed and _drag == Drag.NONE:
				_drag = Drag.PAN
				mouse_default_cursor_shape = CURSOR_DRAG
			elif not event.pressed and _drag == Drag.PAN:
				cancel_drag()
		elif event.button_index == MOUSE_BUTTON_LEFT:
			if event.pressed and _drag == Drag.NONE:
				_begin(p, event.shift_pressed)
			elif not event.pressed and _drag == Drag.DETAIL:
				cancel_drag()
				if detail_index < 0:
					if p.distance_to(_press) < 4.0:
						_add_detail(_world(p))
				elif p.distance_to(_press) >= 4.0:
					detail_edited.emit(detail_tool, detail_index, _translated(_world(p) - _world(_press)))
				else:
					detail_edited.emit(detail_tool, detail_index, {})
			elif not event.pressed and _drag == Drag.MODEL:
				var index := _moving_model
				cancel_drag()
				if p.distance_to(_press) < 3.0:
					model_selected.emit(index)
				else:
					model_moved.emit(index, _world(p) + _offset)
			elif not event.pressed and _drag in [Drag.START, Drag.END, Drag.DRAW, Drag.BEND, Drag.MOVE]:
				_finish(p)
		elif event.pressed and _drag == Drag.NONE and event.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
			var anchor := _world(p)
			_zoom = clampf(_zoom * (1.25 if event.button_index == MOUSE_BUTTON_WHEEL_UP else 0.8), 0.01, 36.0)
			_center += anchor - _world(p)
			queue_redraw()


func _model_hit(p: Vector2) -> int:
	for i in range(models.size() - 1, -1, -1):
		if p.distance_squared_to(_screen(_point(models[i].position))) <= 81.0:
			return i
	return -1


func _begin(p: Vector2, move := false) -> void:
	grab_focus()
	_press = p
	if inspecting:
		inspected.emit(p)
		return
	if not detail_tool.is_empty():
		detail_index = _detail_hit(p)
		_drag = Drag.DETAIL
		_b = Vector2.ZERO
		queue_redraw()
		return
	_moving_model = _model_hit(p)
	if _moving_model >= 0:
		_drag = Drag.MODEL
		_b = _point(models[_moving_model].position)
		_offset = _b - _world(p)
		return
	var road := _selected()
	if move and _independent(road) and _pick(p) == selected_id:
		_drag = Drag.MOVE
		_offset = Vector2.ZERO
		_preview(p)
		return
	_drag = _handle(p, road)
	if _drag != Drag.NONE:
		if _branches.has(selected_id):
			cancel_drag()
			hint_changed.emit("请先删除支路，再调整主路端点。" if chinese else "Remove the branch before moving a main road endpoint.")
			return
		_a = _point(road.start)
		_b = _point(road.end)
		if _drag == Drag.BEND:
			_bend = road.get("bend", 0)
			_offset = _midpoint(_a, _b, _bend) - _world(p)
			return
		if road.has("branch_of"):
			_parent = _by_id[road.branch_of]
			_normal = _axis(_parent).orthogonal()
			if (_b - _a).dot(_normal) < 0:
				_normal = -_normal
		_offset = (_a if _drag == Drag.START else _b) - _world(p)
		return
	_press_road = _pick(p)
	_drag = Drag.DRAW
	_offset = Vector2.ZERO
	_a = _world(p)
	_b = _a


func _preview(p: Vector2) -> void:
	var target := _world(p) + _offset
	if _drag == Drag.DETAIL:
		_b = _world(p) - _world(_press)
	elif _drag == Drag.MOVE:
		var delta := _world(p) - _world(_press)
		_a = _point(_selected().start) + delta
		_b = _point(_selected().end) + delta
	elif _drag == Drag.BEND:
		var limit := _a.distance_to(_b) * 0.35
		_bend = clampf((_b - _a).normalized().cross(target - _a), -limit, limit)
		if absf(_bend) * _zoom < 6:
			_bend = 0
	elif _drag == Drag.DRAW:
		_a = _world(_press)
		_b = target
		_snap_road(target)
	elif _parent.is_empty():
		# Restore both endpoints when leaving a snap target mid-gesture.
		var road := _selected()
		_a = target if _drag == Drag.START else _point(road.start)
		_b = target if _drag == Drag.END else _point(road.end)
		if _ground_line(road) and not _slide_junction(road, target):
			_snap_road(target)
	elif _drag == Drag.START:
		var road := _selected()
		var shift := (target - _point(road.start)).project(_axis(_parent))
		_a = _point(road.start) + shift
		_b = _point(road.end) + shift
	else:
		_b = _a + _normal * maxf(0, (target - _a).dot(_normal))
	queue_redraw()


func _ground_line(road: Dictionary) -> bool:
	return not road.is_empty() and road.get("bend", 0) == 0 and road.get("elevation", 0) == 0


func _snap_distance(road: Dictionary) -> float:
	return maxf(10.0 / _zoom, LANE * maxi(road.forward, road.reverse) + 0.5)


func _slide_junction(road: Dictionary, target: Vector2) -> bool:
	var start := _point(road.start)
	var end := _point(road.end)
	var origin := start if _drag == Drag.START else end
	for main: Dictionary in roads:
		if road == main or not _ground_line(main) or absf(_axis(main).dot(_axis(road))) > 0.00001:
			continue
		var p := _point(main.start)
		var q := _point(main.end)
		if Geometry2D.get_closest_point_to_segment(origin, p, q).distance_to(origin) > 0.02:
			continue
		var hit := Geometry2D.get_closest_point_to_segment(target, p, q)
		if hit.distance_to(target) <= _snap_distance(main):
			_a = start + (hit - origin)
			_b = end + (hit - origin)
			return true
	return false


func _cross_direction(anchor: Vector2, delta: Vector2, drawing: bool) -> Vector2:
	var direction := Vector2.ZERO
	# Prefer a crossed road's normal to world axes on rotated blocks.
	var best := 0.3
	var heading := delta.normalized()
	for road: Dictionary in roads:
		if not _ground_line(road) or (not drawing and road.id == selected_id):
			continue
		var axis := _axis(road)
		var error := absf(heading.dot(axis))
		if error >= best:
			continue
		var start := _point(road.start)
		var end := _point(road.end)
		var foot := start + (anchor - start).project(axis)
		var length := (foot - anchor).dot(axis.orthogonal())
		var reach := delta.dot(axis.orthogonal())
		if (foot - start).dot(foot - end) >= 0 or length * reach <= 0:
			continue
		if absf(length) <= absf(reach) + _snap_distance(road):
			direction = axis.orthogonal()
			best = error
	if direction == Vector2.ZERO:
		if absf(delta.x) <= absf(delta.y) * 0.3:
			direction = Vector2.UP
		elif absf(delta.y) <= absf(delta.x) * 0.3:
			direction = Vector2.RIGHT
	return direction


# Connect the moving endpoint to the road axis, never to a pavement edge.
# Both orientations remain editable source lines. Rust decides their topology.
func _snap_road(target: Vector2) -> void:
	var drawing := _drag == Drag.DRAW
	var anchor := _b if _drag == Drag.START else _a
	var source: Dictionary = _by_id.get(_press_road, {}) if drawing else {}
	var delta := target - anchor
	var direction := Vector2.ZERO
	if _ground_line(source):
		var axis := _axis(source)
		anchor = Geometry2D.get_closest_point_to_segment(anchor, _point(source.start), _point(source.end))
		if anchor.distance_to(_point(source.end)) * _zoom < 12 and delta.normalized().dot(axis) > 0.95:
			anchor = _point(source.end)
			direction = axis
		else:
			direction = axis.orthogonal()
	else:
		direction = _cross_direction(anchor, delta, drawing)
	if direction != Vector2.ZERO:
		target = anchor + (target - anchor).project(direction)
	var nearest := INF
	var snapped := target
	for road: Dictionary in roads:
		if not _ground_line(road) or road == source or (not drawing and road.id == selected_id):
			continue
		var axis := _axis(road)
		var start := _point(road.start)
		var end := _point(road.end)
		var along := (anchor - start).dot(axis)
		var hit := start + axis * along
		var size_m := start.distance_to(end)
		if (target - anchor).normalized().dot(axis) > 0.999 and start.distance_to(target) * _zoom < 12:
			if absf(axis.cross(anchor - start)) < 0.001:
				hit = start
			else:
				continue
		elif along <= 0 or along >= size_m:
			continue
		var distance := hit.distance_to(target)
		var limit := _snap_distance(road)
		if distance < nearest and distance < limit and anchor.distance_to(hit) >= 10:
			nearest = distance
			snapped = hit
	if _drag == Drag.START:
		_a = snapped
	else:
		_a = anchor
		_b = snapped


func _clearance(road: Dictionary) -> float:
	return 16 + LANE * maxi(road.forward, road.reverse)


func _branch_spec() -> Dictionary:
	return _selected() if _drag in [Drag.START, Drag.END] else {"forward": 1, "reverse": 1}


func _problem(a: Vector2, b: Vector2, main: Dictionary, branch: Dictionary) -> String:
	if not main.is_empty():
		var along := (a - _point(main.start)).dot(_axis(main))
		var remaining := (_point(main.end) - a).dot(_axis(main))
		var minimum := _clearance(branch)
		if minf(along, remaining) < minimum:
			return ("交点距主路两端均需至少 %.1f 米。" if chinese else "Keep the junction at least %.1f m from both ends.") % minimum
		if a.distance_to(b) < _clearance(main):
			return ("支路长度需至少 %.1f 米。" if chinese else "Extend the branch to at least %.1f m.") % _clearance(main)
	if a.distance_to(b) < 10 or a.distance_to(b) > 5000:
		return "道路长度需在 10 到 5,000 米之间。" if chinese else "Road length must be between 10 and 5,000 m."
	return ""


func _finish(p: Vector2) -> void:
	_preview(p)
	var gesture := _drag
	var problem := _problem(_a, _b, _parent, _branch_spec())
	cancel_drag()
	if p.distance_to(_press) < 3.0:
		if gesture == Drag.DRAW:
			road_selected.emit(_press_road)
	elif not problem.is_empty():
		hint_changed.emit(problem)
	elif gesture == Drag.BEND:
		bend_changed.emit(selected_id, _bend)
	elif gesture == Drag.DRAW:
		road_drawn.emit(_a, _b)
	else:
		road_moved.emit(selected_id, _a, _b)


func _draw() -> void:
	draw_rect(Rect2(Vector2.ZERO, size), INK)
	# Keep major grid lines and the scale bar on 1, 2, 5 × 10^n metres.
	var metres := 10.0
	while metres * _zoom < 80:
		metres *= 10
	if metres * _zoom >= 400:
		metres /= 5
	elif metres * _zoom >= 160:
		metres /= 2
	var step := metres / 5
	var origin := _screen(Vector2.ZERO)
	_grid(origin.x, step * _zoom, size.x, Vector2.RIGHT, Vector2.DOWN * size.y)
	_grid(origin.y, step * _zoom, size.y, Vector2.DOWN, Vector2.RIGHT * size.x)
	if show_details:
		preload("res://scripts/scene_preview.gd").draw_details(self, details, _screen, _zoom)
	_draw_roads()
	_draw_detail_selection()
	for i in models.size():
		var model: Dictionary = models[i]
		var point := _screen(_b if i == _moving_model else _point(model.position))
		draw_circle(point, 6, Color("#f3bf6f"))
		draw_line(point, point + Vector2.RIGHT.rotated(-deg_to_rad(model.yaw)) * 15, INK, 2)
		draw_string(get_theme_default_font(), point + Vector2(8, -8), "M%d" % model.id, HORIZONTAL_ALIGNMENT_LEFT, -1, 12, MARK)
	var left := Vector2(22, size.y - 22)
	var right := left + Vector2.RIGHT * metres * _zoom
	draw_polyline([left + Vector2.UP * 6, left, right, right + Vector2.UP * 6], MARK, 1.5)
	draw_string(get_theme_default_font(), left + Vector2.UP * 12, "%d m" % metres, HORIZONTAL_ALIGNMENT_LEFT, -1, 13, MARK)


func _grid(origin: float, spacing: float, span: float, axis: Vector2, extent: Vector2) -> void:
	for i in range(ceili(-origin / spacing), ceili((span - origin) / spacing)):
		var p := axis * floorf(origin + i * spacing)
		var color := Color("233142") if i % 5 == 0 else Color("192533")
		draw_line(p, p + extent, Color("314458") if i == 0 else color)


func _draw_roads() -> void:
	var creating := _drag == Drag.DRAW
	var moving := _drag in [Drag.START, Drag.END, Drag.BEND, Drag.MOVE]
	var active := _branch_spec() if creating else _selected()
	var problem := _problem(_a, _b, _parent, active) if creating or moving else ""
	var color := ACCENT if problem.is_empty() else ERROR
	for road: Dictionary in roads:
		if (road.id != selected_id or creating) and road.get("elevation", 0) == 0:
			_draw_segment(road, _point(road.start), _point(road.end), Color.TRANSPARENT)
	var a := _a
	var b := _b
	if not active.is_empty():
		if not creating and not moving:
			a = _point(active.start)
			b = _point(active.end)
		if active.get("elevation", 0) == 0:
			_draw_segment(active, a, b, color)
	elif roads.is_empty():
		_label(size * 0.5, "拖动画出道路" if chinese else "Drag to draw a road", MARK)
	if grid or creating or moving:
		_draw_crossings(active, a, b, creating)
	for deck: Dictionary in roads:
		if deck.get("elevation", 0) > 0:
			if deck.id == selected_id and not creating:
				_draw_segment(deck, a, b, color)
			else:
				_draw_segment(deck, _point(deck.start), _point(deck.end), Color.TRANSPARENT)
	for id: int in _branches:
		var branch: Dictionary = _branches[id]
		if moving and branch.id == selected_id:
			continue
		var error := _problem(_point(branch.start), _point(branch.end), _by_id[id], branch)
		if not error.is_empty():
			var center := _screen(_point(branch.start))
			draw_circle(center, 15, ERROR, false, 3, true)
			if not creating and not moving and selected_id in [id, branch.id]:
				_label(Vector2(size.x * 0.5, 28), error, ERROR)
			continue
		_draw_junction(_by_id[id], branch, _point(branch.start), _point(branch.end))
	if not _parent.is_empty():
		if problem.is_empty():
			_draw_junction(_parent, active, a, b)
		var axis := _axis(_parent)
		var sign_side := 1 if axis.cross(b - a) >= 0 else -1
		var width: int = _parent.forward if sign_side > 0 else _parent.reverse
		var offset := axis.orthogonal() * sign_side * FLIP_Y * (width * LANE * _zoom + 21)
		for bound: Vector2 in [_point(_parent.start), _point(_parent.end)]:
			var distance := bound.distance_to(a)
			_label(_screen(a.lerp(bound, 0.5)) + offset, "%.1f m" % distance, ERROR if distance < _clearance(active) else MARK)
		if not problem.is_empty():
			_label(Vector2(size.x * 0.5, 28), problem, ERROR)
	if active.is_empty():
		return
	for p: Vector2 in [_screen(a), _screen(b)]:
		if not creating and _branches.has(selected_id):
			draw_rect(Rect2(p - Vector2(4, 4), Vector2(8, 8)), MARK)
		else:
			draw_circle(p, 8, INK, true, -1, true)
			draw_circle(p, 6, color, false, 3, true)
	var right := (b - a).normalized().orthogonal() * FLIP_Y
	var bend: float = _bend if _drag == Drag.BEND else active.get("bend", 0)
	var middle := _screen(_midpoint(a, b, bend))
	if not creating and _independent(active):
		var handle := _bend_handle(a, b, bend)
		if handle != middle:
			draw_line(middle, handle, Color("#ffc572"), 1.5)
		draw_rect(Rect2(handle - Vector2.ONE * 6, Vector2.ONE * 12), INK)
		draw_rect(Rect2(handle - Vector2.ONE * 5, Vector2.ONE * 10), Color("#ffc572"), false, 2)
	var label_pos: Vector2 = middle - right * (LANE * _zoom * active.reverse + 24)
	var text := "%.1f m" % a.distance_to(b)
	if bend != 0.0:
		text += "   ↷ %+.1f m" % bend
	if active.get("elevation", 0) > 0:
		text += "   ↑ %.1f m" % active.elevation
		if active.get("ramp_length", 0) > 0:
			text += "   ↗ %.1f m × 2" % active.ramp_length
	_label(label_pos, text, color)


func _draw_endpoint(main: Dictionary, arm: Dictionary, hit: Vector2) -> bool:
	var a := _point(arm.start)
	var b := _point(arm.end)
	if minf(hit.distance_to(a), hit.distance_to(b)) > 0.02:
		return false
	if absf(_axis(main).dot(_axis(arm))) > 0.00001:
		return false
	var reversed := hit.distance_to(b) < hit.distance_to(a)
	var branch := arm.merged({"forward": arm.reverse, "reverse": arm.forward}, true) if reversed else arm
	var tip := a if reversed else b
	if _problem(hit, tip, main, branch).is_empty():
		_draw_junction(main, branch, hit, tip)
	else:
		draw_circle(_screen(hit), 10, ERROR, false, 2, true)
	return true


func _draw_crossings(active: Dictionary, a: Vector2, b: Vector2, creating: bool) -> void:
	var draft := roads.duplicate()
	if not active.is_empty():
		if not creating:
			draft.erase(active)
		draft.append(active.merged({"start": [a.x, a.y], "end": [b.x, b.y],
			"bend": _bend if _drag == Drag.BEND else active.get("bend", 0)}, true))
	var ground := draft.filter(func(road: Dictionary) -> bool:
		return road.get("elevation", 0) == 0 and road.get("bend", 0) == 0)
	for i in ground.size():
		var x: Dictionary = ground[i]
		for j in i:
			var y: Dictionary = ground[j]
			var hit: Variant = Geometry2D.segment_intersects_segment(_point(x.start), _point(x.end), _point(y.start), _point(y.end))
			if hit == null:
				continue
			if x.has("branch_of") and x.branch_of == y.get("id") or y.has("branch_of") and y.branch_of == x.get("id"):
				continue
			if _draw_endpoint(x, y, hit) or _draw_endpoint(y, x, hit):
				continue
			var center := _screen(hit)
			if absf(_axis(x).dot(_axis(y))) > 0.00001:
				draw_circle(center, 10, ERROR, false, 2, true)
				continue
			for road: Dictionary in [x, y]:
				var cross: Dictionary = y if road == x else x
				var cut := (_clearance(cross) - 9.0) * _zoom
				var along := _axis(road) * FLIP_Y
				var right := Vector2(-along.y, along.x)
				var lane := LANE * _zoom
				var shift: Vector2 = right * (road.forward - road.reverse) * lane * 0.5
				draw_line(center + shift - along * cut, center + shift + along * cut,
					Color("#374b5d"), maxf(1, (road.forward + road.reverse) * lane), true)
				for sign_side in [-1, 1]:
					var start: Vector2 = center - along * cut * sign_side
					var stop: Vector2 = start + right * sign_side * lane * (road.forward if sign_side > 0 else road.reverse)
					draw_line(start, stop, MARK, maxf(1.0, _zoom * 0.45), true)
					var light: Vector2 = stop + right * sign_side * maxf(3, _zoom)
					draw_circle(light, 4, INK, true, -1, true)
					draw_circle(light, 2.6, Color("#f5b64a"), true, -1, true)


				for rule: Dictionary in road.get("turns", []):
					if rule.cross != cross.get("id", 0):
						continue
					var direction := 1 if rule.lane < 0 else -1
					var entry := center + (right * (absi(rule.lane) - 0.5) * lane - along * cut) * direction
					_draw_permission(entry, along * direction, right * direction, lane, rule.allowed)


func _draw_permission(stop: Vector2, heading: Vector2, right: Vector2, width: float, allowed: Array, color := Color("ffbd60")) -> void:
	if width < 12:
		draw_circle(stop - heading * 3, 2.5, color, true, -1, true)
		return
	var scale := minf(width, 36)
	var origin := stop - heading * scale * 0.8
	draw_circle(origin, scale * 0.49, INK, true, -1, true)
	draw_line(origin - heading * scale * 0.36, origin, color, 2, true)
	for turn: String in allowed:
		var axis := heading if turn == "straight" else right * (-1 if turn == "left" else 1)
		var tip := origin + axis * scale * 0.38
		var base := tip - axis * scale * 0.15
		var wing := axis.orthogonal() * scale * 0.13
		draw_line(origin, tip, color, 2, true)
		draw_polyline([base - wing, tip, base + wing], color, 2, true)


func _draw_segment(road: Dictionary, a: Vector2, b: Vector2, accent: Color) -> void:
	var bend: float = _bend if _drag == Drag.BEND and road.id == selected_id else road.get("bend", 0.0)
	var elevated: bool = road.get("elevation", 0) > 0
	if bend == 0.0 and not elevated:
		_draw_road(a, b, road.forward, road.reverse, accent)
		return
	if a == b:
		return
	var points := _path(a, b, bend)
	var lane := LANE * _zoom
	var width: float = (road.forward + road.reverse) * lane
	var axis := PackedVector2Array()
	var normals := PackedVector2Array()
	for i in points.size():
		var tangent := (points[mini(i + 1, points.size() - 1)] - points[maxi(i - 1, 0)]).normalized()
		normals.append(Vector2(tangent.y, tangent.x))
		axis.append(_screen(points[i]))
	var center := axis.duplicate()
	for i in center.size():
		center[i] += normals[i] * (road.forward - road.reverse) * lane * 0.5
	if elevated:
		draw_polyline(center, Color("#081323a0"), width + 10, true)
	draw_polyline(center, accent if accent.a > 0 else Color("#92a7bd"), width + (5 if accent.a > 0 else 2), true)
	draw_polyline(center, Color("#39516a"), maxf(1, width), true)
	if lane >= 3:
		for k in range(-road.reverse, road.forward + 1):
			var mark := axis.duplicate()
			for i in axis.size():
				mark[i] += normals[i] * k * lane
			draw_polyline(mark, Color("#f6ce85") if k == 0 else MARK, clampf(_zoom * 0.12, 1, 4), true)

	if lane >= 9:
		var length := a.distance_to(b) * _zoom
		var count := maxi(1, int(length / maxf(180, lane * 8)))
		for j in count:
			var t := (j + 0.5) * (axis.size() - 1) / count
			var n := floori(t)
			var point := axis[n].lerp(axis[n + 1], t - n)
			var right := normals[n].lerp(normals[n + 1], t - n).normalized()
			for side: int in [-1, 1]:
				for k in (road.forward if side == 1 else road.reverse):
					_direction_arrow(point + right * side * (k + 0.5) * lane, right.orthogonal() * side, minf(12, lane * 0.32))

	if elevated and road.get("ramp_length", 0) > 0:
		# Mark the two transitions to the level deck at equal arc-length stations.
		var remaining: float = road.ramp_length * _zoom
		for i in range(1, axis.size()):
			var span := axis[i - 1].distance_to(axis[i])
			if span > 0 and remaining <= span:
				for pair in [[i - 1, i], [-i, -i - 1]]:
					var pos := center[pair[0]].lerp(center[pair[1]], remaining / span)
					var n := normals[pair[0]].lerp(normals[pair[1]], remaining / span) * (width * 0.5 + 3)
					draw_line(pos - n, pos + n, Color("#90e2da"), 2, true)
				break
			remaining -= span


func _draw_road(a: Vector2, b: Vector2, forward: int, reverse: int, accent: Color) -> void:
	var start := _screen(a)
	var end := _screen(b)
	var axis := (end - start).normalized()
	var lane := LANE * _zoom
	var right := Vector2(-axis.y, axis.x)
	var shift := right * lane * (forward - reverse) * 0.5
	var width := lane * (forward + reverse)
	var active := accent.a > 0
	if a != b:
		draw_line(start + shift, end + shift, accent if active else Color("718298"), width + (5 if active else 2), true)
		draw_line(start + shift, end + shift, Color("374b5d") if active else Color("334052"), maxf(width, 1), true)
		if lane >= 4:
			draw_line(start, end, Color("f6ce85"), clampf(0.16 * _zoom, 1, 5), true)
			for side: int in [-1, 1]:
				_draw_lanes(start, end, right * lane * side, axis * side, forward if side == 1 else reverse)


func _draw_junction(main: Dictionary, branch: Dictionary, a: Vector2, b: Vector2) -> void:
	var along := _axis(main)
	var out := (b - a).normalized()
	var main_cut := _clearance(branch) - 10
	var branch_cut := _clearance(main) - 10
	# Clear markings inside the same three cut lines as the compiled junction.
	for pair: Array in [[main, along, -main_cut, main_cut], [branch, out, 0, branch_cut]]:
		var road: Dictionary = pair[0]
		var direction: Vector2 = pair[1]
		var center: Vector2 = a + direction.orthogonal() * LANE * (road.forward - road.reverse) * 0.5
		var width: float = (road.forward + road.reverse) * LANE * _zoom
		draw_line(_screen(center + direction * pair[2]), _screen(center + direction * pair[3]), Color("334052"), width + 4, true)
	if LANE * _zoom < 4:
		return
	var stop := a + out * (branch_cut + 1)
	draw_line(_screen(stop), _screen(stop - out.orthogonal() * LANE * branch.reverse), MARK, maxf(2, 0.4 * _zoom), true)
	for i in range(-main.reverse + 1, main.forward):
		var line := a + along.orthogonal() * LANE * i
		draw_dashed_line(_screen(line - along * main_cut), _screen(line + along * main_cut), Color("b3c2d490"), 1, maxf(4, _zoom), true, true)
	for side: int in [-1, 1]:
		var main_dir := along * side
		var lanes: int = main.forward if side == 1 else main.reverse
		_turns(a, main_dir, out, main_cut, branch_cut, lanes, branch.forward, true)
		_turns(a, -out, main_dir, branch_cut, main_cut, lanes, branch.reverse, false)


func _turns(a: Vector2, entry: Vector2, exit: Vector2, entry_cut: float, exit_cut: float,
		main_lanes: int, branch_lanes: int, from_main: bool) -> void:
	var left := entry.cross(exit) > 0
	var main_offset := LANE * (0.5 if left else main_lanes - 0.5)
	var split := ceili(branch_lanes * 0.5)
	for i in branch_lanes:
		if branch_lanes > 1 and left != (i < split):
			continue
		var branch_offset := LANE * (i + 0.5)
		var start := a - entry * entry_cut + entry.orthogonal() * (main_offset if from_main else branch_offset)
		var end := a + exit * exit_cut + exit.orthogonal() * (branch_offset if from_main else main_offset)
		var corner := start + (end - start).project(entry)
		var radius := minf(start.distance_to(corner), end.distance_to(corner))
		var center := corner + (exit - entry) * radius
		var arc := PackedVector2Array([_screen(start)])
		for step in 13:
			var angle := PI * 0.5 * step / 12
			arc.append(_screen(center + radius * (entry * sin(angle) - exit * cos(angle))))
		arc.append(_screen(end))
		var color := ACCENT if from_main else Color("f6ce85")
		draw_polyline(arc, color, clampf(_zoom * 0.25, 1.3, 4), true)
		var tip := _screen(end)
		var wing := exit.orthogonal() * FLIP_Y * minf(5, _zoom)
		var base := tip - exit * FLIP_Y * wing.length() * 2
		draw_polyline([base - wing, tip, base + wing], color, 2, true)


func _draw_lanes(a: Vector2, b: Vector2, stride: Vector2, direction: Vector2, count: int) -> void:
	var lane := stride.length()
	var length := a.distance_to(b)
	var arrows := maxi(1, int(length / maxf(180, lane * 8)))
	var arrow_size := minf(12, minf(lane * 0.32, length * 0.3))
	for i in count:
		var edge := stride * (i + 1)
		var thickness := clampf(_zoom * 0.12, 1, 4)
		if i == count - 1:
			edge -= stride * 0.055
			draw_line(a + edge, b + edge, MARK, thickness, true)
		else:
			draw_dashed_line(a + edge, b + edge, Color("b3c2d4"), thickness, maxf(5, _zoom * 3), true, true)
		if arrow_size < 3:
			continue
		for j in arrows:
			var p := a.lerp(b, (j + 0.5) / arrows) + stride * (i + 0.5)
			_direction_arrow(p, direction, arrow_size)


func _direction_arrow(p: Vector2, direction: Vector2, arrow_size: float) -> void:
	var tip := p + direction * arrow_size
	var wing := direction.orthogonal() * arrow_size * 0.6
	var stroke := maxf(1.5, arrow_size * 0.24)
	draw_line(p - direction * arrow_size, tip, MARK, stroke, true)
	draw_polyline([p + wing, tip, p - wing], MARK, stroke, true)


func _label(p: Vector2, text: String, color: Color) -> void:
	var font := get_theme_default_font()
	var extent := font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, 15)
	var corner := (p - extent * 0.5).round()
	draw_rect(Rect2(corner, extent).grow_individual(10, 4, 10, 4), INK)
	draw_string(font, corner + Vector2.DOWN * font.get_ascent(15), text, HORIZONTAL_ALIGNMENT_LEFT, -1, 15, color)


func _detail_hit(p: Vector2) -> int:
	var items: Array = details[detail_tool]
	for i in range(items.size() - 1, -1, -1):
		var item: Dictionary = items[i]
		if detail_tool == "trees":
			if _screen(_point(item.position)).distance_to(p) <= maxf(5, item.crown_diameter * _zoom * 0.5):
				return i
		elif Geometry2D.is_point_in_polygon(_world(p), _footprint(item)):
			return i
	return -1


func _footprint(item: Dictionary) -> PackedVector2Array:
	var polygon := PackedVector2Array()
	for pair in item.footprint:
		polygon.append(_point(pair))
	return polygon


func _add_detail(at: Vector2) -> void:
	var id := Crypto.new().generate_random_bytes(8).hex_encode()
	if detail_tool == "trees":
		detail_edited.emit(detail_tool, -1, {"id": id, "height": 8.0, "crown_diameter": 4.0, "position": [at.x, at.y, 0.0]})
	else:
		detail_edited.emit(detail_tool, -1, {"id": id, "height": 12.0, "elevation": 0.0,
			"footprint": [[at.x-8, at.y-6], [at.x+8, at.y-6], [at.x+8, at.y+6], [at.x-8, at.y+6]]})


func _translated(delta: Vector2) -> Dictionary:
	var item: Dictionary = details[detail_tool][detail_index]
	if detail_tool == "trees":
		var p := _point(item.position) + delta
		return {"position": [p.x, p.y, item.position[2]]}
	var points := []
	for p in _footprint(item):
		points.append([p.x + delta.x, p.y + delta.y])
	return {"footprint": points}


func _draw_detail_selection() -> void:
	if detail_tool.is_empty() or detail_index < 0:
		return
	var item: Dictionary = details[detail_tool][detail_index]
	var delta := _b if _drag == Drag.DETAIL else Vector2.ZERO
	if detail_tool == "trees":
		draw_circle(_screen(_point(item.position) + delta), maxf(5, item.crown_diameter * _zoom * 0.5), ACCENT, false, 2, true)
	else:
		var polygon := PackedVector2Array()
		for p in _footprint(item):
			polygon.append(_screen(p + delta))
		polygon.append(polygon[0])
		draw_polyline(polygon, ACCENT, 2, true)
