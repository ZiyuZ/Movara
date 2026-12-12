extends SceneTree
## godot --headless --path client -s tools/verify_scene_assets.gd

const Asset := preload("res://scripts/scene_asset.gd")
const Importer := preload("res://scripts/scene_importer.gd")
const Adapter := preload("res://scripts/scene_model_adapter.gd")
const Role := Asset.Role


func _mesh(parent: Node, label: String, mesh: Mesh = null) -> MeshInstance3D:
	var node := MeshInstance3D.new()
	node.name = label
	node.mesh = mesh if mesh != null else BoxMesh.new()
	parent.add_child(node)
	return node


func _reject_invalid() -> bool:
	var scene := Node3D.new()
	var first := _mesh(scene, "First")
	first.set_meta("extras", {"movara_role": "absent"})
	var valid := not Adapter.tag_mesh(first, true).is_empty()
	first.set_meta("extras", {"movara_signal": {"color": "Red", "group": "wrong"}})
	valid = valid and not Adapter.tag_mesh(first, true).is_empty()
	first.remove_meta("extras")
	Asset.set_signal(first, "Red", "EastWest")
	Asset.set_signal(_mesh(scene, "Second"), "Red", "EastWest")
	var rejected := await Importer.prepare_scene(scene, false, null, Callable(), false)
	if rejected.ok:
		scene.free()
		return false
	return valid and "Duplicate signal" in rejected.error


func _initialize() -> void:
	var scene := Node3D.new()
	var road := _mesh(scene, "Light_Red_Off")
	road.set_meta("extras", {"movara_role": "road", "movara_cover": false})
	Adapter.tag_mesh(road, true)
	var marking := _mesh(scene, "Roads_Road")
	Asset.set_role(marking, Role.MARKING)
	Adapter.tag_mesh(marking, true)
	var unknown := _mesh(scene, "Roads_Sidewalk")
	Adapter.tag_mesh(unknown, false)
	var original := StandardMaterial3D.new()
	original.resource_name = "Glass"
	original.metallic = 0.91
	original.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_HASH
	unknown.material_override = original
	var brick := StandardMaterial3D.new()
	brick.resource_name = "Metal"
	brick.metallic = 1.0
	Asset.set_material_kind(brick, Asset.MaterialKind.DIELECTRIC)
	road.material_override = brick
	var on := _mesh(scene, "Light_Yellow_Off")
	on.set_meta("extras", {"movara_signal": {
		"color": "Green", "powered": true, "group": "NorthSouth", "pair_id": "1"}})
	Adapter.tag_mesh(on, true)
	var off := _mesh(scene, "Other")
	Asset.set_signal(off, "Green", "NorthSouth", false, "1")
	var bush := _mesh(scene, "Bush_1_LOD0_Foliage")
	Adapter.tag_mesh(bush, true)
	bush.name = "Roads_Gutter"
	var other := _mesh(scene, "Streetlight", bush.mesh)
	other.set_meta("extras", {"movara_role": "vegetation"})
	Adapter.tag_mesh(other, true)
	var data := await Importer.prepare_scene(scene, false, null, Callable(), true)
	var valid: bool = data.ok and data.surfaces == [
		{"path": scene.get_path_to(road), "road": true, "cover": false}
	] and data.signals.size() == 1 and data.signals[0].color == "Green" \
		and data.signals[0].group == "NorthSouth" and data.signals[0].on == scene.get_path_to(on) \
		and data.signals[0].off == scene.get_path_to(off) and data.streetlight_positions.is_empty() \
		and data.vegetation_instances == 2 and data.vegetation_batches == 1 \
		and is_equal_approx(original.metallic, 0.91) and is_zero_approx(brick.metallic) \
		and original.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_HASH
	scene.free()
	if not valid or not await _reject_invalid():
		printerr("Scene asset metadata verification failed")
		quit(1)
		return
	print("Verified scene asset metadata")
	quit()
