extends RefCounted
class_name VehicleProfiles

const LIGHT_GROUPS := ["headlights", "brake", "left_blinker", "right_blinker", "reverse"]
const CLUSTER_STYLES := ["wide_oled", "twin_dial"]

# Lamp centers measured on the normalized nose and tail of the CARLA meshes.
# The exported material slots are unnamed and some combine glass and bodywork.
# Nominal body lengths and lamp mounts in normalized vehicle space (+X forward).
const CARLA_FLEET_LENGTHS := {
	"actrosfiretruck": 8.58, "ambulance": 6.36, "carlacola": 8.00, "europeanhgv": 7.92,
	"mercedessprinter": 5.92, "volkswagent2": 4.44, "cybertruck": 6.27,
	"dodgecharger": 5.01, "fordcrown01": 5.37, "teslamodel3ue58": 4.72,
}

const CARLA_LAMP_CENTERS := {
	"actrosfiretruck": [Vector3(4.23, 0.96, 1.01), Vector3(-4.25, 0.77, 1.04)],
	"ambulance": [Vector3(3.08, 0.93, 0.84), Vector3(-3.15, 0.86, 1.04)],
	"carlacola": [Vector3(3.92, 0.92, 1.00), Vector3(-3.95, 0.83, 1.04)],
	"europeanhgv": [Vector3(3.88, 0.93, 1.00), Vector3(-3.91, 0.82, 1.04)],
	"mercedessprinter": [Vector3(2.86, 0.89, 0.77), Vector3(-2.90, 1.03, 0.84)],
	"volkswagent2": [Vector3(2.14, 0.90, 0.69), Vector3(-2.17, 0.69, 0.74)],
	"cybertruck": [Vector3(3.02, 0.97, 0.79), Vector3(-3.05, 0.96, 0.82)],
	"dodgecharger": [Vector3(2.40, 0.68, 0.74), Vector3(-2.45, 0.73, 0.72)],
	"fordcrown01": [Vector3(2.59, 0.71, 0.74), Vector3(-2.62, 0.72, 0.75)],
	"audia2": [Vector3(1.727, 0.743, 0.61), Vector3(-1.789, 0.843, 0.68)],
	"audietron": [Vector3(2.134, 0.884, 0.75), Vector3(-2.045, 0.954, 0.78)],
	"bmwgrantourer": [Vector3(2.061, 0.779, 0.80), Vector3(-2.208, 0.949, 0.77)],
	"citroenc3": [Vector3(1.834, 0.807, 0.65), Vector3(-1.875, 0.967, 0.67)],
	"jeepwranglerrubicon": [Vector3(1.668, 0.977, 0.42), Vector3(-1.640, 0.987, 0.71)],
	"kianiro": [Vector3(1.956, 0.776, 0.71), Vector3(-2.042, 0.896, 0.74)],
	"lincolnmkz": [Vector3(2.127, 0.729, 0.72), Vector3(-2.371, 0.769, 0.67)],
	"mercedesccc": [Vector3(2.087, 0.721, 0.71), Vector3(-2.070, 0.821, 0.68)],
	"minicooper": [Vector3(1.714, 0.928, 0.74), Vector3(-2.100, 0.858, 0.78)],
	"mitsubishifusorosa": [Vector3(3.893, 0.900, 0.97), Vector3(-4.026, 1.060, 1.12)],
	"nissanmicra": [Vector3(1.589, 0.839, 0.61), Vector3(-1.742, 0.899, 0.67)],
	"nissanpatrol": [Vector3(2.348, 1.040, 0.88), Vector3(-2.379, 1.160, 0.94)],
	"seatleon": [Vector3(1.891, 0.767, 0.69), Vector3(-1.987, 0.877, 0.69)],
	"toyotaprius": [Vector3(2.144, 0.808, 0.66), Vector3(-2.197, 0.978, 0.65)],
	"crossbike": [Vector3(0.53, 0.99, 0.0), Vector3(-0.58, 0.79, 0.0)],
	"leisurebike": [Vector3(0.44, 0.96, 0.0), Vector3(-0.82, 0.63, 0.0)],
	"roadbike": [Vector3(0.53, 0.89, 0.0), Vector3(-0.63, 0.76, 0.0)],
	"vespa": [Vector3(0.44, 1.12, 0.0), Vector3(-0.84, 0.63, 0.0)],
	"yamaha": [Vector3(0.89, 0.96, 0.0), Vector3(-1.14, 0.78, 0.0)],
	"harley": [Vector3(0.60, 0.98, 0.0), Vector3(-1.11, 0.74, 0.0)],
	"kawasakininja": [Vector3(0.91, 0.87, 0.0), Vector3(-0.99, 0.77, 0.0)],
}

