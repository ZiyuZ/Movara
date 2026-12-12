extends Control
## Lightweight plan view. All coordinates are in metres, with north up.

var lines: Array[PackedVector2Array] = []
var bounds := Rect2()
var details := {}


func select(entry: Dictionary) -> void:
	lines.clear()
	details = {}
	if entry.get("can_run", false):
		var folder: String = entry.source.get_base_dir().get_base_dir()
		var path := folder.path_join("preview.json")
		if FileAccess.file_exists(path):
			var data: Variant = JSON.parse_string(FileAccess.get_file_as_string(path))
			if data is Array:
				for line in data:
					var points := PackedVector2Array()
					for p in line:
						var point := Vector2(p[0], -p[1])
						if lines.is_empty() and points.is_empty():
							bounds = Rect2(point, Vector2.ZERO)
						bounds = bounds.expand(point)
						points.append(point)
					lines.append(points)
		details = read_details(entry.source)
	queue_redraw()


static func read_details(path: String) -> Dictionary:
	if path.is_empty():
		return {}
	var settings := preload("res://scripts/scene_package.gd").scene_settings(path, false)
	return settings.get("config", {})


static func draw_details(canvas: Control, config: Dictionary, project: Callable, zoom: float) -> void:
	if zoom < 0.25:
		return
	var visible_area := Rect2(Vector2.ZERO, canvas.size)
	for plaza in config.get("plazas", []):
		var paving := PackedVector2Array()
		for p in plaza.footprint:
			paving.append(project.call(Vector2(p[0], p[1])))
		canvas.draw_colored_polygon(paving, Color("#c3b59670"))
	for building in config.get("buildings", []):
		var polygon := PackedVector2Array()
		for p in building.footprint:
			polygon.append(project.call(Vector2(p[0], p[1])))
		canvas.draw_colored_polygon(polygon, Color("#74869b52"))
		polygon.append(polygon[0])
		canvas.draw_polyline(polygon, Color("#95aac07a"), 1, true)
	for tree in config.get("trees", []):
		var radius: float = tree.crown_diameter * zoom * 0.5
		var center: Vector2 = project.call(Vector2(tree.position[0], tree.position[1]))
		if radius >= 1 and visible_area.grow(radius).has_point(center):
			canvas.draw_circle(center, radius, Color("#407b70ce"), true, -1, true)
			if radius > 4:
				canvas.draw_circle(center - Vector2.ONE * radius * 0.16, radius * 0.72, Color("#70ab8f99"), true, -1, true)


func _draw() -> void:
	draw_rect(Rect2(Vector2.ZERO, size), Color("#18283a"))
	for x in range(0, int(size.x), 24):
		draw_line(Vector2(x, 0), Vector2(x, size.y), Color("#29394a"))
	for y in range(0, int(size.y), 24):
		draw_line(Vector2(0, y), Vector2(size.x, y), Color("#29394a"))
	if lines.is_empty():
		return
	var scale_factor := minf((size.x - 44) / maxf(bounds.size.x, 1), (size.y - 40) / maxf(bounds.size.y, 1))
	var origin := size * 0.5 - bounds.get_center() * scale_factor
	draw_details(self, details, func(p: Vector2) -> Vector2: return origin + Vector2(p.x, -p.y) * scale_factor, scale_factor)
	var basis := Transform2D(Vector2.RIGHT * scale_factor, Vector2.DOWN * scale_factor, origin)
	for line in lines:
		draw_polyline(basis * line, Color("#586e85"), maxf(2, 3.7 * scale_factor), true)
	for line in lines:
		draw_polyline(basis * line, Color("#b8dddfe0"), 1, true)
