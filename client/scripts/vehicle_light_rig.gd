extends Node3D

const Profiles := preload("res://scripts/vehicle_profiles.gd")
const HEADLIGHT_COLOR := Color("#fff2dc")
const COLORS := [HEADLIGHT_COLOR, Color("#ff231d"), Color("#ff9908"), Color("#ff9908"), Color.WHITE]
const ENERGIES := [0.0, 4.5, 4.6, 4.6, 4.0]
const TAIL_LIGHT_ENERGY := 0.85

var headlight_mounts: Array[Vector3] = []
var lens_bounds: Dictionary = {}
var _materials: Dictionary = {}
var _overlays: Dictionary = {}
var _energy: Dictionary = {}


func mount(visual: Node3D, profile: Dictionary, model_scale: float = 1.0) -> void:
	name = "VehicleLights"
	var rules: Dictionary = profile["lights"]
	var head_bands: Array[AABB] = [AABB(), AABB()]
	for group in Profiles.LIGHT_GROUPS:
		_materials[group] = []
		_overlays[group] = []
		lens_bounds[group] = []
	for mesh: MeshInstance3D in visual.find_children("*", "MeshInstance3D", true, false):
		if mesh.mesh == null:
			continue
		var xf := _relative_transform(mesh, visual)
		for surface in mesh.mesh.get_surface_count():
			var material := mesh.get_active_material(surface) as StandardMaterial3D
			if material == null:
				continue
			var matched := false
			var shared := false
			for group in Profiles.LIGHT_GROUPS:
				var rule: Dictionary = rules[group]
				var lift: float = rule.get("lift", profile.get("lamp_lift", 0.0)) * model_scale
				for selector: String in rule.get("surfaces", []):
					var split := selector.begins_with("<") or selector.begins_with(">")
					if not Profiles.matches(selector.substr(1) if split else selector, mesh.name, material.resource_name):
						continue
					var arrays := mesh.mesh.surface_get_arrays(surface)
					var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
					if vertices.is_empty():
						continue
					var box := AABB(xf * vertices[0], Vector3.ZERO)
					for vertex in vertices:
						box = box.expand(xf * vertex)
					var x_sign := int(rule.get("x_sign", 0))
					if (x_sign > 0 and box.get_center().x <= 0.3) or (x_sign < 0 and box.get_center().x >= -0.3):
						continue
					if group == "headlights":
						for vertex in vertices:
							var point := xf * vertex
							var band := 0 if point.z < 0.0 else 1
							point.x += lift
							head_bands[band] = head_bands[band].expand(point) if head_bands[band].size != Vector3.ZERO else AABB(point, Vector3.ONE * 0.000001)
					if split or lift > 0.0:
						shared = true
						var side := (-1 if selector.begins_with("<") else 1) if split else 0
						var overlay := _mount_surface_overlay(arrays, xf, side, lift, group)
						if overlay != null:
							lens_bounds[group].append(overlay.mesh.get_aabb())
					else:
						var instance := material.duplicate() as StandardMaterial3D
						instance.shading_mode = BaseMaterial3D.SHADING_MODE_PER_PIXEL
						instance.cull_mode = BaseMaterial3D.CULL_DISABLED
						instance.emission_enabled = false
						if instance.albedo_texture != null and instance.emission_texture == null:
							instance.emission_texture = instance.albedo_texture
							instance.emission_operator = BaseMaterial3D.EMISSION_OP_MULTIPLY
						mesh.set_surface_override_material(surface, instance)
						_materials[group].append(instance)
						lens_bounds[group].append(box)
						matched = true
					break
				if matched:
					break
			if shared and material.emission_enabled:
				var unlit := material.duplicate() as StandardMaterial3D
				unlit.emission_enabled = false
				mesh.set_surface_override_material(surface, unlit)
	for group in Profiles.LIGHT_GROUPS:
		var rule: Dictionary = rules[group]
		if lens_bounds[group].is_empty():
			for point in rule["mounts"]:
				var position := Profiles.vec3(point) * model_scale
				_mount_quad(group, position, Profiles.vec2(rule["size"]) * model_scale)
		for point in rule.get("extra_mounts", []):
			_mount_quad(group, Profiles.vec3(point) * model_scale, Profiles.vec2(rule["size"]) * model_scale)
		if group == "headlights":
			if rule.get("explicit_mounts", false) or not head_bands[0].has_surface() or not head_bands[1].has_surface():
				for point in rule["mounts"]:
					headlight_mounts.append(Profiles.vec3(point) * model_scale)
			else:
				for band in head_bands:
					var center := band.get_center()
					center.x = band.end.x + 0.015
					headlight_mounts.append(center)
	set_light_state(false, 0.0, false, false, false, false)