# Cluster anchors are on the measured driver-facing instrument surfaces.
# Selectors use the imported mesh name and optional surface material, separated by |.
# A leading < or > restricts a shared lens mesh to the left or right side.
# Lift measured lens surfaces through overlapping bodywork or outer glass.
const PROFILES := {
	"small_car": {"lights": ["*|SmallCar_Headlights", "*|SmallCar_Stop_Light", "*|SmallCar_Turn_Signal_L", "*|SmallCar_Turn_Signal_R", "*|SmallCar_Reverse_Light"]},
	"hatchback": {"lights": ["*|Headlights", "*|Stop_Lights", "*|Turn_Signal_L", "*|Turn_Signal_R", "*|Reverse_Lights"]},
	"taxi": {"lamp_lift": 0.014, "lights": ["*|Headlights", "*|Brake_Light", "*|Turn_Signal_L", "*|Turn_Signal_R", "*|Reverse_Light"]},
	"van": {"lamp_lift": 0.014, "lights": [{"surfaces": ["*|HeadLight"], "lift": 0.0}, "*|BrakeLight", "*|TurnSignalL", "*|TurnSignalR", "*|ReverseLight"]},
	"bus": {"lights": ["*|Headlight", "*|Brake_Light", "*|Turn_Signal_L", "*|Turn_Signal_R", "*|Reverse_Light"]},
	"truck_2t": {"lights": ["*|head_Light", "*|brake_Light", "*|turn_signal_L", "*|turn_signal_R", "*|reverse_Light"]},
	"lexus_rx450h": {
		"lights": ["HeadLight|HeadLight", "BreakLight", "TurnSignalL|TurnSignalL", "TurnSignalR|TurnSignalR", "ReverseLight"],
		"cockpit": {
			"eye": Vector3(0.094, 1.47, -0.502), "wheel": Vector3(0.384, 1.091, -0.502), "wheel_parts": ["SteeringWheel"],
			"wheel_authored_axis": true, "wheel_scale": 0.78, "glass": ["BodyCar|Window"],
			"mirrors": {
				"center": {"position": Vector3(0.505, 1.466, -0.083), "yaw_deg": -3.0, "size": Vector2(0.185, 0.046), "housing": AABB(Vector3(0.502, 1.434, -0.122), Vector3(0.023, 0.064, 0.239))},
				"left": {"surface": "BodyCar|Mirror", "camera": Vector3(0.56, 1.25, -1.09)},
				"right": {"surface": "BodyCar|Mirror", "camera": Vector3(0.56, 1.25, 1.09)},
			},
			"cluster": {"position": Vector3(0.750, 1.145, -0.502), "size": Vector2(0.301, 0.112), "tilt_deg": -34.0, "style": "wide_oled"},
		},
	},
	"corolla_e180": {
		"bounds": AABB(Vector3(-1.01836, -0.00619, -2.17172), Vector3(2.03672, 1.38144, 4.34340)),
		"lights": ["*frontlights_klosz_*", "corolla_e180_body_Material_003_*", {"surfaces": ["<*frontlights_Material_014_*"], "lift": 0.048, "extra_mounts": [Vector3(-1.995, 0.832, -0.665)], "size": Vector2(0.092, 0.028)},
			{"surfaces": [">*frontlights_Material_014_*"], "lift": 0.048, "extra_mounts": [Vector3(-1.995, 0.832, 0.665)], "size": Vector2(0.092, 0.028)}, {"mounts": [Vector3(-2.052, 0.799, -0.57), Vector3(-2.052, 0.799, 0.57)], "size": Vector2(0.09, 0.04)}],
		"cockpit": {
			"eye": Vector3(0.10, 1.141, -0.359), "wheel": Vector3(0.535, 0.849, -0.359), "wheel_parts": ["corolla_e180_steering_wheel_*"], "glass": ["corolla_e180_windows_*"],
			"mirrors": {
				"left": {"surface": "corolla_e180_body_miror_*", "camera": Vector3(0.65, 0.997, -1.03)},
				"right": {"surface": "corolla_e180_body_miror_*", "camera": Vector3(0.65, 0.997, 1.03)},
				"center": {"position": Vector3(0.432, 1.173, -0.001), "surface": "corolla_e180_interior1_miror_*", "housing_parts": ["corolla_e180_interior1_miror_*"]},
			},
			"cluster": {"position": Vector3(0.824, 0.905, -0.359), "size": Vector2(0.284, 0.095), "tilt_deg": -7.0, "style": "twin_dial"},
		},
	},
	"mmc_small_suv": {
		"bounds": AABB(Vector3(-0.97733, -0.80460, -2.14494), Vector3(1.95466, 1.55872, 4.19416)),
		"lights": [["headlight-led-*_headligth-lines_*"], "taillight-trunk-led-*_Glass - Red_0", ["headlight-frame-left_*lines_*", "taillight-body-led-left_*Red_0"], ["headlight-frame-right_*lines_*", "taillight-body-led-right_*Red_0"], {"mounts": [Vector3(-1.96, 1.065, -0.52), Vector3(-1.96, 1.065, 0.52)], "size": Vector2(0.08, 0.025)}],
		"cockpit": {
			"eye": Vector3(0.0279, 1.295, -0.369), "wheel": Vector3(0.389, 1.021, -0.369), "wheel_parts": ["steering-wheel_interior_*"], "wheel_trim_x": 0.42,
			"glass": ["glass-windshield_*", "glass-*|Glass_ext-tinted"],
			"mirrors": {
				"left": {"surface": "mirror-left_mirror_*", "camera": Vector3(0.59, 1.15, -0.974)},
				"right": {"surface": "mirror-right_mirror_*", "camera": Vector3(0.59, 1.15, 0.974)},
				"center": {"position": Vector3(0.253, 1.421, 0.0), "size": Vector2(0.171, 0.053), "pitch_deg": 8.0, "housing_parts": ["rearview-mirror-intern_interior_*"]},
			},
			"cluster": {"position": Vector3(0.556, 1.10, -0.369), "size": Vector2(0.267, 0.094), "tilt_deg": -6.0, "style": "twin_dial"},
		},
	},
	"passat_b5": {
		"bounds": AABB(Vector3(-1.08092, -0.86985, -2.53837), Vector3(2.13544, 1.89531, 5.13581)),
		"lights": ["GlassFaraFront*1_front_*", "GlassMarkerBack*_brake_*", ["GlassTurnFrontLeft_*", "GlassMarkerBackLeft_*left_*"], ["GlassTurnFrontRight_*", "GlassMarkerBackRight_*right_*"], "GlassReverse*"],
		"cockpit": {
			"eye": Vector3(0.1005, 1.305, -0.415), "wheel": Vector3(0.5115, 0.985, -0.415), "wheel_parts": ["SteeringWheel"], "glass": ["GlassWindow*_window_*"],
			"mirrors": {
				"left": {"surface": "MirrorLeftMesh_zerkaloL_*", "camera": Vector3(0.66, 1.15, -1.066)},
				"right": {"surface": "MirrorRightMesh_zerkaloR_*", "camera": Vector3(0.66, 1.15, 1.066)},
				"center": {"position": Vector3(0.519, 1.392, 0.0), "size": Vector2(0.183, 0.047), "yaw_deg": -13.5, "pitch_deg": 0.6},
			},
			"cluster": {"position": Vector3(0.783, 1.017, -0.424), "size": Vector2(0.289, 0.119), "tilt_deg": -8.0, "style": "twin_dial", "stock_needles": ["arrowSpeed_*", "arrowTahom_*"]},
		},
	},
	"honda_e": {
		"forward_axis": "-X", "units": 0.01,
		"bounds": AABB(Vector3(-77.49524, -0.96907, -112.636), Vector3(433.5266, 152.2149, 225.2721)),
		"lights": ["LUZ_circuloLuzFarosDelanteros_*", "LUZ_circuloLuzFarosTrasero_*", {"surfaces": ["<IntermitenteRetrovisorLateral_*"], "extra_mounts": [Vector3(1.926, 0.692, -0.56), Vector3(-1.805, 0.771, -0.56)], "size": Vector2(0.073, 0.024)},
			{"surfaces": [">IntermitenteRetrovisorLateral_*"], "extra_mounts": [Vector3(1.926, 0.692, 0.56), Vector3(-1.805, 0.771, 0.56)], "size": Vector2(0.073, 0.024)}, "BackWardLights_*"],
		"cockpit": {
			"eye": Vector3(-0.0273, 1.28, -0.330), "wheel": Vector3(0.3912, 0.9942, -0.3301),
			"wheel_parts": ["*_SteeringWheel_*", "HondaLogoVolante_*", "BlackVolante_*"], "wheel_exclude": ["Intermitentes*", "BolaIntermitentes*"],
			"glass": ["FrontWindshield_Cristal_*", "CristalLateral*_Cristal*", "CristalTrasero_CristalTintado_*"],
			"mirrors": {
				"left": {"surface": "PantallasRetrovisores_RetroScreens_*", "camera": Vector3(0.70, 0.95, -0.88)},
				"right": {"surface": "PantallasRetrovisores_RetroScreens_*", "camera": Vector3(0.70, 0.95, 0.88)},
				"center": {"position": Vector3(0.386, 1.339, -0.009), "surface": "CristalRetrovisorCentral_CenterRetro_*", "housing_parts": ["CristalRetrovisorCentral_CenterRetro_*", "RetrovisorCentral_Plastic*"]},
			},
			"cluster": {"position": Vector3(0.620, 1.053, -0.309), "size": Vector2(0.292, 0.132), "style": "wide_oled"},
		},
	},
	"volvo_s90": {
		"lights": ["Emitters Headlight_*", {"surfaces": ["Diffusers Taillight_Translucent_Glass_*", "Diffuser TrunkTaillight_Translucent_Glass_*"], "lift": 0.035}, ["<Glass Turnsignal_turnsignal_*", "<Diffuser 3 Taillight_*", "<MIrrorTurnSignal Glass_*"], [">Glass Turnsignal_turnsignal_*", ">Diffuser 3 Taillight_*", ">MIrrorTurnSignal Glass_*"], "Diffuser ReverseLight_*"],
		"cockpit": {
			"eye": Vector3(0.137, 1.173, -0.386), "wheel": Vector3(0.56, 0.842, -0.386), "wheel_parts": ["SteeringWheel_Steeringwheel_*", "SteeringWheel Emblem_*"],
			"glass": ["Windsheild*|Glass", "*DoorGlass*|Glass", "QuarterpanelGlass*|Glass", "SpeedoGlass|Glass", "SpeedoGlass_*"],
			"mirrors": {
				"left": {"surface": "MIrror_Chrome_*", "camera": Vector3(0.56, 1.06, -1.003)},
				"right": {"surface": "MIrror_Chrome_*", "camera": Vector3(0.56, 1.06, 1.003)},
				"center": {"position": Vector3(0.389, 1.256, 0.0), "size": Vector2(0.176, 0.040), "yaw_deg": -9.0, "pitch_deg": 8.5, "housing_parts": ["RearviewMirror_Shell_*"]},
			},
			"cluster": {"position": Vector3(0.785, 0.896, -0.389), "size": Vector2(0.336, 0.141), "tilt_deg": 8.5, "style": "wide_oled"},
		},
	},
}


