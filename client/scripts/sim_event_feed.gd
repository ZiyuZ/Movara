extends VBoxContainer

## Bottom-left fading simulation event bubble feed (AutoCAD / HUD style).
## Newest event enters at the bottom; older bubbles push upward and fade out.

var item_lifetime: float = 11.0
var fade_duration: float = 3.0
var max_items := 5:
	set(value):
		max_items = maxi(1, value)
		_trim_items()
		_refresh_previews()

var _preview_language := "en"
var _preview_enabled := false
var _regular_events_visible: bool = true
var _items: Array[Dictionary] = [] # { "panel": PanelContainer, "age": float }


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	alignment = BoxContainer.ALIGNMENT_END
	add_theme_constant_override("separation", 6)


func push(text: String, level: String = "info", action_label: String = "", action_cb: Callable = Callable(), preview: bool = false) -> void:
	if not preview:
		_clear_previews()
	var panel := PanelContainer.new()
	panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	panel.size_flags_horizontal = Control.SIZE_EXPAND_FILL

	match level:
		"critical", "alert": panel.theme_type_variation = &"DangerBubble"
		"warn": panel.theme_type_variation = &"WarningBubble"
		_: panel.theme_type_variation = &"InfoBubble"

	var row := HBoxContainer.new()
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_theme_constant_override("separation", 12)
	panel.add_child(row)

	if level == "critical":
		var prefix := Label.new()
		prefix.text = "CRITICAL"
		prefix.mouse_filter = Control.MOUSE_FILTER_IGNORE
		prefix.add_theme_font_size_override("font_size", 12)
		prefix.theme_type_variation = &"DangerLabel"
		var bold := FontVariation.new()
		bold.base_font = ThemeDB.fallback_font
		bold.variation_embolden = 0.75
		prefix.add_theme_font_override("font", bold)
		row.add_child(prefix)

	var lbl := Label.new()
	lbl.text = text
	lbl.mouse_filter = Control.MOUSE_FILTER_IGNORE
	lbl.add_theme_font_size_override("font_size", 12)
	lbl.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	row.add_child(lbl)
	if not action_label.is_empty() and action_cb.is_valid():
		var action := Button.new()
		action.text = action_label
		action.flat = true
		action.focus_mode = Control.FOCUS_NONE
		action.mouse_filter = Control.MOUSE_FILTER_STOP
		action.add_theme_font_size_override("font_size", 12)
		action.pressed.connect(action_cb)
		row.add_child(action)

	add_child(panel)
	_items.append({"panel": panel, "age": 0.0, "level": level, "preview": preview})
	panel.visible = preview or _regular_events_visible or level in ["alert", "critical"]
	_trim_items()
	_refresh_opacities()


func _trim_items() -> void:
	while _items.size() > max_items:
		var oldest: Dictionary = _items.pop_front()
		var old_panel: PanelContainer = oldest["panel"]
		if is_instance_valid(old_panel):
			old_panel.hide()
			old_panel.queue_free()


func set_regular_events_visible(enabled: bool) -> void:
	if _regular_events_visible == enabled:
		return
	_regular_events_visible = enabled
	for item in _items:
		var panel: PanelContainer = item["panel"]
		panel.visible = item["preview"] or enabled or item["level"] in ["alert", "critical"]


func set_preview(enabled: bool, language: String) -> void:
	_preview_enabled = enabled
	_preview_language = language
	_clear_previews()
	_refresh_previews()


func _clear_previews() -> void:
	for index in range(_items.size() - 1, -1, -1):
		if _items[index]["preview"]:
			var panel: PanelContainer = _items[index]["panel"]
			panel.hide()
			panel.queue_free()
			_items.remove_at(index)


func _refresh_previews() -> void:
	if not _preview_enabled:
		return
	for item in _items:
		if not item["preview"]:
			return
	_clear_previews()
	var chinese := _preview_language == "zh"
	var examples := [
		["Preview · Route updated", "预览 · 路线已更新", "info"],
		["Preview · Reduced visibility", "预览 · 能见度降低", "warn"],
		["Preview · Collision warning", "预览 · 碰撞警告", "alert"],
	]
	for entry in examples.slice(maxi(0, 3 - max_items)):
		push(entry[1] if chinese else entry[0], entry[2], "", Callable(), true)


func clear() -> void:
	for item in _items:
		var panel: PanelContainer = item["panel"]
		panel.hide()
		panel.queue_free()
	_items.clear()


func _process(delta: float) -> void:
	if _items.is_empty():
		_refresh_previews()
		return
	var kept: Array[Dictionary] = []
	for item in _items:
		if item["preview"]:
			kept.append(item)
			continue
		item["age"] = float(item["age"]) + delta
		if float(item["age"]) >= item_lifetime:
			var p: PanelContainer = item["panel"]
			if is_instance_valid(p):
				p.queue_free()
		else:
			kept.append(item)
	_items = kept
	if _items.is_empty():
		_refresh_previews()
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
		var remaining := item_lifetime - float(item["age"])
		var age_alpha := 1.0
		var fade := minf(fade_duration, item_lifetime)
		if fade > 0.0:
			age_alpha = clampf(remaining / fade, 0.0, 1.0)
		p.modulate.a = stack_alpha * age_alpha
