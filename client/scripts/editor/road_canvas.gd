extends Control
## Straight road draft in metres. Only completed edits leave the canvas.

signal road_drawn(a: Vector2, b: Vector2)
signal road_moved(id: int, a: Vector2, b: Vector2)
signal road_selected(id: int)
signal hint_changed(message: String)

enum Drag { NONE, PAN, DRAW, START, END }
const LANE := 3.5
const DEFAULT_ZOOM := 7.0
const FLIP_Y := Vector2(1, -1)
const ACCENT := Color("79e0ce")
const INK := Color("101823")
const MARK := Color("e8eff9")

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
	queue_redraw()


func fit_roads() -> void:
	cancel_drag()
	if size.x <= 0 or size.y <= 0:
		if not resized.is_connected(fit_roads):
			resized.connect(fit_roads, CONNECT_ONE_SHOT)
		return
	_center = Vector2.ZERO
	_zoom = DEFAULT_ZOOM
	if not roads.is_empty():
		var bounds := Rect2(_point(roads[0].start), Vector2.ZERO)
		for road: Dictionary in roads:
			var a := _point(road.start)
			var b := _point(road.end)
			var right := (b - a).normalized().orthogonal() * LANE
			for p: Vector2 in [a, b]:
				bounds = bounds.expand(p + right * road.forward).expand(p - right * road.reverse)
		_center = bounds.get_center()
		var scale_xy := (size * 0.76) / bounds.size
		_zoom = clampf(minf(scale_xy.x, scale_xy.y), 0.01, 36.0)
	queue_redraw()


func cancel_drag() -> bool:
	if _drag == Drag.NONE:
		return false
	_drag = Drag.NONE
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
	for road: Dictionary in roads:
		if road.id == selected_id:
			return road
	return {}


func _handle(p: Vector2, road: Dictionary) -> Drag:
	if road.is_empty():
		return Drag.NONE
	var start := p.distance_to(_screen(_point(road.start)))
	var end := p.distance_to(_screen(_point(road.end)))
	if minf(start, end) > 12.0:
		return Drag.NONE
	return Drag.START if start < end else Drag.END


func _pick(p: Vector2) -> int:
	for i in range(roads.size() - 1, -1, -1):
		var road: Dictionary = roads[i]
		var a := _screen(_point(road.start))
		var b := _screen(_point(road.end))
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
				if _handle(event.position, _selected()) != Drag.NONE:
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
				_begin(p)
			elif not event.pressed and _drag in [Drag.START, Drag.END, Drag.DRAW]:
				_finish(p)
		elif event.pressed and _drag == Drag.NONE and event.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
			var anchor := _world(p)
			_zoom = clampf(_zoom * (1.25 if event.button_index == MOUSE_BUTTON_WHEEL_UP else 0.8), 0.01, 36.0)
			_center += anchor - _world(p)
			queue_redraw()


func _begin(p: Vector2) -> void:
	grab_focus()
	_press = p
	var road := _selected()
	_drag = _handle(p, road)
	if _drag != Drag.NONE:
		_a = _point(road.start)
		_b = _point(road.end)
		_offset = (_a if _drag == Drag.START else _b) - _world(p)
		return
	var hit := _pick(p)
	if hit:
		road_selected.emit(hit)
		return
	_drag = Drag.DRAW
	_offset = Vector2.ZERO
	_a = _world(p)
	_b = _a


func _preview(p: Vector2) -> void:
	if _drag == Drag.START:
		_a = _world(p) + _offset
	else:
		_b = _world(p) + _offset
	queue_redraw()


func _valid_length() -> bool:
	var length := _a.distance_to(_b)
	return length >= 10.0 and length <= 5000.0


func _finish(p: Vector2) -> void:
	_preview(p)
	var creating := _drag == Drag.DRAW
	cancel_drag()
	if p.distance_to(_press) < 3.0:
		if creating:
			road_selected.emit(0)
	elif not _valid_length():
		hint_changed.emit("道路长度需在 10 到 5,000 米之间。" if chinese else "Road length must be between 10 and 5,000 m.")
	elif creating:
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
	for road: Dictionary in roads:
		if road.id != selected_id or _drag == Drag.DRAW:
			_draw_road(_point(road.start), _point(road.end), road.forward, road.reverse, false)
	var selected := _selected()
	if _drag == Drag.DRAW:
		_draw_road(_a, _b, 1, 1, true)
	elif not selected.is_empty():
		var moving := _drag in [Drag.START, Drag.END]
		var a := _a if moving else _point(selected.start)
		var b := _b if moving else _point(selected.end)
		_draw_road(a, b, selected.forward, selected.reverse, true)
	elif roads.is_empty():
		_label(size * 0.5, "拖动画出道路" if chinese else "Drag to draw a road", MARK)
	var left := Vector2(22, size.y - 22)
	var right := left + Vector2.RIGHT * metres * _zoom
	draw_polyline([left + Vector2.UP * 6, left, right, right + Vector2.UP * 6], MARK, 1.5)
	draw_string(get_theme_default_font(), left + Vector2.UP * 12, "%d m" % metres, HORIZONTAL_ALIGNMENT_LEFT, -1, 13, MARK)


func _grid(origin: float, spacing: float, span: float, axis: Vector2, extent: Vector2) -> void:
	for i in range(ceili(-origin / spacing), ceili((span - origin) / spacing)):
		var p := axis * floorf(origin + i * spacing)
		var color := Color("233142") if i % 5 == 0 else Color("192533")
		draw_line(p, p + extent, Color("314458") if i == 0 else color)


func _draw_road(a: Vector2, b: Vector2, forward: int, reverse: int, active: bool) -> void:
	var start := _screen(a)
	var end := _screen(b)
	var axis := (end - start).normalized()
	var lane := LANE * _zoom
	var right := Vector2(-axis.y, axis.x)
	var shift := right * lane * (forward - reverse) * 0.5
	var width := lane * (forward + reverse)
	var accent := ACCENT if _drag in [Drag.NONE, Drag.PAN] or _valid_length() else Color("ff9eaa")
	if a != b:
		draw_line(start + shift, end + shift, accent if active else Color("718298"), width + (5 if active else 2), true)
		draw_line(start + shift, end + shift, Color("374b5d") if active else Color("334052"), maxf(width, 1), true)
		if lane >= 4:
			draw_line(start, end, Color("f6ce85"), clampf(0.16 * _zoom, 1, 5), true)
			for side: int in [-1, 1]:
				_draw_lanes(start, end, right * lane * side, axis * side, forward if side == 1 else reverse)
	if active:
		for p: Vector2 in [start, end]:
			draw_circle(p, 8, INK, true, -1, true)
			draw_circle(p, 6, accent, false, 3, true)
		var offset := -right * (lane * reverse + 24)
		_label((start + end) * 0.5 + offset, "%.1f m" % a.distance_to(b), accent)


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
			var tip := p + direction * arrow_size
			var wing := stride.normalized() * arrow_size * 0.6
			var stroke := maxf(1.5, arrow_size * 0.24)
			draw_line(p - direction * arrow_size, tip, MARK, stroke, true)
			draw_polyline([p + wing, tip, p - wing], MARK, stroke, true)


func _label(p: Vector2, text: String, color: Color) -> void:
	var font := get_theme_default_font()
	var extent := font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, 15)
	var corner := (p - extent * 0.5).round()
	draw_rect(Rect2(corner, extent).grow_individual(10, 4, 10, 4), INK)
	draw_string(font, corner + Vector2.DOWN * font.get_ascent(15), text, HORIZONTAL_ALIGNMENT_LEFT, -1, 15, color)
