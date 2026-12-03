extends Node2D

const INK := Color("#edf7ff")
const MUTED := Color("#93a9be")
const TEAL := Color("#41dfcb")
const RAIL := Color("#273a4e")

var settings := {"show_speed": true, "show_gear": true, "show_turn_signals": true, "show_lights": true}
var speed_kmh: float = 0.0
var drive_mode: String = "AUTO"
var gear: String = "D"
var headlight_level: int = 0
var left_on: bool = false
var right_on: bool = false


func _draw() -> void:
	draw_rect(Rect2(0, 0, 768, 330), Color("#0b1420"))
	if settings["show_speed"]:
		var center := Vector2(256, 169)
		var start := deg_to_rad(145.0)
		var sweep := deg_to_rad(250.0)
		draw_arc(center, 133.0, start, start + sweep, 96, RAIL, 10.0, true)
		if speed_kmh > 0.1:
			draw_arc(center, 133.0, start, start + sweep * minf(speed_kmh / 100.0, 1.0), 96, TEAL, 10.0, true)
		for i in range(21):
			var direction := Vector2.from_angle(start + sweep * i / 20.0)
			var inner := 110.0 if i % 5 == 0 else 115.0
			draw_line(center + direction * inner, center + direction * 121.0, MUTED, 2.0, true)

		_centered_text(str(roundi(speed_kmh)), Vector2(256, 191), 100, INK)
		_centered_text("km/h", Vector2(256, 232), 28, MUTED)
	if settings["show_turn_signals"]:
		var green := Color("#55f38d")
		draw_colored_polygon(PackedVector2Array([Vector2(38, 56), Vector2(66, 39), Vector2(66, 73)]), green if left_on else RAIL)
		draw_colored_polygon(PackedVector2Array([Vector2(476, 56), Vector2(448, 39), Vector2(448, 73)]), green if right_on else RAIL)

	draw_line(Vector2(493, 36), Vector2(493, 294), RAIL, 2.0, true)
	var mode_color := TEAL
	if drive_mode == "LOCK":
		mode_color = Color("#ff7277")
	elif drive_mode == "JOLT":
		mode_color = Color("#ffca64")
	_centered_text(drive_mode, Vector2(622, 124), 32, mode_color)
	if settings["show_gear"]:
		_centered_text(gear, Vector2(622, 216), 72, INK)
	if settings["show_lights"]:
		var beam_color := Color("#78baff") if headlight_level == 2 else (Color("#63e6a2") if headlight_level == 1 else RAIL)
		var lens := PackedVector2Array([Vector2(617, 251), Vector2(627, 251), Vector2(634, 255), Vector2(638, 262),
			Vector2(634, 269), Vector2(627, 273), Vector2(617, 273), Vector2(617, 251)])
		draw_polyline(lens, beam_color, 3.0, true)
		for i in 3:
			var y := 253.0 + float(i) * 8.0
			draw_line(Vector2(593, y + (5.0 if headlight_level == 1 else 0.0)), Vector2(610, y), beam_color, 3.0, true)


func _centered_text(value: String, baseline: Vector2, font_size: int, color: Color) -> void:
	var font := ThemeDB.fallback_font
	var width := font.get_string_size(value, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
	draw_string(font, baseline - Vector2(width * 0.5, 0.0), value, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, color)
