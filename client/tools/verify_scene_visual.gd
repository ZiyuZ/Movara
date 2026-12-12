extends SceneTree
## godot --headless --path client -s tools/verify_scene_visual.gd -- ScenarioBasic

const Importer := preload("res://scripts/scene_importer.gd")
const Frame := preload("res://scripts/spatial_frame.gd")
const View := preload("res://scripts/scene_3d_view.gd")


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	var maps := OS.get_cmdline_user_args()
	if maps.is_empty():
		printerr("Expected one or more local map names.")
		quit(1)
		return
	var cache := ProjectSettings.globalize_path("res://../.cache").simplify_path()
	var path := cache.path_join("verify-visual-%d.scn" % OS.get_process_id())
	for map in maps:
		var source := ProjectSettings.globalize_path("res://../.local/maps/%s/%s.glb" % [map, map])
		var ok := await _verify(source, path)
		if FileAccess.file_exists(path):
			DirAccess.remove_absolute(path)
		if not ok:
			printerr("Scene round trip failed: ", map)
			quit(1)
			return
		print("Verified scene: ", map)
	quit()


func _verify(source: String, path: String) -> bool:
	var original := await Importer.build(Importer.parse(source), null, Callable(), false)
	if not original.ok:
		return false
	var layout := {}
	var original_scene: Node3D = original.scene
	for mi: MeshInstance3D in original_scene.find_children("*", "MeshInstance3D", true, false):
		layout[original_scene.get_path_to(mi)] = Frame.map_transform(mi)
	original_scene.free()

	var built := await Importer.build(Importer.parse(source))
	if not built.ok:
		return false
	var signature := _signature(built.scene)
	var error := Importer.save_visual(built, path)
	built.scene.free()
	built.erase("scene")
	if error != OK or not ResourceLoader.get_dependencies(path).is_empty():
		return false
	var worker := Thread.new()
	if worker.start(Importer.load_visual.bind(path)) != OK:
		return false
	while worker.is_alive():
		await process_frame
	var loaded: Dictionary = worker.wait_to_finish()
	if not loaded.ok:
		return false
	var scene: Node3D = loaded.scene
	var valid := _signature(scene) == signature and _matches_layout(scene, layout, loaded)
	var view := View.new()
	view.defer_ego_visual = true
	root.add_child(view)
	var mounted := view.mount_imported_scene(loaded)
	view.free()
	loaded.erase("scene")
	return valid and built == loaded and mounted.ok and mounted.signal_bulbs == loaded.signals.size()


func _matches_layout(scene: Node3D, layout: Dictionary, data: Dictionary) -> bool:
	var count := 0
	var batches := 0
	for mi in scene.find_children("*", "MeshInstance3D", true, false):
		if not layout.erase(scene.get_path_to(mi)):
			return false
	for batch: MultiMeshInstance3D in scene.find_children("*", "MultiMeshInstance3D", true, false):
		if not batch.has_meta("vegetation"):
			continue
		var paths: Array = batch.get_meta("source_paths")
		var transforms: Array = batch.get_meta("transforms")
		if paths.size() != transforms.size() or paths.size() != batch.multimesh.instance_count:
			return false
		for i in paths.size():
			var expected: Transform3D = layout[paths[i]]
			var current: Transform3D = Frame.map_transform(batch) * transforms[i]
			if not expected.basis.is_equal_approx(current.basis) or expected.origin.distance_to(current.origin) > 0.001:
				return false
			layout.erase(paths[i])
		count += paths.size()
		batches += 1
	return layout.is_empty() and count == data.vegetation_instances and batches == data.vegetation_batches


func _signature(scene: Node3D) -> Array:
	var signature := []
	for shape: CollisionShape3D in scene.find_children("*", "CollisionShape3D", true, false):
		signature.append(hash(shape.shape.get_faces()))
	var materials := {}
	for instance in scene.find_children("*", "GeometryInstance3D", true, false):
		var mesh: Mesh = instance.multimesh.mesh if instance is MultiMeshInstance3D else instance.mesh
		for s in mesh.get_surface_count():
			var mat := mesh.surface_get_material(s) as StandardMaterial3D
			if mat == null or materials.has(mat):
				continue
			materials[mat] = true
			signature.append([mat.resource_name, mat.metallic, mat.roughness, mat.transparency])
			if mat.albedo_texture != null:
				var image := mat.albedo_texture.get_image()
				signature.append([image.get_size(), image.get_format(), image.has_mipmaps(), hash(image.get_data())])
	return signature
