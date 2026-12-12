extends SceneTree
## godot --path client -s tools/verify_road_map.gd -- ScenarioBasic TunnelAndBridge USCityBlockBidirectional
## Omitting the names runs only the portable geometry checks.

const MapOverlay := preload("res://scripts/ui/map_view_overlay.gd")
const View := preload("res://scripts/tactical_2d_view.gd")
const ThemeFactory := preload("res://scripts/ui/ui_theme.gd")
const Layer := View.RoadMapLayer
const LaneGeometry := Layer.LaneGeometry

var view := View.new()
var failed := false


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	root.mode = Window.MODE_WINDOWED
	root.size = Vector2i(1280, 720)
	view.theme = ThemeFactory.build("light")
	root.add_child(view)
	view.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	await process_frame
	await _geometry()
	_vehicle_hit()
	_lane_runs()
	_lane_selection()
	var ring := MovaraBridge.new()
	_check(ring.init_local(0.02, 2026), "Unable to create built-in map")
	view.set_map_data(JSON.parse_string(ring.get_map_json()))
	_check(not view._roads._batches.is_empty(), "Missing ring geometry")
	view.pixels_per_meter = 13.0
	await _capture("ring")
	view.set_lane_guides_visible(true)
	await _capture("ring-guides")
	view.set_lane_guides_visible(false)
	for map_name in OS.get_cmdline_user_args():
		await _real_map(map_name)
	print("Road map verification ", "FAILED" if failed else "passed")
	quit(1 if failed else 0)


func _check(ok: bool, message: String) -> void:
	if not ok:
		printerr(message)
		failed = true


func _point(x: float, y: float, z := 0.0) -> Dictionary:
	return {"x": x, "y": y, "z": z}


func _vehicle_hit() -> void:
	var vehicle := {"id": 9, "kind": "BackgroundVehicle", "pose": {"position": _point(1, 4), "yaw": PI * 0.25},
		"footprint": {"Rectangle": {"length": 4.5, "width": 1.86}}}
	view.camera_yaw = 0.2
	view.pixels_per_meter = 16.0
	var center := view.core_to_screen(Vector2(1, 4))
	var road := center + Vector2(20, 20)
	_check(view.contains_entity(vehicle, center), "Missed vehicle body")
	_check(view.project_entity(vehicle).has_point(road) and not view.contains_entity(vehicle, road),
		"Rotated vehicle stole a road click")
	var overlay := MapOverlay.new()
	var snapshot := {"entities": [vehicle]}
	overlay.build(preload("res://scripts/ui/ui_strings.gd").new(), null)
	overlay.sync_projection(snapshot, 2, view.project_junction, view.project_entity, view.contains_entity)
	_check(overlay._hit_entity(center) == 9 and overlay._hit_entity(road) == -1, "Incorrect map click target")
	overlay.sync_projection(snapshot, 2, view.project_junction, view.project_entity)
	_check(overlay._hit_entity(road) == 9, "Map hit test leaked across projections")
	overlay.free()
	view.camera_yaw = 0.0