static func source_profile(id: String, overrides: Dictionary = {}) -> Dictionary:
	var profile: Dictionary = PROFILES.get(id, {}).duplicate(true)
	var lights: Dictionary = {}
	var entries: Array = profile.get("lights", [])
	for index in entries.size():
		var entry: Variant = entries[index]
		lights[LIGHT_GROUPS[index]] = entry if entry is Dictionary else {"surfaces": entry if entry is Array else [entry]}
	if CARLA_LAMP_CENTERS.has(id):
		var centers: Array = CARLA_LAMP_CENTERS[id]
		lights = two_wheeler_lights(centers[0], centers[1]) if centers[0].z == 0.0 else _carla_car_lights(centers[0], centers[1])
	profile["lights"] = lights
	profile["forward_axis"] = profile.get("forward_axis", "-Z" if id == "ferrari_458" else "+Z")
	profile["units"] = profile.get("units", 1.0)
	var result := _merge(profile, overrides)
	var light_overrides: Dictionary = overrides.get("lights", {})
	for group in result["lights"]:
		var rule: Dictionary = result["lights"][group]
		if rule.has("mounts"):
			rule["explicit_mounts"] = true
			var override: Dictionary = light_overrides.get(group, {})
			if override.has("mounts") and not override.has("surfaces"):
				rule.erase("surfaces")
	return result


