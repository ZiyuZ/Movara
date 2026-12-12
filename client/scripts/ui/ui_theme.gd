extends RefCounted
class_name UiTheme

const LIGHT := {
	"map_bg": Color("#f1f5f9"), "map_grid": Color("#d6e0ebd9"), "map_sidewalk": Color("#c9d4e0"),
	"surface": Color("#f5f8fc"), "card": Color("#f8fbff"), "panel": Color("#ffffff"),
	"border": Color("#ccd6e2"), "text": Color("#1e293b"), "muted": Color("#596e81"),
	"accent": Color("#08786f"), "accent_fill": Color("#d7eeeb"), "hover": Color("#eaf2f8"),
	"disabled": Color("#f3f5f8"), "disabled_text": Color("#8493a5"),
	"danger": Color("#a51d2e"), "danger_fill": Color("#fee2e2"),
	"warning": Color("#884410"), "warning_fill": Color("#fff5dc"),
}
const DARK := {
	"map_bg": Color("#101823"), "map_grid": Color("#233142"), "map_sidewalk": Color("#34475e"),
	"surface": Color("#151c27"), "card": Color("#202a39"), "panel": Color("#283446"),
	"border": Color("#45566c"), "text": Color("#e8eff9"), "muted": Color("#aebed0"),
	"accent": Color("#79e0ce"), "accent_fill": Color("#254840"), "hover": Color("#35455d"),
	"disabled": Color("#232d3d"), "disabled_text": Color("#8696aa"),
	"danger": Color("#ff9eaa"), "danger_fill": Color("#482831"),
	"warning": Color("#f6ce85"), "warning_fill": Color("#443620"),
}


static func box(fill: Color, border: Color, padding: float = 8.0, radius: int = 6, shadow: int = 0) -> StyleBoxFlat:
	var style := StyleBoxFlat.new()
	style.bg_color = fill
	style.border_color = border
	style.set_border_width_all(1 if border.a > 0.0 else 0)
	style.set_corner_radius_all(radius)
	style.set_content_margin_all(padding)
	style.shadow_size = shadow
	style.shadow_offset = Vector2(0, 2)
	style.shadow_color = Color(0, 0, 0, 0.15)
	return style


