extends RefCounted

const SpatialFrame := preload("res://scripts/spatial_frame.gd")

## Lightweight runtime loader and prototype cache for local AWSIM FBX vehicles.
## Falls back cleanly when `.local/assets/manifest.json` is absent.

const PASSENGER_POOL: Array[String] = ["hatchback", "taxi", "van", "small_car"]
const HEAVY_POOL: Array[String] = ["bus", "truck_2t"]
const PEDESTRIAN_ASSETS: Array[String] = ["human_casual", "human_elegant"]
const PEDESTRIAN_HEIGHTS: Array[float] = [1.38, 1.52, 1.62, 1.68, 1.74, 1.79, 1.84]
const COCKPIT_CACHE_VERSION := 2
# Measured in the imported coordinate system, including the centimeter units of Honda e.
const CALIBRATED_COCKPITS := {
	"corolla_e180": {"forward": "+Z", "units": 1.0, "bounds": AABB(Vector3(-1.01836, -0.00619, -2.17172), Vector3(2.03672, 1.38144, 4.34340))},
	"mmc_small_suv": {"forward": "+Z", "units": 1.0, "bounds": AABB(Vector3(-0.97733, -0.80460, -2.14494), Vector3(1.95466, 1.55872, 4.19416))},
	"passat_b5": {"forward": "+Z", "units": 1.0, "bounds": AABB(Vector3(-1.08092, -0.86985, -2.53837), Vector3(2.13544, 1.89531, 5.13581))},
	"honda_e": {"forward": "-X", "units": 0.01, "bounds": AABB(Vector3(-77.49524, -0.96907, -112.636), Vector3(433.5266, 152.2149, 225.2721))},
}
const EGO_ASSET_ID := "lexus_rx450h"
const NPC_PAINT_PALETTE: Array[Color] = [
	Color(0.95, 0.96, 0.98, 1.0), # Pearl White
	Color(0.76, 0.80, 0.85, 1.0), # Metallic Silver
	Color(0.32, 0.48, 0.72, 1.0), # Ocean Blue
	Color(0.74, 0.22, 0.24, 1.0), # Deep Crimson
	Color(0.24, 0.30, 0.42, 1.0), # Midnight Slate
	Color(0.34, 0.56, 0.46, 1.0), # Sage Green
	Color(0.84, 0.76, 0.62, 1.0), # Warm Champagne
	Color(0.82, 0.46, 0.22, 1.0), # Copper Orange
	Color(0.42, 0.45, 0.50, 1.0), # Graphite Grey
]

var _base_dir: String = ""
var _manifest_by_id: Dictionary = {}
var _cockpit_names: Dictionary = {}
var _prototypes: Dictionary = {}
var _loaded_manifest: bool = false


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE:
		for proto in _prototypes.values():
			if is_instance_valid(proto):
				(proto as Node).free()
		_prototypes.clear()


func _ensure_manifest() -> void:
	if _loaded_manifest:
		return
	_loaded_manifest = true
	var project_root := ProjectSettings.globalize_path("res://..").simplify_path()
	var candidates: Array[String] = [
		project_root.path_join(".local/assets"),
		project_root.path_join("assets"),
	]
	for candidate in candidates:
		var manifest_path := candidate.path_join("manifest.json")
		if FileAccess.file_exists(manifest_path):
			var parsed = JSON.parse_string(FileAccess.get_file_as_string(manifest_path))
			if typeof(parsed) == TYPE_DICTIONARY:
				_base_dir = candidate
				for item in parsed.get("assets", []):
					if typeof(item) == TYPE_DICTIONARY and item.has("id") and item.has("model"):
						var id := String(item["id"])
						_manifest_by_id[id] = String(item["model"])
						if item.get("category") in ["ego", "cockpit"]:
							_cockpit_names[id] = item.get("display_name", {"lexus_rx450h": "Lexus RX450h", "car_concept": "Car Concept", "ferrari_458": "Ferrari 458"}.get(id, id.capitalize()))
				return


