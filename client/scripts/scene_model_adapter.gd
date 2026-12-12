extends RefCounted
## The sole map boundary that interprets RoadRunner export labels.
## glTF extras use the same movara_* fields as native Godot assets.

const Asset := preload("res://scripts/scene_asset.gd")
const Role := Asset.Role
const Kind := Asset.MaterialKind
const SURFACES := {
	"roads_marking": Role.MARKING, "roads_road": Role.ROAD, "roads_sidewalk": Role.SIDEWALK,
	"roads_curb": Role.CURB, "roads_gutter": Role.GUTTER, "terrain_ground": Role.GROUND,
}


static func _fields(object: Object) -> Dictionary:
	var extras: Variant = object.get_meta(&"extras", {})
	var fields: Dictionary = extras.duplicate() if extras is Dictionary else {}
	for key in [&"movara_role", &"movara_cover", &"movara_signal", &"movara_material"]:
		if object.has_meta(key):
			fields[key] = object.get_meta(key)
	return fields


static func _enum_value(values: Dictionary, value: Variant) -> int:
	if value is String:
		return values.get(value.to_upper(), -1)
	if (value is int or value is float) and values.values().has(int(value)) and int(value) == value:
		return int(value)
	return -1


static func tag_materials(state: GLTFState, road_runner: bool) -> String:
	var materials := state.get_materials()
	var sources: Array = state.json.get("materials", [])
	for i in materials.size():
		var mat := materials[i]
		if mat == null:
			continue
		var fields := _fields(mat)
		if fields.has("movara_material"):
			var kind := _enum_value(Kind, fields.movara_material)
			if kind == -1:
				return "Invalid movara_material at material %d" % i
			Asset.set_material_kind(mat, kind)
		elif road_runner and i < sources.size():
			var pbr: Dictionary = sources[i].get("pbrMetallicRoughness", {})
			if not pbr.has("metallicFactor") and not pbr.has("metallicRoughnessTexture"):
				Asset.set_material_kind(mat, _material_kind(mat.resource_name))
	return ""


static func _material_kind(label: String) -> Asset.MaterialKind:
	# Match a material family, not arbitrary substrings such as "alu" in "value".
	var family := label.to_lower().get_slice("_", 0).rstrip("0123456789")
	match family:
		"glass":
			return Kind.GLASS
		"metal", "iron", "steel", "chrome", "alu", "aluminum", "aluminium":
			return Kind.METAL
		"asphalt", "brick", "bricks", "concrete", "wood", "stone", "bitumen", "rubber", \
		"cement", "dirt", "gravel", "grass", "bark", "leaf", "rock", "cobblestone", \
		"lanemarking", "lanemarkingyellow":
			return Kind.DIELECTRIC
	return Kind.UNKNOWN


static func tag_mesh(mi: MeshInstance3D, road_runner: bool) -> String:
	var fields := _fields(mi)
	fields.merge(_fields(mi.mesh))
	var parent := mi.get_parent()
	if parent != null and not fields.has("movara_role") and not fields.has("movara_signal"):
		var inherited := _fields(parent)
		if inherited.has("movara_role"):
			var inherited_role := _enum_value(Role, inherited.movara_role)
			if inherited_role == -1:
				return "Invalid parent movara_role"
			if Asset.is_surface(inherited_role) or inherited_role == Role.MARKING:
				fields.merge(inherited)
	var role := Role.UNKNOWN
	if not fields.get("movara_signal", {}) is Dictionary:
		return "Invalid movara_signal"
	if not fields.get("movara_cover", true) is bool:
		return "Invalid movara_cover"
	var lens: Dictionary = fields.get("movara_signal", {})
	if fields.has("movara_role"):
		role = _enum_value(Role, fields.movara_role)
		if role == -1 or (role != Role.SIGNAL and fields.has("movara_signal")):
			return "Invalid movara_role"
	elif fields.has("movara_signal"):
		role = Role.SIGNAL
	elif road_runner:
		var key := mi.name.to_lower()
		var parent_key := parent.name.to_lower() if parent != null else ""
		role = _role(key, parent_key)
		if Asset.is_surface(role) and ("signal" in key or "signal" in parent_key):
			fields.get_or_add("movara_cover", false)
	if role == Role.SIGNAL:
		lens = lens.duplicate()
		if road_runner and not lens.has_all(["color", "powered", "pair_id"]):
			lens.merge(_lens(mi.name.to_lower()))
		lens.get_or_add("powered", true)
		lens.get_or_add("pair_id", "")
		if not Asset.valid_signal(lens, true):
			return "Invalid movara_signal"
		Asset.set_signal(mi, lens.color, lens.get("group", ""), lens.powered, lens.pair_id)
	elif role != Role.UNKNOWN or fields.has("movara_role"):
		Asset.set_role(mi, role)
		# A consumed role alone need not block static vegetation batching.
		var extras: Variant = mi.get_meta(&"extras", {})
		if extras is Dictionary and extras.size() == 1 and extras.has("movara_role"):
			mi.remove_meta(&"extras")
	if fields.has("movara_cover"):
		mi.set_meta(&"movara_cover", fields.movara_cover)
	return ""


static func _role(key: String, parent: String) -> Asset.Role:
	if "light_" in key and not _lens(key).is_empty():
		return Role.SIGNAL
	if "signal_post" in key:
		return Role.SIGNAL_POST
	if ("luminaire_head" in key or "streetlamp" in key or "streetlight" in key or "lamp_head" in key) \
			and not ("signal" in key or "mast_arm" in key or "post" in key):
		return Role.STREETLIGHT
	for token: String in SURFACES:
		if token in key or token in parent:
			return Role.MARKING if "marking" in key or "marking" in parent else SURFACES[token]
	if (key.begins_with("bush_") or key.begins_with("azalea") or key.begins_with("hydrangea")) \
			and "lod0" in key and ("foliage" in key or "leaves" in key or "flowers" in key):
		return Role.VEGETATION
	for token in ["bush", "azalea", "hydrangea", "planter", "bollard", "fencepost",
			"woodenfencesupport", "table", "firehydrant"]:
		if token in key:
			return Role.PROP
	if "leaves" in key or "foliage" in key:
		return Role.FOLIAGE
	return Role.UNKNOWN


static func _lens(key: String) -> Dictionary:
	for color: String in ["Red", "Yellow", "Green"]:
		var prefix := "light_%s_" % color.to_lower()
		for state: String in ["on", "off"]:
			if prefix + state in key:
				return {"color": color, "powered": state == "on", "pair_id": key.replace(prefix + state, "")}
	return {}