static func build(mode: String) -> Theme:
	var dark := mode == "dark"
	var p := DARK if dark else LIGHT
	var t := Theme.new()
	var normal := box(p.panel, p.border, 4)
	normal.content_margin_left = 10
	normal.content_margin_right = 10
	var hover_fill: Color = p.hover.darkened(0.05) if not dark else p.hover.lightened(0.07)
	var hover_border: Color = p.border.lerp(p.accent, 0.55)
	var hover := _recolor(normal, hover_fill, hover_border)
	var pressed := _recolor(normal, p.accent_fill, p.accent)
	var disabled := _recolor(normal, p.disabled, p.border)
	var focus := box(Color.TRANSPARENT, p.accent, 4)
	focus.set_border_width_all(2)
	var states := {"normal": normal, "hover": hover, "pressed": pressed, "hover_pressed": pressed, "disabled": disabled, "focus": focus}
	var hover_fg: Color = p.text.lerp(p.accent, 0.35)
	for theme_type in ["Button", "MenuButton", "OptionButton", "CheckButton", "CheckBox"]:
		for state in states:
			t.set_stylebox(state, theme_type, states[state])
		_button_colors(t, theme_type, p.text, p.disabled_text)
		t.set_color("font_hover_color", theme_type, hover_fg)
		t.set_color("icon_hover_color", theme_type, hover_fg)
	for entry in [["ToolbarButton", "Button", 6.0], ["TitleMenu", "MenuButton", 3.0]]:
		t.set_type_variation(entry[0], entry[1])
		for state in states:
			var style: StyleBoxFlat = states[state].duplicate()
			style.content_margin_left = entry[2]
			style.content_margin_right = entry[2]
			t.set_stylebox(state, entry[0], style)
	_action(t, "RunToolbarButton", "ToolbarButton", p.accent_fill if dark else Color("#ccfbf1"), p.accent if dark else Color("#0f766e"), Color("#0d9488"), p.accent if dark else Color("#5eead4"))
	_action(t, "PauseToolbarButton", "ToolbarButton", p.danger_fill, p.danger if dark else Color("#b91c1c"), Color("#dc2626"), p.danger if dark else Color("#fca5a5"))
	_action(t, "PrimaryButton", "Button", Color("#126c63"), Color.WHITE, Color("#095a53"), Color("#126c63"))
	for type in ["WindowButton", "WindowCloseButton"]:
		t.set_type_variation(type, "Button")
		t.set_stylebox("normal", type, box(Color.TRANSPARENT, Color.TRANSPARENT, 0))
		for state in ["hover", "pressed", "hover_pressed"]:
			t.set_stylebox(state, type, box(Color("#be234d") if type == "WindowCloseButton" else p.hover, Color.TRANSPARENT, 0))
		_button_colors(t, type, p.text, p.disabled_text)
		if type == "WindowCloseButton":
			for state in ["hover", "pressed", "hover_pressed"]:
				t.set_color("icon_%s_color" % state, type, Color.WHITE)
	t.set_type_variation("PanelIconButton", "Button")
	t.set_stylebox("normal", "PanelIconButton", box(Color.TRANSPARENT, Color.TRANSPARENT, 4, 5))
	t.set_stylebox("hover", "PanelIconButton", box(p.hover.darkened(0.06) if not dark else p.hover.lightened(0.08), Color(p.accent, 0.45), 4, 5))
	for state in ["pressed", "hover_pressed"]:
		t.set_stylebox(state, "PanelIconButton", box(p.accent_fill, p.accent, 4, 5))
	_button_colors(t, "PanelIconButton", p.muted, p.disabled_text)
	t.set_color("icon_hover_color", "PanelIconButton", p.accent)
	t.set_color("icon_pressed_color", "PanelIconButton", p.accent)
	t.set_color("icon_hover_pressed_color", "PanelIconButton", p.accent)

	t.set_type_variation("PanelCloseButton", "Button")
	t.set_stylebox("normal", "PanelCloseButton", box(Color.TRANSPARENT, Color.TRANSPARENT, 4, 5))
	t.set_stylebox("hover", "PanelCloseButton", box(Color(p.danger, 0.14) if not dark else Color(p.danger, 0.24), Color(p.danger, 0.45), 4, 5))
	for state in ["pressed", "hover_pressed"]:
		t.set_stylebox(state, "PanelCloseButton", box(p.danger, p.danger, 4, 5))
	_button_colors(t, "PanelCloseButton", p.muted, p.disabled_text)
	t.set_color("icon_hover_color", "PanelCloseButton", p.danger)
	t.set_color("icon_pressed_color", "PanelCloseButton", Color.WHITE)
	t.set_color("icon_hover_pressed_color", "PanelCloseButton", Color.WHITE)
	for checked in [true, false]:
		var name := "checked" if checked else "unchecked"
		t.set_icon(name, "CheckButton", _switch_texture(Color("#16847a") if checked else p.border, checked))
		t.set_icon(name + "_disabled", "CheckButton", _switch_texture(p.disabled_text, checked))
	t.set_type_variation("CommandRow", "Button")
	t.set_stylebox("normal", "CommandRow", box(Color.TRANSPARENT, Color.TRANSPARENT, 8))
	t.set_stylebox("hover", "CommandRow", box(p.hover, Color.TRANSPARENT, 8))
	t.set_stylebox("pressed", "CommandRow", box(p.accent_fill, p.accent, 8))
	t.set_type_variation("CommandSelected", "CommandRow")
	for state in ["normal", "hover"]:
		t.set_stylebox(state, "CommandSelected", t.get_stylebox("pressed", "CommandRow"))
	t.set_type_variation("ShortcutLabel", "MutedLabel")
	var badge := box(p.surface, Color.TRANSPARENT, 0, 4)
	badge.content_margin_left = 5
	badge.content_margin_right = 5
	t.set_stylebox("normal", "ShortcutLabel", badge)
	var line := StyleBoxLine.new()
	line.color = p.border
	t.set_stylebox("separator", "HSeparator", line)
	t.set_stylebox("separator", "PopupMenu", line)
	t.set_stylebox("panel", "PopupMenu", box(p.card, p.border, 5, 6, 5))
	t.set_stylebox("hover", "PopupMenu", hover)
	t.set_color("font_color", "PopupMenu", p.text)
	t.set_color("font_hover_color", "PopupMenu", p.text)
	for suffix in ["accelerator", "separator", "disabled"]:
		t.set_color("font_%s_color" % suffix, "PopupMenu", p.muted)
	var chevron := _svg('<path d="m3 5 3 3 3-3" fill="none" stroke="%s" stroke-width="1.4"/>' % ("#" + p.text.to_html(false)), 12, 12)
	t.set_icon("clear", "LineEdit", _svg('<path d="m3 3 6 6m0-6-6 6" fill="none" stroke="%s" stroke-width="1.4"/>' % ("#" + p.muted.to_html(false)), 12, 12))
	t.set_color("clear_button_color", "LineEdit", Color.WHITE)
	t.set_color("clear_button_color_pressed", "LineEdit", Color.WHITE)
	t.set_icon("arrow", "OptionButton", chevron)
	t.set_icon("submenu", "PopupMenu", _svg('<path d="m5 3 3 3-3 3" fill="none" stroke="#%s" stroke-width="1.4"/>' % p.text.to_html(false), 12, 12))
	for checked in [false, true]:
		var icon_name := "checked" if checked else "unchecked"
		var circle_name := "radio_" + icon_name
		for inactive in [false, true]:
			var color: Color = p.disabled_text if inactive else p.accent
			var suffix := "_disabled" if inactive else ""
			var square := '<rect x="2" y="2" width="12" height="12" rx="2" fill="none" stroke="#%s"/>' % color.to_html(false)
			var circle := '<circle cx="8" cy="8" r="6" fill="none" stroke="#%s"/>' % color.to_html(false)
			if checked:
				square += '<path d="m4.6 8 2.2 2.4 4.6-4.8" fill="none" stroke="#%s" stroke-width="1.5"/>' % color.to_html(false)
				circle += '<circle cx="8" cy="8" r="3" fill="#%s"/>' % color.to_html(false)
			var check_icon := _svg(square, 16, 16)
			var radio_icon := _svg(circle, 16, 16)
			t.set_icon(icon_name + suffix, "CheckBox", check_icon)
			t.set_icon(circle_name + suffix, "CheckBox", radio_icon)
			t.set_icon(icon_name + suffix, "PopupMenu", check_icon)
			t.set_icon(circle_name + suffix, "PopupMenu", radio_icon)
	t.set_stylebox("panel", "TooltipPanel", box(p.card, p.border, 6))
	t.set_color("font_color", "TooltipLabel", p.text)
	t.set_color("font_color", "Label", p.text)
	for entry in [["MutedLabel", p.muted], ["AccentLabel", p.accent], ["WarningLabel", p.warning], ["DangerLabel", p.danger]]:
		t.set_type_variation(entry[0], "Label")
		t.set_color("font_color", entry[0], entry[1])
	t.set_stylebox("normal", "LineEdit", normal)
	t.set_stylebox("read_only", "LineEdit", disabled)
	t.set_stylebox("focus", "LineEdit", focus)
	for entry in [["font_color", p.text], ["font_uneditable_color", p.disabled_text], ["font_placeholder_color", p.muted],
		["caret_color", p.accent], ["selection_color", p.accent_fill], ["font_selected_color", p.text]]:
		t.set_color(entry[0], "LineEdit", entry[1])
	var rail := box(p.border, Color.TRANSPARENT, 0, 4)
	rail.content_margin_top = 3
	rail.content_margin_bottom = 3
	t.set_stylebox("slider", "HSlider", rail)
	t.set_stylebox("grabber_area", "HSlider", _recolor(rail, p.accent_fill, Color.TRANSPARENT))
	t.set_stylebox("grabber_area_highlight", "HSlider", _recolor(rail, p.accent, Color.TRANSPARENT))
	for state in ["grabber", "grabber_highlight", "grabber_disabled"]:
		var color: Color = p.disabled_text if state == "grabber_disabled" else p.accent
		t.set_icon(state, "HSlider", _svg('<circle cx="7" cy="7" r="5" fill="#%s"/>' % color.to_html(false), 14, 14))
	t.set_stylebox("background", "ProgressBar", rail)
	t.set_stylebox("fill", "ProgressBar", _recolor(rail, p.accent, Color.TRANSPARENT))
	t.set_color("font_color", "ProgressBar", p.text)
	t.set_stylebox("panel", "PanelContainer", box(p.card, p.border, 8))
	for entry in [["TitleBar", p.surface, 8, 0, 0], ["SettingsCard", p.card, 12, 6, 5],
		["FloatingCard", p.card, 9, 6, 4], ["InputCard", p.card, 16, 10, 6],
		["LauncherCard", p.card, 22, 12, 6], ["LauncherTile", p.surface, 14, 8, 0],
		["HintCard", p.surface, 6, 6, 0], ["StatusCard", p.card, 4, 6, 0],
		["WarningCard", p.warning_fill, 10, 6, 0], ["DangerCard", p.danger_fill, 9, 6, 0],
		["CommandCard", p.card, 10, 6, 8], ["CriticalCard", Color("#a51d2e"), 9, 6, 0],
		["WindowOutline", Color.TRANSPARENT, 0, 0, 0]]:
		t.set_type_variation(entry[0], "PanelContainer")
		var style := box(entry[1], p.border, entry[2], entry[3], entry[4])
		if entry[0] == "TitleBar":
			style.content_margin_left = 12
			style.content_margin_right = 12
			style.set_border_width_all(0)
			style.border_width_bottom = 1
		elif entry[0] in ["HintCard", "StatusCard"]:
			style.content_margin_left = 8
			style.content_margin_right = 8
		t.set_stylebox("panel", entry[0], style)
	for entry in [["InfoBubble", p.accent_fill, p.accent], ["WarningBubble", p.warning_fill, p.warning], ["DangerBubble", p.danger_fill, p.danger]]:
		t.set_type_variation(entry[0], "PanelContainer")
		var bubble := box(entry[1], entry[2], 5, 8)
		bubble.border_width_left = 3
		bubble.content_margin_left = 10
		bubble.content_margin_right = 12
		t.set_stylebox("panel", entry[0], bubble)
	for key in p:
		t.set_color(key, "Movara", p[key])
	return t