func has_asset(asset_id: String) -> bool:
	_ensure_manifest()
	if not _manifest_by_id.has(asset_id):
		return false
	return FileAccess.file_exists(_asset_path(asset_id))


func cockpit_models() -> Dictionary:
	_ensure_manifest()
	var models := {}
	for id in _cockpit_names:
		if has_asset(id):
			models[id] = _cockpit_names[id]
	return models


func _asset_path(asset_id: String) -> String:
	return _base_dir.path_join(String(_manifest_by_id[asset_id]))


func pick_npc_asset_id(entity_id: int, footprint_length: float) -> String:
	_ensure_manifest()
	var pool := HEAVY_POOL if footprint_length >= 7.5 else PASSENGER_POOL
	var available: Array[String] = []
	for aid in pool:
		if has_asset(aid):
			available.append(aid)
	if available.is_empty():
		return ""
	return available[absi(entity_id) % available.size()]


static func pedestrian_height(entity_id: int) -> float:
	return PEDESTRIAN_HEIGHTS[posmod(entity_id, PEDESTRIAN_HEIGHTS.size())]


func instantiate_pedestrian(entity_id: int) -> Node3D:
	var index := posmod(entity_id, PEDESTRIAN_ASSETS.size())
	for offset in PEDESTRIAN_ASSETS.size():
		var prototype := _get_or_load_prototype(PEDESTRIAN_ASSETS[(index + offset) % PEDESTRIAN_ASSETS.size()])
		if prototype != null:
			var instance := prototype.duplicate() as Node3D
			instance.scale = Vector3.ONE * (pedestrian_height(entity_id) / float(prototype.get_meta("pose_height")))
			return instance
	return null


func instantiate_vehicle(asset_id: String, target_length: float = 0.0, paint_seed: int = -1) -> Dictionary:
	var proto := _get_or_load_prototype(asset_id)
	if proto == null:
		return {}
	var wrapper := Node3D.new()
	wrapper.name = "VehicleVisual_" + asset_id
	var instance: Node3D = proto.duplicate()
	if target_length > 0.5:
		var proto_len := float(proto.get_meta("model_length", target_length))
		if proto_len > 0.5:
			# Gently clamp scale so models stay natural while fitting lane footprint
			var s := clampf(target_length / proto_len, 0.85, 1.12)
			instance.scale *= s
	wrapper.add_child(instance)

	var rig := {
		"node": wrapper,
		"bounds": Transform3D(instance.basis, instance.position) * (proto.get_meta("model_bounds") as AABB),
		"source_frame": instance.transform * (proto.get_meta("source_frame", Transform3D.IDENTITY) as Transform3D),
		"brake_mats": [] as Array[StandardMaterial3D],
		"reverse_mats": [] as Array[StandardMaterial3D],
		"headlight_mats": [] as Array[StandardMaterial3D],
		"left_blinker_mats": [] as Array[StandardMaterial3D],
		"right_blinker_mats": [] as Array[StandardMaterial3D],
		"body_mats": [] as Array[StandardMaterial3D],
		"body_base_colors": [] as Array[Color],
		"steering_wheel": null,
	}
	_bind_instance_materials(instance, rig)
	if paint_seed >= 0 and asset_id != "taxi" and asset_id != EGO_ASSET_ID:
		var idx := absi(paint_seed * 2654435761) % NPC_PAINT_PALETTE.size()
		var tint := NPC_PAINT_PALETTE[idx]
		var mats: Array = rig["body_mats"]
		var bases: Array = rig["body_base_colors"]
		for i in range(mats.size()):
			var sm := mats[i] as StandardMaterial3D
			if sm != null:
				sm.albedo_color = tint
				bases[i] = tint
	return rig


static func set_lamp_emission(materials: Array, color: Color, energy: float) -> void:
	for material: StandardMaterial3D in materials:
		material.emission = color
		material.emission_energy_multiplier = energy
		material.emission_enabled = energy > 0.0