func _lane_runs() -> void:
	# Reverse travel, changing lane number, sparse indices and unordered input.
	var a := {"index": 12, "key": {"road_id": "test", "lane_id": 1, "section_index": 1},
		"road_s_direction": -1, "polyline": [_point(6, 1), _point(3, 1)], "predecessors": [], "successors": [8]}
	var b := {"index": 8, "key": {"road_id": "test", "lane_id": 2, "section_index": 0},
		"road_s_direction": -1, "polyline": [_point(3, 1), _point(0, 1)], "predecessors": [12], "successors": []}
	var runs := LaneGeometry.continuous_runs([b, a])
	_check(runs.size() == 1 and LaneGeometry.polyline(runs[0]) == [_point(6, 1), _point(3, 1), _point(0, 1)],
		"Disconnected guide across a renumbered reverse lane")
	var surfaces := {
		a.key: {"inner_boundary": [_point(3, 0), _point(6, 0)], "outer_boundary": [_point(3, 2), _point(6, 2)]},
		b.key: {"inner_boundary": [_point(0, -1), _point(3, 0)], "outer_boundary": [_point(0, 3), _point(3, 2)]},
	}
	var mesh := LaneGeometry.highlight_mesh(runs[0], surfaces)
	var arrays := mesh.surface_get_arrays(0)
	var vertices: PackedVector2Array = arrays[Mesh.ARRAY_VERTEX]
	var colors: PackedColorArray = arrays[Mesh.ARRAY_COLOR]
	var at_joint := 0
	for i in vertices.size():
		if vertices[i].is_equal_approx(Vector2(3, 1)):
			at_joint += 1
			_check(colors[i].a > 0.3, "Internal joint faded out")
		if is_zero_approx(vertices[i].x) or is_equal_approx(vertices[i].x, 6.0):
			_check(is_zero_approx(colors[i].a), "Hard highlight boundary at a true end")
	_check(at_joint == 1, "Expected a single shared cross section")
	_check(vertices.has(Vector2(0, -1)) and vertices.has(Vector2(0, 3)), "Lost variable road width")
	var short_mesh := LaneGeometry.highlight_mesh([a], surfaces)
	var short_colors: PackedColorArray = short_mesh.surface_get_arrays(0)[Mesh.ARRAY_COLOR]
	var visible := false
	for color in short_colors:
		visible = visible or color.a > 0.3
	_check(visible, "Short two-sample highlight vanished")
	a.successors = [8, 42]
	_check(LaneGeometry.continuous_runs([a, b]).size() == 2, "Crossed a fork")
	a.successors = [8]
	b.predecessors = [12, 7]
	_check(LaneGeometry.continuous_runs([a, b]).size() == 2, "Crossed a merge")
	b.predecessors = [12]
	b.polyline[0].z = 6
	_check(LaneGeometry.continuous_runs([a, b]).size() == 2, "Crossed elevations")
	_check(LaneGeometry.continuous_runs([a]).size() == 1, "Missing neighbour removed the selected lane")


func _lane_selection() -> void:
	# Same XY, three decks, plus a second same-grade connector and a slope.
	var net := {"driving_lanes": [], "road_surfaces": []}
	for i in 4:
		var key := {"road_id": str(i), "section_index": 0, "lane_id": -1}
		var z := 5.0 * mini(i, 2)
		var rise := 2.0 if i == 0 else 0.0
		net.driving_lanes.append({"index": i, "key": key, "road_s_direction": 1,
			"polyline": [_point(-10, 0, z), _point(10, 0, z + rise)],
			"predecessors": [], "successors": []})
		net.road_surfaces.append({"key": key, "kind": "driving",
			"inner_boundary": [_point(-10, 2, z), _point(10, 2, z + rise)],
			"outer_boundary": [_point(-10, -2, z), _point(10, -2, z + rise)]})
	view.set_opendrive_network(net)
	view.camera_center_core = Vector2.ZERO
	view.camera_yaw = 0.6
	view.pixels_per_meter = 16
	var index := view.lane_index()
	var p := Vector2(-5, 0)
	var groups := index.levels(p)
	_check(groups.size() == 3 and groups[0].size() == 2, "Confused same-grade connectors with separate decks")
	_check(is_equal_approx(groups[-1][0].z, 0.5), "Expected local slope height")
	_check(index.vehicle(p, 5.1, 0.0).index == 1 and index.vehicle(p, 15, 0.0).is_empty(),
		"Vehicle assigned to the wrong level")
	_check(index.levels(Vector2(-5, 3)).is_empty(), "Picked beyond the outside lane boundary")
	var overlay := MapOverlay.new()
	view.add_child(overlay)
	overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	overlay.build(preload("res://scripts/ui/ui_strings.gd").new(), null, view)
	overlay.sync_projection({}, 2, view.project_junction, view.project_entity, view.contains_entity)
	var card := overlay.lane_card
	overlay.pick(view.core_to_screen(p))
	_check(card.visible and card.selected.index == 2, "Rotated upper-deck pick failed")
	card.handle_key(KEY_BRACKETLEFT)
	card.handle_key(KEY_BRACKETLEFT)
	card.handle_key(KEY_BRACKETLEFT)
	_check(card.selected.index == 0, "Cycling wrapped past the lowest deck")
	card.handle_key(KEY_BRACKETRIGHT)
	_check(card.selected.index == 1, "Could not select the middle deck")
	card._toggle_lock()
	overlay.pick(view.core_to_screen(Vector2(20, 0)))
	_check(card.locked and card.selected.index == 1, "Empty click invalidated a locked deck")
	overlay.sync_projection({}, 2, view.project_junction, view.project_entity)
	_check(not card.locked and not card.visible, "Map state leaked to the 3D camera")
	overlay.sync_projection({}, 2, view.project_junction, view.project_entity, view.contains_entity)
	overlay.pick(view.core_to_screen(p))
	view.set_opendrive_network({})
	_check(not card.visible and view._highlight.is_empty() and view.material == null, "Switching maps kept the old highlight")
	overlay.free()


