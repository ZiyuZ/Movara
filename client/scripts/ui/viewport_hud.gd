extends Control

const ClientConfig := preload("res://scripts/client_config.gd")
const CommandPalette := preload("res://scripts/command_palette.gd")
const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const HudLayoutEditor := preload("res://scripts/hud_layout_editor.gd")
const SimEventFeed := preload("res://scripts/sim_event_feed.gd")
const MIRROR_LAYOUT_IDS := ["mirror_left", "mirror_right", "mirror_center"]

signal settings_changed
signal camera_changed
signal calibration_reset_requested
signal editing_finished
signal ego_contact_started

var _client_config: ClientConfig
var _command_palette: CommandPalette
var _strings: UiStrings
var _scene_3d: Scene3DView
var _viewport_3d: SubViewport
var _calibration: Dictionary
var _driving := false
var _halted := false
var snapshot_data: Dictionary = {}
var _windshield_hud: Control
var _hud_content: VBoxContainer
var _hud_layout_editor: HudLayoutEditor
var _hud_speed: Label
var _hud_status: Label
var _hud_left_indicator: Label
var _hud_right_indicator: Label
var _mirror_panels: Array[PanelContainer] = []
var _active_contact_keys: Dictionary = {}
var _contact_overlay: CenterContainer
var _contact_details: Label
var _contact_clear_btn: Button
var _detail_contact_key: String
var _hint_panel: PanelContainer
var _contact_border: Panel
var _event_feed: SimEventFeed
var _status_label: Label
var _telemetry_panel: PanelContainer
var _telemetry_fps: int = -1
var _hint_label: Label


func build(config: ClientConfig, palette: CommandPalette, strings: UiStrings, scene: Scene3DView, viewport: SubViewport) -> void:
	_client_config = config
	_command_palette = palette
	_strings = strings
	_scene_3d = scene
	_viewport_3d = viewport
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_build_mirror_panels(self)
	_build_telemetry_panel(self)
	_build_windshield_hud(self)
	# Viewport red alert border for active contact lock (never alters 3D vehicle paint)
	_contact_border = Panel.new()
	_contact_border.z_index = 20
	_contact_border.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_contact_border.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	var border_style := StyleBoxFlat.new()
	border_style.bg_color = Color(0.92, 0.16, 0.16, 0.04)
	border_style.border_width_left = 5
	border_style.border_width_top = 5
	border_style.border_width_right = 5
	border_style.border_width_bottom = 5
	border_style.border_color = Color(0.90, 0.20, 0.22, 0.85)
	_contact_border.add_theme_stylebox_override("panel", border_style)
	_contact_border.visible = false
	add_child(_contact_border)

	# Bottom-left fading simulation event bubble feed (AutoCAD / HUD style)
	_event_feed = SimEventFeed.new()
	_event_feed.z_index = 20
	_event_feed.anchor_left = 0.0
	_event_feed.anchor_right = 0.0
	_event_feed.anchor_top = 1.0
	_event_feed.anchor_bottom = 1.0
	_event_feed.grow_vertical = Control.GROW_DIRECTION_BEGIN
	_event_feed.offset_left = 14
	_event_feed.offset_bottom = -14
	_event_feed.offset_top = -240
	_event_feed.offset_right = 380
	add_child(_event_feed)
	_build_contact_card(self)
	# Bottom-right subtle hotkey hint (light frosted pill)
	_hint_panel = PanelContainer.new()
	var hint_panel := _hint_panel
	hint_panel.z_index = 20
	hint_panel.theme_type_variation = &"StatusCard"
	hint_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	hint_panel.anchor_left = 1.0
	hint_panel.anchor_right = 1.0
	hint_panel.anchor_top = 1.0
	hint_panel.anchor_bottom = 1.0
	hint_panel.grow_horizontal = Control.GROW_DIRECTION_BEGIN
	hint_panel.grow_vertical = Control.GROW_DIRECTION_BEGIN
	hint_panel.offset_right = -14
	hint_panel.offset_bottom = -12
	add_child(hint_panel)

	_hint_label = Label.new()
	_hint_label.add_theme_font_size_override("font_size", 12)
	hint_panel.add_child(_hint_label)
	resized.connect(_fit_all_hud_labels)

	_build_hud_layout_editor(self)