static func apply_light_signals(
	rig: Dictionary,
	brake_on: bool,
	left_on: bool,
	right_on: bool,
	blink_phase_on: bool
) -> void:
	if rig.is_empty():
		return
	for mat in rig.get("brake_mats", []):
		var sm := mat as StandardMaterial3D
		if sm == null:
			continue
		sm.emission_enabled = brake_on
		if brake_on:
			sm.albedo_color = Color(0.95, 0.10, 0.08, 1.0)
			sm.emission = Color(1.0, 0.08, 0.06, 1.0)
			sm.emission_energy_multiplier = 4.2
		else:
			sm.albedo_color = Color(0.32, 0.05, 0.05, 1.0)
			sm.emission_energy_multiplier = 0.0

	var left_lit := left_on and blink_phase_on
	for mat in rig.get("left_blinker_mats", []):
		var sm := mat as StandardMaterial3D
		if sm == null:
			continue
		sm.emission_enabled = left_lit
		if left_lit:
			sm.albedo_color = Color(1.0, 0.65, 0.08, 1.0)
			sm.emission = Color(1.0, 0.58, 0.04, 1.0)
			sm.emission_energy_multiplier = 4.6
		else:
			sm.albedo_color = Color(0.36, 0.24, 0.06, 1.0)
			sm.emission_energy_multiplier = 0.0

	var right_lit := right_on and blink_phase_on
	for mat in rig.get("right_blinker_mats", []):
		var sm := mat as StandardMaterial3D
		if sm == null:
			continue
		sm.emission_enabled = right_lit
		if right_lit:
			sm.albedo_color = Color(1.0, 0.65, 0.08, 1.0)
			sm.emission = Color(1.0, 0.58, 0.04, 1.0)
			sm.emission_energy_multiplier = 4.6
		else:
			sm.albedo_color = Color(0.36, 0.24, 0.06, 1.0)
			sm.emission_energy_multiplier = 0.0


static func apply_contact_tint(rig: Dictionary, stopped: bool) -> void:
	if rig.is_empty():
		return
	var mats: Array = rig.get("body_mats", [])
	var bases: Array = rig.get("body_base_colors", [])
	for i in range(mini(mats.size(), bases.size())):
		var sm := mats[i] as StandardMaterial3D
		if sm != null:
			sm.albedo_color = Color(0.95, 0.25, 0.25, 1.0) if stopped else bases[i]


func prepare_cockpit(asset_id: String, tree: SceneTree) -> bool:
	if _prototypes.has(asset_id):
		return true
	if not cockpit_models().has(asset_id):
		return false
	var source := _asset_path(asset_id)
	if source.get_extension().to_lower() != "glb" or DisplayServer.get_name() == "headless":
		return _get_or_load_prototype(asset_id) != null
	var loader := Thread.new()
	if loader.start(_load_prototype.bind(asset_id, source, _cockpit_cache_path(asset_id))) != OK:
		return false
	while loader.is_alive():
		await tree.process_frame
	var prototype := loader.wait_to_finish() as Node3D
	if prototype == null:
		return false
	_prototypes[asset_id] = prototype
	return true


func _cockpit_cache_path(asset_id: String) -> String:
	return ProjectSettings.globalize_path("res://../.cache/cockpit").simplify_path().path_join(asset_id + ".scn")


func _get_or_load_prototype(asset_id: String) -> Node3D:
	if _prototypes.has(asset_id):
		return _prototypes[asset_id]
	if not has_asset(asset_id):
		return null
	var full_path := _asset_path(asset_id)
	var cache := _cockpit_cache_path(asset_id) if _cockpit_names.has(asset_id) and full_path.get_extension().to_lower() == "glb" else ""
	var prototype := _load_prototype(asset_id, full_path, cache)
	if prototype != null:
		_prototypes[asset_id] = prototype
	return prototype


