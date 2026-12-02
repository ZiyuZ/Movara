extends VBoxContainer

## Bottom-left fading simulation event bubble feed (AutoCAD / HUD style).
## Newest event enters at the bottom; older bubbles push upward and fade out.

const MAX_ITEMS := 5
const ITEM_LIFETIME := 6.5
const FADE_DURATION := 2.0

var _items: Array[Dictionary] = [] # { "panel": PanelContainer, "age": float }


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	alignment = BoxContainer.ALIGNMENT_END
	add_theme_constant_override("separation", 6)


func push(text: String, level: String = "info", action_label: String = "", action_cb: Callable = Callable()) -> void:
	var panel := PanelContainer.new()
	panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	panel.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN

	var style := StyleBoxFlat.new()
	style.bg_color = Color(0.97, 0.98, 0.99, 0.78)
	style.border_width_left = 3
	style.border_width_top = 1
	style.border_width_right = 1
	style.border_width_bottom = 1
	style.corner_radius_top_left = 8
	style.corner_radius_top_right = 8
	style.corner_radius_bottom_left = 8
	style.corner_radius_bottom_right = 8
	style.content_margin_left = 10
	style.content_margin_right = 12
	style.content_margin_top = 5
	style.content_margin_bottom = 5

	var accent := Color(0.08, 0.62, 0.56, 0.90)
	match level:
		"alert":
			accent = Color(0.88, 0.22, 0.24, 0.95)
			style.bg_color = Color(0.99, 0.94, 0.94, 0.84)
		"warn":
			accent = Color(0.88, 0.56, 0.08, 0.95)
			style.bg_color = Color(0.99, 0.97, 0.92, 0.82)
	style.border_color = Color(accent.r, accent.g, accent.b, 0.45)
	panel.add_theme_stylebox_override("panel", style)

	var row := HBoxContainer.new()
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_theme_constant_override("separation", 12)
	panel.add_child(row)

	var lbl := Label.new()
	lbl.text = text
	lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	lbl.add_theme_font_size_override("font_size", 12)
	lbl.add_theme_color_override("font_color", Color(0.14, 0.19, 0.26, 0.95))
	row.add_child(lbl)
	if not action_label.is_empty() and action_cb.is_valid():
		var action := Button.new()
		action.text = action_label
		action.flat = true
		action.focus_mode = Control.FOCUS_NONE
		action.mouse_filter = Control.MOUSE_FILTER_STOP
		action.add_theme_font_size_override("font_size", 12)
		action.add_theme_color_override("font_color", Color("#086761"))
		action.add_theme_color_override("font_hover_color", Color("#094840"))
		action.pressed.connect(action_cb)
		row.add_child(action)

	add_child(panel)
	_items.append({"panel": panel, "age": 0.0})

	while _items.size() > MAX_ITEMS:
		var oldest: Dictionary = _items.pop_front()
		var old_panel: PanelContainer = oldest["panel"]
		if is_instance_valid(old_panel):
			old_panel.queue_free()
	_refresh_opacities()


func clear() -> void:
	for item in _items:
		var panel: PanelContainer = item["panel"]
		panel.hide()
		panel.queue_free()
	_items.clear()


func _process(delta: float) -> void:
	if _items.is_empty():
		return
	var changed := false
	var kept: Array[Dictionary] = []
	for item in _items:
		item["age"] = float(item["age"]) + delta
		if float(item["age"]) >= ITEM_LIFETIME:
			var p: PanelContainer = item["panel"]
			if is_instance_valid(p):
				p.queue_free()
			changed = true
		else:
			kept.append(item)
	_items = kept
	if changed or not _items.is_empty():
		_refresh_opacities()


func _refresh_opacities() -> void:
	var n := _items.size()
	for i in range(n):
		var item := _items[i]
		var p: PanelContainer = item["panel"]
		if not is_instance_valid(p):
			continue
		# Higher bubbles (smaller index) are naturally more translucent
		var dist_from_bottom := n - 1 - i
		var stack_alpha := maxf(0.28, 1.0 - float(dist_from_bottom) * 0.18)
		var remaining := ITEM_LIFETIME - float(item["age"])
		var age_alpha := clampf(remaining / FADE_DURATION, 0.0, 1.0)
		p.modulate.a = stack_alpha * age_alpha
