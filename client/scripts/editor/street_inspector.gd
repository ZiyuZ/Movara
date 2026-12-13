extends Node
## Read-only canvas overlays. Only the turn dialog submits an edit.

signal changed

const Project := preload("res://scripts/editor/road_project.gd")
const Canvas := preload("res://scripts/editor/road_canvas.gd")
const Strings := preload("res://scripts/ui/ui_strings.gd")
const HEIGHTS := [1.2, 1.6, 2.5, 8.5, 20.0]

var turns := preload("res://scripts/editor/turn_dialog.gd").new()
var heights := OptionButton.new()
var junctions: Array = []
var points := PackedVector2Array()
var result := {}
var _canvas: Canvas
var _project: Project
var _strings: Strings
var _layer := 0
var _status: Label


func setup(canvas: Canvas, strings: Strings, status: Label, footer: Control) -> void:
	_canvas = canvas
	_strings = strings
	_status = status
	add_child(turns)
	turns.confirmed.connect(changed.emit)
	for height in HEIGHTS:
		heights.add_item("Z  %.1f m" % height)
	heights.select(1)
	heights.tooltip_text = strings.text("Absolute height of both endpoints", "两个端点的绝对高程")
	heights.item_selected.connect(func(_i: int) -> void: changed.emit())
	footer.add_child(heights)
	canvas.inspected.connect(_inspect)
	canvas.draw.connect(_overlay)


func refresh(project: Project, layer: int) -> void:
	if _layer != layer or project != _project:
		points.clear()
	_layer = layer
	_project = project
	heights.visible = layer == 4
	_canvas.inspecting = layer >= 3
	if layer == 3:
		junctions = project.junctions()
		if junctions.is_empty():
			_status.text = _strings.text("Use auto junctions with perpendicular ground roads", "开启自动路口，让两条地面直路垂直相交")
		else:
			_status.text = _strings.text("Click a ring to edit turns   ·   Amber marks custom rules", "点击圆圈编辑车道转向   ·   金色表示已自定义")
	elif layer == 4:
		_measure()


func _inspect(p: Vector2) -> void:
	if _layer == 3:
		var nearest := 19.0
		var target := {}
		for junction: Dictionary in junctions:
			var d := p.distance_to(_canvas._screen(_canvas._point(junction.position)))
			if d < nearest:
				nearest = d
				target = junction
		if not target.is_empty():
			turns.present(_project, _canvas, target, _strings)
	elif _layer == 4:
		if points.size() == 2:
			points.clear()
		points.append(_canvas._world(p))
		changed.emit()


func _measure() -> void:
	result = {}
	if points.is_empty():
		_status.text = _strings.text("Click observer and target   ·   Buildings and trunks only", "依次点选观察点和目标   ·   仅检测建筑和树干")
	elif points.size() == 1:
		_status.text = _strings.text("Click the target", "点击目标位置")
	else:
		var z: float = HEIGHTS[heights.selected]
		result = _project.sight_line(Vector3(points[0].x, points[0].y, z), Vector3(points[1].x, points[1].y, z))
		if result.is_empty():
			return
		if result.visible:
			_status.text = _strings.text("Clear for %.1f m", "%.1f 米内无遮挡") % result.distance_m
		else:
			var hit: Dictionary = result.occluder
			var kind := _strings.text("Building", "建筑") if hit.kind == "building" else _strings.text("Trunk", "树干")
			_status.text = _strings.text("%s %s blocks sight at %.1f / %.1f m", "%s %s 遮挡   ·   距离 %.1f / %.1f 米") % [kind, hit.id, hit.distance_m, result.distance_m]


func _overlay() -> void:
	if _layer == 3:
		for junction: Dictionary in junctions:
			var p := _canvas._screen(_canvas._point(junction.position))
			var color := Canvas.ACCENT
			for id in junction.roads:
				var road: Dictionary = _canvas._by_id[int(id)]
				for rule: Dictionary in road.get("turns", []):
					if rule.cross == int(junction.roads[0]) or rule.cross == int(junction.roads[1]):
						color = Color("ffbd60")
			_canvas.draw_arc(p, 14, 0, TAU, 36, Canvas.INK, 6, true)
			_canvas.draw_arc(p, 14, 0, TAU, 36, color, 3, true)
	elif _layer == 4 and not points.is_empty():
		var a := _canvas._screen(points[0])
		if not result.is_empty():
			var b := _canvas._screen(points[1])
			var end := b if result.visible else _canvas._screen(_canvas._point(result.occluder.point))
			_canvas.draw_line(a, b, Canvas.INK, 5, true)
			_canvas.draw_line(a, end, Canvas.ACCENT, 3, true)
			if not result.visible:
				_canvas.draw_dashed_line(end, b, Canvas.ERROR, 3)
				_canvas.draw_circle(end, 6, Canvas.ERROR)
			_canvas.draw_circle(b, 5, Canvas.MARK)
			_canvas._label(b + Vector2.UP * 22, "B", Canvas.MARK)
		_canvas.draw_circle(a, 5, Canvas.ACCENT)
		_canvas._label(a + Vector2.UP * 22, "A", Canvas.ACCENT)
