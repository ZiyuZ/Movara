extends SceneTree
## godot --headless --path client -s tools/verify_procedural.gd
## Omit --headless to save a junction and a straight road with both materials.

const Package := preload("res://scripts/scene_package.gd")
const Asset := preload("res://scripts/scene_asset.gd")
const MAP := "Town10HD_Opt"
var folder := Package.project_root().path_join(".cache/verify-procedural")
var settings := folder.path_join(MAP + ".scene.json")


func _initialize() -> void:
	call_deferred("_run")


func _write(config: Dictionary) -> void:
	var file := FileAccess.open(settings, FileAccess.WRITE)
	file.store_string(JSON.stringify(config))
	file.close()


func _import_scene(config: Dictionary, entry: Dictionary) -> Dictionary:
	_write(config)
	var package := Package.prepare(entry)
	if not package.ok:
		return package
	var result := await Package.load_visual(package, self)
	if not result.ok:
		return result
	result.network_hit = package.network_hit
	result.key = package.info.visual_source
	result.faces = []
	for shape: CollisionShape3D in result.scene.find_children("*", "CollisionShape3D", true, false):
		result.faces.append(hash(shape.shape.get_faces()))
	return result


func _run() -> void:
	var ok := await _verify()
	print("Procedural scene: ", "PASS" if ok else "FAIL")
	quit(0 if ok else 1)


func _verify() -> bool:
	if DirAccess.make_dir_recursive_absolute(folder) != OK:
		return false
	var entry := Package.source(folder.path_join(MAP + ".xodr"))
	entry.output = folder.path_join("package")
	var original := Package.source(Package.project_root().path_join("assets/maps/" + MAP))
	if DirAccess.copy_absolute(original.source, entry.source) != OK:
		return false
	var building := {"id": "corner", "footprint": [[66, 6], [81, 6], [81, 29], [71, 29], [71, 19], [66, 19]],
		"height": 18, "elevation": -0.67}
	var trees := []
	for x in [85, 125]:
		for y in range(4, 36, 7):
			trees.append({"id": "oak_%d_%d" % [x, y], "position": [x, y, -0.67], "height": 9, "crown_diameter": 5})
	var config := {"seed": 7, "buildings": [building], "trees": trees, "asphalt": false}
	var flat := await _import_scene(config, entry)
	if not flat.ok:
		printerr(flat.error)
		return false
	var plain_signature := _instances(flat.scene)
	var plain_saved := await _capture(flat.scene, "plain")
	flat.scene.free()
	config.asphalt = true
	var built := await _import_scene(config, entry)
	if not built.ok:
		printerr(built.error)
		return false
	var valid: bool = plain_saved and built.network_hit and not built.cache_hit and built.key != flat.key and flat.faces == built.faces
	valid = valid and flat.procedural.network == built.procedural.network and not flat.faces.is_empty()
	var signature := _instances(built.scene)
	valid = valid and signature.size() == trees.size() and signature == plain_signature
	for tree in trees:
		var p: Array = tree.position
		var transform: Transform3D = signature.get(tree.id, Transform3D.IDENTITY)
		valid = valid and transform.origin.is_equal_approx(Vector3(p[0], p[2], -p[1]))
		valid = valid and transform.basis.get_scale().is_equal_approx(Vector3(5, 9, 5))
	built.scene.free()
	trees.reverse()
	var reused := await _import_scene(config, entry)
	if not reused.ok:
		printerr(reused.error)
		return false
	valid = valid and reused.cache_hit and reused.vegetation_instances == trees.size() and reused.vegetation_batches == 4
	valid = valid and _instances(reused.scene) == signature and reused.procedural == built.procedural
	var structures: Array = reused.scene.find_children("*", "MeshInstance3D", true, false).filter(
		func(mesh: Node) -> bool: return Asset.role(mesh) == Asset.Role.BUILDING)
	valid = valid and structures.size() == 1 and structures[0].get_aabb().size.is_equal_approx(Vector3(15, 18, 23))
	valid = await _check_physics(reused.scene) and valid
	var network_path: String = entry.output.path_join(built.procedural.network + ".json")
	var draft := await Package.load_visual({
		"draft_network": JSON.parse_string(FileAccess.get_file_as_string(network_path)),
		"settings": {"config": built.procedural.config},
	}, self)
	if draft.ok:
		valid = await _check_physics(draft.scene) and valid
		draft.scene.free()
	else:
		printerr(draft.error)
		valid = false
	var texture: Texture2D
	for surface: Dictionary in reused.surfaces:
		if surface.road:
			texture = reused.scene.get_node(surface.path).get_active_material(0).albedo_texture
			if texture:
				break
	valid = valid and texture != null and texture.get_image().has_mipmaps()
	var asphalt_saved := await _capture(reused.scene, "asphalt")
	valid = valid and asphalt_saved
	reused.scene.free()
	for invalid in [{"trees": [trees[0], trees[0]]}, {"trees": [{"id": "missing", "height": 5}]},
			{"buildings": [{"id": "bow", "height": 4, "elevation": 0, "footprint": [[0, 0], [1, 1], [0, 1], [1, 0]]}]}]:
		var rejected := await _import_scene(invalid, entry)
		if rejected.ok:
			rejected.scene.free()
			valid = false
		valid = valid and settings in rejected.get("error", "")
	_write(config)
	return valid


