extends SceneTree

const Clips := preload("res://tools/humanoid_clips.gd")
const TextureImport := preload("res://scripts/texture_import.gd")
const Assets := preload("res://scripts/vehicle_asset_library.gd")
var clips := Clips.new()


func _initialize() -> void:
	var assets := Assets.new()
	assets._ensure_manifest()
	var count := 0
	var has_carla := false
	for id: String in assets._carla_pedestrians + assets.PEDESTRIAN_ASSETS:
		if not assets._manifest_by_id.has(id):
			continue
		var model := assets._asset_path(id)
		if not FileAccess.file_exists(model):
			continue
		if id in assets.PEDESTRIAN_ASSETS and has_carla and "--include-fbx" not in OS.get_cmdline_user_args():
			continue
		var paths: Array[String] = []
		if id in assets._carla_pedestrians:
			has_carla = true
			var motion: String = assets._motion_sets[id]
			if not Clips.CLIPS.has(motion):
				printerr("Unknown motion set for ", id, ": ", motion)
				quit(1)
				return
			for path in Clips.CLIPS[motion]:
				paths.append(assets._base_dir.path_join("carla/animations/" + path + ".glb"))
		if not _convert(model, paths, Assets.humanoid_path(model)):
			printerr("Failed to import ", model)
			quit(1)
			return
		count += 1
	print("Humanoid assets ready: ", count)
	quit()


func _convert(model: String, paths: Array[String], output: String) -> bool:
	var stamp := str(Engine.get_version_info().hex)
	for path in paths + [model, "res://scripts/texture_import.gd", "res://tools/import_humanoids.gd", "res://tools/humanoid_clips.gd", "res://tools/humanoid_rig.gd"]:
		if not FileAccess.file_exists(path):
			printerr("Missing dependency: ", path)
			return false
		stamp += "|%s:%d:%d" % [path, FileAccess.get_modified_time(path), FileAccess.get_size(path)]
	if FileAccess.file_exists(output) and FileAccess.file_exists(output + ".stamp") and FileAccess.get_file_as_string(output + ".stamp") == stamp:
		return true
	print("Importing ", model)
	var doc: GLTFDocument = FBXDocument.new() if paths.is_empty() else GLTFDocument.new()
	var state: GLTFState = FBXState.new() if paths.is_empty() else GLTFState.new()
	if doc.append_from_file(model, state) != OK:
		return false
	var scene := doc.generate_scene(state) as Node3D
	if scene == null:
		return false
	var ok := clips.rig.normalize(scene) != null
	if ok and not paths.is_empty():
		ok = clips.bind_clips(scene, paths)
	TextureImport.optimize_subtree(scene, Assets.NPC_MAX_TEX_DIM)
	var packed := PackedScene.new()
	for child in scene.find_children("*", "", true, false):
		child.owner = scene
	ok = ok and packed.pack(scene) == OK
	scene.free()
	if not ok or DirAccess.make_dir_recursive_absolute(output.get_base_dir()) != OK:
		return false
	var temporary := output.get_basename() + ".%d.scn" % OS.get_process_id()
	if ResourceSaver.save(packed, temporary) != OK or DirAccess.rename_absolute(temporary, output) != OK:
		return false
	var file := FileAccess.open(output + ".stamp", FileAccess.WRITE)
	return file != null and file.store_string(stamp)