static func _carla_car_lights(front: Vector3, rear: Vector3) -> Dictionary:
	var front_turn := front + Vector3(0.0, -0.039, 0.0)
	var rear_turn := rear + Vector3(0.0, -0.039, 0.0)
	var reverse := rear + Vector3(0.0, -0.078, 0.0)
	return {
		"headlights": {
			"surfaces": ["*|M_*_FrontLight*", "*|M_*_LightFront*", "*|M_*_LightsFront*", "*|M_*_HeadLights*"],
			"x_sign": 1, "mounts": [_mirror_lamp(front), front], "size": Vector2(0.14, 0.035),
		},
		"brake": {
			"surfaces": ["*|M_*_BackLight*", "*|M_*_LightBack*", "*|M_*_LightsBack*", "*|M_*_RearLight*", "*|M_BMWGranTourer_HeadLights"],
			"x_sign": -1, "mounts": [_mirror_lamp(rear), rear], "size": Vector2(0.13, 0.035),
		},
		"left_blinker": {"mounts": [_mirror_lamp(front_turn), _mirror_lamp(rear_turn)], "size": Vector2(0.09, 0.024)},
		"right_blinker": {"mounts": [front_turn, rear_turn], "size": Vector2(0.09, 0.024)},
		"reverse": {"mounts": [_mirror_lamp(reverse), reverse], "size": Vector2(0.08, 0.022)},
	}