static func _button_colors(t: Theme, type: String, foreground: Color, disabled: Color) -> void:
	for prefix in ["font_color", "font_hover_color", "font_pressed_color", "font_hover_pressed_color", "font_focus_color",
		"icon_normal_color", "icon_hover_color", "icon_hover_pressed_color", "icon_pressed_color", "icon_focus_color"]:
		t.set_color(prefix, type, foreground)
	t.set_color("font_disabled_color", type, disabled)
	t.set_color("icon_disabled_color", type, disabled)


static func _action(t: Theme, type: String, base: String, fill: Color, foreground: Color, active: Color, border: Color) -> void:
	t.set_type_variation(type, base)
	var normal: StyleBoxFlat = t.get_stylebox("normal", base)
	t.set_stylebox("normal", type, _recolor(normal, fill, border))
	t.set_color("font_color", type, foreground)
	t.set_color("icon_normal_color", type, foreground)
	for state in ["hover", "pressed", "hover_pressed"]:
		t.set_stylebox(state, type, _recolor(normal, active, active))
		t.set_color("font_%s_color" % state, type, Color.WHITE)
		t.set_color("icon_%s_color" % state, type, Color.WHITE)


static func _recolor(style: StyleBoxFlat, fill: Color, border: Color) -> StyleBoxFlat:
	var variant := style.duplicate() as StyleBoxFlat
	variant.bg_color = fill
	variant.border_color = border
	return variant


static func _switch_texture(track: Color, checked: bool) -> ImageTexture:
	return _svg('<rect x="1" y="1" width="34" height="18" rx="9" fill="#%s"/><circle cx="%d" cy="10" r="6.8" fill="white"/>' % [track.to_html(false), 26 if checked else 10], 36, 20)


static func _svg(content: String, width: int, height: int) -> ImageTexture:
	var image := Image.new()
	var svg := '<svg xmlns="http://www.w3.org/2000/svg" width="%d" height="%d">%s</svg>' % [width, height, content]
	if image.load_svg_from_string(svg) != OK:
		push_error("Could not rasterize theme icon")
		return null
	return ImageTexture.create_from_image(image)
