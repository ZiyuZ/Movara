extends RefCounted
## Stable metadata shared by authored, generated and imported map assets.

## Solid scenery is separate from the suspension rays' road layer.
const OBSTACLE_LAYER := 8

enum Role {
	UNKNOWN, ROAD, SIDEWALK, CURB, GUTTER, GROUND, MARKING, SIGNAL_POST,
	SIGNAL, STREETLIGHT, PROP, FOLIAGE, VEGETATION, MODEL, BUILDING,
}
enum MaterialKind { UNKNOWN, GLASS, METAL, DIELECTRIC }


static func set_role(node: Node, value: Role) -> void:
	node.set_meta(&"movara_role", value)


static func role(node: Node) -> Role:
	return node.get_meta(&"movara_role", Role.UNKNOWN)


static func set_signal(node: Node, color: String, group: String, powered := true, pair_id := "") -> void:
	set_role(node, Role.SIGNAL)
	node.set_meta(&"movara_signal", {
		"color": color, "group": group, "powered": powered, "pair_id": pair_id,
	})


static func signal_data(node: Node) -> Dictionary:
	return node.get_meta(&"movara_signal", {})


static func set_material_kind(material: Material, kind: MaterialKind) -> void:
	material.set_meta(&"movara_material", kind)


static func material_kind(material: Material) -> MaterialKind:
	return material.get_meta(&"movara_material", MaterialKind.UNKNOWN)


static func is_surface(value: Role) -> bool:
	return value in [Role.ROAD, Role.SIDEWALK, Role.CURB, Role.GUTTER, Role.GROUND]


static func valid_signal(lens: Variant, allow_missing_group := false) -> bool:
	if not lens is Dictionary or lens.get("color") not in ["Red", "Yellow", "Green"]:
		return false
	if not lens.get("powered") is bool or not lens.get("pair_id") is String:
		return false
	return (allow_missing_group and not lens.has("group")) or lens.get("group") in ["NorthSouth", "EastWest"]
