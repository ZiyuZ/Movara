extends SceneTree

const Main := preload("res://scripts/main.gd")
const Library := preload("res://scripts/scene_library.gd")

class TestConfig extends "res://scripts/client_config.gd":
	func sync_boot_window_override() -> Error:
		return OK

var failed := false


func check(ok: bool, reason: String) -> void:
	if not ok:
		failed = true
		printerr("FAIL: ", reason)


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	create_timer(900 if "--run-maps" in OS.get_cmdline_user_args() else 90).timeout.connect(func() -> void: quit(1))
	root.size = Vector2i(1120, 680)
	var app: Main = load("res://scenes/main.tscn").instantiate()
	var test := Library.Package.project_root().path_join(".cache/home-" + Library.new()._token())
	DirAccess.make_dir_recursive_absolute(test)
	app._client_config = TestConfig.new(test.path_join("settings.json"))
	app._client_config.values.ui.flat_2d_only = true
	app._client_config.values.connection.startup_view = "flat_2d"
	app._client_config.values.connection.start_paused = true
	root.add_child(app)
	for i in 120:
		await process_frame
		if app._launcher.visible:
			break
	var home := app._launcher
	home.library.root = test.path_join("library")
	home.present(app._client_config.values.connection, false, true)
	check(home._maps.is_empty() and not home._launch.is_visible_in_tree(), "Unexpected scene")
	check(not app._chrome._btn_play.visible, "Playback on home")
	home.focus_remote()
	check(home._host.is_visible_in_tree() and not home._local.visible, "Remote switch")
	home._port.text = "bad"
	home._request_remote()
	check(home._remote_status.visible, "Remote validation")
	home._switch_page(0)
	var example := Library.Package.project_root().path_join("assets/examples/junction.movara.json")
	home.cancel_import.call_deferred()
	await home._import_sources(PackedStringArray([example]))
	check(home._maps.is_empty() and not home.is_pending(), "Cancelled import")
	var invalid := test.path_join("bad.movara.json")
	home.library._write(invalid, '{"version":1,"roads":[{"id":2}]}')
	var bad := home.library.stage_source(invalid)
	var refused := await home.library.import_async(bad, "bad", self, func() -> bool: return false)
	check(not refused.ok and home.library.entries().is_empty(), "Malformed draft published")
	if bad.ok:
		check(not DirAccess.dir_exists_absolute(bad.folder), "Rejected revision left files behind")
	var cancelled := home.library.stage_source(example)
	var stopped := await home.library.import_async(cancelled, "cancel", self, func() -> bool: return true)
	check(not stopped.ok and home.library.entries().is_empty() and not DirAccess.dir_exists_absolute(cancelled.folder), "Cancel during compile")
	await home._import_sources(PackedStringArray([example]))
	check(home._maps.size() == 1 and not home._preview.lines.is_empty() and not home._preview.details.trees.is_empty(), "Preview")
	for lang in ["zh", "en"]:
		home.set_language(lang)
		for i in 5:
			await process_frame
		print(lang, " card ", home._form.size, " stage ", home.size)
		check(home._form.size.x <= home.size.x and home._form.size.y <= home.size.y, "Card overflow")
	var id := home.selected_id()
	home._edit.pressed.emit()
	await process_frame
	check(app._editor.entry.id == id and not app._editor.canvas.details.trees.is_empty(), "Open draft")
	app._editor.project.change(1, {"forward": 3})
	app._editor.request_close()
	check(app._editor._discard.visible, "Discard protection")
	app._editor._discard.hide()
	var draft := app._editor.project
	var before := draft.encode()
	var zoom := app._editor.canvas._zoom
	app._editor._start()
	for i in 600:
		await process_frame
		if app._viewport_input_enabled() or (not app._editor.trial.candidate and app._editor.visible):
			break
	check(app._running_draft() and app._chrome._return.visible and app._viewport_input_enabled(), "Missing runtime")
	check(app._editor.trial.session == null and not app.snapshot_data.is_empty(), "Trial session ownership")
	check(not app._command_palette.execute_command("file.launcher"), "Trial left workspace")
	app._chrome._return.pressed.emit()
	await process_frame
	check(app.map_data.is_empty() and app._editor.visible and draft.dirty() and draft.encode() == before and app._editor.canvas._zoom == zoom, "Trial lost draft")
	app._editor._save()
	check(not app._editor.project.dirty() and app._editor.entry.revision == 2, "Save in place")
	app._editor.request_close()
	await process_frame
	check(home.visible and home.selected_id() == id and home._maps.size() == 1, "Lost selection")
	home._ask_remove()
	home._confirm_remove.hide()
	home._confirm_remove.confirmed.emit()
	check(home.scenes().is_empty() and home._trash_button.visible, "Remove failed")
	home._browse_trash()
	home._trash.hide()
	home._trash.confirmed.emit()
	check(home.selected_id() == id and home.scenes()[0].revision == 2, "Restore lost latest revision")
	await app._launch_local_from_overlay(id, "IdmStandard")
	check(not home.visible and app._chrome._btn_play.visible and not app.snapshot_data.is_empty(), "Run " + app._launch_error)
	check(not app._tactical_2d.details.get("trees", []).is_empty(), "2D backdrop")
	var session := app._session
	app._open_startup_launcher()
	home._back.pressed.emit()
	check(app._session == session and not home.visible and app._viewport_input_enabled(), "Return")
	app._open_startup_launcher()
	home.end_requested.emit()
	check(home.visible and app.map_data.is_empty() and not home._back.visible, "End session")
	if "--existing" in OS.get_cmdline_user_args() or "--run-maps" in OS.get_cmdline_user_args():
		home._choose_maps()
		home._existing.hide()
		for i in home._sources.item_count:
			var path: String = home._sources.get_item_metadata(i)
			var count := home._maps.size()
			await home._import_sources(PackedStringArray([path]))
			check(home._maps.size() == count + 1, "Migration " + path + " " + home._error_message)
			if home._maps.size() == count:
				continue
			var item := home._maps[home._selected]
			var original := Library.Package.source(path)
			check(FileAccess.get_sha256(item.source) == FileAccess.get_sha256(path), "Changed network source")
			if not original.model.is_empty():
				check(FileAccess.get_sha256(item.model) == FileAccess.get_sha256(original.model), "Changed model")
			if "--run-maps" in OS.get_cmdline_user_args():
				app._client_config.values.ui.flat_2d_only = false
				var loaded := await app._load_scene_package(item)
				check(loaded and app._session.physics_ready, "Scene or road colliders missing: " + path)
				if loaded:
					app.is_running = false
					if path.get_file() == "Town10HD_Opt.xodr":
						check(app._scene_3d._glb_signal_nodes.size() == 51 and app.map_data.name == "Town10HD_Opt", "Town10 signal heads or network name changed")
					for tick in 50:
						check(app._advance_core_step(), "Step failed: " + path)
					app._render_views(0, 1)
					app._clear_local_session()
				app._client_config.values.ui.flat_2d_only = true
			home._edit_scene()
			check(home._convert.visible, "Missing conversion report")
			home._convert.hide()
			print("Verified ", item.name, " lanes ", home._preview.lines.size(), " extractable ", home._draft.size())
			if not home._draft.is_empty():
				home._make_copy()
				if app._editor == null:
					check(false, home._error_message + " " + str(home._draft[0]))
					continue
				check(app._editor.entry.id != item.id, "Copy overwrote baseline")
				app._editor.request_close()
				await process_frame
	var library := home.library
	app.free()
	for item in library.entries():
		library._cleanup(item.output)
	library._cleanup(test)
	if not failed:
		print("PASS: scene home")
	quit(int(failed))