func editing() -> bool:
	return _hud_layout_editor.active


func set_editing(enabled: bool) -> void:
	_hud_layout_editor.set_editing(enabled)
	_event_feed.set_preview(enabled, _strings.language)
	refresh_physical_mirror_markers()


func refresh_language() -> void:
	_hud_layout_editor.set_language(_strings.language)
	_event_feed.set_preview(editing(), _strings.language)
	_refresh_telemetry()


func apply_layout() -> void:
	_hud_layout_editor.set_layout(_client_config.values["layout"])
	for id in ClientConfig.LAYOUT_SPECS:
		_apply_hud_component(id)


func bind_model_calibration(calibration: Dictionary) -> void:
	_calibration = calibration
	_hud_layout_editor.set_camera_settings(_client_config.values["cockpit"], ClientConfig.CAMERA_PROPERTIES, _calibration)
	apply_calibration()


func apply_calibration() -> void:
	_scene_3d.ego_vehicle.apply_cluster_calibration(_calibration["cluster"])
	_scene_3d.set_cockpit_calibration(
		Vector3(_calibration["seat_offset_x"], _calibration["seat_offset_y"], _calibration["seat_offset_z"]),
		Vector3(_calibration["center_mirror_x"], _calibration["center_mirror_y"], _calibration["center_mirror_z"]),
		_calibration["center_mirror_scale"]
	)


func refresh_view(driving: bool) -> void:
	_driving = driving
	_refresh_side_mirrors()
	_windshield_hud.visible = driving and _client_config.values["cockpit"]["windshield_hud"]
	update_windshield_hud()
	var cockpit: Dictionary = _client_config.values["cockpit"]
	var immersive := driving and bool(cockpit["immersive_driving"])
	var overlays: Dictionary = cockpit if immersive else _client_config.values["ui"]
	_telemetry_panel.visible = overlays.show_telemetry
	_hint_panel.visible = overlays.show_key_hints
	_event_feed.set_regular_events_visible(not immersive or cockpit["show_sim_bubbles"])
	_refresh_telemetry()


func key_hints_visible() -> bool:
	return _hint_panel.visible


func telemetry_visible() -> bool:
	return _telemetry_panel.visible


func update_status(snapshot: Dictionary, bridge: MovaraBridge, ego_id: int, halted: bool, is_3d_view: bool, map_orbit: bool = false) -> void:
	snapshot_data = snapshot
	_halted = halted
	var contacts: Array = snapshot_data.get("active_contacts", [])
	var has_contact := not contacts.is_empty()
	if _contact_border != null:
		_contact_border.visible = has_contact
	var current_keys: Dictionary = {}
	for contact in contacts:
		var key := _contact_key(contact)
		current_keys[key] = true
		if not _active_contact_keys.has(key):
			_announce_contact(contact, key, bridge, ego_id)
	_active_contact_keys = current_keys
	_contact_clear_btn.disabled = halted or not current_keys.has(_detail_contact_key)

	_refresh_telemetry()

	if map_orbit:
		_hint_label.text = _strings.text("Wheel Zoom · LMB Pan / Select · Dbl-Click Focus · RMB Orbit · Tab View · V First-Person · Home Ego",
			"滚轮缩放 · 左键平移或选择 · 双击聚焦车辆 · 右键旋转 · Tab 切换视图 · V 第一人称 · Home 主车")
	elif is_3d_view:
		_hint_label.text = _strings.text("Wheel Zoom / Mode · LMB Drag Map · RMB Orbit · Tab Map · V First-Person · Home Ego · M Auto/Jolt · WASD Drive · Space Run",
			"滚轮缩放或切视角 · 左键拖动进全局地图 · 右键环顾 · Tab 地图 · V 第一人称 · Home 主车 · M 自动／手动 · WASD 驾驶 · 空格运行")
	else:
		_hint_label.text = _strings.text("Wheel Zoom · LMB Pan / Select · RMB Rotate",
			"滚轮缩放 · 左键平移或选择 · 右键旋转")
	_fit_hud_label(_hint_panel, _hint_label)