func _load_prototype(asset_id: String, full_path: String, cache: String) -> Node3D:
	var stamp := {}
	if not cache.is_empty():
		stamp = {
			"version": COCKPIT_CACHE_VERSION,
			"source": full_path,
			"size": FileAccess.get_size(full_path),
			"mtime": FileAccess.get_modified_time(full_path),
		}
		if FileAccess.file_exists(cache):
			var packed := ResourceLoader.load(cache, "PackedScene", ResourceLoader.CACHE_MODE_IGNORE) as PackedScene
			if packed != null and packed.get_meta("cockpit_source", {}) == stamp:
				return packed.instantiate() as Node3D

	var gltf := full_path.get_extension().to_lower() in ["glb", "gltf"]
	var raw_scene: Node
	if gltf:
		var doc := GLTFDocument.new()
		var state := GLTFState.new()
		if doc.append_from_file(full_path, state) != OK:
			return null
		raw_scene = doc.generate_scene(state)
	else:
		var fbx := FBXDocument.new()
		var state := FBXState.new()
		if fbx.append_from_file(full_path, state) != OK:
			return null
		raw_scene = fbx.generate_scene(state)
	if raw_scene == null or not (raw_scene is Node3D):
		if raw_scene != null:
			raw_scene.free()
		return null

	var raw_3d := raw_scene as Node3D
	if asset_id in PEDESTRIAN_ASSETS:
		var pedestrian := _prepare_pedestrian(raw_3d, full_path.get_base_dir(), asset_id == "human_elegant")
		return pedestrian

	_strip_collider_meshes(raw_3d)
	if not gltf:
		var body_tex := _find_body_texture(full_path.get_base_dir())
		_polish_prototype_materials(raw_3d, body_tex, asset_id == EGO_ASSET_ID)

	# Normalize once at asset import boundary into MovaraEntityLocal (+X fwd, +Y up, -Z left)
	var calibration: Dictionary = CALIBRATED_COCKPITS.get(asset_id, {})
	var forward: String = calibration.get("forward", "-Z" if asset_id == "ferrari_458" else "+Z")
	var units: float = calibration.get("units", 1.0)
	var source_bounds: AABB = calibration.get("bounds", AABB())
	raw_3d.scale *= units
	var norm := SpatialFrame.normalize_entity_asset(raw_3d, forward, "+Y", AABB(source_bounds.position * units, source_bounds.size * units))
	var proto: Node3D = norm["node"]
	proto.name = "Proto_" + asset_id
	var bounds: AABB = norm["bounds"]
	proto.set_meta("model_bounds", bounds)
	if not calibration.is_empty():
		var source_basis := SpatialFrame.asset_alignment_basis(forward).scaled(Vector3.ONE * units)
		var aligned := Transform3D(source_basis, Vector3.ZERO) * source_bounds
		var origin := -aligned.get_center()
		origin.y = -aligned.position.y
		proto.set_meta("source_frame", Transform3D(source_basis, origin))
	proto.set_meta("model_length", bounds.size.x if bounds.size.x > 0.5 else 4.5)
	if not cache.is_empty():
		_save_cockpit_cache(proto, cache, stamp)
	return proto


func _save_cockpit_cache(prototype: Node3D, cache: String, stamp: Dictionary) -> void:
	for child in prototype.find_children("*", "", true, false):
		child.owner = prototype
	var packed := PackedScene.new()
	packed.set_meta("cockpit_source", stamp)
	var error := packed.pack(prototype)
	if error == OK:
		error = DirAccess.make_dir_recursive_absolute(cache.get_base_dir())
	if error == OK:
		var temporary := "%s.%d.scn" % [cache.get_basename(), OS.get_process_id()]
		error = ResourceSaver.save(packed, temporary)
		if error == OK:
			error = DirAccess.rename_absolute(temporary, cache)
		if FileAccess.file_exists(temporary):
			DirAccess.remove_absolute(temporary)
	if error != OK:
		push_warning("Could not cache cockpit %s (%s)" % [cache, error_string(error)])