static func _mirror_lamp(point: Vector3) -> Vector3:
	return Vector3(point.x, point.y, -point.z)


static func two_wheeler_lights(front: Vector3, rear: Vector3) -> Dictionary:
	return {
		"headlights": {"surfaces": ["*|MI_*_FrontLamp*"], "x_sign": 1, "mounts": [front], "size": Vector2(0.08, 0.05)},
		"brake": {"mounts": [rear], "size": Vector2(0.07, 0.035)},
		"left_blinker": {"mounts": [front + Vector3(0, -0.03, -0.11), rear + Vector3(0, -0.02, -0.10)], "size": Vector2(0.046, 0.026)},
		"right_blinker": {"mounts": [front + Vector3(0, -0.03, 0.11), rear + Vector3(0, -0.02, 0.10)], "size": Vector2(0.046, 0.026)},
		"reverse": {"mounts": []},
	}


static func resolve(profile: Dictionary, bounds: AABB) -> Dictionary:
	var front := bounds.end.x
	var rear := bounds.position.x
	var y := bounds.position.y + bounds.size.y * 0.42
	var z := bounds.size.z * 0.36
	var defaults := {
		"headlights": {"mounts": [Vector3(front, y, -z), Vector3(front, y, z)], "size": Vector2(0.23, 0.085)},
		"brake": {"mounts": [Vector3(rear, y, -z), Vector3(rear, y, z)], "size": Vector2(0.19, 0.08)},
		"left_blinker": {"mounts": [Vector3(front, y - 0.09, -z), Vector3(rear, y - 0.09, -z)], "size": Vector2(0.12, 0.055)},
		"right_blinker": {"mounts": [Vector3(front, y - 0.09, z), Vector3(rear, y - 0.09, z)], "size": Vector2(0.12, 0.055)},
		"reverse": {"mounts": [Vector3(rear, y, -z * 0.61), Vector3(rear, y, z * 0.61)], "size": Vector2(0.09, 0.045)},
	}
	var eye := Vector3(-bounds.size.x * 0.055, bounds.position.y + bounds.size.y * 0.83, -bounds.size.z * 0.18)
	var cockpit := {
		"eye": eye, "wheel": eye + Vector3(0.37, -0.27, 0), "wheel_parts": ["*steering*wheel*"],
		"glass": ["*windshield*", "*window*"],
		"mirrors": {
			"left": {"position": Vector3(bounds.size.x * 0.13, y + 0.32, bounds.position.z), "size": Vector2(0.18, 0.09), "yaw_deg": -15.0},
			"right": {"position": Vector3(bounds.size.x * 0.13, y + 0.32, bounds.end.z), "size": Vector2(0.18, 0.09), "yaw_deg": 15.0},
			"center": {"position": Vector3(bounds.size.x * 0.11, eye.y + 0.13, 0), "size": Vector2(0.18, 0.05)},
		},
		"cluster": {"position": eye + Vector3(0.64, -0.22, 0), "size": Vector2(0.28, 0.11), "tilt_deg": 0.0, "style": "wide_oled"},
	}
	return _merge({"lights": defaults, "cockpit": cockpit}, profile)