func _process(_delta: float) -> void:
	if _telemetry_panel != null and _telemetry_panel.visible and _telemetry_fps != Engine.get_frames_per_second():
		_refresh_telemetry()


func push_event(text: String, level: String) -> void:
	_event_feed.push(text, level)


func contact_details_visible() -> bool:
	return _contact_overlay.visible


func hide_contact_details() -> void:
	_contact_overlay.hide()


func _build_hud_layout_editor(stage: Control) -> void:
	_hud_layout_editor = HudLayoutEditor.new()
	stage.add_child(_hud_layout_editor)
	var components: Array[Control] = [_mirror_panels[0], _mirror_panels[1], _mirror_panels[2], _windshield_hud, _telemetry_panel, _event_feed, _hint_panel]
	var ids := MIRROR_LAYOUT_IDS + ["windshield_hud", "telemetry", "event_feed", "key_hints"]
	for index in ids.size():
		var id: String = ids[index]
		_hud_layout_editor.register_component(id, components[index], ClientConfig.LAYOUT_SPECS[id], ClientConfig.layout_defaults(id))
	_hud_layout_editor.component_changed.connect(_on_hud_component_changed)
	_hud_layout_editor.reset_requested.connect(_reset_hud_layout)
	_hud_layout_editor.finished.connect(editing_finished.emit)
	_hud_layout_editor.camera_changed.connect(camera_changed.emit)
	_hud_layout_editor.cockpit_reset_requested.connect(calibration_reset_requested.emit)
	_hud_layout_editor.center_mirror_dragged.connect(_drag_center_mirror)


func _drag_center_mirror(delta: Vector2) -> void:
	var ego := _scene_3d.ego_vehicle
	var mirrors := ego.physical_mirror_nodes()
	if mirrors.size() < 3:
		return
	var glass := mirrors[2]
	if not is_instance_valid(glass):
		return
	var camera := _scene_3d.camera
	var center := glass.global_transform * glass.get_aabb().get_center()
	var depth := -camera.to_local(center).z
	if depth <= camera.near:
		return
	var pixel := camera.unproject_position(center)
	var displacement := camera.project_position(pixel + delta, depth) - camera.project_position(pixel, depth)
	var shift := ego.global_basis.inverse() * displacement
	var cockpit := _calibration
	var keys := ["center_mirror_x", "center_mirror_y", "center_mirror_z"]
	for axis in 3:
		var key: String = keys[axis]
		var limits: Vector2 = ClientConfig.COCKPIT_CALIBRATION_LIMITS[key]
		cockpit[key] = clampf(float(cockpit[key]) + shift[axis], limits.x, limits.y)
	camera_changed.emit()


func refresh_physical_mirror_markers() -> void:
	var camera := _scene_3d.camera
	var vehicle := _scene_3d.ego_vehicle
	var physical_enabled: bool = _driving and not _client_config.values["cockpit"]["virtual_side_mirrors"]
	var markers := {}
	var viewport_rect := Rect2(Vector2.ZERO, Vector2(_viewport_3d.size))
	var mirrors := vehicle.physical_mirror_nodes()
	for index in mirrors.size():
		var rect := _project_cockpit_surface(mirrors[index], camera, viewport_rect) if physical_enabled else Rect2()
		vehicle.set_physical_mirror_visible(index, rect.has_area())
		if _hud_layout_editor.active and rect.has_area():
			markers[MIRROR_LAYOUT_IDS[index]] = rect.grow(5.0).intersection(viewport_rect)
	if _hud_layout_editor.active and _driving:
		var cluster := _project_cockpit_surface(vehicle.cluster_screen, camera, viewport_rect)
		if cluster.has_area():
			markers["cluster"] = cluster.grow(5.0).intersection(viewport_rect)
	_hud_layout_editor.set_physical_mirror_markers(markers)


