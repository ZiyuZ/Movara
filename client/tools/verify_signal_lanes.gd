extends SceneTree
## godot --headless --path client -s tools/verify_signal_lanes.gd

const View := preload("res://scripts/scene_3d_view.gd")
const Lanes := preload("res://scripts/signal_lanes.gd")
const TrialView := preload("res://scripts/editor/trial_view.gd")


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	var bridge := MovaraBridge.new()
	var view := View.new()
	view.defer_ego_visual = true
	root.add_child(view)
	var net := {"driving_lanes": [], "signals": []}
	# Southbound, with the mast displaced 2 m toward the driver's right.
	for i: int in [2, 0, 3, 1]:
		var x := 5.25 - 3.5 * i
		net.driving_lanes.append({
			"index": i, "signal_junction_id": 7, "signal_group": "NorthSouth",
			"approach_direction": "North", "widths": [3.5, 3.5],
			"left_turn_only": i < 2, "right_turn_only": false,
			"polyline": [{"x": x, "y": 22, "z": 0}, {"x": x, "y": 20, "z": 0}],
		})
		net.signals.append({
			"position": {"x": x - 2, "y": -20, "z": 5},
			"dynamic": true, "heading": -PI / 2, "lane_indices": [],
		})
		for color in ["Green", "Yellow", "Red"]:
			var on := MeshInstance3D.new()
			view.add_child(on)
			view._glb_signal_nodes.append({
				"position": Vector3(x - 2, 5, 20), "group": "NorthSouth", "color": color,
				"on": on, "mat": StandardMaterial3D.new(), "junction_id": 7, "index": i,
			})
	view.set_signal_network(bridge, net)
	view.set_signal_arrow_style("left_and_straight")
	var state := {"junction_id": 7, "x": 0, "y": 0, "north_south": "Green", "east_west": "Red"}
	var snapshot := {"junction_signals": [state]}
	view.sync_signals(bridge, snapshot)
	var ok := _check(view, "Green", "Green")
	state.phasing_scheme = "ProtectedLeft"
	state.north_south_left = "Red"
	view.sync_signals(bridge, snapshot)
	ok = _check(view, "Red", "Green") and ok
	state.north_south_left = "Yellow"
	state.north_south = "Red"
	view.sync_signals(bridge, snapshot)
	ok = _check(view, "Yellow", "Red") and ok
	state.phasing_scheme = "SplitApproach"
	state.north_approach = "Green"
	view.sync_signals(bridge, snapshot)
	view.set_signal_arrow_style("left_and_circle")
	ok = _check(view, "Green", "Green", true) and ok

	# Incomplete rows need an explicit binding. A different elevation must not match.
	net.signals.pop_back()
	net.signals[0].lane_indices = [2]
	# A fresh, partial installation must never overlay a turn arrow on a red group.
	view.set_signal_network(bridge, net)
	state.phasing_scheme = "ProtectedLeft"
	state.north_south_left = "Yellow"
	state.north_south = "Red"
	view.sync_signals(bridge, snapshot)
	for bulb in view._glb_signal_nodes:
		ok = ok and bulb.has("turn") == (bulb.index == 2)
		var arrow: MeshInstance3D = bulb.get("arrow")
		if bulb.on.visible != (bulb.color == "Red") or (arrow != null and arrow.visible):
			printerr("Conflicting indication on lane ", bulb.index)
			ok = false
	net.signals[0].position.z = 15
	var lanes := Lanes.new()
	lanes.load_network(bridge, net)
	lanes.bind_heads(view._glb_signal_nodes)
	for bulb in view._glb_signal_nodes:
		ok = ok and not bulb.has("turn")
	view.free()
	ok = _check_preview(bridge) and ok
	if not ok:
		printerr("Signal lane binding failed.")
		quit(1)
		return
	print("Signal lane binding passed.")
	quit()


func _check_preview(bridge: MovaraBridge) -> bool:
	var preview := TrialView.new()
	root.add_child(preview)
	var network := {"bounds_min": {"x": -30, "y": -20, "z": 0}, "bounds_max": {"x": 100, "y": 20, "z": 0},
		"signals": [], "driving_lanes": []}
	for x: int in [-10, 70]:
		network.signals.append({"id": str(x), "signal_group": "EastWest", "dynamic": true, "sign": null,
			"heading": 0, "lane_indices": [], "position": {"x": x, "y": -4, "z": 0}})
	preview.build(network, {"streetscape": true, "asphalt": false, "buildings": [], "trees": []})
	var a := {"junction_id": 7, "x": 0, "y": 0, "north_south": "Red", "east_west": "Green"}
	var b := {"junction_id": 9, "x": 80, "y": 0, "north_south": "Green", "east_west": "Red"}
	var snapshot := {"entities": [], "junction_signals": [b, a]}
	var ok := preview._bulbs.size() == 6
	for phase in ["Green", "Yellow", "Red"]:
		a.east_west = phase
		preview.present(snapshot, bridge)
		for bulb in preview._bulbs:
			var expected: String = phase if bulb.position.x < 0 else "Red"
			ok = ok and bulb.on.visible == (bulb.color == expected)
	snapshot.junction_signals = []
	snapshot.signals = {"north_south": "Red", "east_west": "Green"}
	preview.present(snapshot, bridge)
	for bulb in preview._bulbs:
		ok = ok and bulb.on.visible == (bulb.color == "Green")
	preview.free()
	if not ok:
		printerr("Preview did not follow the independent junction signals")
	return ok


func _check(view: Scene3DView, left: String, through: String, circle := false) -> bool:
	for bulb in view._glb_signal_nodes:
		var is_left: bool = bulb.index < 2
		var active: bool = bulb.color == (left if is_left else through)
		var arrow: MeshInstance3D = bulb.get("arrow")
		var show_arrow: bool = active and bulb.color != "Red" and (is_left or not circle)
		if bulb.on.visible != (active and not show_arrow) or (arrow != null and arrow.visible) != show_arrow:
			printerr("Unexpected lamp state for lane ", bulb.index, " ", bulb.color, " during ", left, "/", through)
			return false
		if show_arrow:
			var texture := view._left_arrow_texture if is_left else view._straight_arrow_texture
			if arrow.material_override.albedo_texture != texture:
				printerr("Unexpected arrow for lane ", bulb.index)
				return false
	return true
