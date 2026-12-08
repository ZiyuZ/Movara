extends Control
class_name UiProgressBar

enum Mode { DETERMINATE, INDETERMINATE }

const DEFAULT_HEIGHT := 9.0
const PING_PONG_SPEED := 0.9

var _mode: Mode = Mode.INDETERMINATE
var _value: float = 0.0
var _active: bool = false
var _phase: float = 0.0
var _track_style := StyleBoxFlat.new()
var _fill_style := StyleBoxFlat.new()


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	clip_contents = true
	custom_minimum_size = Vector2(0.0, DEFAULT_HEIGHT)
	size_flags_horizontal = Control.SIZE_EXPAND_FILL
	set_process(false)
	_sync_theme_colors()


func set_mode(mode: Mode) -> void:
	if _mode == mode:
		return
	_mode = mode
	set_process(_active and _mode == Mode.INDETERMINATE)
	queue_redraw()


func get_mode() -> Mode:
	return _mode


func set_value(ratio: float) -> void:
	var clamped := clampf(ratio, 0.0, 1.0)
	if is_equal_approx(_value, clamped):
		return
	_value = clamped
	queue_redraw()


func get_value() -> float:
	return _value


func set_active(active: bool) -> void:
	if _active == active:
		return
	_active = active
	if _active:
		_phase = 0.0
	set_process(_active and _mode == Mode.INDETERMINATE)
	queue_redraw()


func is_active() -> bool:
	return _active


func get_slider_rect() -> Rect2:
	if size.x <= 0.0 or size.y <= 0.0:
		return Rect2()
	if _mode == Mode.DETERMINATE:
		var fill_w := size.x * _value
		return Rect2(0.0, 0.0, fill_w, size.y) if fill_w > 0.0 else Rect2()
	var base_w := clampf(size.x * 0.28, 36.0, size.x * 0.5)
	var stretch := absf(sin(_phase * PI))
	var slider_w := clampf(base_w * (1.0 + 0.32 * stretch), 12.0, size.x * 0.85)
	var travel := maxf(0.0, size.x - slider_w)
	var t := 0.5 * (1.0 - cos(_phase * PI))
	return Rect2(t * travel, 0.0, slider_w, size.y)


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_sync_theme_colors()
		queue_redraw()


func _process(delta: float) -> void:
	if not _active or _mode != Mode.INDETERMINATE:
		set_process(false)
		return
	_phase = fposmod(_phase + maxf(delta, 0.0) * PING_PONG_SPEED, 2.0)
	queue_redraw()


func _sync_theme_colors() -> void:
	var track_color := get_theme_color("border", "Movara") if has_theme_color("border", "Movara") else Color("#ccd6e2")
	var accent_color := get_theme_color("accent", "Movara") if has_theme_color("accent", "Movara") else Color("#08786f")
	_track_style.bg_color = track_color
	_fill_style.bg_color = accent_color


func _draw() -> void:
	if size.x <= 1.0 or size.y <= 1.0:
		return
	_sync_theme_colors()
	var radius := maxi(1, roundi(size.y * 0.5))
	_track_style.set_corner_radius_all(radius)
	draw_style_box(_track_style, Rect2(Vector2.ZERO, size))
	if _mode == Mode.INDETERMINATE and not _active:
		return
	var fill_rect := get_slider_rect()
	if fill_rect.size.x <= 0.5:
		return
	_fill_style.set_corner_radius_all(mini(radius, maxi(1, roundi(fill_rect.size.x * 0.5))))
	draw_style_box(_fill_style, fill_rect)