func _project_cockpit_surface(mesh: MeshInstance3D, camera: Camera3D, viewport_rect: Rect2) -> Rect2:
	if not is_instance_valid(mesh) or not mesh.is_visible_in_tree():
		return Rect2()
	var bounds := mesh.get_aabb()
	var transform := camera.global_transform.affine_inverse() * mesh.global_transform
	var projected := PackedVector2Array()
	var near_plane := -camera.near
	for corner in 8:
		var point := transform * bounds.get_endpoint(corner)
		if point.z <= near_plane:
			projected.append(camera.unproject_position(camera.to_global(point)))
			continue
		for axis in [1, 2, 4]:
			var neighbor := transform * bounds.get_endpoint(corner ^ axis)
			if neighbor.z < near_plane:
				var clipped := point.lerp(neighbor, (near_plane - point.z) / (neighbor.z - point.z))
				projected.append(camera.unproject_position(camera.to_global(clipped)))
	if projected.is_empty():
		return Rect2()
	var rect := Rect2(projected[0], Vector2.ZERO)
	for point in projected:
		rect = rect.expand(point)
	if viewport_rect.encloses(rect) or not viewport_rect.intersects(rect):
		return rect.intersection(viewport_rect)
	var hull := Geometry2D.convex_hull(projected)
	if hull.size() > 1 and hull[0].is_equal_approx(hull[-1]):
		hull.remove_at(hull.size() - 1)
	var screen := PackedVector2Array([viewport_rect.position, Vector2(viewport_rect.end.x, viewport_rect.position.y),
		viewport_rect.end, Vector2(viewport_rect.position.x, viewport_rect.end.y)])
	if hull.size() < 3:
		return Rect2()
	for polygon in Geometry2D.intersect_polygons(hull, screen):
		var clipped_rect := Rect2(polygon[0], Vector2.ZERO)
		for point in polygon:
			clipped_rect = clipped_rect.expand(point)
		return clipped_rect
	return Rect2()


func _on_hud_component_changed(id: String) -> void:
	_apply_hud_component(id)
	settings_changed.emit()


func _reset_hud_layout() -> void:
	var layout: Dictionary = _client_config.values["layout"]
	for id in ClientConfig.LAYOUT_SPECS:
		layout[id] = ClientConfig.layout_defaults(id)
		_apply_hud_component(id)
	_hud_layout_editor.set_layout(layout)
	settings_changed.emit()


func _apply_hud_component(id: String) -> void:
	var settings: Dictionary = _client_config.values["layout"][id]
	var mirror_index := MIRROR_LAYOUT_IDS.find(id)
	if mirror_index >= 0:
		_scene_3d.ego_vehicle.set_mirror_camera_params(mirror_index, settings["yaw_deg"], settings["pitch_deg"], settings["fov_deg"], settings["roll_deg"])
		(_mirror_panels[mirror_index].get_child(0) as TextureRect).flip_h = settings["flip_h"]
		return
	match id:
		"windshield_hud":
			_windshield_hud.modulate.a = settings["opacity"]
			_hud_speed.visible = settings["show_speed"]
			_hud_left_indicator.visible = settings["show_turn_signals"]
			_hud_right_indicator.visible = settings["show_turn_signals"]
			_scale_windshield_hud()
			update_windshield_hud()
		"telemetry":
			_telemetry_panel.modulate.a = settings["opacity"]
			if settings["detailed"] and float(settings["width"]) < 460.0:
				settings["width"] = 460.0
				_hud_layout_editor.apply_layout()
			_refresh_telemetry()
		"event_feed":
			_event_feed.item_lifetime = settings["lifetime_s"]
			_event_feed.fade_duration = settings["fade_s"]
			_event_feed.max_items = int(settings["max_items"])


func _scale_windshield_hud() -> void:
	var base: Vector2 = ClientConfig.LAYOUT_SPECS["windshield_hud"][3]
	var layout: Dictionary = _client_config.values["layout"]["windshield_hud"]
	var fit := Vector2(layout["width"], layout["height"]) / base
	var scale_factor := minf(fit.x, fit.y) * float(layout["scale"])
	_hud_content.size = base
	_hud_content.scale = Vector2.ONE * scale_factor
	var measured := _hud_content.size * scale_factor
	_windshield_hud.custom_minimum_size = measured
	_hud_content.position = (_windshield_hud.size - measured) * 0.5


