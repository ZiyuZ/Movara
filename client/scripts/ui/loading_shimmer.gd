extends Control

const SWEEP_SPEED := 0.82
const DOT_FRAMES := ["", " ·", " ··", " ···"]

var phase: float = 0.0
var elapsed_s: float = 0.0

var _active: bool = false
var _bar: ProgressBar
var _stage_label: Label
var _base_stage_text: String = ""
var _show_elapsed: bool = false
var _last_label_key: String = ""
var _creep_target: float = -1.0
var _creep_ceiling: float = -1.0


static func attach(bar: ProgressBar, stage_label: Label = null) -> Control:
	var script_node := preload("res://scripts/ui/loading_shimmer.gd").new()
	bar.clip_contents = true
	script_node.name = "LoadingShimmer"
	script_node.mouse_filter = Control.MOUSE_FILTER_IGNORE
	script_node.clip_contents = true
	script_node._bar = bar
	script_node._stage_label = stage_label
	bar.add_child(script_node)
	script_node.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	script_node.set_active(false)
	return script_node


func set_active(enabled: bool) -> void:
	if enabled == _active:
		if enabled:
			_refresh_stage_label()
		return
	_active = enabled
	visible = enabled
	set_process(enabled)
	if enabled:
		phase = 0.0
		elapsed_s = 0.0
		_last_label_key = ""
		_refresh_stage_label()
		queue_redraw()
	else:
		phase = 0.0
		elapsed_s = 0.0
		_last_label_key = ""
		clear_creep()
		queue_redraw()


func is_active() -> bool:
	return _active


func set_stage_text(text: String, show_elapsed: bool = false) -> void:
	var clean := text.strip_edges()
	if clean.ends_with("..."):
		clean = clean.substr(0, clean.length() - 3).strip_edges()
	elif clean.ends_with("…"):
		clean = clean.substr(0, clean.length() - 1).strip_edges()
	_base_stage_text = clean
	_show_elapsed = show_elapsed
	_last_label_key = ""
	if _active:
		_refresh_stage_label()


func set_creep(target: float, ceiling: float) -> void:
	_creep_target = target
	_creep_ceiling = ceiling


func clear_creep() -> void:
	_creep_target = -1.0
	_creep_ceiling = -1.0


func _process(delta: float) -> void:
	if not _active:
		set_process(false)
		return
	var dt := maxf(delta, 0.0)
	elapsed_s += dt
	phase = fposmod(phase + dt * SWEEP_SPEED, 1.0)
	if _bar != null and not _bar.indeterminate and _creep_ceiling > _creep_target:
		if _bar.value >= _creep_target - 0.05 and _bar.value < _creep_ceiling:
			_bar.value = minf(_creep_ceiling, _bar.value + (_creep_ceiling - _bar.value) * minf(dt * 0.18, 0.25))
	_refresh_stage_label()
	queue_redraw()


func _refresh_stage_label() -> void:
	if _stage_label == null or _base_stage_text.is_empty():
		return
	var dot_idx := int(floor(elapsed_s / 0.35)) % DOT_FRAMES.size()
	var suffix := ""
	if _show_elapsed and elapsed_s >= 1.0:
		var tenths := int(floor(elapsed_s * 5.0))
		suffix = " (%.1fs)" % (float(tenths) / 5.0)
	var key := "%s|%d|%s" % [_base_stage_text, dot_idx, suffix]
	if key == _last_label_key:
		return
	_last_label_key = key
	_stage_label.text = _base_stage_text + suffix + DOT_FRAMES[dot_idx]


func _draw() -> void:
	if not _active or size.x <= 1.0 or size.y <= 1.0:
		return
	var accent := get_theme_color("accent", "Movara") if has_theme_color("accent", "Movara") else Color("#08786f")
	var surface := get_theme_color("surface", "Movara") if has_theme_color("surface", "Movara") else Color("#f5f8fc")
	var dark := surface.get_luminance() < 0.45

	var band_w := clampf(size.x * 0.30, 52.0, 112.0)
	var skew := size.y * 0.65
	var center_x := lerpf(-band_w * 0.65, size.x + band_w * 0.65, phase)

	var halo_peak := Color(accent.lightened(0.28), 0.28 if dark else 0.26)
	var halo_zero := Color(accent, 0.0)
	_draw_gradient_band(center_x, band_w, skew, halo_zero, halo_peak)

	var core_peak := Color(0.92, 1.0, 0.98, 0.42) if dark else Color(1.0, 1.0, 1.0, 0.58)
	var core_zero := Color(core_peak.r, core_peak.g, core_peak.b, 0.0)
	_draw_gradient_band(center_x, band_w * 0.48, skew, core_zero, core_peak)


func _draw_gradient_band(center_x: float, width: float, skew: float, edge_color: Color, peak_color: Color) -> void:
	var half_w := width * 0.5
	var left_top := center_x - half_w + skew
	var left_bot := center_x - half_w
	var mid_top := center_x + skew
	var mid_bot := center_x
	var right_top := center_x + half_w + skew
	var right_bot := center_x + half_w
	var h := size.y

	draw_polygon(
		PackedVector2Array([
			Vector2(left_top, 0.0),
			Vector2(mid_top, 0.0),
			Vector2(mid_bot, h),
			Vector2(left_bot, h),
		]),
		PackedColorArray([edge_color, peak_color, peak_color, edge_color])
	)
	draw_polygon(
		PackedVector2Array([
			Vector2(mid_top, 0.0),
			Vector2(right_top, 0.0),
			Vector2(right_bot, h),
			Vector2(mid_bot, h),
		]),
		PackedColorArray([peak_color, edge_color, edge_color, peak_color])
	)