func _prepare_pedestrian(raw: Node3D, model_dir: String, elegant: bool) -> Node3D:
	var atlas := "humanElegant_ElegantHuman" if elegant else "humanCasual_HumanCaucasian"
	var textures := model_dir.path_join("textures")
	var material := StandardMaterial3D.new()
	material.roughness = 0.76
	material.albedo_texture = _load_local_texture(textures.path_join(atlas + "_BaseMap.png"))
	material.normal_texture = _load_local_texture(textures.path_join(atlas + "_Normal.png"))
	material.normal_enabled = material.normal_texture != null
	var cutout := material.duplicate() as StandardMaterial3D
	cutout.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
	cutout.alpha_scissor_threshold = 0.42

	for child in raw.find_children("*", "MeshInstance3D", true, false):
		var mesh := child as MeshInstance3D
		var name_lower := mesh.name.to_lower()
		if name_lower.ends_with("_lod1"):
			mesh.free()
			continue
		if material.albedo_texture != null:
			mesh.material_override = cutout if "_short" in name_lower or "eyebrow" in name_lower else material
		else:
			var muted := material.duplicate() as StandardMaterial3D
			if "_body" in name_lower:
				muted.albedo_color = Color("#b99278")
			elif "suit" in name_lower:
				muted.albedo_color = Color("#353d46") if elegant else Color("#465972")
			else:
				muted.albedo_color = Color("#282823")
			mesh.material_override = muted

	# The FBX bind vertices are in mixed scales. These are the LOD0 skinned pose
	# bounds measured after applying the bind matrices, in imported Godot units.
	var pose_bounds := AABB(Vector3(-0.266641, 0.000089, -0.224187), Vector3(0.595795, 1.766382, 0.455383)) if elegant else (
		AABB(Vector3(-0.252323, 0.000078, -0.222469), Vector3(0.561937, 1.770869, 0.461795))
	)
	var normalized := SpatialFrame.normalize_entity_asset(raw, "+Z", "+Y", pose_bounds)
	var prototype: Node3D = normalized["node"]
	prototype.name = "PedestrianElegant" if elegant else "PedestrianCasual"
	prototype.set_meta("pose_height", pose_bounds.size.y)
	return prototype


func _load_local_texture(path: String) -> ImageTexture:
	if not FileAccess.file_exists(path):
		return null
	var image := Image.load_from_file(path)
	return ImageTexture.create_from_image(image) if image != null and not image.is_empty() else null


func _strip_collider_meshes(node: Node) -> void:
	for child in node.get_children():
		if child is MeshInstance3D and child.name.to_lower().contains("collider"):
			child.get_parent().remove_child(child)
			child.free()
			continue
		_strip_collider_meshes(child)


func _find_body_texture(model_dir: String) -> ImageTexture:
	var search_dirs: Array[String] = [
		model_dir.path_join("Textures"),
		model_dir.path_join("Texture"),
		model_dir.get_base_dir().path_join("Textures"),
		model_dir.get_base_dir().path_join("Texture"),
	]
	for d in search_dirs:
		if not DirAccess.dir_exists_absolute(d):
			continue
		var da := DirAccess.open(d)
		if da == null:
			continue
		da.list_dir_begin()
		var fname := da.get_next()
		while fname != "":
			var lower := fname.to_lower()
			if lower.ends_with(".png") and (
				lower.contains("basemap") or lower.contains("basecolor") or lower == "diffuse.png"
			) and not lower.contains("redroof"):
				var img := Image.load_from_file(d.path_join(fname))
				if img != null and not img.is_empty():
					da.list_dir_end()
					return ImageTexture.create_from_image(img)
			fname = da.get_next()
		da.list_dir_end()
	return null