func _relative_transform(mesh: Node3D, visual: Node3D) -> Transform3D:
	var xf := Transform3D.IDENTITY
	var node := mesh
	while node != visual:
		xf = node.transform * xf
		node = node.get_parent_node_3d()
	return xf


func _mount_surface_overlay(arrays: Array, xf: Transform3D, side: int, lift: float, group: String) -> MeshInstance3D:
	var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var indices: PackedInt32Array = arrays[Mesh.ARRAY_INDEX] if arrays[Mesh.ARRAY_INDEX] != null else PackedInt32Array()
	var result := PackedVector3Array()
	var normals := PackedVector3Array()
	var count := indices.size() if not indices.is_empty() else vertices.size()
	for i in range(0, count - 2, 3):
		var a := xf * vertices[indices[i] if not indices.is_empty() else i]
		var b := xf * vertices[indices[i + 1] if not indices.is_empty() else i + 1]
		var c := xf * vertices[indices[i + 2] if not indices.is_empty() else i + 2]
		var center := (a + b + c) / 3.0
		if side == 0 or (center.z < 0.0) == (side < 0):
			var radial := Vector3(center.x, 0.0, center.z)
			var outward := (radial.normalized() * 0.002) if radial.length_squared() > 1e-8 else Vector3.ZERO
			outward.x += signf(center.x) * lift
			result.append_array([a + outward, b + outward, c + outward])
			var cross := (c - a).cross(b - a)
			var normal := cross.normalized() if cross.length_squared() > 1e-10 else Vector3.UP
			normals.append_array([normal, normal, normal])
	if result.is_empty():
		return null
	var data := []
	data.resize(Mesh.ARRAY_MAX)
	data[Mesh.ARRAY_VERTEX] = result
	data[Mesh.ARRAY_NORMAL] = normals
	var geometry := ArrayMesh.new()
	geometry.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, data)
	return _mount_overlay(group, geometry)


func _mount_quad(group: String, position: Vector3, size: Vector2) -> void:
	var quad := QuadMesh.new()
	quad.size = size
	var lens := _mount_overlay(group, quad)
	lens.position = position
	lens.rotation.y = PI * 0.5 if position.x > 0.0 else -PI * 0.5
	lens_bounds[group].append(lens.transform * quad.get_aabb())


func _mount_overlay(group: String, geometry: Mesh) -> MeshInstance3D:
	var lens := MeshInstance3D.new()
	lens.mesh = geometry
	lens.visible = false
	lens.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var material := StandardMaterial3D.new()
	material.shading_mode = BaseMaterial3D.SHADING_MODE_PER_PIXEL
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	material.albedo_color = COLORS[Profiles.LIGHT_GROUPS.find(group)].darkened(0.88)
	lens.material_override = material
	add_child(lens)
	_materials[group].append(material)
	_overlays[group].append(lens)
	return lens


func set_light_state(headlights_on: bool, headlight_energy: float, brake: bool, left_blinker: bool, right_blinker: bool, reverse: bool) -> void:
	var active := [headlights_on, brake, left_blinker, right_blinker, reverse]
	for index in active.size():
		var group: String = Profiles.LIGHT_GROUPS[index]
		var energy := (headlight_energy if index == 0 else float(ENERGIES[index])) if active[index] else 0.0
		if group == "brake" and not brake and headlights_on and headlight_energy > 0.0:
			energy = TAIL_LIGHT_ENERGY
		if _energy.get(group, -1.0) == energy:
			continue
		_energy[group] = energy
		for material: StandardMaterial3D in _materials[group]:
			material.emission = COLORS[index]
			material.emission_energy_multiplier = energy
			material.emission_enabled = energy > 0.0
		for lens: MeshInstance3D in _overlays[group]:
			lens.visible = energy > 0.0


func headlight_transform(index: int, direction: Vector3) -> Transform3D:
	var position := headlight_mounts[0]
	if headlight_mounts.size() > 1:
		position = headlight_mounts[0].lerp(headlight_mounts[1], 0.5) if index < 0 else headlight_mounts[index]
	return global_transform * Transform3D(Basis.looking_at(direction), position)
