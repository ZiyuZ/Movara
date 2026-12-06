extends Node2D

const INK := Color("#edf7ff")
const MUTED := Color("#93a9be")
const TEAL := Color("#41dfcb")
const RAIL := Color("#273a4e")

var settings := {"show_speed": true, "show_gear": true, "show_turn_signals": true, "show_lights": true}
var style := "wide_oled"
var speed_kmh: float = 0.0
var drive_mode: String = "AUTO"
var gear: String = "D"
var headlight_level: int = 0
var left_on: bool = false
var right_on: bool = false


func _draw() -> void:
	if style == "twin_dial":
		_draw_twin_dial()
	else:
		_draw_wide_oled()
	_draw_indicators()


func _draw_wide_oled() -> void:
	draw_rect(Rect2(0, 24, 768, 282), Color(0.018, 0.033, 0.056, 0.93))
	if settings["show_speed"]:
		_centered_text(str(roundi(speed_kmh)), Vector2(285, 199), 116, INK)
		_centered_text("km/h", Vector2(285, 240), 28, MUTED)
		draw_rect(Rect2(106, 269, 357, 5), RAIL)
		draw_rect(Rect2(106, 269, 357 * clampf(speed_kmh / 130.0, 0.0, 1.0), 5), TEAL)
	draw_line(Vector2(491, 99), Vector2(491, 256), RAIL, 2.0)
	_draw_drive_status(624, 140, 218, 75)


func _draw_twin_dial() -> void:
	var speed_center := Vector2(145, 177)
	var gear_center := Vector2(623, 177)
	for center in [speed_center, gear_center]:
		draw_circle(center, 128, Color(0.017, 0.025, 0.034, 0.95), true, -1.0, true)
		draw_arc(center, 122, 0, TAU, 96, RAIL, 4, true)
		var start := deg_to_rad(145)
		var sweep := deg_to_rad(250)
		for i in range(21):
			var direction := Vector2.from_angle(start + sweep * i / 20.0)
			draw_line(center + direction * (101.0 if i % 5 == 0 else 109.0), center + direction * 115.0, MUTED, 2.0, true)
	if settings["show_speed"]:
		var needle := Vector2.from_angle(deg_to_rad(145.0 + 250.0 * clampf(speed_kmh / 160.0, 0, 1)))
		draw_line(speed_center, speed_center + needle * 94, TEAL, 4, true)
		draw_circle(speed_center, 7, TEAL, true, -1.0, true)
		_centered_text("km/h", speed_center + Vector2(0, 81), 24, MUTED)
	draw_rect(Rect2(281, 110, 206, 126), Color(0.018, 0.033, 0.056, 0.91))
	draw_rect(Rect2(281, 110, 206, 126), RAIL, false, 2.0)
	_draw_mode(384, 153)
	if settings["show_speed"]:
		_centered_text(str(roundi(speed_kmh)), Vector2(384, 218), 62, INK)
	if settings["show_gear"]:
		_centered_text(gear, gear_center + Vector2(0, 25), 74, INK)


func _draw_drive_status(x: float, mode_y: float, gear_y: float, gear_size: int) -> void:
	_draw_mode(x, mode_y)
	if settings["show_gear"]:
		_centered_text(gear, Vector2(x, gear_y), gear_size, INK)


func _draw_mode(x: float, y: float) -> void:
	var mode_color := TEAL
	if drive_mode == "LOCK":
		mode_color = Color("#ff7277")
	elif drive_mode == "JOLT":
		mode_color = Color("#ffca64")
	_centered_text(drive_mode, Vector2(x, y), 30, mode_color)


func _draw_indicators() -> void:
	if settings["show_turn_signals"]:
		var green := Color("#55f38d")
		draw_colored_polygon(PackedVector2Array([Vector2(303, 69), Vector2(334, 51), Vector2(334, 87)]), green if left_on else RAIL)
		draw_colored_polygon(PackedVector2Array([Vector2(465, 69), Vector2(434, 51), Vector2(434, 87)]), green if right_on else RAIL)
	if settings["show_lights"]:
		var beam_color := Color("#78baff") if headlight_level == 2 else (Color("#63e6a2") if headlight_level == 1 else RAIL)
		var lens := PackedVector2Array([Vector2(385, 250), Vector2(397, 250), Vector2(404, 255), Vector2(408, 263),
			Vector2(404, 271), Vector2(397, 276), Vector2(385, 276), Vector2(385, 250)])
		draw_polyline(lens, beam_color, 3.0, true)
		for i in 3:
			var y := 254.0 + float(i) * 8.0
			draw_line(Vector2(361, y + (5.0 if headlight_level == 1 else 0.0)), Vector2(378, y), beam_color, 3.0, true)


func _centered_text(value: String, baseline: Vector2, font_size: int, color: Color) -> void:
	var font := ThemeDB.fallback_font
	var width := font.get_string_size(value, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
	draw_string(font, baseline - Vector2(width * 0.5, 0.0), value, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, color)
