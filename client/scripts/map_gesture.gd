extends RefCounted
## Shared pointer state for the digital map and scene overview.
enum Action { NONE, PICK, BEGIN_PAN, PAN, ROTATE, ZOOM }
const DRAG_DISTANCE_SQUARED := 25.0

var double_click := false
var motion := Vector2.ZERO
var zoom_steps := 0.0
var _press := Vector2.INF
var _last := Vector2.ZERO
var _panning := false
var _rotating := false


func active() -> bool:
	return _press.is_finite() or _rotating


func reset() -> void:
	_press = Vector2.INF
	_panning = false
	_rotating = false
	double_click = false


func begin_pan(position: Vector2) -> void:
	reset()
	_press = position
	_last = position
	_panning = true


func feed(event: InputEvent) -> Action:
	if event is InputEventMouseButton:
		if event.pressed and event.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
			var direction := 1.0 if event.button_index == MOUSE_BUTTON_WHEEL_UP else -1.0
			zoom_steps = direction * (event.factor if event.factor > 0.0 else 1.0)
			return Action.ZOOM
		if event.button_index == MOUSE_BUTTON_RIGHT:
			if event.pressed:
				reset()
				_last = event.position
			_rotating = event.pressed
		elif event.button_index == MOUSE_BUTTON_LEFT and not _rotating:
			if event.pressed:
				_press = event.position
				_last = event.position
				double_click = event.double_click
				_panning = false
			else:
				var pick := _press.is_finite() and not _panning and _press.distance_squared_to(event.position) < DRAG_DISTANCE_SQUARED
				_press = Vector2.INF
				_panning = false
				if pick:
					return Action.PICK
	elif event is InputEventMouseMotion and active():
		motion = event.position - _last
		if _rotating:
			_last = event.position
			return Action.ROTATE
		if _panning:
			_last = event.position
			return Action.PAN
		if motion.length_squared() >= DRAG_DISTANCE_SQUARED:
			begin_pan(event.position)
			return Action.BEGIN_PAN
	return Action.NONE
