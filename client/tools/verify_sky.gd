extends SceneTree
## godot --audio-driver Dummy --disable-vsync --resolution 1600x900 --path client -s tools/verify_sky.gd

const Trial := preload("res://scripts/editor/trial_view.gd")
const Package := preload("res://scripts/scene_package.gd")
const View := preload("res://scripts/scene_3d_view.gd")
const Config := preload("res://scripts/client_config.gd")
var folder := Package.project_root().path_join(".cache/verify-sky")
var failed := false


func _initialize() -> void:
	_run.call_deferred()


func _check(ok: bool, message: String) -> void:
	if not ok:
		printerr(message)
		failed = true


func _capture(viewport: Viewport, label: String, measure := false) -> void:
	if DisplayServer.get_name() == "headless":
		return
	var rid := viewport.get_viewport_rid()
	RenderingServer.viewport_set_measure_render_time(rid, true)
	for i in 20:
		await RenderingServer.frame_post_draw
	if measure:
		var times := []
		for i in 90:
			await RenderingServer.frame_post_draw
			times.append(RenderingServer.viewport_get_measured_render_time_gpu(rid))
		times.sort()
		print(label, " ", viewport.size, " GPU median/p95 ms: ", times[45], " / ", times[85])
	var image := viewport.get_texture().get_image()
	_check(image.save_png(folder.path_join(label + ".png")) == OK, "Cannot save " + label)


func _run() -> void:
	create_timer(45).timeout.connect(func(): quit(1))
	DirAccess.make_dir_recursive_absolute(folder)
	var entry := Package.source(Package.project_root().path_join("assets/examples/avenue.movara.json"))
	entry.output = folder
	var package := Package.prepare(entry)
	if not package.ok:
		printerr(package.error)
		quit(1)
		return
	var network: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(folder.path_join(package.info.network + ".json")))
	var preview := Trial.new()
	root.add_child(preview)
	preview.build(network, package.settings.config)
	await process_frame
	var orbit := preview._camera.transform
	preview.street_view(network)
	await _capture(preview._world, "street", true)
	var sky := preview._camera.environment.sky
	for index in [1, 2, 0]:
		preview.set_lighting(index)
		_check(preview._camera.environment.sky == sky, "Sky was recreated")
		_check(is_equal_approx(sky.sky_material.get_shader_parameter("cloud_cover"), Trial.LIGHTING[index].cloud_cover), "Trial clouds")
		_check(is_equal_approx(-preview._sun.rotation_degrees.x, Trial.LIGHTING[index].elevation), "Trial sun elevation")
		_check(is_equal_approx(preview._sun.shadow_opacity, 0.35 if index == 2 else 1.0), "Trial shadows")
		if index != 0:
			await _capture(preview._world, "street-golden" if index == 1 else "street-overcast")
	var street := preview._camera.transform
	_check(street.basis.z.x < -0.99 and is_equal_approx(street.origin.y, 1.7), "Street camera direction")
	var click := InputEventMouseButton.new()
	click.pressed = true
	click.button_index = MOUSE_BUTTON_RIGHT
	preview._gui_input(click)
	var drag := InputEventMouseMotion.new()
	drag.position = Vector2(100, 50)
	preview._gui_input(drag)
	_check(not preview._camera.basis.is_equal_approx(street.basis), "Street rotation")
	click.button_index = MOUSE_BUTTON_WHEEL_UP
	preview._gui_input(click)
	_check(is_equal_approx(preview._camera.position.distance_to(street.origin), 2.0), "Street movement")
	preview.orbit_view()
	_check(preview._camera.transform.is_equal_approx(orbit), "Orbit not restored")
	await _capture(preview._world, "orbit")
	preview.free()
	var view := View.new()
	view.defer_ego_visual = true
	root.add_child(view)
	var imported := await Package.load_visual(package, self)
	if not imported.ok or not view.mount_imported_scene(imported).ok:
		printerr("Cannot mount avenue")
		quit(1)
		return
	view.camera.transform = street
	for quality in ["off", "low", "medium", "high"]:
		view.apply_graphics_settings("high", quality)
		_check(view._sun.shadow_enabled == (quality != "off"), "Shadow setting " + quality)
	await _capture(root, "noon", true)
	for preset in [["Golden", "Clear", 12.0, 0.24], ["Noon", "Rain", 38.0, 0.9], ["Night", "Clear", -5.0, 0.15]]:
		var settings: Dictionary = Config.DEFAULTS.environment.duplicate()
		settings.sun_preset = preset[0]
		settings.weather_preset = preset[1]
		settings.sun_elevation_deg = preset[2]
		settings.cloud_cover = preset[3]
		var animate: bool = DisplayServer.get_name() != "headless" and settings.weather_preset == "Rain"
		view.set_environment_controls(settings, animate)
		if animate:
			var times := []
			while view._atmosphere_tween.is_running():
				await RenderingServer.frame_post_draw
				times.append(RenderingServer.viewport_get_measured_render_time_gpu(root.get_viewport_rid()))
			times.sort()
			print("Weather transition GPU median/p95 ms: ", times[times.size() >> 1], " / ", times[floori(times.size() * 0.95)])
		_check(view._sun.visible == (preset[0] != "Night"), "Sun visibility")
		_check(is_equal_approx(view._atmosphere.cloud_cover, preset[3]), "Cloud cover")
		await _capture(root, preset[0] + "-" + preset[1])
	view.free()
	quit(1 if failed else 0)