func _check_physics(scene: Node3D) -> bool:
	root.add_child(scene)
	await physics_frame
	var space := scene.get_world_3d().direct_space_state
	var roof := _probe(space, Vector3(74, 20, -25))
	var ok := not roof.is_empty() and is_equal_approx(roof.position.y, 17.33)
	ok = ok and _probe(space, Vector3(68, 20, -25)).is_empty() # Recessed corner.
	for placement: Transform3D in _instances(scene).values():
		var start := placement.origin + Vector3.UP * 10
		var trunk := _probe(space, start)
		ok = ok and not trunk.is_empty() and is_equal_approx(trunk.position.y, -0.67 + 9 * 0.79)
		ok = ok and _probe(space, start + Vector3.RIGHT).is_empty() # Crown only.
	if not ok:
		printerr("Incorrect roof, footprint or trunk bounds")
	ok = await _drive_into(scene, Vector3(62, 1, -10), Vector3.RIGHT, "building_id") and ok
	ok = await _drive_into(scene, Vector3(89, 1, -4), Vector3.LEFT, "instance_ids") and ok
	root.remove_child(scene)
	return ok


func _probe(space: PhysicsDirectSpaceState3D, start: Vector3) -> Dictionary:
	return space.intersect_ray(PhysicsRayQueryParameters3D.create(
		start, start + Vector3.DOWN * 21, Asset.OBSTACLE_LAYER))


func _drive_into(scene: Node3D, start: Vector3, direction: Vector3, tag: String) -> bool:
	var ego := JoltEgoVehicle.new()
	ego.defer_visual = true
	ego.gravity_scale = 0
	ego.position = start
	ego.max_contacts_reported = 8
	ego.contact_monitor = true
	scene.add_child(ego)
	ego.set_manual_enabled(true, direction * 12.0)
	var hit := false
	for i in 20:
		await physics_frame
		for body in ego.get_colliding_bodies():
			if body.get_parent().has_meta(tag):
				hit = true
		if hit:
			break
	if not hit:
		printerr("Jolt ego missed ", tag, " at ", ego.position)
	ego.free()
	return hit


func _instances(scene: Node3D) -> Dictionary:
	var result := {}
	for batch in scene.find_children("*", "MultiMeshInstance3D", true, false):
		var ids: PackedStringArray = batch.get_meta("instance_ids")
		for i in ids.size():
			result[ids[i]] = batch.get_meta("transforms")[i]
	return result


func _capture(scene: Node3D, label: String) -> bool:
	if DisplayServer.get_name() == "headless":
		return true
	var camera := Camera3D.new()
	var sun := DirectionalLight3D.new()
	sun.shadow_enabled = true
	sun.rotation_degrees = Vector3(-48, -35, 0)
	var world := WorldEnvironment.new()
	var env := Environment.new()
	env.background_mode = Environment.BG_SKY
	env.sky = Sky.new()
	env.sky.sky_material = ProceduralSkyMaterial.new()
	world.environment = env
	for node in [camera, sun, world]:
		scene.add_child(node)
	root.add_child(scene)
	for view in ["", "-straight"]:
		var from := Vector3(102, 2.1, 34) if view.is_empty() else Vector3(106.5, 1.6, -6)
		camera.look_at_from_position(from, from + Vector3(-4, -0.7, -48))
		for i in 12:
			await RenderingServer.frame_post_draw
		var image := root.get_texture().get_image()
		if image.save_png(folder.path_join(label + view + ".png")) != OK:
			return false
	return true