func _build_windshield_hud(stage: Control) -> void:
	_windshield_hud = Control.new()
	_windshield_hud.z_index = 20
	_windshield_hud.mouse_filter = Control.MOUSE_FILTER_IGNORE
	stage.add_child(_windshield_hud)
	_windshield_hud.hide()
	_hud_content = VBoxContainer.new()
	_hud_content.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_hud_content.alignment = BoxContainer.ALIGNMENT_CENTER
	_hud_content.add_theme_constant_override("separation", 0)
	_windshield_hud.add_child(_hud_content)
	_windshield_hud.resized.connect(_scale_windshield_hud)
	_hud_content.minimum_size_changed.connect(_scale_windshield_hud)

	var row := HBoxContainer.new()
	row.alignment = BoxContainer.ALIGNMENT_CENTER
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_theme_constant_override("separation", 12)
	_hud_content.add_child(row)
	_hud_left_indicator = _make_hud_label(row, "◀", 15)
	_hud_speed = _make_hud_label(row, "0", 29)
	_hud_speed.custom_minimum_size.x = 62.0
	_hud_right_indicator = _make_hud_label(row, "▶", 15)
	_hud_status = _make_hud_label(_hud_content, "km/h    D    AUTO", 13)


func _make_hud_label(parent: Control, text: String, font_size: int) -> Label:
	var label := Label.new()
	label.text = text
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.add_theme_font_size_override("font_size", font_size)
	label.add_theme_color_override("font_color", Color(0.46, 1.0, 0.83, 0.85))
	label.add_theme_color_override("font_outline_color", Color(0.03, 0.17, 0.16, 0.68))
	label.add_theme_constant_override("outline_size", 2)
	parent.add_child(label)
	return label


func update_windshield_hud() -> void:
	if not _windshield_hud.visible:
		return
	# Use the same telemetry and blinker phase as the in-dash instrument screen.
	var cluster := _scene_3d.ego_vehicle._cluster
	var settings: Dictionary = _client_config.values["layout"]["windshield_hud"]
	_hud_speed.text = str(roundi(cluster.speed_kmh))
	var gear := cluster.gear + "    " if settings["show_gear"] else ""
	_hud_status.text = "%s%s%s" % ["km/h    " if settings["show_speed"] else "", gear, cluster.drive_mode]
	_hud_left_indicator.modulate.a = 1.0 if cluster.left_on else 0.0
	_hud_right_indicator.modulate.a = 1.0 if cluster.right_on else 0.0


func _build_mirror_panels(stage: Control) -> void:
	var style := StyleBoxFlat.new()
	style.bg_color = Color("#192331")
	style.border_color = Color("#8297aa")
	style.set_border_width_all(1)
	style.set_content_margin_all(2)
	style.shadow_size = 4
	style.shadow_offset = Vector2(0, 2)
	style.shadow_color = Color(0.06, 0.10, 0.18, 0.12)
	for index in MIRROR_LAYOUT_IDS.size():
		var frame := PanelContainer.new()
		frame.z_index = 20
		frame.mouse_filter = Control.MOUSE_FILTER_IGNORE
		frame.add_theme_stylebox_override("panel", style)
		stage.add_child(frame)
		var texture := TextureRect.new()
		texture.texture = _scene_3d.ego_vehicle.mirror_texture(index)
		texture.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		texture.stretch_mode = TextureRect.STRETCH_KEEP
		texture.flip_h = true
		texture.mouse_filter = Control.MOUSE_FILTER_IGNORE
		frame.add_child(texture)
		texture.resized.connect(_resize_virtual_mirror.bind(index, texture))
		var badge := Label.new()
		badge.text = ["L", "R", "C"][index]
		badge.position = Vector2(7, 4)
		badge.mouse_filter = Control.MOUSE_FILTER_IGNORE
		badge.add_theme_font_size_override("font_size", 12)
		badge.add_theme_color_override("font_color", Color.WHITE)
		badge.add_theme_color_override("font_outline_color", Color("#182b3d"))
		badge.add_theme_constant_override("outline_size", 5)
		texture.add_child(badge)
		frame.hide()
		_mirror_panels.append(frame)


func _refresh_side_mirrors() -> void:
	var enabled: bool = _driving and _client_config.values["cockpit"]["virtual_side_mirrors"]
	for panel in _mirror_panels:
		panel.visible = enabled
	_scene_3d.ego_vehicle.set_virtual_mirrors_enabled(enabled)
	for index in _mirror_panels.size():
		_resize_virtual_mirror(index, _mirror_panels[index].get_child(0) as TextureRect)
	if _hud_layout_editor != null:
		refresh_physical_mirror_markers()


