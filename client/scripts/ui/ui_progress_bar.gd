extends Control
class_name UiProgressBar

enum Mode { DETERMINATE, INDETERMINATE }

const DEFAULT_HEIGHT := 9.0
const SWEEP_SPEED := 0.82

var _mode: Mode = Mode.INDETERMINATE
var _value: float = 0.0
var _active: bool = false
var _phase: float = 0.0
var _track_style := StyleBoxFlat.new()
var _fill_style := StyleBoxFlat.new()
var _track_clip: Panel
var _fill_canvas: Control


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	clip_contents = true
	custom_minimum_size = Vector2(0.0, DEFAULT_HEIGHT)
	size_flags_horizontal = Control.SIZE_EXPAND_FILL
	set_process(false)

	_track_clip = Panel.new()
	_track_clip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_track_clip.clip_children = CanvasItem.CLIP_CHILDREN_AND_DRAW
	_track_clip.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_track_clip.add_theme_stylebox_override("panel", _track_style)
	add_child(_track_clip)

	_fill_canvas = Control.new()
	_fill_canvas.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_fill_canvas.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_fill_canvas.draw.connect(_draw_fill)
	_track_clip.add_child(_fill_canvas)

	_sync_theme_colors()


func set_mode(mode: Mode) -> void:
	if _mode == mode:
		return
	_mode = mode
	set_process(_active and _mode == Mode.INDETERMINATE)
	_redraw()


func get_mode() -> Mode:
	return _mode


func set_value(ratio: float) -> void:
	var clamped := clampf(ratio, 0.0, 1.0)
	if is_equal_approx(_value, clamped):
		return
	_value = clamped
	_redraw()


func get_value() -> float:
	return _value


func set_active(active: bool) -> void:
	if _active == active:
		return
	_active = active
	if _active:
		_phase = 0.0
	set_process(_active and _mode == Mode.INDETERMINATE)
	_redraw()


func is_active() -> bool:
	return _active


func get_slider_rect() -> Rect2:
	if size.x <= 0.0 or size.y <= 0.0:
		return Rect2()
	if _mode == Mode.DETERMINATE:
		var fill_w := size.x * _value
		return Rect2(0.0, 0.0, fill_w, size.y) if fill_w > 0.0 else Rect2()
	var band_w := clampf(size.x * 0.44, 68.0, size.x * 0.62)
	var start_x := lerpf(-band_w, size.x, _phase)
	return Rect2(start_x, 0.0, band_w, size.y)


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED or what == NOTIFICATION_RESIZED:
		_sync_theme_colors()
		_redraw()


func _process(delta: float) -> void:
	if not _active or _mode != Mode.INDETERMINATE:
		set_process(false)
		return
	_phase = fposmod(_phase + maxf(delta, 0.0) * SWEEP_SPEED, 1.0)
	_redraw()


func _sync_theme_colors() -> void:
	var track_color := get_theme_color("border", "Movara") if has_theme_color("border", "Movara") else Color("#ccd6e2")
	var accent_color := get_theme_color("accent", "Movara") if has_theme_color("accent", "Movara") else Color("#08786f")
	_track_style.bg_color = track_color
	_fill_style.bg_color = accent_color
	var radius := maxi(1, roundi(maxf(size.y, DEFAULT_HEIGHT) * 0.5))
	_track_style.set_corner_radius_all(radius)


func _redraw() -> void:
	if _track_clip != null:
		_track_clip.queue_redraw()
	if _fill_canvas != null:
		_fill_canvas.queue_redraw()


func _draw_fill() -> void:
	if _fill_canvas == null or size.x <= 1.0 or size.y <= 1.0:
		return
	_sync_theme_colors()
	if _mode == Mode.INDETERMINATE and not _active:
		return
	var fill_rect := get_slider_rect()
	if fill_rect.size.x <= 0.5:
		return
	var radius := maxi(1, roundi(size.y * 0.5))
	if _mode == Mode.DETERMINATE:
		_fill_style.set_corner_radius_all(mini(radius, maxi(1, roundi(fill_rect.size.x * 0.5))))
		_fill_canvas.draw_style_box(_fill_style, fill_rect)
		return
	var accent: Color = _fill_style.bg_color
	var edge := Color(accent.r, accent.g, accent.b, 0.0)
	var mid := Color(accent.r, accent.g, accent.b, 0.45)
	var peak := Color(accent.r, accent.g, accent.b, 0.96)
	var x0 := fill_rect.position.x
	var w := fill_rect.size.x
	var h := size.y
	var stops := [0.0, 0.26, 0.5, 0.74, 1.0]
	var colors := [edge, mid, peak, mid, edge]
	for i in range(stops.size() - 1):
		var ax: float = x0 + w * float(stops[i])
		var bx: float = x0 + w * float(stops[i + 1])
		var ca: Color = colors[i]
		var cb: Color = colors[i + 1]
		_fill_canvas.draw_polygon(
			PackedVector2Array([Vector2(ax, 0.0), Vector2(bx, 0.0), Vector2(bx, h), Vector2(ax, h)]),
			PackedColorArray([ca, cb, cb, ca])
		)
