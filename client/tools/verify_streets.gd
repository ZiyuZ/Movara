extends SceneTree
## godot --headless --path client -s tools/verify_streets.gd

const Semantic := preload("res://scripts/semantic_scene.gd")
const Importer := preload("res://scripts/scene_importer.gd")


func _initialize() -> void:
	call_deferred("_run")


func _lane(id: int, lane: int, high: bool) -> Dictionary:
	var inner := []
	var outer := []
	for station in range(-30, 31):
		var edge := lane * 3.5
		inner.append({"x": 0 if high else station, "y": station if high else 0, "z": 7 if high else 0})
		outer.append({"x": -edge if high else station, "y": station if high else edge, "z": 7 if high else 0})
	return {"key": {"road_id": id, "section_index": 0, "lane_id": lane}, "is_junction_lane": false,
		"kind": "driving", "inner_boundary": inner, "outer_boundary": outer}


func _run() -> void:
	var ok := await _verify()
	print("Street details: ", "PASS" if ok else "FAIL")
	quit(0 if ok else 1)


func _verify() -> bool:
	var config := {"asphalt": false, "buildings": [{"id": "shop", "height": 12, "elevation": 0,
		"footprint": [[8, 10], [19, 10], [19, 22], [8, 22]]}]}
	var network := {"bounds_min": {"x": -30, "y": -30, "z": 0}, "bounds_max": {"x": 30, "y": 30, "z": 7},
		"signals": [{"id": "east", "signal_group": "EastWest", "heading": 0, "sign": null,
			"position": {"x": -8, "y": -4.25, "z": 0}}],
		"road_surfaces": [_lane(1, 1, false), _lane(1, -1, false), _lane(2, 1, true), _lane(2, -1, true)]}
	var ok := Semantic.Details._validate(config).is_empty()
	var plain := Semantic.new().generate(network, config)
	var original := await Importer.prepare_scene(plain, false, self, Callable(), false)
	ok = ok and original.ok and original.streetlight_positions.is_empty() and not plain.has_node("StreetDetails")
	config.bridges = true
	var bridge := Semantic.new().generate(network, config)
	ok = ok and bridge.has_node("StreetDetails") and not bridge.has_node("Paving")
	bridge.free()
	config.streetscape = true
	config.plazas = [{"id": "square", "elevation": 0, "footprint": [[-20, 7], [-10, 7], [-10, 16], [-20, 16]]}]
	ok = ok and Semantic.Details._validate(config).is_empty()
	var scene := Semantic.new().generate(network, config)
	var built := await Importer.prepare_scene(scene, false, self, Callable(), false)
	ok = ok and built.ok and built.streetlight_positions.size() == 4
	ok = ok and built.signals.size() == 3 and scene.has_node("Signal_east/Backplate")
	var head: Node3D = scene.get_node("Signal_east")
	ok = ok and head.basis.z.is_equal_approx(Vector3.LEFT) and not plain.has_node("Signal_east/Backplate")
	for light: Vector3 in built.streetlight_positions:
		ok = ok and is_equal_approx(absf(light.x), 15) and absf(light.z) < 3.5 and light.y > 7
	ok = ok and built.collider_meshes == original.collider_meshes and built.surfaces == original.surfaces
	for surface in built.surfaces:
		ok = ok and scene.get_node(surface.path).mesh.get_faces() == plain.get_node(surface.path).mesh.get_faces()
	var paving: MeshInstance3D = scene.get_node("Paving")
	ok = ok and paving.get_aabb().position.z == -16
	var support := false
	var entrance := false
	for p: Vector3 in scene.get_node("StreetDetails").mesh.get_faces():
		if p.y > 1 and p.y < 6.2 and absf(p.x) < 2:
			support = true
			ok = ok and absf(p.z) > 3.5
		if p.y > 2 and p.y < 4 and p.x > 8 and p.z < -8 and p.z > -10:
			entrance = true
	ok = ok and support and entrance
	# A shorter street would have just one lamp per side directly under the bridge.
	for lane in network.road_surfaces.slice(0, 2):
		lane.outer_boundary = lane.outer_boundary.slice(15, 46)
		lane.inner_boundary = lane.inner_boundary.slice(15, 46)
	# Ground-level endpoints must not suppress the bridge or misplace lamps below it.
	for lane in network.road_surfaces.slice(2):
		for edge in [lane.outer_boundary, lane.inner_boundary]:
			for sample in edge:
				sample.z = 7.0 * smoothstep(0.0, 20.0, 30.0 - absf(sample.y))
	var crossing := Semantic.new().generate(network, config)
	ok = ok and crossing.get_node("StreetDetails").get_aabb().end.y > 8
	var imported := await Importer.prepare_scene(crossing, false, self, Callable(), false)
	ok = ok and imported.ok and imported.streetlight_positions.is_empty()
	crossing.free()
	for invalid in [{"streetscape": 1}, {"bridges": "on"}, {"plazas": [{"id": "bad", "footprint": []}]}]:
		ok = ok and not Semantic.Details._validate(invalid).is_empty()
	plain.free()
	scene.free()
	return ok