func _resize_virtual_mirror(index: int, texture: TextureRect) -> void:
	if texture.get_parent().visible:
		_scene_3d.ego_vehicle.set_virtual_mirror_size(index, texture.size)


func _build_telemetry_panel(stage: Control) -> void:
	_telemetry_panel = PanelContainer.new()
	_telemetry_panel.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_telemetry_panel.z_index = 20
	_telemetry_panel.theme_type_variation = &"StatusCard"
	stage.add_child(_telemetry_panel)

	_status_label = Label.new()
	_status_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_status_label.add_theme_font_size_override("font_size", 12)
	var font := SystemFont.new()
	font.font_names = PackedStringArray(["Cascadia Mono", "Consolas", "Monospace"])
	_status_label.add_theme_font_override("font", font)
	_telemetry_panel.add_child(_status_label)


func _fit_all_hud_labels() -> void:
	if _telemetry_panel != null and _status_label != null:
		_fit_hud_label(_telemetry_panel, _status_label)
	if _hint_panel != null and _hint_label != null:
		_fit_hud_label(_hint_panel, _hint_label)


func _fit_hud_label(panel: PanelContainer, label: Label) -> void:
	if panel == null or label == null or size.x <= 0.0:
		return
	var font := label.get_theme_font("font")
	var font_size := label.get_theme_font_size("font_size")
	var text_w := font.get_string_size(label.text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x if font != null else 0.0
	var max_safe_w := maxf(size.x - 36.0, 240.0)
	var style := panel.get_theme_stylebox("panel")
	var pad_x := (style.get_margin(SIDE_LEFT) + style.get_margin(SIDE_RIGHT)) if style != null else 18.0
	if text_w + pad_x > max_safe_w:
		label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		label.custom_minimum_size.x = maxf(max_safe_w - pad_x, 120.0)
	else:
		label.autowrap_mode = TextServer.AUTOWRAP_OFF
		label.custom_minimum_size.x = 0.0
	if _hud_layout_editor != null:
		_hud_layout_editor.apply_layout()


func _refresh_telemetry() -> void:
	if not _telemetry_panel.visible:
		return
	_telemetry_fps = Engine.get_frames_per_second()
	var signals: Dictionary = snapshot_data.get("signals", {})
	var vehicles := 0
	for entity in snapshot_data.get("entities", []):
		if entity["kind"] in ["EgoVehicle", "BackgroundVehicle"]:
			vehicles += 1
	_status_label.text = _strings.text("Tick %d  %.1fs  NS:%s EW:%s  Veh:%d  %d FPS", "帧 %d  %.1f秒  南北:%s 东西:%s  车辆:%d  %d FPS") % [
		int(snapshot_data.get("tick", 0)), float(snapshot_data.get("sim_time", 0.0)),
		_signal_status_text(signals.get("north_south", "-")), _signal_status_text(signals.get("east_west", "-")),
		vehicles, _telemetry_fps,
	]
	if _client_config.values["layout"]["telemetry"]["detailed"]:
		_status_label.text += _strings.text("  Ped:%d  Haz:%d", "  行人:%d  抛洒物:%d") % [
			snapshot_data.get("entities", []).size() - vehicles, snapshot_data.get("hazards", []).size()]
	_fit_hud_label(_telemetry_panel, _status_label)


func _signal_status_text(state: String) -> String:
	if _command_palette.display_language == "zh":
		return {"Red": "红", "Yellow": "黄", "Green": "绿"}.get(state, state.left(1))
	return state.left(1)


func _build_contact_card(stage: Control) -> void:
	_contact_overlay = CenterContainer.new()
	_contact_overlay.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_contact_overlay.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_contact_overlay.z_index = 22
	_contact_overlay.hide()
	stage.add_child(_contact_overlay)

	var card := PanelContainer.new()
	card.custom_minimum_size.x = 370
	card.theme_type_variation = &"InputCard"
	_contact_overlay.add_child(card)

	var column := VBoxContainer.new()
	column.add_theme_constant_override("separation", 14)
	card.add_child(column)
	var heading := Label.new()
	heading.text = "Contact details"
	heading.add_theme_font_size_override("font_size", 18)
	column.add_child(heading)

	_contact_details = Label.new()
	column.add_child(_contact_details)

	var actions := HBoxContainer.new()
	actions.alignment = BoxContainer.ALIGNMENT_END
	actions.add_theme_constant_override("separation", 8)
	column.add_child(actions)
	_contact_clear_btn = UiStrings.button("Clear Contact (C)", _command_palette.execute_command.bind("contact.clear"))
	actions.add_child(_contact_clear_btn)
	actions.add_child(UiStrings.button("Close", _contact_overlay.hide))


func _contact_entity(entity_id: int) -> Dictionary:
	for entity in snapshot_data.get("entities", []):
		if int(entity["id"]) == entity_id:
			return entity
	for hazard in snapshot_data.get("hazards", []):
		if int(hazard["id"]) == entity_id:
			return {"kind": hazard["kind"], "pose": hazard["pose"], "speed": 0.0}
	return {}


func _contact_party(entity_id: int, entity: Dictionary) -> String:
	var kind := String(entity.get("kind", "Entity"))
	match kind:
		"EgoVehicle":
			kind = "Ego"
		"BackgroundVehicle":
			kind = "Vehicle"
	return "%s #%d" % [kind, entity_id]


func _contact_key(contact: Dictionary) -> String:
	return "%d:%d:%d" % [int(contact.get("id", contact.get("contact_id", 0))), int(contact["first"]), int(contact["second"])]


func _announce_contact(contact: Dictionary, key: String, bridge: MovaraBridge, ego_id: int) -> void:
	var first_id := int(contact["first"])
	var second_id := int(contact["second"])
	if ego_id in [first_id, second_id]:
		ego_contact_started.emit()
	var first := _contact_entity(first_id)
	# Older OpenDRIVE bridges report the ego ID in both fields.
	var second := _contact_entity(second_id) if first_id != second_id else {}
	var first_name := _contact_party(first_id, first)
	var second_name := _contact_party(second_id, second) if first_id != second_id else "Unknown participant"
	var first_speed := "%.1f km/h" % (absf(float(first["speed"])) * 3.6) if first.has("speed") else "Unavailable"
	var second_speed := "%.1f km/h" % (absf(float(second["speed"])) * 3.6) if second.has("speed") else "Unavailable"
	var position: Variant = contact.get("contact_point")
	var position_label := "Position (MovaraWorld)"
	var position_text := "Unavailable"
	if position is Dictionary:
		var point := bridge.core_pos_to_godot(float(position["x"]), float(position["y"]), float(position["z"]))
		position_text = "(%.2f, %.2f, %.2f) m" % [point.x, point.y, point.z]
	elif first.has("pose") and second.has("pose"):
		var a: Dictionary = first["pose"]["position"]
		var b: Dictionary = second["pose"]["position"]
		var point := bridge.core_pos_to_godot(
			(float(a["x"]) + float(b["x"])) * 0.5,
			(float(a["y"]) + float(b["y"])) * 0.5,
			(float(a["z"]) + float(b["z"])) * 0.5
		)
		position_label = "Entity midpoint (MovaraWorld)"
		position_text = "(%.2f, %.2f, %.2f) m" % [point.x, point.y, point.z]
	var summary := "%s ↔ %s" % [first_name, second_name]
	var details := "%s   %s\n%s   %s\n\nTick %d   Simulation time %.2f s\n%s   %s" % [
		first_name, first_speed, second_name, second_speed,
		int(contact.get("tick", snapshot_data.get("tick", 0))),
		float(contact.get("sim_time", snapshot_data.get("sim_time", 0.0))),
		position_label, position_text,
	]
	_event_feed.push("Contact: " + summary, "alert", "Details", _show_contact_details.bind(key, details))


func _show_contact_details(key: String, details: String) -> void:
	_detail_contact_key = key
	_contact_details.text = details
	_contact_clear_btn.disabled = _halted or not _active_contact_keys.has(key)
	_contact_overlay.show()


func reset_contacts() -> void:
	_active_contact_keys.clear()
	_contact_overlay.hide()
	_event_feed.clear()

