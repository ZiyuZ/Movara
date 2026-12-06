extends RefCounted

const CommandPalette := preload("res://scripts/command_palette.gd")
const BRAND_PATH := "res://assets/icons/movara.svg"
const BRAND_NATIVE_WIDTH := 1254.0
const CONTROL_ICONS := {
	"minimize": ["minus", 14], "maximize": ["square", 14],
	"restore": ["copy", 14], "close": ["x", 16], "pin": ["pin", 16],
	"search": ["search", 14], "layers": ["layers", 16], "car": ["car", 16],
	"sun": ["sun", 14], "eye": ["eye", 14], "sliders-horizontal": ["sliders-horizontal", 14],
	"chevron-down": ["chevron-down", 12], "play": ["play", 16], "pause": ["pause", 16],
}


static func load_controls() -> Dictionary[String, Texture2D]:
	var icons: Dictionary[String, Texture2D] = {}
	for name: String in CONTROL_ICONS:
		var spec: Array = CONTROL_ICONS[name]
		icons[name] = CommandPalette.load_lucide_icon(spec[0], Color.WHITE, spec[1])
	return icons


static func add_brand_icon(parent: Control, set_window_icon: bool) -> void:
	var svg := FileAccess.get_file_as_bytes(BRAND_PATH)
	if svg.is_empty():
		return
	if set_window_icon:
		var window_image := Image.new()
		if window_image.load_svg_from_buffer(svg, 128.0 / BRAND_NATIVE_WIDTH) == OK:
			DisplayServer.set_icon(window_image)
	var toolbar_image := Image.new()
	if toolbar_image.load_svg_from_buffer(svg, 44.0 / BRAND_NATIVE_WIDTH) != OK:
		return
	var icon := TextureRect.new()
	icon.texture = ImageTexture.create_from_image(toolbar_image)
	icon.custom_minimum_size = Vector2(22, 22)
	icon.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	icon.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	icon.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	icon.mouse_filter = Control.MOUSE_FILTER_IGNORE
	parent.add_child(icon)