func _geometry() -> void:
	var line := [_point(-15, 0), _point(-10, 0), _point(13, 0)]
	var mark := {"kind": "broken solid", "stations": [2, 7, 30], "polyline": line,
		"width": 0.125, "color": "yellow"}
	var explicit := mark.duplicate(true)
	explicit.lines = [{"length": 1, "space": 0, "t_offset": -1, "s_offset": 4.5,
		"width": 0.2, "explicit": true, "color": "white"}]
	var layer := Layer.new()
	layer._marking(explicit)
	var detail := layer._batch(0, Layer.Pass.DETAIL)
	_check(detail.vertices.size() == 8, "A single explicit stripe must span the station seam")
	_check(detail.vertices[0].is_equal_approx(Vector2(-10.5, -0.9)) and
		detail.vertices[6].is_equal_approx(Vector2(-9.5, -1.1)), "Unexpected explicit stripe coordinates")
	layer._marking({"kind": "none", "polyline": line})
	_check(detail.vertices.size() == 8, "A none record added paint")
	layer._fill_seams({Vector2(0, 0): [0, 1], Vector2(1, 0): [0, 1], Vector2(0, 1): [5, 2]})
	_check(layer._batches.size() == 2, "Seam crosses elevations")
	layer._fill_seams({Vector2(0, 0): [0, 1], Vector2(1, 0): [0, 1], Vector2(0, 1): [0, 2]})
	_check(layer._batches.size() == 3, "Missing local seam")
	view.set_opendrive_network({
		"road_surfaces": [
			{"kind": "driving", "inner_boundary": [_point(-15, -3), _point(15, -3)],
				"outer_boundary": [_point(-15, 1), _point(15, 6)]},
			{"kind": "driving", "inner_boundary": [_point(0, -8, 5), _point(0, 8, 5)],
				"outer_boundary": [_point(4, -8, 5), _point(4, 8, 5)]},
		],
		"road_markings": [mark, explicit, {"kind": "none", "polyline": line}],
		"driving_lanes": [{"index": 0, "polyline": line, "successors": []}],
	})
	var ids := {7: {"id": 7}}
	view.set_snapshot_data({}, {"entities": ids.values()}, 0.5, ids)
	_check(is_same(ids, view._prev_by_id), "Snapshot index was copied")
	view.set_snapshot_data({})
	_check(ids.size() == 1, "Caller index was cleared")
	_check(Layer.semantic_tier(1) == 0 and Layer.semantic_tier(2) == 1 and Layer.semantic_tier(4) == 2,
		"Unexpected zoom levels")
	if DisplayServer.get_name() == "headless":
		return
	for yaw in [0.0, -0.36]:
		view.camera_yaw = yaw
		view.pixels_per_meter = 28.0
		var image := await _frame()
		_pixel(image, Vector2(-10, -1), Layer.WHITE)
		_pixel(image, Vector2(-11, -1), Layer.ASPHALT)
		_pixel(image, Vector2(-14, 0.19), Layer.PAINT.yellow)
		_pixel(image, Vector2(-10, 0.19), Layer.ASPHALT)
		_pixel(image, Vector2(-10, -0.19), Layer.PAINT.yellow)
		_pixel(image, Vector2(1, 0.19), Layer.ASPHALT)
		_pixel(image, Vector2(14, 0.19), Layer.ASPHALT)
		_pixel(image, Vector2(12, 4), Layer.ASPHALT)
		_pixel(image, Vector2(-12, 4), ThemeFactory.LIGHT.map_bg)