static func matches(selector: String, mesh_name: String, material_name: String = "") -> bool:
	var pattern := selector.split("|", true, 1)
	return mesh_name.matchn(pattern[0]) and (pattern.size() == 1 or material_name.matchn(pattern[1]))


static func vec3(value: Variant) -> Vector3:
	if value is Array and value.size() == 3:
		return Vector3(float(value[0]), float(value[1]), float(value[2]))
	return value if value is Vector3 else Vector3.ZERO


static func vec2(value: Variant) -> Vector2:
	if value is Array and value.size() == 2:
		return Vector2(float(value[0]), float(value[1]))
	return value if value is Vector2 else Vector2.ZERO


static func _merge(base: Dictionary, overrides: Dictionary) -> Dictionary:
	var merged := base.duplicate(true)
	for key in overrides:
		var value: Variant = overrides[key]
		if value is Dictionary and merged.get(key) is Dictionary:
			merged[key] = _merge(merged[key], value)
		else:
			merged[key] = value
	return merged


## Resolve source-specific selectors once, before packing the prototype.
## Instances use typed flags, surface slots and signed lamp sides.
static func bind_prototype(root: Node3D, resolved: Dictionary) -> void:
	var cockpit: Dictionary = resolved.cockpit
	for pattern: String in cockpit.wheel_parts:
		for part in root.find_children(pattern, "Node3D", true, false):
			if not cockpit.get("wheel_exclude", []).any(func(excluded: String) -> bool: return String(part.name).matchn(excluded)):
				part.set_meta(&"steering_part", true)
	for pattern: String in cockpit.cluster.get("stock_needles", []):
		for needle in root.find_children(pattern, "MeshInstance3D", true, false):
			needle.set_meta(&"cluster_needle", true)
	for pattern: String in cockpit.mirrors.center.get("housing_parts", []):
		for part in root.find_children(pattern, "MeshInstance3D", true, false):
			part.set_meta(&"mirror_housing", true)
	for node: MeshInstance3D in root.find_children("*", "MeshInstance3D", true, false):
		if node.mesh == null:
			continue
		if cockpit.mirrors.center.has("housing") and node.name == "BodyCar":
			node.set_meta(&"mirror_body", true)
		var lower := node.name.to_lower()
		for token in ["seat", "dash", "doorpanel", "console", "caliper", "disc", "carpet"]:
			if token in lower:
				node.set_meta(&"near_detail", true)
				break
		var slots := {}
		for i in node.mesh.get_surface_count():
			var mat := node.get_active_material(i)
			var label := mat.resource_name if mat else ""
			var key := label.to_lower()
			var slot := {}
			if key == "body" or "whitemetal" in key or key == "mhatchback" or "body_white" in key:
				slot.paint = true
			for selector: String in cockpit.glass:
				if matches(selector, node.name, label):
					slot.glass = true
			for side: String in cockpit.mirrors:
				var mirror: Dictionary = cockpit.mirrors[side]
				if mirror.has("surface") and matches(mirror.surface, node.name, label):
					slot[side] = true
			for group: String in LIGHT_GROUPS:
				for selector: String in resolved.lights[group].get("surfaces", []):
					var side := -1 if selector.begins_with("<") else (1 if selector.begins_with(">") else 0)
					if matches(selector.substr(1) if side else selector, node.name, label):
						slot[group] = side
						break
			if not slot.is_empty():
				slots[i] = slot
		if not slots.is_empty():
			node.set_meta(&"vehicle_slots", slots)
