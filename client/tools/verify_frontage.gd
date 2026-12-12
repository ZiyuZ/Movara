extends SceneTree
## godot --headless --path client -s tools/verify_frontage.gd

const Frontage := preload("res://scripts/editor/frontage.gd")
const Details := preload("res://scripts/semantic_details.gd")

var failed := false


func check(ok: bool, message: String) -> void:
	if not ok:
		printerr("FAIL: ", message)
		failed = true


func _road(id: int, a: Array, b: Array) -> Dictionary:
	return {"id": id, "start": a, "end": b, "forward": 1, "reverse": 1}


func _initialize() -> void:
	var diagonal := [_road(4, [-60, -60], [60, 60])]
	var fresh := Frontage.fill(diagonal, {})
	check(fresh.streetscape and not fresh.trees.is_empty() and not fresh.buildings.is_empty(), "Empty street")
	check(Details._validate(fresh.duplicate(true)).is_empty(), "Invalid scene")
	check(Frontage.fill(diagonal, fresh) == fresh, "Repeat fill changed diagonal street")
	for obj: Dictionary in fresh.buildings:
		var p: Array = obj.footprint
		check(is_equal_approx(p[1][0] - p[0][0], p[1][1] - p[0][1]), "Misaligned facade")

	var bridge := _road(3, [70, -90], [70, 90])
	bridge.elevation = 7.0
	var arc := _road(2, [-80, -90], [-80, 90])
	arc.bend = 15.0
	var roads := [bridge, arc, _road(1, [-180, 0], [180, 0]), _road(5, [0, -110], [0, 110])]
	var config := {"seed": 17, "asphalt": false, "bridges": true,
			"plazas": [{"id": "square", "elevation": 0, "footprint": [[110, 7], [170, 7], [170, 44], [110, 44]]}],
			"trees": [{"id": "oak", "position": [-145, -13, 0], "height": 12, "crown_diameter": 12}],
			"buildings": [{"id": "inn", "elevation": 0, "height": 7,
					"footprint": [[-175, 9], [-125, 9], [-125, 38], [-175, 38]]}]}
	var before := [roads, config].duplicate(true)
	var result := Frontage.fill(roads, config)
	check(before == [roads, config], "Inputs changed")
	check(result.bridges and not result.asphalt and result.seed == 17, "Lost options")
	check(result.trees.size() > 1 and result.buildings.size() > 1, "No free sites found")
	check(Details._validate(result.duplicate(true)).is_empty(), "Invalid mixed scene")
	roads.reverse()
	check(result == Frontage.fill(roads, config), "Road order changed output")
	check(result == Frontage.fill(roads, result), "Duplicate infill")
	var occupied: Array[Rect2] = []
	for kind in ["plazas", "buildings", "trees"]:
		check(result[kind][0] == config[kind][0], "Lost hand-edited " + kind)
		for item: Dictionary in result[kind]:
			var box := Frontage._reserve(item).bounds
			for other in occupied:
				check(not box.intersects(other, true), "Overlapping objects")
			occupied.append(box)
			if item.id.begins_with("front-"):
				for corridor: Rect2 in [Rect2(-9.5, -120, 19, 240), Rect2(-190, -9.5, 380, 19),
						Rect2(60.5, -90, 19, 180), Rect2(-104.5, -90, 49, 180)]:
					check(not box.intersects(corridor, true), "Road encroachment")
	result.trees[0].position[0] = 0
	check(before[1] == config, "Aliased input")
	var long_road := [_road(6, [-1500, -2000], [1500, 2000])]
	var started := Time.get_ticks_msec()
	var full := Frontage.fill(long_road, {})
	print("5 km: %d objects in %d ms" % [full.trees.size() + full.buildings.size(), Time.get_ticks_msec() - started])
	check(full.trees.size() == 714 and full.buildings.size() == 416, "Lost sites on long diagonal")
	var saved: Dictionary = JSON.parse_string(JSON.stringify(full, "", true, true))
	check(Details._validate(saved).is_empty(), "Invalid saved scene")
	check(saved == Frontage.fill(long_road, saved), "Reload changed generated sites")
	if not failed:
		print("Frontage checks passed")
	quit(1 if failed else 0)