func _pixel(image: Image, point: Vector2, expected: Color) -> void:
	var actual := image.get_pixelv(Vector2i(view.core_to_screen(point)))
	var difference := Vector3(actual.r - expected.r, actual.g - expected.g, actual.b - expected.b)
	_check(difference.length() < 0.055, "Unexpected color at %s: %s, expected %s" % [point, actual, expected])


func _frame() -> Image:
	view.queue_redraw()
	await process_frame
	await RenderingServer.frame_post_draw
	return root.get_texture().get_image()


func _capture(label: String) -> void:
	if DisplayServer.get_name() == "headless":
		return
	var image := await _frame()
	var path := ProjectSettings.globalize_path("res://../.cache/road-" + label + ".png")
	_check(image.save_png(path) == OK, "Cannot write " + path)


func _real_map(map_name: String) -> void:
	var path := ProjectSettings.globalize_path("res://../.local/maps/%s/%s.xodr" % [map_name, map_name])
	var bridge := MovaraBridge.new()
	if not bridge.load_opendrive_map(path, 40, 0.05, 42):
		_check(false, bridge.last_error())
		return
	var net: Dictionary = JSON.parse_string(bridge.get_opendrive_network_json())
	if net.get("road_surfaces", []).is_empty() or net.get("road_markings", []).is_empty():
		_check(false, map_name + " missing surfaces or markings")
		return
	var start := Time.get_ticks_usec()
	view.set_opendrive_network(net)
	print(map_name, " static mesh build (ms) ", (Time.get_ticks_usec() - start) / 1000.0,
		", surfaces ", net.road_surfaces.size(), ", marks ", net.road_markings.size())
	start = Time.get_ticks_usec()
	var index := view.lane_index()
	print(map_name, " lane index (ms) ", (Time.get_ticks_usec() - start) / 1000.0)
	var traced := 0
	for id in index.lanes:
		var lane: Dictionary = index.lanes[id]
		_check(index.runs.has(id), "Missing selectable lane %d" % id)
		if lane.is_junction_lane or index.runs[id][-1].index != id:
			continue
		for route in index.paths_from(id):
			_check(route in index.paths_from(route[-1], true), "No matching upstream route for %s" % [route])
			traced += 1
	print(map_name, " reversible lane paths ", traced)
	var snapshot: Dictionary = JSON.parse_string(bridge.get_snapshot_json())
	for entity in snapshot.entities:
		if entity.kind == "BackgroundVehicle":
			_check(not view.vehicle_lane(entity).is_empty(), "No matching initial road for vehicle %d" % entity.id)
	view.set_snapshot_data({"junction_signals": snapshot.junction_signals})
	await _capture(map_name + "-overview")
	if map_name == "TunnelAndBridge":
		await _bridge_pick()
		view.camera_center_core = Vector2(-190, 156)
		view.pixels_per_meter = 7.2
		await _capture(map_name + "-bridge")
		view.camera_center_core = Vector2(-197, 113)
		view.camera_yaw = -1.78
		view.pixels_per_meter = 13
		await _capture(map_name + "-lanes")
		view.camera_yaw = 0
	var center: Dictionary = net.signalized_junctions[0].center
	view.camera_center_core = Vector2(center.x, center.y)
	view.pixels_per_meter = 2.7
	await _capture(map_name + "-mid")
	view.pixels_per_meter = 8.0 if map_name == "TunnelAndBridge" else 13.0
	await _capture(map_name + "-junction")
	view.set_snapshot_data(snapshot)
	view.camera_yaw = 0.32
	await _capture(map_name + "-rotated")
	view.set_lane_guides_visible(true)
	await _capture(map_name + "-guides")
	view.set_lane_guides_visible(false)


