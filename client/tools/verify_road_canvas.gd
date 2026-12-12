extends SceneTree
## godot --headless --path client -s tools/verify_road_canvas.gd

const Canvas := preload("res://scripts/editor/road_canvas.gd")
var canvas := Canvas.new()
var events: Array = []


func _initialize() -> void:
	call_deferred("_run")


func _button(at: Vector2, pressed: bool, button := MOUSE_BUTTON_LEFT) -> void:
	var event := InputEventMouseButton.new()
	event.button_index = button
	event.pressed = pressed
	event.position = at
	root.push_input(event, true)


func _run() -> void:
	root.add_child(canvas)
	canvas.size = Vector2(800, 600)
	canvas.road_drawn.connect(func(a, b): events.append([a, b]))
	canvas.branch_drawn.connect(func(id, a, b): events.append(["branch", id, a, b]))
	canvas.road_moved.connect(func(id, a, b): events.append([id, a, b]))
	canvas.road_selected.connect(func(id): events.append(id))
	canvas.hint_changed.connect(func(_message): events.append("hint"))
	await process_frame
	var origin := canvas.size * 0.5
	_button(origin, true)
	_button(origin + Vector2.UP * 70, false)
	_button(origin, true)
	_button(origin + Vector2.RIGHT * 69, false)
	_button(origin, true)
	var motion := InputEventMouseMotion.new()
	motion.position = origin + Vector2.RIGHT * 140
	motion.relative = motion.position - origin
	motion.button_mask = MOUSE_BUTTON_MASK_LEFT
	root.push_input(motion, true)
	await process_frame
	var esc := InputEventKey.new()
	esc.keycode = KEY_ESCAPE
	esc.pressed = true
	root.push_input(esc, true)
	_button(origin + Vector2.RIGHT * 140, false)
	var items := [{"id": 9, "start": [0, 0], "end": [40, 0], "forward": 4, "reverse": 1}]
	var original := items.duplicate(true)
	canvas.set_model(items, 0)
	var at := origin + Vector2(100, 80)
	_button(at, true)
	_button(at, false)
	canvas.set_model(items, 9)
	await process_frame
	_button(origin, true)
	_button(origin - Vector2(70, 0), false)
	var anchor := canvas._world(at)
	_button(at, true, MOUSE_BUTTON_WHEEL_UP)
	_button(at, false, MOUSE_BUTTON_WHEEL_UP)
	var zoom_ok := anchor.is_equal_approx(canvas._world(at))
	_button(origin, true, MOUSE_BUTTON_MIDDLE)
	motion.button_mask = MOUSE_BUTTON_MASK_MIDDLE
	root.push_input(motion, true)
	_button(motion.position, false, MOUSE_BUTTON_MIDDLE)
	var pan_ok := anchor.is_equal_approx(canvas._world(at + motion.relative))
	var expected := [[Vector2.ZERO, Vector2(0, 10)], "hint", 9, [9, Vector2(-10, 0), Vector2(40, 0)]]
	if events != expected or items != original or not zoom_ok or not pan_ok:
		push_error("Canvas events %s, input %s, zoom %s, pan %s" % [events, items, zoom_ok, pan_ok])
		quit(1)
		return
	if not await _branches():
		quit(1)
		return
	print("Road canvas checks passed.")
	quit()


func _drag(a: Vector2, b: Vector2) -> void:
	_button(a, true)
	var motion := InputEventMouseMotion.new()
	motion.position = b
	motion.relative = b - a
	motion.button_mask = MOUSE_BUTTON_MASK_LEFT
	root.push_input(motion, true)
	await process_frame
	_button(b, false)


func _branches() -> bool:
	events.clear()
	canvas.set_model([], 0)
	canvas.fit_roads()
	var main := {"id": 7, "start": [-50, 0], "end": [50, 0], "forward": 2, "reverse": 1}
	var branch := {"id": 8, "branch_of": 7, "start": [10, 0], "end": [10, 30], "forward": 2, "reverse": 3}
	var original := [main, branch].duplicate(true)
	canvas.set_model([main], 7)
	var origin := canvas.size * 0.5
	await _drag(origin + Vector2(0, 70), origin + Vector2(12, 161))
	await _drag(origin + Vector2(0, 70), origin + Vector2(12, 160))
	# Select a point ten metres from the middle, then drag its upper plus.
	_button(origin + Vector2(70, 0), true)
	_button(origin + Vector2(70, 0), false)
	await _drag(origin + Vector2(70, -46), origin + Vector2(75, -210))
	await _drag(origin + Vector2(-140, -210), origin + Vector2(-132, -10))
	await _drag(origin + Vector2(-280, -210), origin + Vector2(-280, 0))
	canvas.set_model([main, branch], 7)
	await _drag(origin + Vector2(-350, 0), origin + Vector2(-300, 20))
	canvas.set_model([main, branch], 8)
	await _drag(origin + Vector2(70, -210), origin + Vector2(95, -245))
	await _drag(origin + Vector2(70, 0), origin + Vector2(140, 34))
	await _drag(origin + Vector2(70, 0), origin + Vector2(175, 0))
	var expected := [
		["branch", 7, Vector2.ZERO, Vector2(0, -23)], "hint",
		7, ["branch", 7, Vector2(10, 0), Vector2(10, 30)],
		["branch", 7, Vector2(-20, 0), Vector2(-20, 30)], "hint",
		"hint", [8, Vector2(10, 0), Vector2(10, 35)], [8, Vector2(20, 0), Vector2(20, 30)], "hint",
	]
	if events != expected or original != [main, branch]:
		push_error("Branch events %s, input %s" % [events, [main, branch]])
		return false
	return true