func _polish_prototype_materials(node: Node, body_tex: ImageTexture, lexus: bool) -> void:
	if node is MeshInstance3D:
		var mi := node as MeshInstance3D
		if mi.mesh != null:
			for i in range(mi.mesh.get_surface_count()):
				var mat := mi.mesh.surface_get_material(i)
				if mat == null:
					continue
				var dup := mat.duplicate() as StandardMaterial3D
				if dup == null:
					continue
				var mname := dup.resource_name.to_lower()
				if body_tex != null and dup.albedo_texture == null and (
					mname == "body" or mname.contains("body_white") or mname == "mhatchback"
				):
					dup.albedo_texture = body_tex
					dup.albedo_color = Color.WHITE
					dup.roughness = 0.35
					dup.metallic = 0.15
				elif lexus and mname == "window":
					dup.albedo_color = Color(0.82, 0.90, 0.96, 0.14)
					dup.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
					dup.cull_mode = BaseMaterial3D.CULL_DISABLED
					dup.roughness = 0.05
					dup.metallic = 0.0
					dup.metallic_specular = 0.12
				elif lexus and mname == "interior":
					dup.albedo_color = Color(0.11, 0.12, 0.14)
					dup.roughness = 0.68
					dup.metallic = 0.08
					dup.cull_mode = BaseMaterial3D.CULL_DISABLED
				elif mname.contains("window") or mname.contains("glass"):
					dup.albedo_color = Color(0.08, 0.11, 0.16, 0.86)
					dup.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
					dup.roughness = 0.08
					dup.metallic = 0.25
				elif mname.contains("headlight") or mname.contains("head_light") or mname.contains("foglight"):
					dup.albedo_color = Color(0.96, 0.98, 1.0, 1.0)
					dup.emission_enabled = true
					dup.emission = Color(0.96, 0.98, 1.0, 1.0)
					dup.emission_energy_multiplier = 1.4
				elif mname.contains("whitemetal"):
					dup.albedo_color = Color(0.92, 0.94, 0.97, 1.0)
					dup.roughness = 0.26
					dup.metallic = 0.35
				mi.set_surface_override_material(i, dup)
	for child in node.get_children():
		_polish_prototype_materials(child, body_tex, lexus)


func _bind_instance_materials(node: Node, rig: Dictionary) -> void:
	var nlower := node.name.to_lower()
	if node is MeshInstance3D and nlower == "steeringwheel":
		rig["steering_wheel"] = node

	if node is MeshInstance3D:
		var mi := node as MeshInstance3D
		if mi.mesh != null:
			for i in range(mi.mesh.get_surface_count()):
				var src := mi.get_surface_override_material(i)
				if src == null:
					src = mi.mesh.surface_get_material(i)
				if src == null or not (src is StandardMaterial3D):
					continue
				var mname := src.resource_name.to_lower()
				var is_brake := (
					(mname.contains("brake") or mname.contains("break") or mname.contains("stop_light"))
					and not mname.contains("caliper")
					and not mname.contains("disc")
				)
				var is_turn_l := mname.contains("turn") and (mname.ends_with("l") or mname.contains("_l"))
				var is_turn_r := mname.contains("turn") and (mname.ends_with("r") or mname.contains("_r"))
				var is_reverse := mname in ["reverselight", "reverse_light"]
				var is_headlight := mname in ["headlight", "head_light"]
				var is_body := mname == "body" or mname.contains("whitemetal") or mname == "mhatchback" or mname.contains("body_white")

				if is_brake or is_turn_l or is_turn_r or is_reverse or is_headlight or is_body:
					var inst_mat := src.duplicate() as StandardMaterial3D
					mi.set_surface_override_material(i, inst_mat)
					if is_brake:
						rig["brake_mats"].append(inst_mat)
					elif is_turn_l:
						rig["left_blinker_mats"].append(inst_mat)
					elif is_turn_r:
						rig["right_blinker_mats"].append(inst_mat)
					elif is_reverse:
						rig["reverse_mats"].append(inst_mat)
					elif is_headlight:
						rig["headlight_mats"].append(inst_mat)
					elif is_body:
						rig["body_mats"].append(inst_mat)
						rig["body_base_colors"].append(inst_mat.albedo_color)

	for child in node.get_children():
		_bind_instance_materials(child, rig)


func _compute_aabb(node: Node, parent_xf: Transform3D) -> AABB:
	var xf := parent_xf
	if node is Node3D:
		xf = parent_xf * (node as Node3D).transform
	var acc := AABB()
	var has_any := false
	if node is MeshInstance3D:
		var mi := node as MeshInstance3D
		if mi.mesh != null:
			var world_bb := xf * mi.mesh.get_aabb()
			acc = world_bb
			has_any = true
	for child in node.get_children():
		var cbb := _compute_aabb(child, xf)
		if cbb.size != Vector3.ZERO:
			if has_any:
				acc = acc.merge(cbb)
			else:
				acc = cbb
				has_any = true
	return acc