func _settle() -> void:
	if DisplayServer.get_name() != "headless":
		await create_timer(0.30).timeout


func _pointer_at(point: Vector2, click := false) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = point
	root.push_input(motion, true)
	if click:
		for down: bool in [true, false]:
			var event := InputEventMouseButton.new()
			event.position = point
			event.button_index = MOUSE_BUTTON_LEFT
			event.pressed = down
			root.push_input(event, true)


func _bridge_pick() -> void:
	var overlay := MapOverlay.new()
	var strings := preload("res://scripts/ui/ui_strings.gd").new()
	strings.language = "zh"
	view.add_child(overlay)
	overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	overlay.build(strings, preload("res://scripts/ui/client_icons.gd").load_controls()["close"], view)
	var card := overlay.lane_card
	var center := Vector2(-192.648, 150.355)
	view.camera_center_core = center + Vector2(3, 0)
	view.pixels_per_meter = 18
	view.set_lane_guides_visible(true)
	var car := {"id": 27, "kind": "BackgroundVehicle", "speed": 14.4, "motion_status": null,
		"pose": {"position": _point(-196.25, 153.2415, 154.874), "yaw": -0.675579},
		"footprint": {"Rectangle": {"length": 4.6, "width": 1.9}}}
	var snap := {"entities": [car]}
	view.set_snapshot_data(snap)
	overlay.sync_projection(snap, 2, view.project_junction, view.project_entity, view.contains_entity)
	var pointer := view.core_to_screen(center)
	overlay.pick(pointer)
	_check(card.groups.size() == 2 and card.selected.z > 170, "Expected the upper deck on a road click")
	await _settle()
	await _capture("pick-top")
	if DisplayServer.get_name() == "headless":
		card.handle_key(KEY_BRACKETLEFT)
	else:
		var lower := (card._body.get_child(1) as Button).get_global_rect().get_center()
		_pointer_at(lower)
		_check(card.selected.z > 170 and view._level_focus.z < 160, "Hover should preview without committing")
		_pointer_at(pointer)
		_check(view._level_focus.z > 170, "Leaving the row should release the preview")
		_pointer_at(lower, true)
		_pointer_at(pointer)
	_check(card.selected.z < 160, "Lower deck not selected")
	await _settle()
	await _capture("pick-bottom")
	card._toggle_lock()
	overlay.pick(pointer)
	_check(card.selected.z < 160 and card.locked, "Automatic pick lost the lock")
	card._toggle_lock()
	overlay.pick(pointer)
	card._toggle_lock()
	overlay.pick(view.project_entity(car).get_center())
	_check(overlay.selected_entity == 27 and not card.visible and view._level_focus.z < 160,
		"A vehicle on the lower deck must override an upper lock")
	await _settle()
	await _capture("pick-vehicle")
	overlay.entity_card.close_requested.emit()
	_check(card.visible and card.locked and view._level_focus.z > 170, "Closing vehicle did not restore the locked level")
	card.handle_key(KEY_ESCAPE)
	_check(not card.locked and card.selected.is_empty(), "Esc kept the level lock")
	var index := view.lane_index()
	for id in index.lanes:
		var lane: Dictionary = index.lanes[id]
		if lane.successors.size() != 3:
			continue
		var routes := index.paths_from(id)
		_check(routes.size() == 3, "Expected three distinct exits at a branching approach")
		for route in routes:
			_check(route in index.paths_from(route[-1], true), "Cannot trace a junction path back to its approach")
		var pt: Dictionary = lane.polyline[-5]
		view.camera_center_core = Vector2(pt.x, pt.y)
		view.pixels_per_meter = 7.0
		overlay.pick(view.size * 0.5)
		_check(card.selected.index == id, "Wrong junction approach")
		card._toggle_path(routes[0])
		await _settle()
		await _capture("pick-route")
		break
	overlay.dismiss_cards()
	overlay.free()
	view.set_lane_guides_visible(false)
