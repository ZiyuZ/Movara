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
	print("Road canvas checks passed.")
	quit()
