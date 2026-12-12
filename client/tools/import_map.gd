extends SceneTree

const Package := preload("res://scripts/scene_package.gd")


func _initialize() -> void:
	call_deferred("_run")


func _error(message: String) -> void:
	printerr("Scene import failed: ", message)
	quit(1)


func _path(value: String) -> String:
	var path := value.replace("\\", "/")
	if not path.is_absolute_path():
		path = Package.project_root().path_join(path)
	return path.simplify_path().trim_suffix("/")


func _run() -> void:
	var args := Array(OS.get_cmdline_user_args())
	if args.is_empty() or "--help" in args:
		print("just import-map <source-folder|file.xodr|file.movara.json> [--visual <file.glb>] [--out <folder>] [--network-only] [--no-batch]\njust import-map <package-folder> --verify")
		quit(0 if "--help" in args else 1)
		return
	var started := Time.get_ticks_msec()
	var folder := _path(args.pop_front())
	var entry := Package.source(folder)
	var verify := args.has("--verify")
	var network_only := args.has("--network-only")
	var batch := not args.has("--no-batch")
	if verify:
		entry.output = folder
		entry.source = folder.path_join(Package.MANIFEST)
		args.erase("--verify")
	else:
		for flag in ["--out", "--visual"]:
			var index := args.find(flag)
			if index < 0:
				continue
			if index + 1 >= args.size() or String(args[index + 1]).begins_with("--"):
				_error("Missing path after " + flag)
				return
			entry["output" if flag == "--out" else "model"] = _path(args[index + 1])
			args.remove_at(index + 1)
			args.remove_at(index)
		args.erase("--network-only")
		args.erase("--no-batch")
		if entry.output == entry.source.get_base_dir():
			_error("Use a separate output directory.")
			return
	if not args.is_empty():
		_error("Unexpected arguments: " + str(args))
		return
	var package := Package.prepare(entry)
	if not package.ok:
		_error(package.error)
		return
	if not verify and (network_only or not Package.has_visual(package)):
		Package.clear_visual(package.info)
	elif Package.has_visual(package):
		var result := await Package.load_visual(package, self, batch)
		if not result.ok:
			_error(result.error)
			return
		print("Visual ", "reused" if result.cache_hit else "built", " | colliders ", result.collider_meshes,
			" | signals ", result.signals.size(), " | vegetation ", result.vegetation_instances,
			" instances / ", result.vegetation_batches, " batches")
		result.scene.free()
	# The visual and road network have independent cache lifetimes. A reused
	# scene can still need a newly compiled network in its manifest.
	if not verify:
		var err := Package.publish(package)
		if err != OK:
			_error(error_string(err))
			return
	var error := MovaraSceneCompiler.validate_network(package.path)
	if not error.is_empty():
		_error(error)
		return
	print("Network ", "reused" if package.network_hit else "built", " | ", package.path,
		" | ", Time.get_ticks_msec() - started, " ms")
	quit(0)
