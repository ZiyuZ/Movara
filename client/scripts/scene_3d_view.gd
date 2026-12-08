extends Node3D
class_name Scene3DView

const VehicleProfiles := preload("res://scripts/vehicle_profiles.gd")
const PedestrianGait := preload("res://scripts/pedestrian_gait.gd")
const VehicleAssetLibrary := preload("res://scripts/vehicle_asset_library.gd")
const LeftTurnSignals := preload("res://scripts/left_turn_signals.gd")
const SpatialFrame := preload("res://scripts/spatial_frame.gd")
const WheelSpin := preload("res://scripts/vehicle_wheel_spin.gd")

const ROAD_MAT_COLOR := Color(0.145, 0.165, 0.195, 1.0)
const SIDEWALK_MAT_COLOR := Color(0.24, 0.27, 0.31, 1.0)
const CROSSWALK_MAT_COLOR := Color(0.86, 0.89, 0.93, 1.0)
const LANE_MARK_MAT_COLOR := Color(0.56, 0.63, 0.72, 1.0)
const NPC_COLOR := Color(0.376, 0.647, 0.980, 1.0)
const PED_WALK_COLOR := Color(0.204, 0.827, 0.600, 1.0)
const PED_WAIT_COLOR := Color(0.984, 0.749, 0.141, 1.0)
const PED_JAYWALK_COLOR := Color(0.957, 0.247, 0.369, 1.0)
const STREETLIGHT_LIMIT := 12
const NPC_HEADLIGHT_LIMIT := 8
const NPC_HEADLIGHT_RADIUS_SQUARED := 65.0 * 65.0
const LightRig := preload("res://scripts/vehicle_light_rig.gd")

signal lighting_availability_changed
const STOPPED_COLOR := Color(0.937, 0.267, 0.267, 1.0)

var ego_vehicle: JoltEgoVehicle
const ENVIRONMENT_TRANSITION_SECONDS := 1.1
const MAP_MIN_ALTITUDE := 3.5
const MAP_DEFAULT_MAX_ALTITUDE := 600.0
var map_max_altitude: float = MAP_DEFAULT_MAX_ALTITUDE
const MAP_DEFAULT_ALTITUDE := 90.0
const MAP_2D_BLEND_START := 110.0
const MAP_2D_BLEND_END := 150.0
const MAP_HIGH_ALTITUDE := 120.0
const MAP_MID_ALTITUDE := 72.0
const MAP_NEAR_ALTITUDE := 20.0
const CHASE_MIN_DISTANCE := 3.5
const CHASE_MAX_DISTANCE := 18.0
const CHASE_DEFAULT_DISTANCE := 11.5
const CAMERA_TRANSITION_SECONDS := 0.34
const CHASE_FOV_DEG := 62.0
const MAP_FOV_DEG := 56.0
const WORLD_MAX_TEX_DIM := 1024
const PROP_CULL_DISTANCES := {
	"low": [75.0, 110.0],
	"medium": [135.0, 180.0],
	"high": [220.0, 300.0],
	"ultra": [280.0, 360.0],
}

enum CameraMode { FIRST_PERSON, CHASE, FREE_MAP }

var defer_ego_visual: bool = false
var camera: Camera3D
var camera_mode: CameraMode = CameraMode.FREE_MAP
var target_entity_id: int = -1
var _ego_entity_id: int = -1
var _last_vehicle_mode: CameraMode = CameraMode.CHASE
var map_orbit_mode := false
var map_altitude := MAP_DEFAULT_ALTITUDE
var map_pitch_deg := -88.0
var map_follow_id := -1
var _map_target_altitude := MAP_DEFAULT_ALTITUDE
var _map_focus := Vector3.ZERO
var _map_target_focus := Vector3.ZERO
var _map_yaw := 0.0
var _map_tilt := 0.0
var _map_north_tween: Tween
var _free_look := Vector2.ZERO
var _free_look_dragging := false
var _chase_offset := Vector3.ZERO
var _chase_distance := CHASE_DEFAULT_DISTANCE
var _chase_target_distance := CHASE_DEFAULT_DISTANCE
var _atmosphere := {}
var _atmosphere_tween: Tween
var _surface_from := Vector4.ZERO
var _surface_target := Vector4.ZERO
var _environment_blend := 1.0
var driver_cockpit_mode: bool = false
var _cam_transition_active := false
var _cam_transition_elapsed := 0.0
var _cam_transition_duration := CAMERA_TRANSITION_SECONDS
var _cam_from_transform := Transform3D.IDENTITY
var _cam_from_local_target: Node3D
var _cam_from_fov := CHASE_FOV_DEG
var _cam_from_near := 0.05
var _cam_pending_cockpit_reveal := false

var _world_root: Node3D
var _entity_nodes: Dictionary = {} # entity_id -> Node3D
var _signal_lamps: Array[Dictionary] = []
var _glb_signal_nodes: Array[Dictionary] = []
var _left_turn_states: Dictionary = {}
var _left_arrow_texture: ImageTexture
var _straight_arrow_texture: ImageTexture
var _signal_arrow_style: String = "auto"
var _left_arrow_lens: QuadMesh
var _signal_centers: Dictionary = {}
var _junction_light_states: Dictionary = {}
var _north_south_signal := "Red"
var _east_west_signal := "Red"
var _blinker_clock: float = 0.0
var _prev_by_id: Dictionary = {}
var _asset_library := VehicleAssetLibrary.new()
var _sky_mat: ProceduralSkyMaterial
var _env: Environment
var _sun: DirectionalLight3D
var _rain_particles: GPUParticles3D
var _snow_particles: GPUParticles3D
var _sand_particles: GPUParticles3D
var _road_surfaces: Array[Dictionary] = []
var _ring_road_material: StandardMaterial3D
var _cover_surfaces: Dictionary = {}
var _road_wetness: float = -1.0
var _snow_cover: float = -1.0
var _sand_cover: float = -1.0
var _surface_cover_overlay: ShaderMaterial
const SnowRoadShader := preload("res://scripts/snow_road.gdshader")
var _sun_preset: String = "Noon"
var _weather_preset: String = "Clear"
var _sun_elevation := 56.0
var _fog_visibility := 2000.0
var _precip_intensity := 0.0
var _cloud_cover := 0.15
var driver_fov_deg := 64.0
var _hazard_nodes: Dictionary = {}
var _night_active := false
var _streetlight_brightness := 1.0
var _npc_headlight_brightness := 1.0
var _npc_headlights: Array[SpotLight3D] = []
var _streetlight_positions: Array[Vector3] = []
var _streetlights: Array[SpotLight3D] = []
var _streetlight_lens_sizes: Array[Vector2] = []
var _streetlight_lenses: MultiMeshInstance3D
var _light_refresh_timer := 0.0
var _quality_preset: String = "medium"
var _shadow_quality: String = "medium"
var _cull_props: Array[Dictionary] = []


func _ready() -> void:
	_setup_environment()
	_world_root = Node3D.new()
	_world_root.name = "WorldRoot"
	add_child(_world_root)

	ego_vehicle = JoltEgoVehicle.new()
	ego_vehicle.name = "JoltEgoVehicle"
	ego_vehicle.defer_visual = defer_ego_visual
	add_child(ego_vehicle)

	camera = Camera3D.new()
	camera.fov = 64.0
	camera.near = 0.25
	camera.far = 1500.0
	camera.position = Vector3(0.0, 22.0, 32.0)
	add_child(camera)
	_rain_particles = _make_precipitation(false)
	_snow_particles = _make_precipitation(true)
	_sand_particles = _make_sand_particles()
	_surface_cover_overlay = ShaderMaterial.new()
	_surface_cover_overlay.shader = SnowRoadShader
	_apply_atmosphere()
	apply_graphics_settings(_quality_preset, _shadow_quality)


func apply_graphics_settings(quality_preset: String, shadow_quality: String) -> void:
	_quality_preset = quality_preset if quality_preset in ["low", "medium", "high", "ultra"] else "medium"
	_shadow_quality = shadow_quality if shadow_quality in ["off", "low", "medium", "high"] else "medium"
	if _sun != null:
		_sun.shadow_bias = 0.05
		_sun.shadow_normal_bias = 1.4
		match _shadow_quality:
			"off":
				_sun.shadow_enabled = false
			"low":
				_sun.shadow_enabled = true
				_sun.directional_shadow_mode = DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS
				_sun.directional_shadow_max_distance = 85.0
				_sun.shadow_blur = 0.8
				RenderingServer.directional_shadow_atlas_set_size(1024, true)
			"medium":
				_sun.shadow_enabled = true
				_sun.directional_shadow_mode = DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS
				_sun.directional_shadow_max_distance = 135.0
				_sun.shadow_blur = 1.25
				RenderingServer.directional_shadow_atlas_set_size(2048, true)
			"high":
				_sun.shadow_enabled = true
				_sun.directional_shadow_mode = DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS
				_sun.directional_shadow_max_distance = 220.0
				_sun.shadow_blur = 1.6
				RenderingServer.directional_shadow_atlas_set_size(4096, true)
	var vp := get_viewport()
	if vp != null:
		vp.use_taa = false
		vp.screen_space_aa = Viewport.SCREEN_SPACE_AA_FXAA
		match _quality_preset:
			"low":
				vp.msaa_3d = Viewport.MSAA_DISABLED
			"medium":
				vp.msaa_3d = Viewport.MSAA_2X
			"high", "ultra":
				vp.msaa_3d = Viewport.MSAA_4X
	if _env != null:
		_env.ssao_enabled = false
		_env.glow_enabled = _quality_preset != "low"
		_env.ambient_light_sky_contribution = 0.88 if _quality_preset == "ultra" else 0.75
		var base_ambient := float(_atmosphere.get("ambient_energy", 0.85))
		_env.ambient_light_energy = base_ambient * _ambient_energy_scale()
	_apply_prop_culling_distances()


func _ambient_energy_scale() -> float:
	return 1.15 if _quality_preset == "ultra" else 1.0


func _apply_prop_culling_distances() -> void:
	var dists: Array = PROP_CULL_DISTANCES.get(_quality_preset, [135.0, 180.0])
	var prop_dist := float(dists[0])
	var foliage_dist := float(dists[1])
	for entry in _cull_props:
		var mi: MeshInstance3D = entry["mesh"]
		if is_instance_valid(mi):
			mi.visibility_range_end = foliage_dist if bool(entry["foliage"]) else prop_dist


func set_environment_controls(settings: Dictionary, animate: bool = false) -> void:
	if _atmosphere_tween != null:
		_atmosphere_tween.kill()
	_environment_blend = 0.0 if animate else 1.0
	_surface_from = Vector4(maxf(_road_wetness, 0.0), maxf(_snow_cover, 0.0), maxf(_sand_cover, 0.0), ego_vehicle.surface_friction_scale)
	_sun_preset = settings["sun_preset"]
	_weather_preset = settings["weather_preset"]
	_sun_elevation = settings["sun_elevation_deg"]
	_streetlight_brightness = settings["streetlight_brightness"]
	_npc_headlight_brightness = settings["npc_headlight_brightness"]
	_fog_visibility = settings["fog_visibility_m"]
	_precip_intensity = settings["precip_intensity"]
	_cloud_cover = settings["cloud_cover"]
	_apply_atmosphere(animate)
	sync_environment({})


func set_lighting_brightness(streetlights: float, npc_headlights: float) -> void:
	_streetlight_brightness = streetlights
	_npc_headlight_brightness = npc_headlights
	_update_streetlights()
	_update_npc_headlight_setting()


func is_free_map() -> bool:
	return camera_mode == CameraMode.FREE_MAP


func is_first_person() -> bool:
	return camera_mode == CameraMode.FIRST_PERSON


func is_chase() -> bool:
	return camera_mode == CameraMode.CHASE


func is_ego_target() -> bool:
	return target_entity_id < 0 or target_entity_id == _ego_entity_id


func is_ego_cockpit() -> bool:
	return camera_mode == CameraMode.FIRST_PERSON and is_ego_target()


func last_vehicle_mode() -> CameraMode:
	return _last_vehicle_mode


func _resolve_target_node(ego_id: int = -1) -> Node3D:
	if ego_id >= 0:
		_ego_entity_id = ego_id
	if is_ego_target():
		return ego_vehicle
	return _entity_nodes.get(target_entity_id)


func set_driver_fov(value: float) -> void:
	driver_fov_deg = value
	if is_ego_cockpit() and not _cam_transition_active and camera != null:
		camera.fov = value


func set_cockpit_calibration(seat_offset: Vector3, mirror_offset: Vector3, mirror_scale: float) -> void:
	ego_vehicle.set_cockpit_calibration(seat_offset, mirror_offset, mirror_scale)
	if is_ego_cockpit():
		_update_camera(0.0)


func set_free_look_dragging(enabled: bool) -> void:
	_free_look_dragging = enabled


func drag_free_look(motion: Vector2) -> void:
	_free_look += motion * 0.003
	if camera_mode == CameraMode.FIRST_PERSON:
		_free_look.x = clampf(_free_look.x, deg_to_rad(-110.0), deg_to_rad(110.0))
		_free_look.y = clampf(_free_look.y, deg_to_rad(-45.0), deg_to_rad(45.0))
	else:
		_free_look.x = wrapf(_free_look.x, -PI, PI)
		_free_look.y = clampf(_free_look.y, deg_to_rad(-20.0), deg_to_rad(50.0))


func reset_free_look() -> void:
	_free_look = Vector2.ZERO
	_chase_offset = Vector3.ZERO


func reset_map_orbit(focus: Vector3) -> void:
	if _map_north_tween != null:
		_map_north_tween.kill()
	_map_focus = focus
	_map_target_focus = focus
	map_altitude = MAP_DEFAULT_ALTITUDE
	_map_target_altitude = map_altitude
	_map_yaw = 0.0
	_map_tilt = 0.0
	map_follow_id = -1


func set_map_extent(span_m: float) -> void:
	map_max_altitude = maxf(MAP_DEFAULT_MAX_ALTITUDE, span_m * 1.8)
	if camera != null:
		camera.far = maxf(1800.0, map_max_altitude * 3.5)


func prepare_map_from_target(target_id: int = -1, from_scroll: bool = false) -> void:
	if _map_north_tween != null:
		_map_north_tween.kill()
	var anchor := ego_vehicle as Node3D
	if target_id >= 0 and target_id != _ego_entity_id:
		var candidate: Node3D = _entity_nodes.get(target_id)
		if is_instance_valid(candidate):
			anchor = candidate
	elif not is_ego_target():
		var current := _resolve_target_node()
		if is_instance_valid(current):
			anchor = current
	if anchor == null:
		return
	var offset := camera.global_position - anchor.global_position
	_map_focus = anchor.global_position
	_map_target_focus = anchor.global_position
	map_altitude = clampf(offset.y, MAP_MIN_ALTITUDE, map_max_altitude)
	_map_target_altitude = map_altitude if from_scroll else clampf(maxf(map_altitude * 1.18, 22.0), MAP_MIN_ALTITUDE, map_max_altitude)
	var xz := Vector2(offset.x, offset.z)
	_map_yaw = atan2(xz.x, xz.y) if xz.length_squared() > 0.001 else 0.0
	_map_tilt = 0.0
	map_follow_id = -1


func prepare_map_from_vehicle(from_scroll: bool = false) -> void:
	prepare_map_from_target(target_entity_id, from_scroll)


func prepare_vehicle_chase(initial_distance: float = CHASE_DEFAULT_DISTANCE) -> void:
	_chase_distance = clampf(initial_distance, CHASE_MIN_DISTANCE, CHASE_MAX_DISTANCE)
	_chase_target_distance = _chase_distance
	_chase_offset = Vector3.ZERO
	_free_look = Vector2.ZERO


func prepare_ego_chase() -> void:
	prepare_vehicle_chase(CHASE_DEFAULT_DISTANCE)


func set_map_follow_id(id: int, animate: bool = true) -> void:
	if map_follow_id == id:
		return
	map_follow_id = id
	if id < 0:
		_map_target_focus = _map_focus
		return
	if _map_target_altitude > MAP_HIGH_ALTITUDE - 15.0:
		_map_target_altitude = MAP_MID_ALTITUDE
	if animate and camera_mode == CameraMode.FREE_MAP and camera != null and is_inside_tree():
		_begin_camera_transition(null, 0.32)


func scroll_vehicle_camera(steps: float) -> Dictionary:
	if camera_mode == CameraMode.FIRST_PERSON:
		if steps < 0.0:
			_chase_distance = CHASE_MIN_DISTANCE
			_chase_target_distance = clampf(CHASE_MIN_DISTANCE * pow(0.85, steps), CHASE_MIN_DISTANCE, CHASE_MAX_DISTANCE)
			_chase_offset = Vector3.ZERO
			return {"action": "exit_chase", "map_steps": 0.0}
		return {"action": "none", "map_steps": 0.0}
	if camera_mode != CameraMode.CHASE:
		return {"action": "none", "map_steps": 0.0}
	var distance := _chase_target_distance * pow(0.85, steps)
	if steps > 0.0 and _chase_target_distance <= CHASE_MIN_DISTANCE + 0.05 and distance < CHASE_MIN_DISTANCE:
		return {"action": "enter_first_person", "map_steps": 0.0}
	_chase_target_distance = clampf(distance, CHASE_MIN_DISTANCE, CHASE_MAX_DISTANCE)
	if distance > CHASE_MAX_DISTANCE:
		var overflow := log(distance / CHASE_MAX_DISTANCE) / log(0.85)
		return {"action": "enter_free_map", "map_steps": overflow}
	return {"action": "none", "map_steps": 0.0}


func zoom_map(steps: float) -> void:
	_map_target_altitude = clampf(_map_target_altitude * pow(0.82, steps), MAP_MIN_ALTITUDE, map_max_altitude)


func focus_map_junction(focus: Vector3, junction_id: int) -> void:
	var closest := INF
	for head: Dictionary in _glb_signal_nodes + _signal_lamps:
		if head.get("junction_id", -1) != junction_id:
			continue
		var position: Vector3 = head["position"]
		var distance := camera.global_position.distance_squared_to(position)
		if distance < closest:
			closest = distance
			_map_target_focus = position
	if closest == INF:
		_map_target_focus = focus
	_map_target_altitude = minf(_map_target_altitude, 40.0)
	_begin_camera_transition(null)


func begin_map_pan() -> void:
	_cam_transition_active = false
	_map_target_focus = _map_focus


func pan_map(motion: Vector2) -> void:
	var meters_per_pixel := 2.0 * tan(deg_to_rad(camera.fov * 0.5)) * camera.global_position.distance_to(_map_focus)
	meters_per_pixel /= maxf(float(get_viewport().get_visible_rect().size.y), 1.0)
	var right := camera.global_basis.x
	var forward := Vector3.UP.cross(right)
	var pitch_scale := maxf(sin(deg_to_rad(-map_pitch_deg)), 0.5)
	_map_target_focus += (-right * motion.x + forward * motion.y / pitch_scale) * meters_per_pixel


func rotate_map(motion: Vector2) -> void:
	if _map_north_tween != null:
		_map_north_tween.kill()
	_map_yaw = wrapf(_map_yaw - motion.x * 0.005, -PI, PI)
	_map_tilt = clampf(_map_tilt - motion.y * 0.14, -14.0, 14.0)


func reset_map_north() -> void:
	if _map_north_tween != null:
		_map_north_tween.kill()
	_map_yaw = wrapf(_map_yaw, -PI, PI)
	_map_north_tween = create_tween().set_trans(Tween.TRANS_CUBIC).set_ease(Tween.EASE_OUT)
	_map_north_tween.tween_property(self, "_map_yaw", 0.0, 0.35)


func map_yaw() -> float:
	return _map_yaw


func map_focus() -> Vector3:
	return _map_focus


func map_2d_blend() -> float:
	if camera_mode != CameraMode.FREE_MAP:
		return 0.0
	return clampf(smoothstep(MAP_2D_BLEND_START, MAP_2D_BLEND_END, map_altitude), 0.0, 1.0)


func map_pixels_per_meter(viewport_height: float) -> float:
	if camera == null:
		return 5.6
	var dist := maxf(camera.global_position.distance_to(_map_focus), 1.0)
	var world_h := 2.0 * dist * tan(deg_to_rad(camera.fov * 0.5))
	return maxf(viewport_height, 1.0) / maxf(world_h, 0.01)


func map_semantic_tier() -> int:
	if map_altitude >= MAP_HIGH_ALTITUDE:
		return 0
	return 1 if map_altitude >= MAP_MID_ALTITUDE else 2


func _compute_map_camera_pose(delta: float, ego_id: int) -> Transform3D:
	if map_follow_id >= 0:
		var target: Node3D = ego_vehicle if map_follow_id == ego_id else _entity_nodes.get(map_follow_id)
		if is_instance_valid(target):
			_map_target_focus = target.global_position + Vector3.UP * 0.8
		else:
			map_follow_id = -1
	var weight := 1.0 if delta <= 0.0 else (1.0 - exp(-11.0 * delta))
	map_altitude = lerpf(map_altitude, _map_target_altitude, weight)
	_map_focus = _map_focus.lerp(_map_target_focus, 1.0 if _cam_transition_active else weight)
	var overhead := smoothstep(MAP_NEAR_ALTITUDE, MAP_HIGH_ALTITUDE, map_altitude)
	var blend_2d := map_2d_blend()
	var base_pitch := lerpf(-42.0, -88.0, overhead) + _map_tilt * (1.0 - 0.8 * overhead)
	map_pitch_deg = clampf(lerpf(base_pitch, -89.5, blend_2d), -89.5, -28.0)
	var back := Vector3.BACK.rotated(Vector3.UP, _map_yaw)
	var horizontal := map_altitude / tan(deg_to_rad(-map_pitch_deg))
	var cam_pos := _map_focus + Vector3.UP * map_altitude + back * horizontal
	return Transform3D(Basis.looking_at((_map_focus - cam_pos).normalized(), Vector3.UP), cam_pos)


func project_map_junction(junction: Dictionary, bridge: MovaraBridge) -> Vector2:
	var z := float(junction.get("z", 0.0)) + 0.5
	var world := bridge.core_pos_to_godot(junction["x"], junction["y"], z)
	return Vector2.INF if camera.is_position_behind(world) else camera.unproject_position(world)


func project_map_entity(entity: Dictionary) -> Rect2:
	var kind: String = entity["kind"]
	var node: Node3D = ego_vehicle if kind == "EgoVehicle" else _entity_nodes.get(int(entity["id"]))
	if not is_instance_valid(node) or not node.visible:
		return Rect2()
	var footprint: Dictionary = entity["footprint"]
	var dimensions := Vector3(1.8, 1.3, 0.62) if kind == "Cyclist" else Vector3(0.7, 1.7, 0.7)
	if footprint.has("Rectangle"):
		dimensions = Vector3(footprint["Rectangle"]["length"], dimensions.y if kind == "Cyclist" else 1.5, footprint["Rectangle"]["width"])
	var center := node.global_position + Vector3.UP * dimensions.y * 0.5
	if camera.is_position_behind(center):
		return Rect2()
	var screen := camera.unproject_position(center)
	var bounds := Rect2(screen - Vector2(6, 6), Vector2(12, 12))
	for x in [-0.5, 0.5]:
		for z in [-0.5, 0.5]:
			for y in [0.0, 1.0]:
				var corner := node.global_transform * (dimensions * Vector3(x, y, z))
				if not camera.is_position_behind(corner):
					bounds = bounds.expand(camera.unproject_position(corner))
	return bounds


func _begin_camera_transition(relative_node: Node3D = null, duration: float = CAMERA_TRANSITION_SECONDS) -> void:
	if camera == null:
		return
	_cam_transition_active = true
	_cam_transition_elapsed = 0.0
	_cam_transition_duration = maxf(duration, 0.05)
	_cam_from_fov = camera.fov
	_cam_from_near = camera.near
	if is_instance_valid(relative_node) and relative_node.is_inside_tree():
		_cam_from_local_target = relative_node
		_cam_from_transform = relative_node.global_transform.affine_inverse() * camera.global_transform
	else:
		_cam_from_local_target = null
		_cam_from_transform = camera.global_transform


func set_camera_mode(next_mode: CameraMode, next_target_id: int = -1, animate: bool = true) -> void:
	var was_mode := camera_mode
	var was_target := target_entity_id
	if next_target_id >= 0:
		target_entity_id = next_target_id
	elif target_entity_id < 0 and _ego_entity_id >= 0:
		target_entity_id = _ego_entity_id
	if next_mode != CameraMode.FREE_MAP and not is_ego_target() and not has_entity(target_entity_id):
		target_entity_id = _ego_entity_id
	camera_mode = next_mode
	map_orbit_mode = next_mode == CameraMode.FREE_MAP
	driver_cockpit_mode = is_ego_cockpit()
	if next_mode != CameraMode.FREE_MAP:
		_last_vehicle_mode = next_mode
	if camera != null:
		camera.keep_aspect = Camera3D.KEEP_HEIGHT
	var mode_changed := (was_mode != next_mode) or (was_target != target_entity_id)
	var entering_cockpit := is_ego_cockpit()
	if animate and mode_changed and camera != null and is_inside_tree():
		var stay_local := was_mode != CameraMode.FREE_MAP and next_mode != CameraMode.FREE_MAP and was_target == target_entity_id
		_begin_camera_transition(_resolve_target_node() if stay_local else null, CAMERA_TRANSITION_SECONDS)
		_cam_pending_cockpit_reveal = entering_cockpit
		if ego_vehicle != null:
			ego_vehicle.set_cockpit_view(false)
	else:
		_cam_transition_active = false
		_cam_pending_cockpit_reveal = false
		if ego_vehicle != null:
			ego_vehicle.set_cockpit_view(entering_cockpit)
		if camera != null:
			camera.fov = driver_fov_deg if entering_cockpit else (MAP_FOV_DEG if map_orbit_mode else CHASE_FOV_DEG)
			_update_camera(0.0)


func set_driver_cockpit_mode(enabled: bool, animate: bool = false, _was_map_mode: bool = false, front_id: int = -1) -> void:
	var next_mode := CameraMode.FREE_MAP if map_orbit_mode else (CameraMode.FIRST_PERSON if (enabled or front_id >= 0) else CameraMode.CHASE)
	var next_target := front_id if front_id >= 0 else (_ego_entity_id if enabled else target_entity_id)
	set_camera_mode(next_mode, next_target, animate)


func _setup_environment() -> void:
	_sky_mat = ProceduralSkyMaterial.new()
	_sky_mat.sun_angle_max = 30.0

	var sky := Sky.new()
	sky.sky_material = _sky_mat

	_env = Environment.new()
	_env.background_mode = Environment.BG_SKY
	_env.sky = sky
	_env.ambient_light_source = Environment.AMBIENT_SOURCE_SKY
	_env.ambient_light_sky_contribution = 0.75
	_env.ambient_light_energy = 0.85
	_env.tonemap_mode = Environment.TONE_MAPPER_AGX
	_env.ssao_enabled = false
	_env.glow_intensity = 0.24
	_env.glow_strength = 0.75
	_env.glow_hdr_threshold = 1.35
	_env.glow_hdr_scale = 1.0
	_env.glow_bloom = 0.0

	var world_env := WorldEnvironment.new()
	world_env.environment = _env
	add_child(world_env)

	_sun = DirectionalLight3D.new()
	_sun.shadow_enabled = true
	_sun.light_cull_mask = 0xFFFFFFFF
	_sun.shadow_opacity = 1.0
	_sun.shadow_blur = 1.25
	_sun.shadow_bias = 0.05
	_sun.shadow_normal_bias = 1.4
	_sun.directional_shadow_mode = DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS
	_sun.directional_shadow_split_1 = 0.16
	_sun.directional_shadow_blend_splits = false
	_sun.directional_shadow_fade_start = 0.85
	_sun.directional_shadow_max_distance = 135.0
	add_child(_sun)


func _make_precipitation(snow: bool) -> GPUParticles3D:
	var particles := GPUParticles3D.new()
	particles.amount = 2200 if snow else 1400
	particles.lifetime = 6.0 if snow else 0.85
	particles.preprocess = 3.0 if snow else 0.0
	particles.visibility_aabb = AABB(Vector3(-40.0, -24.0, -40.0), Vector3(80.0, 40.0, 80.0))
	particles.emitting = false
	particles.visible = false
	var motion := ParticleProcessMaterial.new()
	motion.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_BOX
	motion.emission_box_extents = Vector3(16.0, 2.0, 16.0)
	motion.direction = Vector3(0.25, -1.0, 0.12) if snow else Vector3.DOWN
	motion.spread = 16.0 if snow else 3.0
	motion.gravity = Vector3.DOWN * (0.45 if snow else 24.0)
	motion.initial_velocity_min = 1.5 if snow else 16.0
	motion.initial_velocity_max = 3.0 if snow else 22.0
	motion.scale_min = 0.45 if snow else 0.75
	motion.scale_max = 1.25
	particles.process_material = motion

	var material := StandardMaterial3D.new()
	material.albedo_color = Color(0.95, 0.98, 1.0, 0.9) if snow else Color(0.76, 0.84, 0.94, 0.42)
	material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	if snow:
		var flakes := SphereMesh.new()
		flakes.radius = 0.043
		flakes.height = 0.086
		flakes.radial_segments = 6
		flakes.rings = 3
		flakes.material = material
		particles.draw_pass_1 = flakes
	else:
		var streak := BoxMesh.new()
		streak.size = Vector3(0.016, 0.55, 0.016)
		streak.material = material
		particles.draw_pass_1 = streak
	add_child(particles)
	return particles


func _make_sand_particles() -> GPUParticles3D:
	var particles := GPUParticles3D.new()
	particles.name = "SandParticles"
	particles.top_level = true
	particles.amount = 4200
	particles.lifetime = 1.25
	particles.preprocess = 0.8
	particles.visibility_aabb = AABB(Vector3(-24.0, -10.0, -26.0), Vector3(94.0, 22.0, 52.0))
	particles.emitting = false
	particles.visible = false
	var motion := ParticleProcessMaterial.new()
	motion.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_BOX
	motion.emission_box_extents = Vector3(18.0, 4.0, 20.0)
	motion.direction = Vector3(1.0, -0.04, 0.22)
	motion.spread = 9.0
	motion.gravity = Vector3.DOWN * 1.1
	motion.turbulence_enabled = true
	motion.turbulence_noise_strength = 1.6
	motion.scale_min = 0.40
	motion.scale_max = 1.10
	particles.process_material = motion

	var gradient := Gradient.new()
	gradient.colors = PackedColorArray([Color.WHITE, Color(1.0, 1.0, 1.0, 0.0)])
	var softness := GradientTexture2D.new()
	softness.gradient = gradient
	softness.width = 16
	softness.height = 16
	softness.fill = GradientTexture2D.FILL_RADIAL
	softness.fill_from = Vector2(0.5, 0.5)
	softness.fill_to = Vector2(1.0, 0.5)
	var material := StandardMaterial3D.new()
	# Fine dark dusty-brown sand grains rather than bright floating puffs
	material.albedo_color = Color(0.24, 0.18, 0.12, 0.72)
	material.albedo_texture = softness
	material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	material.billboard_mode = BaseMaterial3D.BILLBOARD_ENABLED
	var streak := QuadMesh.new()
	streak.size = Vector2(0.042, 0.024)
	streak.material = material
	particles.draw_pass_1 = streak
	camera.add_child(particles)
	return particles


func sync_scenario_fog(visibility: float) -> void:
	if _atmosphere.is_empty():
		return
	if _atmosphere_tween != null and _atmosphere_tween.is_running():
		_atmosphere_tween.kill()
		_environment_blend = 1.0
	var density := 3.0 / maxf(visibility, 1.0) if visibility < 1999.5 else 0.0
	_atmosphere["fog_density"] = density
	_env.fog_density = density
	_env.fog_enabled = density > 0.0


func sync_environment(environment: Dictionary) -> void:
	var rain := _weather_preset == "Rain"
	var snow := _weather_preset == "Snow"
	var sandstorm := _weather_preset == "Sandstorm"
	var local_grip := 0.60 if sandstorm else 1.0 - _precip_intensity * (0.58 if snow else (0.32 if rain else 0.0))

	var wetness := clampf(float(environment.get("road_wetness", _precip_intensity if rain else 0.0)), 0.0, 1.0)
	var cover := clampf(float(environment.get("snow_cover", _precip_intensity if snow else 0.0)), 0.0, 1.0)
	var sand := clampf(float(environment.get("sand_cover", _precip_intensity if sandstorm else 0.0)), 0.0, 1.0)
	_surface_target = Vector4(wetness, cover, sand, float(environment.get("global_friction_scale", local_grip)))
	_apply_surface_blend()


func _apply_surface_blend() -> void:
	var surface := _surface_from.lerp(_surface_target, _environment_blend)
	var wetness := surface.x
	var cover := surface.y
	var sand := surface.z
	ego_vehicle.surface_friction_scale = surface.w
	if wetness == _road_wetness and cover == _snow_cover and sand == _sand_cover:
		return
	_road_wetness = wetness
	_snow_cover = cover
	_sand_cover = sand
	_surface_cover_overlay.set_shader_parameter("snow_cover", cover)
	_surface_cover_overlay.set_shader_parameter("sand_cover", sand)
	if _ring_road_material != null:
		_ring_road_material.roughness = lerpf(0.88, 0.18, wetness)
		_ring_road_material.albedo_color = ROAD_MAT_COLOR.darkened(wetness * 0.22)
	for mesh: MeshInstance3D in _cover_surfaces:
		if is_instance_valid(mesh):
			mesh.material_overlay = _surface_cover_overlay if cover > 0.0 or sand > 0.0 else _cover_surfaces[mesh]
	for entry in _road_surfaces:
		var mesh: MeshInstance3D = entry["mesh"]
		if not is_instance_valid(mesh):
			continue
		var original: StandardMaterial3D = entry["original"]
		var wet: StandardMaterial3D = entry["wet"]
		wet.roughness = lerpf(original.roughness, 0.18, wetness)
		wet.albedo_color = original.albedo_color.darkened(wetness * 0.22)
		mesh.set_surface_override_material(entry["surface"], wet if wetness > 0.0 else entry["override"])


func _apply_atmosphere(animate: bool = false) -> void:
	if _sky_mat == null or _env == null or _sun == null:
		return

	var sky_top := Color(0.24, 0.48, 0.82, 1.0)
	var sky_hor := Color(0.68, 0.78, 0.88, 1.0)
	var gnd_hor := Color(0.55, 0.62, 0.68, 1.0)
	var sun_col := Color(1.0, 0.98, 0.94, 1.0)
	var sun_energy := 1.38
	var amb_energy := 0.85
	var azimuth := 35.0
	var sandstorm := _weather_preset == "Sandstorm"

	match _sun_preset:
		"Morning":
			sky_top = Color(0.28, 0.52, 0.80, 1.0)
			sky_hor = Color(0.90, 0.82, 0.72, 1.0)
			gnd_hor = Color(0.66, 0.62, 0.58, 1.0)
			sun_col = Color(1.0, 0.92, 0.80, 1.0)
			sun_energy = 1.18
			amb_energy = 0.78
			azimuth = -68.0
		"Golden":
			sky_top = Color(0.20, 0.30, 0.52, 1.0)
			sky_hor = Color(0.95, 0.58, 0.34, 1.0)
			gnd_hor = Color(0.55, 0.40, 0.32, 1.0)
			sun_col = Color(1.0, 0.72, 0.44, 1.0)
			sun_energy = 1.08
			amb_energy = 0.68
			azimuth = 118.0
		"Dusk":
			sky_top = Color(0.08, 0.12, 0.24, 1.0)
			sky_hor = Color(0.24, 0.30, 0.46, 1.0)
			gnd_hor = Color(0.14, 0.16, 0.22, 1.0)
			sun_col = Color(0.56, 0.68, 0.92, 1.0)
			sun_energy = 0.42
			amb_energy = 0.46
			azimuth = 138.0
		"Night":
			azimuth = 160.0

	match _weather_preset:
		"Fog":
			sky_top = sky_top.lerp(Color(0.68, 0.73, 0.78, 1.0), 0.72)
			sky_hor = sky_hor.lerp(Color(0.78, 0.82, 0.86, 1.0), 0.80)
			gnd_hor = sky_hor
			sun_energy *= 0.52
		"Rain":
			sky_top = sky_top.lerp(Color(0.32, 0.38, 0.46, 1.0), 0.76)
			sky_hor = sky_hor.lerp(Color(0.46, 0.52, 0.60, 1.0), 0.76)
			gnd_hor = sky_hor.darkened(0.25)
			sun_energy *= 0.42
			amb_energy *= 0.82
		"Snow":
			sky_top = sky_top.lerp(Color("#a1b5c7"), 0.78)
			sky_hor = sky_hor.lerp(Color("#d6e2eb"), 0.82)
			gnd_hor = sky_hor.darkened(0.15)
			sun_energy *= 0.58
		"Sandstorm":
			sky_top = Color(0.62, 0.48, 0.30)
			sky_hor = Color(0.76, 0.59, 0.37)
			gnd_hor = Color(0.58, 0.42, 0.24)
			sun_col = Color(1.0, 0.82, 0.55)
			sun_energy *= 0.63

	var warm := 1.0 - smoothstep(5.0, 65.0, _sun_elevation)
	sun_col = sun_col.lerp(Color("#ffc28e"), warm * 0.55)
	sky_hor = sky_hor.lerp(Color("#cfaaa0"), warm * 0.28)
	sky_top = sky_top.lerp(Color("#927046") if sandstorm else Color("#727f90"), _cloud_cover * 0.75)
	sky_hor = sky_hor.lerp(Color("#ba955a") if sandstorm else Color("#adb7c2"), _cloud_cover * 0.72)
	gnd_hor = gnd_hor.lerp(sky_hor, _cloud_cover * 0.35)
	sun_energy *= lerpf(1.0, 0.36, _cloud_cover)
	amb_energy *= lerpf(1.0, 0.72, _cloud_cover)

	_night_active = _sun_preset == "Night" or _sun_elevation < 2.0
	var ground_bottom := Color(0.14, 0.16, 0.19)
	if _night_active:
		sky_top = Color("#080e24").lerp(sky_top, 0.07)
		sky_hor = Color("#182641").lerp(sky_hor, 0.09)
		gnd_hor = Color("#101727").lerp(gnd_hor, 0.05)
		ground_bottom = Color("#080d16")
		sun_energy = 0.0
		amb_energy = 0.23
	_env.glow_enabled = _quality_preset != "low"
	_refresh_signal_lamps()
	ego_vehicle.set_headlights_enabled(_night_active or night_lighting_available())
	_update_streetlights()
	_update_npc_headlight_setting()
	lighting_availability_changed.emit()
	var target := {
		"sky_top": sky_top, "sky_horizon": sky_hor, "ground_bottom": ground_bottom, "ground_horizon": gnd_hor,
		"sky_energy": 0.22 if _night_active else 1.0, "sun_angle": lerpf(30.0, 65.0, _cloud_cover),
		"ambient_energy": amb_energy, "sun_color": sun_col, "sun_energy": sun_energy,
		"elevation": _sun_elevation, "azimuth": azimuth,
		"fog_color": Color(0.75, 0.58, 0.36) if sandstorm else sky_hor,
		"fog_density": 3.0 / _fog_visibility if _fog_visibility < 1999.5 else 0.0,
		"fog_sky": 0.18 if _night_active else 1.0, "fog_energy": 0.45 if _night_active else 1.0,
		"rain": _precip_intensity if _weather_preset == "Rain" else 0.0,
		"snow": _precip_intensity if _weather_preset == "Snow" else 0.0,
		"sand": _precip_intensity if sandstorm else 0.0,
	}
	if animate:
		_atmosphere_tween = create_tween().set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_IN_OUT)
		_atmosphere_tween.tween_method(_blend_atmosphere.bind(_atmosphere, target),
			0.0, 1.0, ENVIRONMENT_TRANSITION_SECONDS)
	else:
		_set_atmosphere(target)


func _blend_atmosphere(weight: float, from: Dictionary, target: Dictionary) -> void:
	var state := {}
	for key in target:
		state[key] = lerp(from[key], target[key], weight)
	state["azimuth"] = rad_to_deg(lerp_angle(deg_to_rad(from["azimuth"]), deg_to_rad(target["azimuth"]), weight))
	_set_atmosphere(state)
	_environment_blend = weight
	_apply_surface_blend()


func _set_atmosphere(state: Dictionary) -> void:
	_atmosphere = state
	_sky_mat.sky_top_color = state["sky_top"]
	_sky_mat.sky_horizon_color = state["sky_horizon"]
	_sky_mat.ground_bottom_color = state["ground_bottom"]
	_sky_mat.ground_horizon_color = state["ground_horizon"]
	_sky_mat.energy_multiplier = state["sky_energy"]
	_sky_mat.sun_angle_max = state["sun_angle"]
	_env.ambient_light_energy = float(state["ambient_energy"]) * _ambient_energy_scale()
	_env.fog_mode = Environment.FOG_MODE_EXPONENTIAL
	_env.fog_aerial_perspective = 0.55
	_env.fog_density = state["fog_density"]
	_env.fog_enabled = state["fog_density"] > 0.0
	_env.fog_light_color = state["fog_color"]
	_env.fog_light_energy = state["fog_energy"]
	_env.fog_sky_affect = state["fog_sky"]
	_sun.light_color = state["sun_color"]
	_sun.light_energy = state["sun_energy"]
	_sun.visible = state["sun_energy"] > 0.0
	_sun.rotation_degrees = Vector3(-state["elevation"], state["azimuth"], 0.0)
	_update_precipitation(_rain_particles, state["rain"], 16.0, 22.0)
	_update_precipitation(_snow_particles, state["snow"], 1.5, 3.0)
	_update_precipitation(_sand_particles, state["sand"], 22.0, 34.0)


func _update_precipitation(particles: GPUParticles3D, intensity: float, slow: float, fast: float) -> void:
	if is_equal_approx(particles.amount_ratio, intensity) and particles.visible == (intensity > 0.0):
		return
	particles.amount_ratio = intensity
	particles.transparency = 1.0 - intensity
	var motion := particles.process_material as ParticleProcessMaterial
	var speed := lerpf(0.7, 1.12, intensity)
	motion.initial_velocity_min = slow * speed
	motion.initial_velocity_max = fast * speed
	particles.visible = intensity > 0.0
	particles.emitting = particles.visible


func _collect_streetlights(node: Node) -> void:
	if node is MeshInstance3D and node.mesh != null:
		var key := String(node.name).to_lower()
		var is_head := "luminaire_head" in key or "streetlamp" in key or "streetlight" in key or "lamp_head" in key
		if is_head and not ("signal" in key or "mast_arm" in key or "post" in key):
			var bounds: AABB = node.global_transform * node.mesh.get_aabb()
			var point := bounds.get_center()
			point.y = bounds.position.y - 0.01
			_streetlight_positions.append(point)
			_streetlight_lens_sizes.append(Vector2(clampf(bounds.size.x * 0.68, 0.12, 0.58), clampf(bounds.size.z * 0.68, 0.12, 0.58)))
	for child in node.get_children():
		_collect_streetlights(child)


func _build_streetlight_lenses() -> void:
	if _streetlight_positions.is_empty():
		return
	var lens := BoxMesh.new()
	lens.size = Vector3(1.0, 0.018, 1.0)
	var material := StandardMaterial3D.new()
	material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	material.albedo_color = Color("#ffe7be")
	material.emission_enabled = true
	material.emission = Color("#ffe0a8")
	material.emission_energy_multiplier = 2.6
	lens.material = material
	var instances := MultiMesh.new()
	instances.transform_format = MultiMesh.TRANSFORM_3D
	instances.mesh = lens
	instances.instance_count = _streetlight_positions.size()
	for index in _streetlight_positions.size():
		var dimensions := _streetlight_lens_sizes[index]
		var basis := Basis.from_scale(Vector3(dimensions.x, 1.0, dimensions.y))
		instances.set_instance_transform(index, Transform3D(basis, _streetlight_positions[index]))
	_streetlight_lenses = MultiMeshInstance3D.new()
	_streetlight_lenses.multimesh = instances
	_streetlight_lenses.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_world_root.add_child(_streetlight_lenses)


func night_lighting_available() -> bool:
	return _sun_elevation <= 8.0


func streetlights_available() -> bool:
	return night_lighting_available() and not _streetlight_positions.is_empty()


func _update_streetlights() -> void:
	var active := streetlights_available() and _streetlight_brightness > 0.0
	if is_instance_valid(_streetlight_lenses):
		_streetlight_lenses.visible = active
		var lens := _streetlight_lenses.multimesh.mesh as BoxMesh
		(lens.material as StandardMaterial3D).emission_energy_multiplier = 2.6 * _streetlight_brightness
	var nearby: Array[Vector3] = []
	if active:
		var origin := ego_vehicle.global_position
		nearby.assign(_streetlight_positions)
		nearby.sort_custom(func(a: Vector3, b: Vector3) -> bool:
			return origin.distance_squared_to(a) < origin.distance_squared_to(b))
	var count := mini(nearby.size(), STREETLIGHT_LIMIT)
	while _streetlights.size() < count:
		var light := SpotLight3D.new()
		light.light_color = Color(1.0, 0.84, 0.62)
		light.light_temperature = 3200.0
		light.spot_range = 28.0
		light.spot_angle = 62.0
		light.spot_angle_attenuation = 0.65
		light.rotation_degrees.x = -90.0
		add_child(light)
		_streetlights.append(light)
	for index in _streetlights.size():
		var light := _streetlights[index]
		light.visible = index < count
		light.light_energy = 2.9 * _streetlight_brightness if light.visible else 0.0
		if light.visible:
			light.global_position = nearby[index] + Vector3.DOWN * 0.08


func _npc_headlights_active() -> bool:
	return night_lighting_available() and _npc_headlight_brightness > 0.0


func _update_npc_headlight_setting() -> void:
	for node: Node3D in _entity_nodes.values():
		if node.has_meta("vehicle_lights"):
			_sync_npc_lights(node, node.get_meta("signals", [false, false, false, false]))
	_update_npc_headlight_pool()


func _sync_npc_lights(node: Node3D, signals: Array) -> void:
	var lights := node.get_meta("vehicle_lights") as LightRig
	node.set_meta("signals", signals)
	lights.set_light_state(_npc_headlights_active(), 3.8 * _npc_headlight_brightness, signals[0], signals[1], signals[2], signals[3])


func _update_npc_headlight_pool() -> void:
	var nearby: Array[Node3D] = []
	if _npc_headlights_active():
		var origin := ego_vehicle.global_position
		for node: Node3D in _entity_nodes.values():
			if node.has_meta("vehicle_lights") and origin.distance_squared_to(node.global_position) <= NPC_HEADLIGHT_RADIUS_SQUARED:
				nearby.append(node)
		nearby.sort_custom(func(a: Node3D, b: Node3D) -> bool:
			return origin.distance_squared_to(a.global_position) < origin.distance_squared_to(b.global_position))
	var count := mini(nearby.size(), NPC_HEADLIGHT_LIMIT)
	while _npc_headlights.size() < count:
		var light := SpotLight3D.new()
		light.light_color = LightRig.HEADLIGHT_COLOR
		light.shadow_enabled = false
		light.spot_range = 23.0
		light.spot_angle = 31.0
		add_child(light)
		_npc_headlights.append(light)
	for index in _npc_headlights.size():
		var light := _npc_headlights[index]
		light.visible = index < count
		light.light_energy = 1.6 * _npc_headlight_brightness if light.visible else 0.0
		if light.visible:
			var rig := nearby[index].get_meta("vehicle_lights") as LightRig
			light.global_transform = rig.headlight_transform(-1, Vector3(1.0, -0.12, 0.0))


func clear_entities() -> void:
	for existing_id in _entity_nodes.keys():
		var node: Node3D = _entity_nodes[existing_id]
		if is_instance_valid(node):
			node.queue_free()
	_entity_nodes.clear()
	_update_npc_headlight_pool()
	_prev_by_id.clear()
	for id in _hazard_nodes.keys():
		_remove_hazard(id)


func parse_glb_to_state(asset_path: String) -> Dictionary:
	if not FileAccess.file_exists(asset_path):
		return {"ok": false, "error": "3D asset not found: " + asset_path}
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	var err := doc.append_from_file(asset_path, state)
	if err != OK:
		return {"ok": false, "error": "GLTFDocument.append_from_file failed (code %d)" % err}
	var opt_images: Array = []
	var src_images := state.get_images()
	opt_images.resize(src_images.size())
	for i in src_images.size():
		var tex := src_images[i]
		if tex == null:
			continue
		var img := tex.get_image()
		if img == null or img.is_empty():
			continue
		var copy := img.duplicate() as Image
		if VehicleAssetLibrary.optimize_image_in_place(copy, WORLD_MAX_TEX_DIM, true):
			opt_images[i] = copy
	return {"ok": true, "doc": doc, "state": state, "opt_images": opt_images}


func _clear_world() -> void:
	clear_entities()
	for child in _world_root.get_children():
		_world_root.remove_child(child)
		child.queue_free()
	_signal_lamps.clear()
	_glb_signal_nodes.clear()
	_signal_centers.clear()
	_junction_light_states.clear()
	_left_turn_states.clear()
	_streetlight_positions.clear()
	_streetlight_lens_sizes.clear()
	_streetlight_lenses = null
	_update_streetlights()
	lighting_availability_changed.emit()
	_road_surfaces.clear()
	_ring_road_material = null
	_cover_surfaces.clear()
	_cull_props.clear()
	_road_wetness = -1.0


func mount_parsed_glb(parsed: Dictionary) -> Dictionary:
	_clear_world()

	if not bool(parsed.get("ok", false)):
		return {"ok": false, "error": String(parsed.get("error", "parse failed")), "collider_meshes": 0}

	var doc: GLTFDocument = parsed["doc"]
	var state: GLTFState = parsed["state"]
	var opt_images: Array = parsed.get("opt_images", [])
	if not opt_images.is_empty():
		var imgs := state.get_images()
		var replaced := false
		for i in mini(imgs.size(), opt_images.size()):
			var opt_img: Variant = opt_images[i]
			if opt_img is Image:
				imgs[i] = ImageTexture.create_from_image(opt_img)
				replaced = true
		if replaced:
			state.set_images(imgs)
	var scene_node := doc.generate_scene(state)
	if scene_node == null:
		return {"ok": false, "error": "GLTFDocument.generate_scene returned null", "collider_meshes": 0}

	_world_root.add_child(scene_node)
	var flipped_fixed := scene_node is Node3D and SpatialFrame.normalize_map_root(scene_node as Node3D)

	_normalize_world_materials(scene_node)
	_optimize_world_meshes(scene_node)
	var collider_count := _attach_road_colliders(scene_node)
	return _finalize_mounted_world(scene_node, flipped_fixed, collider_count)


func mount_parsed_glb_async(parsed: Dictionary, tree: SceneTree) -> Dictionary:
	if tree == null or DisplayServer.get_name() == "headless":
		return mount_parsed_glb(parsed)
	_clear_world()

	if not bool(parsed.get("ok", false)):
		return {"ok": false, "error": String(parsed.get("error", "parse failed")), "collider_meshes": 0}

	var doc: GLTFDocument = parsed["doc"]
	var state: GLTFState = parsed["state"]
	var opt_images: Array = parsed.get("opt_images", [])
	if not opt_images.is_empty():
		var imgs := state.get_images()
		var replaced := false
		var uploaded := 0
		for i in mini(imgs.size(), opt_images.size()):
			var opt_img: Variant = opt_images[i]
			if opt_img is Image:
				imgs[i] = ImageTexture.create_from_image(opt_img)
				replaced = true
				uploaded += 1
				if uploaded % 8 == 0:
					await tree.process_frame
		if replaced:
			state.set_images(imgs)
	await tree.process_frame

	var scene_node := doc.generate_scene(state)
	if scene_node == null:
		return {"ok": false, "error": "GLTFDocument.generate_scene returned null", "collider_meshes": 0}

	_world_root.add_child(scene_node)
	var flipped_fixed := scene_node is Node3D and SpatialFrame.normalize_map_root(scene_node as Node3D)
	await tree.process_frame

	await _normalize_world_materials_async(scene_node, tree)
	await tree.process_frame

	_optimize_world_meshes(scene_node)
	await tree.process_frame

	var collider_count := await _attach_road_colliders_async(scene_node, tree)
	await tree.process_frame

	return _finalize_mounted_world(scene_node, flipped_fixed, collider_count)


func _finalize_mounted_world(scene_node: Node, flipped_fixed: bool, collider_count: int) -> Dictionary:
	_collect_glb_signal_bulbs(scene_node)
	_collect_streetlights(scene_node)
	_build_streetlight_lenses()
	_update_streetlights()
	lighting_availability_changed.emit()
	sync_environment({})
	return {
		"ok": true,
		"error": "",
		"collider_meshes": collider_count,
		"flipped_fixed": flipped_fixed,
		"signal_bulbs": _glb_signal_nodes.size(),
	}


func _collect_mesh_instances(root: Node) -> Array[MeshInstance3D]:
	var meshes: Array[MeshInstance3D] = []
	if root is MeshInstance3D:
		meshes.append(root as MeshInstance3D)
	for child in root.find_children("*", "MeshInstance3D", true, false):
		if child is MeshInstance3D:
			meshes.append(child as MeshInstance3D)
	return meshes


func _normalize_mesh_materials(mi: MeshInstance3D, seen: Dictionary) -> int:
	if mi.mesh == null:
		return 0
	var uploads := 0
	for s in mi.mesh.get_surface_count():
		var mat := mi.get_active_material(s) as StandardMaterial3D
		if mat == null or seen.has(mat.get_instance_id()):
			continue
		seen[mat.get_instance_id()] = true
		var mn := mat.resource_name.to_lower()
		if mat.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_HASH:
			mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
		# Ensure mipmaps on any texture not already optimized at GLTF image level.
		for prop in ["albedo_texture", "normal_texture", "roughness_texture", "metallic_texture"]:
			var tex = mat.get(prop)
			if tex is ImageTexture:
				var img := (tex as ImageTexture).get_image()
				if img != null and not img.has_mipmaps():
					var copy := img.duplicate() as Image
					if VehicleAssetLibrary.optimize_image_in_place(copy, WORLD_MAX_TEX_DIM, true):
						mat.set(prop, ImageTexture.create_from_image(copy))
						uploads += 1
		if "glass" in mn:
			mat.normal_enabled = false
			mat.metallic = 0.15
			mat.metallic_texture = null
			mat.roughness = 0.12
			mat.roughness_texture = null
		elif "metal" in mn or "iron" in mn or "steel" in mn or "chrome" in mn or "alu" in mn:
			mat.metallic = minf(mat.metallic, 0.72)
			if mat.roughness_texture == null:
				mat.roughness = maxf(mat.roughness, 0.28)
		else:
			# RoadRunner glTF omits metallicFactor (defaults to 1.0 in glTF 2.0), which
			# zeroes out diffuse on brick/concrete/wood/stone/asphalt and causes black noise.
			mat.metallic = 0.0
			mat.metallic_texture = null
			if mat.normal_enabled:
				mat.normal_scale = minf(mat.normal_scale, 0.75)
			if mat.roughness_texture == null:
				mat.roughness = maxf(mat.roughness, 0.35)
	return uploads


func _normalize_world_materials(root: Node) -> void:
	var seen := {}
	for mi in _collect_mesh_instances(root):
		_normalize_mesh_materials(mi, seen)


func _normalize_world_materials_async(root: Node, tree: SceneTree) -> void:
	var seen := {}
	var uploads := 0
	var meshes := _collect_mesh_instances(root)
	for idx in meshes.size():
		uploads += _normalize_mesh_materials(meshes[idx], seen)
		if uploads >= 8 or (idx > 0 and idx % 64 == 0):
			uploads = 0
			await tree.process_frame


func _optimize_world_meshes(root: Node) -> void:
	for n in root.find_children("*", "MeshInstance3D", true, false):
		var mi := n as MeshInstance3D
		if mi.mesh == null:
			continue
		var ln := mi.name.to_lower()
		if ("roads_road" in ln or "roads_sidewalk" in ln or "roads_curb" in ln
			or "roads_gutter" in ln or "roads_marking" in ln or "terrain_ground" in ln
			or "light_red" in ln or "light_yellow" in ln or "light_green" in ln):
			mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		elif ("bush" in ln or "azalea" in ln or "hydrangea" in ln or "planter" in ln
			or "bollard" in ln or "fencepost" in ln or "woodenfencesupport" in ln
			or "table" in ln or "firehydrant" in ln):
			mi.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			_cull_props.append({"mesh": mi, "foliage": false})
		elif "leaves" in ln or "foliage" in ln:
			_cull_props.append({"mesh": mi, "foliage": true})
	_apply_prop_culling_distances()


func _collect_glb_signal_bulbs(node: Node) -> void:
	var pairs := {}
	for lens: MeshInstance3D in node.find_children("*", "MeshInstance3D", true, false):
		if lens.mesh == null:
			continue
		var key := lens.name.to_lower()
		for color in ["Red", "Yellow", "Green"]:
			var prefix := "light_%s_" % String(color).to_lower()
			var powered := prefix + "on" in key
			if not powered and not prefix + "off" in key:
				continue
			var suffix := key.replace(prefix + ("on" if powered else "off"), prefix)
			var pair_key := "%d/%s" % [lens.get_parent().get_instance_id(), suffix]
			var pair: Dictionary = pairs.get_or_add(pair_key, {"color": color})
			pair["on" if powered else "off"] = lens
			break
	for pair: Dictionary in pairs.values():
		var powered: MeshInstance3D = pair.get("on")
		if powered == null:
			continue
		pair["group"] = SpatialFrame.signal_group_from_flat_mesh(powered)
		var center := powered.global_transform * powered.mesh.get_aabb().get_center()
		pair["position"] = center
		pair["junction_id"] = -1
		pair["mat"] = _signal_material(_signal_color(pair["color"]))
		powered.material_override = pair["mat"]
		_glb_signal_nodes.append(pair)
	_refresh_signal_lamps()


func _signal_material(color: Color) -> StandardMaterial3D:
	var material := StandardMaterial3D.new()
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	material.albedo_color = color
	material.emission_enabled = true
	material.emission = color
	return material


func set_signal_arrow_style(style: String) -> void:
	var next := style if style in ["auto", "left_and_circle", "left_and_straight"] else "auto"
	if _signal_arrow_style == next:
		return
	_signal_arrow_style = next
	_refresh_signal_lamps()


func _ensure_signal_arrow_textures() -> void:
	if _left_arrow_texture != null and _straight_arrow_texture != null:
		return
	var left_img := Image.create_empty(64, 64, false, Image.FORMAT_RGBA8)
	var up_img := Image.create_empty(64, 64, false, Image.FORMAT_RGBA8)
	left_img.fill(Color(0.0, 0.0, 0.0, 0.0))
	up_img.fill(Color(0.0, 0.0, 0.0, 0.0))
	for y in 64:
		for x in 64:
			var dx := float(x) - 31.5
			var dy := float(y) - 31.5
			if dx * dx + dy * dy > 30.0 * 30.0:
				continue
			var l_shaft := x >= 20 and x <= 50 and absi(y - 32) <= 4
			var l_chevron := x >= 12 and x <= 30 and absi(absi(y - 32) - (x - 12)) <= 5
			left_img.set_pixel(x, y, Color(1.0, 1.0, 1.0, 1.0) if (l_shaft or l_chevron) else Color(0.04, 0.05, 0.06, 0.92))
			var u_shaft := y >= 20 and y <= 50 and absi(x - 32) <= 4
			var u_chevron := y >= 12 and y <= 30 and absi(absi(x - 32) - (y - 12)) <= 5
			up_img.set_pixel(x, y, Color(1.0, 1.0, 1.0, 1.0) if (u_shaft or u_chevron) else Color(0.04, 0.05, 0.06, 0.92))
	_left_arrow_texture = ImageTexture.create_from_image(left_img)
	_straight_arrow_texture = ImageTexture.create_from_image(up_img)
	_left_arrow_lens = QuadMesh.new()
	_left_arrow_lens.size = Vector2(0.30, 0.30)


func _make_left_arrow(position: Vector3, facing: Vector3) -> MeshInstance3D:
	_ensure_signal_arrow_textures()
	var lens := MeshInstance3D.new()
	lens.name = "SignalArrowOverlay"
	lens.mesh = _left_arrow_lens
	lens.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_world_root.add_child(lens)
	lens.global_basis = Basis.looking_at(facing, Vector3.UP, true)
	lens.global_position = position + facing.normalized() * 0.04
	var material := StandardMaterial3D.new()
	material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
	material.alpha_scissor_threshold = 0.5
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	material.albedo_texture = _left_arrow_texture
	material.albedo_color = Color.WHITE
	material.emission_enabled = true
	material.emission_texture = _left_arrow_texture
	material.emission_operator = BaseMaterial3D.EMISSION_OP_MULTIPLY
	lens.material_override = material
	return lens


func _refresh_left_arrow(head: Dictionary, energy: float, through_color: String = "") -> bool:
	var turns: Dictionary = _left_turn_states.get(head.get("junction_id", -1), {})
	var left_color: String = turns.get(head["group"], turns.get(head.get("approach", ""), ""))
	var show_left := left_color in ["Green", "Yellow"]
	var has_protected_scheme := not turns.is_empty()
	var use_straight_arrow := has_protected_scheme and (through_color in ["Green", "Yellow"]) and (
		_signal_arrow_style == "left_and_straight"
		or (_signal_arrow_style == "auto" and turns.has(head["group"]))
	)
	var arrow: MeshInstance3D = head.get("arrow")
	if not show_left and not use_straight_arrow:
		if arrow != null:
			arrow.hide()
		return false
	if arrow == null:
		arrow = _make_left_arrow(head["position"], head["facing"])
		head["arrow"] = arrow
	arrow.show()
	var tex := _left_arrow_texture if show_left else _straight_arrow_texture
	var col := _signal_color(left_color if show_left else through_color)
	var material := arrow.material_override as StandardMaterial3D
	material.albedo_texture = tex
	material.emission_texture = tex
	material.albedo_color = col
	material.emission = col
	material.emission_energy_multiplier = energy
	return true


func _refresh_signal_lamps() -> void:
	var energy := 5.5 if night_lighting_available() else 2.6
	for lamp in _signal_lamps:
		var material: StandardMaterial3D = lamp["mat"]
		var target := _north_south_signal if lamp["group"] == "NorthSouth" else _east_west_signal
		var color := _signal_color(target)
		material.albedo_color = color
		material.emission = color
		material.emission_energy_multiplier = energy
		_refresh_left_arrow(lamp, energy, target)
	for bulb in _glb_signal_nodes:
		var powered: MeshInstance3D = bulb["on"]
		var unpowered: MeshInstance3D = bulb.get("off")
		var east_west: bool = bulb["group"] == "EastWest"
		var target := _east_west_signal if east_west else _north_south_signal
		if _junction_light_states.has(bulb["junction_id"]):
			target = _junction_light_states[bulb["junction_id"]][int(east_west)]
		var arrow_override := false
		if bulb["color"] == "Green":
			arrow_override = _refresh_left_arrow(bulb, energy, target)
		powered.visible = (bulb["color"] == target) and not arrow_override
		if unpowered != null:
			unpowered.visible = not powered.visible and not arrow_override
		(bulb["mat"] as StandardMaterial3D).emission_energy_multiplier = energy


func sync_signals(bridge: MovaraBridge, snapshot: Dictionary) -> void:
	var centers := {}
	var states := {}
	var left_states := {}
	for junction: Dictionary in snapshot.get("junction_signals", []):
		var id := int(junction["junction_id"])
		centers[id] = Vector3(float(junction["x"]), float(junction["y"]), float(junction.get("z", 0.0)))
		states[id] = [junction["north_south"], junction["east_west"]]
		left_states[id] = LeftTurnSignals.colors(junction)
	var changed := centers != _signal_centers or states != _junction_light_states or left_states != _left_turn_states
	if centers != _signal_centers:
		var world_centers := {}
		for id in centers:
			var point: Vector3 = centers[id]
			world_centers[id] = bridge.core_pos_to_godot(point.x, point.y, point.z)
		for head: Dictionary in _glb_signal_nodes + _signal_lamps:
			var closest := -1
			var distance := INF
			var pos: Vector3 = head["position"]
			for id in world_centers:
				var c3: Vector3 = world_centers[id]
				var d := pos.distance_squared_to(c3)
				if d < distance:
					distance = d
					closest = id
			head["junction_id"] = closest
			if closest != -1:
				var c3: Vector3 = world_centers[closest]
				var offset := Vector2(c3.x - pos.x, c3.z - pos.z)
				if head["group"] == "EastWest":
					head["facing"] = Vector3.RIGHT if offset.x >= 0.0 else Vector3.LEFT
					head["approach"] = "East" if offset.x >= 0.0 else "West"
				else:
					head["facing"] = Vector3.BACK if offset.y >= 0.0 else Vector3.FORWARD
					head["approach"] = "South" if offset.y >= 0.0 else "North"
				var arrow: MeshInstance3D = head.get("arrow")
				if arrow != null:
					arrow.queue_free()
					head.erase("arrow")
		_signal_centers = centers
	_junction_light_states = states
	_left_turn_states = left_states
	var representative: Dictionary = snapshot.get("signals", {})
	var ns := String(representative.get("north_south", "Red"))
	var ew := String(representative.get("east_west", "Red"))
	if changed or ns != _north_south_signal or ew != _east_west_signal:
		_north_south_signal = ns
		_east_west_signal = ew
		_refresh_signal_lamps()


func load_roadrunner_glb(asset_path: String) -> Dictionary:
	return mount_parsed_glb(parse_glb_to_state(asset_path))


func _attach_road_collider_to_mesh(mesh_inst: MeshInstance3D) -> bool:
	var lower := mesh_inst.name.to_lower()
	var parent_lower := mesh_inst.get_parent().name.to_lower() if mesh_inst.get_parent() != null else ""
	var combined := lower + " " + parent_lower
	var is_drivable := (
		("roads_road" in combined)
		or ("roads_sidewalk" in combined)
		or ("roads_curb" in combined)
		or ("roads_gutter" in combined)
		or ("terrain_ground" in combined)
	) and not ("marking" in combined)
	if not is_drivable or mesh_inst.mesh == null:
		return false
	mesh_inst.create_trimesh_collision()
	if not "signal" in combined:
		_cover_surfaces[mesh_inst] = mesh_inst.material_overlay
	if "roads_road" in combined:
		for surface in range(mesh_inst.mesh.get_surface_count()):
			var original := mesh_inst.get_active_material(surface) as StandardMaterial3D
			if original == null:
				continue
			var wet := original.duplicate() as StandardMaterial3D
			wet.roughness_texture = null
			_road_surfaces.append({
				"mesh": mesh_inst, "surface": surface, "original": original, "wet": wet,
				"override": mesh_inst.get_surface_override_material(surface),
			})
	return true


func _attach_road_colliders(node: Node) -> int:
	var count := 0
	for mesh_inst in _collect_mesh_instances(node):
		if _attach_road_collider_to_mesh(mesh_inst):
			count += 1
	return count


func _attach_road_colliders_async(node: Node, tree: SceneTree) -> int:
	var count := 0
	for mesh_inst in _collect_mesh_instances(node):
		if _attach_road_collider_to_mesh(mesh_inst):
			count += 1
			if count % 16 == 0:
				await tree.process_frame
	return count


func build_from_map(bridge: MovaraBridge, map_data: Dictionary) -> void:
	_clear_world()

	if map_data.is_empty():
		return

	var cfg: Dictionary = map_data["config"]
	var arm_len := float(cfg["arm_length"])
	var half := float(map_data["roadway_half_width"])
	var ring_r := float(map_data.get("ring_radius", arm_len))
	var sw_w := float(cfg["sidewalk_width"])

	# Ground plane with Jolt static collider
	var ground_body := StaticBody3D.new()
	ground_body.collision_layer = 1
	var ground_col := CollisionShape3D.new()
	var ground_shape := BoxShape3D.new()
	ground_shape.size = Vector3((ring_r + half + 30.0) * 2.0, 1.0, (ring_r + half + 30.0) * 2.0)
	ground_col.shape = ground_shape
	ground_col.position = Vector3(0.0, -0.5, 0.0)
	ground_body.add_child(ground_col)

	var ground_mesh := MeshInstance3D.new()
	var plane := PlaneMesh.new()
	plane.size = Vector2((ring_r + half + 30.0) * 2.0, (ring_r + half + 30.0) * 2.0)
	var ground_mat := StandardMaterial3D.new()
	ground_mat.albedo_color = Color(0.09, 0.115, 0.145, 1.0)
	ground_mat.roughness = 0.95
	ground_mesh.mesh = plane
	ground_mesh.material_override = ground_mat
	ground_mesh.position = Vector3(0.0, -0.02, 0.0)
	ground_body.add_child(ground_mesh)
	_world_root.add_child(ground_body)
	_cover_surfaces[ground_mesh] = null

	# Roadway strips (center cross)
	var road_mat := StandardMaterial3D.new()
	road_mat.albedo_color = ROAD_MAT_COLOR
	road_mat.roughness = 0.88
	_ring_road_material = road_mat
	_add_core_box(bridge, Vector2(-half, -arm_len), Vector2(half, arm_len), 0.02, 0.0, road_mat)
	_add_core_box(bridge, Vector2(-arm_len, -half), Vector2(arm_len, half), 0.02, 0.0, road_mat)

	# Outer circular ring roadway + outer/inner curbs + dashed centerline
	var sw_mat := StandardMaterial3D.new()
	sw_mat.albedo_color = SIDEWALK_MAT_COLOR
	sw_mat.roughness = 0.9
	var mark_mat := StandardMaterial3D.new()
	mark_mat.albedo_color = LANE_MARK_MAT_COLOR
	mark_mat.roughness = 0.65

	_add_ring_mesh(ring_r - half, ring_r + half, 0.015, 96, road_mat)
	_add_ring_mesh(ring_r + half, ring_r + half + sw_w, 0.12, 96, sw_mat)
	_add_ring_mesh(ring_r - half - sw_w, ring_r - half, 0.12, 96, sw_mat)
	_add_ring_dashes(ring_r, 0.16, 0.025, 64, mark_mat)

	# Raised center sidewalks
	for sw in map_data.get("sidewalks", []):
		var b: Dictionary = sw["bounds"]
		_add_core_box(
			bridge,
			Vector2(float(b["min"]["x"]), float(b["min"]["y"])),
			Vector2(float(b["max"]["x"]), float(b["max"]["y"])),
			0.14,
			0.07,
			sw_mat
		)

	sync_environment({})

	# Crosswalk stripes
	var cw_mat := StandardMaterial3D.new()
	cw_mat.albedo_color = CROSSWALK_MAT_COLOR
	cw_mat.roughness = 0.7
	for cw in map_data.get("crosswalks", []):
		var b: Dictionary = cw["bounds"]
		var mn := Vector2(float(b["min"]["x"]), float(b["min"]["y"]))
		var mx := Vector2(float(b["max"]["x"]), float(b["max"]["y"]))
		var arm: String = cw["arm"]
		var stripes := 6
		if arm == "North" or arm == "South":
			var w := (mx.x - mn.x) / float(stripes * 2 - 1)
			for i in range(stripes):
				var sx := mn.x + float(i * 2) * w
				_add_core_box(bridge, Vector2(sx, mn.y + 0.35), Vector2(sx + w, mx.y - 0.35), 0.02, 0.02, cw_mat)
		else:
			var h := (mx.y - mn.y) / float(stripes * 2 - 1)
			for i in range(stripes):
				var sy := mn.y + float(i * 2) * h
				_add_core_box(bridge, Vector2(mn.x + 0.35, sy), Vector2(mx.x - 0.35, sy + h), 0.02, 0.02, cw_mat)

	# Signal poles
	var pole_mat := StandardMaterial3D.new()
	pole_mat.albedo_color = Color(0.22, 0.26, 0.32, 1.0)
	pole_mat.metallic = 0.5
	for sig in map_data.get("signals", []):
		var pos := bridge.core_pos_to_godot(float(sig["position"]["x"]), float(sig["position"]["y"]), 0.0)
		var pole := MeshInstance3D.new()
		var cyl := CylinderMesh.new()
		cyl.top_radius = 0.12
		cyl.bottom_radius = 0.15
		cyl.height = 4.6
		pole.mesh = cyl
		pole.material_override = pole_mat
		pole.position = pos + Vector3(0.0, 2.3, 0.0)
		_world_root.add_child(pole)

		var lamp := MeshInstance3D.new()
		var sphere := SphereMesh.new()
		sphere.radius = 0.38
		var lamp_mat := _signal_material(_signal_color("Red"))
		lamp.mesh = sphere
		lamp.material_override = lamp_mat
		lamp.position = pos + Vector3(0.0, 4.75, 0.0)
		_world_root.add_child(lamp)
		_signal_lamps.append({
			"group": String(sig["group"]),
			"mat": lamp_mat, "position": lamp.global_position,
		})
	_refresh_signal_lamps()


func _add_ring_mesh(r_in: float, r_out: float, y: float, segments: int, mat: StandardMaterial3D) -> void:
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	st.set_normal(Vector3.UP)
	for i in range(segments):
		var a0 := TAU * float(i) / float(segments)
		var a1 := TAU * float(i + 1) / float(segments)
		var p0_in := Vector3(r_in * cos(a0), y, -r_in * sin(a0))
		var p0_out := Vector3(r_out * cos(a0), y, -r_out * sin(a0))
		var p1_in := Vector3(r_in * cos(a1), y, -r_in * sin(a1))
		var p1_out := Vector3(r_out * cos(a1), y, -r_out * sin(a1))
		# Top face winding for +Y normal
		# Godot front-face winding is clockwise when viewed from +Y
		st.add_vertex(p0_in)
		st.add_vertex(p1_out)
		st.add_vertex(p0_out)
		st.add_vertex(p0_in)
		st.add_vertex(p1_in)
		st.add_vertex(p1_out)
	var mesh_inst := MeshInstance3D.new()
	mesh_inst.mesh = st.commit()
	mesh_inst.material_override = mat
	if mat == _ring_road_material or mat.albedo_color == SIDEWALK_MAT_COLOR:
		_cover_surfaces[mesh_inst] = null
	_world_root.add_child(mesh_inst)


func _add_ring_dashes(radius: float, width: float, y: float, dashes: int, mat: StandardMaterial3D) -> void:
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	st.set_normal(Vector3.UP)
	var r_in := radius - width * 0.5
	var r_out := radius + width * 0.5
	var step_a := TAU / float(dashes)
	for i in range(dashes):
		var a0 := float(i) * step_a
		var a1 := a0 + step_a * 0.52
		var p0_in := Vector3(r_in * cos(a0), y, -r_in * sin(a0))
		var p0_out := Vector3(r_out * cos(a0), y, -r_out * sin(a0))
		var p1_in := Vector3(r_in * cos(a1), y, -r_in * sin(a1))
		var p1_out := Vector3(r_out * cos(a1), y, -r_out * sin(a1))
		# Godot front-face winding is clockwise when viewed from +Y
		st.add_vertex(p0_in)
		st.add_vertex(p1_out)
		st.add_vertex(p0_out)
		st.add_vertex(p0_in)
		st.add_vertex(p1_in)
		st.add_vertex(p1_out)
	var mesh_inst := MeshInstance3D.new()
	mesh_inst.mesh = st.commit()
	mesh_inst.material_override = mat
	_world_root.add_child(mesh_inst)


func _add_core_box(
	bridge: MovaraBridge,
	min_pt: Vector2,
	max_pt: Vector2,
	height: float,
	center_y: float,
	mat: StandardMaterial3D
) -> void:
	var c := (min_pt + max_pt) * 0.5
	var g_center := bridge.core_pos_to_godot(c.x, c.y, 0.0)
	var mesh_inst := MeshInstance3D.new()
	var box := BoxMesh.new()
	box.size = Vector3(absf(max_pt.x - min_pt.x), height, absf(max_pt.y - min_pt.y))
	mesh_inst.mesh = box
	mesh_inst.material_override = mat
	mesh_inst.position = Vector3(g_center.x, center_y, g_center.z)
	if mat == _ring_road_material or mat.albedo_color == SIDEWALK_MAT_COLOR:
		_cover_surfaces[mesh_inst] = null
	_world_root.add_child(mesh_inst)


func _signal_color(name_str: String) -> Color:
	match name_str:
		"Green":
			return Color(0.133, 0.773, 0.369, 1.0)
		"Yellow":
			return Color(0.980, 0.800, 0.082, 1.0)
		_:
			return Color(0.937, 0.267, 0.267, 1.0)


func snap_to_road_y(pos: Vector3) -> float:
	var origin := pos + Vector3.UP * 1.2
	var query := PhysicsRayQueryParameters3D.create(origin, origin + Vector3.DOWN * 2.6, 1)
	var hit := get_world_3d().direct_space_state.intersect_ray(query)
	if not hit.is_empty():
		var hit_pos: Vector3 = hit["position"]
		if absf(hit_pos.y - pos.y) <= 1.2:
			return hit_pos.y
	return pos.y


func prepare_fleet_for_snapshot(snapshot: Dictionary, tree: SceneTree) -> void:
	await _asset_library.prepare_fleet_for_snapshot(snapshot, tree)


func sync_snapshot(
	bridge: MovaraBridge,
	snapshot: Dictionary,
	delta: float,
	prev_snapshot: Dictionary = {},
	alpha: float = 1.0,
	simulation_running: bool = true
) -> void:
	if snapshot.is_empty():
		return
	_sync_hazards(bridge, snapshot.get("hazards", []))
	var impact_ids := {}
	for contact in snapshot.get("active_contacts", []):
		impact_ids[int(contact["first"])] = true
		impact_ids[int(contact["second"])] = true
	if _sun_elevation <= 8.0:
		_light_refresh_timer -= delta
		if _light_refresh_timer <= 0.0:
			_update_streetlights()
			_light_refresh_timer = 0.35
	_blinker_clock += delta
	var blink_on := fmod(_blinker_clock, 0.9) < 0.45
	_prev_by_id.clear()
	for pe in prev_snapshot.get("entities", []):
		_prev_by_id[int(pe["id"])] = pe

	sync_signals(bridge, snapshot)

	var a := clampf(alpha, 0.0, 1.0)
	var snap_vehicles := bridge.is_opendrive_mode()
	var seen: Dictionary = {}
	var ego_id := -1
	for e in snapshot.get("entities", []):
		var id := int(e["id"])
		seen[id] = true
		var kind: String = e["kind"]
		var stopped := typeof(e["motion_status"]) == TYPE_DICTIONARY
		var p: Dictionary = e["pose"]["position"]
		var g_pos := bridge.core_pos_to_godot(float(p["x"]), float(p["y"]), float(p["z"]))
		var g_rot := bridge.core_quat_to_godot(
			float(e["pose"]["yaw"]),
			float(e["pose"]["pitch"]),
			float(e["pose"]["roll"])
		)

		if a < 0.999 and _prev_by_id.has(id):
			var pe: Dictionary = _prev_by_id[id]
			var pp: Dictionary = pe["pose"]["position"]
			var prev_pos := bridge.core_pos_to_godot(float(pp["x"]), float(pp["y"]), float(pp["z"]))
			var prev_rot := bridge.core_quat_to_godot(
				float(pe["pose"]["yaw"]),
				float(pe["pose"]["pitch"]),
				float(pe["pose"]["roll"])
			)
			g_pos = prev_pos.lerp(g_pos, a)
			g_rot = prev_rot.slerp(g_rot, a)

		if snap_vehicles and (kind in ["BackgroundVehicle", "Cyclist"] or (kind == "EgoVehicle" and not ego_vehicle.manual_enabled)):
			g_pos.y = snap_to_road_y(g_pos)

		if kind == "EgoVehicle":
			ego_vehicle.set_stopped_visual(stopped)
			ego_vehicle.set_light_signals(
				bool(e.get("brake_light", false)),
				bool(e.get("left_blinker", false)),
				bool(e.get("right_blinker", false)),
				blink_on
			)
			ego_vehicle.update_cockpit_hud(float(e.get("speed", 0.0)))
			if not ego_vehicle.manual_enabled:
				ego_vehicle.apply_kinematic_pose(g_pos, g_rot)
				ego_vehicle.set_visual_steering(float(e.get("steering_angle", 0.0)))
			elif stopped:
				ego_vehicle.apply_kinematic_pose(g_pos, g_rot)
			ego_id = id
			continue

		var node: Node3D = _entity_nodes.get(id)
		if node != null and String(node.get_meta("entity_kind", "")) != kind:
			if is_instance_valid(node):
				node.queue_free()
			_entity_nodes.erase(id)
			node = null
		if node == null:
			node = _create_npc_node(kind, e)
			node.set_meta("entity_kind", kind)
			_entity_nodes[id] = node
			node.transform = Transform3D(Basis(g_rot), g_pos)
			add_child(node)

		var travel := Vector2(node.global_position.x - g_pos.x, node.global_position.z - g_pos.z).length()
		node.global_transform = Transform3D(Basis(g_rot), g_pos)
		if kind == "Pedestrian":
			_set_pedestrian_impact(node, impact_ids.has(id))

		if kind in ["BackgroundVehicle", "Cyclist"]:
			var veh_speed := float(e.get("speed", 0.0)) if (simulation_running and not stopped) else 0.0
			var active_travel := travel if simulation_running else 0.0
			var active_delta := delta if simulation_running else 0.0
			_sync_npc_lights(node, [
				bool(e.get("brake_light", false)),
				bool(e.get("left_blinker", false)) and blink_on,
				bool(e.get("right_blinker", false)) and blink_on,
				bool(e.get("reverse_light", float(e.get("speed", 0.0)) < 0.0)),
			])
			if node.has_meta("wheel_spin") and simulation_running:
				var spin: WheelSpin = node.get_meta("wheel_spin")
				spin.update(veh_speed, active_travel, active_delta, float(e.get("steering_angle", 0.0)))
			if kind == "Cyclist" and node.has_meta("cyclist_pedal") and simulation_running:
				var pedal = node.get_meta("cyclist_pedal")
				pedal.update(veh_speed, minf(active_travel, veh_speed * maxf(active_delta, 0.04) * 1.5), active_delta)
		elif node.has_meta("pedestrian_visual"):
			var gait: PedestrianGait = node.get_meta("gait") if node.has_meta("gait") else null
			if gait == null:
				gait = PedestrianGait.new(node.get_meta("pedestrian_visual"), id)
				node.set_meta("gait", gait)
			if simulation_running:
				var speed := float(e.get("speed", 0.0)) if not stopped else 0.0
				gait.update(speed, minf(travel, speed * maxf(delta, 0.04) * 1.5), delta)
		else:
			var mat: StandardMaterial3D = node.get_meta("body_mat")
			var col := PED_WALK_COLOR
			if stopped:
				col = STOPPED_COLOR
			else:
				var beh = e.get("pedestrian_behavior")
				if typeof(beh) == TYPE_DICTIONARY:
					if beh.has("Jaywalking"):
						col = PED_JAYWALK_COLOR
					elif beh.has("WaitingAtCrosswalk"):
						col = PED_WAIT_COLOR
			mat.albedo_color = col
			var speed := float(e.get("speed", 0.0)) if not stopped else 0.0
			var phase := fposmod(float(node.get_meta("step_phase", float(id))) + minf(travel, speed * maxf(delta, 0.04) * 1.5) * TAU / 1.35, TAU)
			node.set_meta("step_phase", phase)
			var left_leg: Node3D = node.get_meta("left_leg")
			var right_leg: Node3D = node.get_meta("right_leg")
			var running := speed >= PedestrianGait.RUN_SPEED
			var swing := sin(phase) * clampf(speed * 0.35, 0.0, 0.95 if running else 0.6)
			var visual := left_leg.get_parent() as Node3D
			visual.rotation.z = lerpf(visual.rotation.z, -0.16 if running else 0.0, 1.0 - exp(-delta * 14.0))
			left_leg.rotation.z = swing
			right_leg.rotation.z = -swing

	for existing_id in _entity_nodes.keys():
		if not seen.has(existing_id):
			var orphan: Node3D = _entity_nodes[existing_id]
			orphan.queue_free()
			_entity_nodes.erase(existing_id)
	if ego_id >= 0:
		_update_camera(delta, ego_id)
	if _npc_headlights_active():
		_update_npc_headlight_pool()


func _sync_hazards(bridge: MovaraBridge, hazards: Array) -> void:
	var seen := {}
	for hazard in hazards:
		var id := int(hazard["id"])
		seen[id] = true
		var previous: Dictionary = _hazard_nodes.get(id, {})
		if previous.get("data") == hazard or (previous.get("node") is RigidBody3D and previous["data"]["kind"] == hazard["kind"]):
			continue
		_remove_hazard(id)
		var body := _create_hazard(hazard)
		var pose: Dictionary = hazard["pose"]
		var position: Dictionary = pose["position"]
		body.position = bridge.core_pos_to_godot(float(position["x"]), float(position["y"]), float(position["z"]))
		body.quaternion = bridge.core_quat_to_godot(float(pose.get("yaw", 0.0)), float(pose.get("pitch", 0.0)), float(pose.get("roll", 0.0)))
		add_child(body)
		_hazard_nodes[id] = {"data": hazard, "node": body}
	for id in _hazard_nodes.keys():
		if not seen.has(id):
			_remove_hazard(id)


func _remove_hazard(id: int) -> void:
	if not _hazard_nodes.has(id):
		return
	var body: Node3D = _hazard_nodes[id]["node"]
	remove_child(body)
	body.queue_free()
	_hazard_nodes.erase(id)


func _create_hazard(hazard: Dictionary) -> Node3D:
	var size := Vector3(float(hazard["length"]), float(hazard["height"]), float(hazard["width"]))
	var kind := String(hazard["kind"])
	if kind == "Pothole":
		var patch := Node3D.new()
		var mesh := CylinderMesh.new()
		mesh.top_radius = 0.43
		mesh.bottom_radius = 0.50
		mesh.height = 0.014
		mesh.radial_segments = 18
		var visual := _add_hazard_mesh(patch, mesh, Vector3(0.0, 0.022, 0.0), Color("#34343b"))
		visual.scale = Vector3(size.x, 1.0, size.z)
		return patch

	var body: PhysicsBody3D
	if kind in ["Cone", "Debris"]:
		var lightweight := RigidBody3D.new()
		lightweight.mass = 2.5 if kind == "Cone" else 8.0
		lightweight.continuous_cd = true
		lightweight.sleeping = true
		lightweight.linear_damp = 0.24
		lightweight.angular_damp = 0.55
		lightweight.collision_mask = 1 | 2 | 4
		var material := PhysicsMaterial.new()
		material.friction = 0.68
		material.bounce = 0.25 if kind == "Cone" else 0.15
		lightweight.physics_material_override = material
		body = lightweight
	else:
		body = StaticBody3D.new()
		body.collision_mask = 0
	body.collision_layer = 4
	var collider := CollisionShape3D.new()
	var shape := BoxShape3D.new()
	shape.size = size
	collider.shape = shape
	collider.position.y = size.y * 0.5
	body.add_child(collider)
	match kind:
		"Cone":
			_add_hazard_box(body, size * Vector3(1.0, 0.1, 1.0), Vector2.ZERO, Color("#b94e19"))
			var radius := minf(size.x, size.z) * 0.42
			var levels := [0.1, 0.49, 0.65, 1.0]
			for i in 3:
				var lower := float(levels[i])
				var upper := float(levels[i + 1])
				var cone := CylinderMesh.new()
				cone.bottom_radius = lerpf(radius, radius * 0.12, (lower - 0.1) / 0.9)
				cone.top_radius = lerpf(radius, radius * 0.12, (upper - 0.1) / 0.9)
				cone.height = size.y * (upper - lower)
				cone.radial_segments = 24
				_add_hazard_mesh(body, cone, Vector3(0.0, size.y * (upper + lower) * 0.5, 0.0),
					Color("#faf5df") if i == 1 else Color("#f46b22"))
		"Debris":
			_add_hazard_box(body, size * Vector3(0.72, 0.94, 0.79), Vector2(-size.x * 0.10, 0), Color("#ab8052"))
			_add_hazard_box(body, size * Vector3(0.40, 0.10, 0.52), Vector2(size.x * 0.24, size.z * 0.16), Color("#735538"))
		_:
			_add_hazard_box(body, size * Vector3(0.95, 0.96, 0.97), Vector2.ZERO, Color("#89613e"))
			for side in [-0.34, 0.34]:
				_add_hazard_box(body, size * Vector3(0.13, 1.0, 1.0), Vector2(size.x * side, 0), Color("#bc925a"))
	return body


func _add_hazard_box(root: Node3D, size: Vector3, offset: Vector2, color: Color) -> void:
	var box := BoxMesh.new()
	box.size = size
	_add_hazard_mesh(root, box, Vector3(offset.x, size.y * 0.5, offset.y), color)


func _add_hazard_mesh(root: Node3D, mesh: Mesh, center: Vector3, color: Color) -> MeshInstance3D:
	var visual := MeshInstance3D.new()
	visual.mesh = mesh
	visual.position = center
	var material := StandardMaterial3D.new()
	material.albedo_color = color
	material.roughness = 0.84
	visual.material_override = material
	root.add_child(visual)
	return visual


func _create_npc_node(kind: String, entity: Dictionary) -> Node3D:
	if kind == "Cyclist":
		return _create_cyclist(entity)
	var root: Node3D = AnimatableBody3D.new() if kind == "BackgroundVehicle" else Node3D.new()
	var mat := StandardMaterial3D.new()
	mat.roughness = 0.45
	root.set_meta("body_mat", mat)

	if kind == "BackgroundVehicle":
		var rect: Dictionary = entity["footprint"]["Rectangle"]
		var l := float(rect["length"])
		var w := float(rect["width"])
		var body_physics := root as AnimatableBody3D
		body_physics.collision_layer = 4
		body_physics.collision_mask = 0
		var shape := BoxShape3D.new()
		shape.size = Vector3(l, 1.5, w)
		var collider := CollisionShape3D.new()
		collider.shape = shape
		collider.position.y = shape.size.y * 0.5
		body_physics.add_child(collider)
		var asset_id := _asset_library.pick_npc_asset_id(int(entity["id"]), l)
		if asset_id != "":
			var rig := _asset_library.instantiate_vehicle(asset_id, l, int(entity["id"]))
			if not rig.is_empty():
				root.add_child(rig["node"])
				root.set_meta("vehicle_lights", rig["lights"])
				root.set_meta("front_view_bounds", rig["bounds"])
				var wheel_spin := WheelSpin.new(root)
				if wheel_spin.has_wheels():
					root.set_meta("wheel_spin", wheel_spin)
				return root

		var body := MeshInstance3D.new()
		var bm := BoxMesh.new()
		bm.size = Vector3(l, 0.72, w)
		body.mesh = bm
		body.material_override = mat
		body.position = Vector3(0.0, 0.62, 0.0)
		root.add_child(body)

		var cabin := MeshInstance3D.new()
		var cm := BoxMesh.new()
		cm.size = Vector3(l * 0.52, 0.54, w * 0.86)
		var glass := StandardMaterial3D.new()
		glass.albedo_color = Color(0.11, 0.15, 0.21, 1.0)
		cabin.mesh = cm
		cabin.material_override = glass
		cabin.position = Vector3(-l * 0.06, 1.24, 0.0)
		root.add_child(cabin)

		var bounds := AABB(Vector3(-l * 0.5 - 0.002, 0, -w * 0.5), Vector3(l + 0.004, 1.56, w))
		root.set_meta("front_view_bounds", bounds)
		root.set_meta("vehicle_lights", VehicleAssetLibrary.mount_fallback_lights(root, bounds))
		VehicleAssetLibrary.configure_npc_shadows(root)
	else:
		var id := int(entity["id"])
		var reaction := Node3D.new()
		root.add_child(reaction)
		root.set_meta("impact_pivot", reaction)
		var pedestrian := _asset_library.instantiate_pedestrian(id)
		if pedestrian != null:
			reaction.add_child(pedestrian)
			root.set_meta("pedestrian_visual", pedestrian)
			return root
		var capsule_visual := Node3D.new()
		reaction.add_child(capsule_visual)
		var torso := MeshInstance3D.new()
		var tm := CapsuleMesh.new()
		tm.radius = 0.22
		tm.height = 0.85
		torso.mesh = tm
		torso.material_override = mat
		torso.position = Vector3(0.0, 1.05, 0.0)
		capsule_visual.add_child(torso)

		var head := MeshInstance3D.new()
		var hm := SphereMesh.new()
		hm.radius = 0.16
		hm.height = 0.32
		var head_mat := StandardMaterial3D.new()
		head_mat.albedo_color = Color(0.88, 0.90, 0.94, 1.0)
		head.mesh = hm
		head.material_override = head_mat
		head.position = Vector3(0.0, 1.62, 0.0)
		capsule_visual.add_child(head)

		var leg_mat := StandardMaterial3D.new()
		leg_mat.albedo_color = Color(0.16, 0.20, 0.26, 1.0)
		for side in [-1.0, 1.0]:
			var pivot := Node3D.new()
			pivot.position = Vector3(0.0, 0.65, side * 0.12)
			var leg := MeshInstance3D.new()
			var lm := BoxMesh.new()
			lm.size = Vector3(0.14, 0.62, 0.14)
			leg.mesh = lm
			leg.material_override = leg_mat
			leg.position = Vector3(0.0, -0.31, 0.0)
			pivot.add_child(leg)
			capsule_visual.add_child(pivot)
			if side < 0.0:
				root.set_meta("left_leg", pivot)
			else:
				root.set_meta("right_leg", pivot)
		var bounds := SpatialFrame.compute_world_aabb(capsule_visual, Transform3D.IDENTITY)
		var size_scale := VehicleAssetLibrary.pedestrian_height(id) / bounds.size.y
		capsule_visual.scale = Vector3.ONE * size_scale
		capsule_visual.position.y = -bounds.position.y * size_scale
	return root


func _create_cyclist(entity: Dictionary) -> Node3D:
	var root := Node3D.new()
	var id := int(entity["id"])
	var asset_id := _asset_library.pick_cyclist_asset_id(id)
	var footprint: Dictionary = entity.get("footprint", {}).get("Rectangle", {})
	if not asset_id.is_empty():
		var rig := _asset_library.instantiate_vehicle(asset_id, float(footprint.get("length", 0.0)), -1, id)
		if not rig.is_empty():
			root.add_child(rig["node"])
			root.set_meta("vehicle_lights", rig["lights"])
			if rig.has("cyclist_pedal"):
				root.set_meta("cyclist_pedal", rig["cyclist_pedal"])
			return root

	var length := float(footprint.get("length", 1.8))
	var tire := TorusMesh.new()
	tire.inner_radius = 0.26
	tire.outer_radius = 0.32
	var rubber := StandardMaterial3D.new()
	rubber.albedo_color = Color("#232a32")
	tire.material = rubber
	for x in [-length * 0.32, length * 0.32]:
		var wheel := MeshInstance3D.new()
		wheel.mesh = tire
		wheel.position = Vector3(x, 0.32, 0.0)
		wheel.rotation.x = PI * 0.5
		root.add_child(wheel)
	var frame := MeshInstance3D.new()
	var bar := BoxMesh.new()
	bar.size = Vector3(length * 0.68, 0.10, 0.14)
	var paint := StandardMaterial3D.new()
	paint.albedo_color = Color("#168475")
	bar.material = paint
	frame.mesh = bar
	frame.position.y = 0.59
	root.add_child(frame)
	var lights := LightRig.new()
	var bounds := AABB(Vector3(-length * 0.5, 0.0, -0.2), Vector3(length, 0.70, 0.4))
	var front := Vector3(length * 0.36, 0.59, 0.0)
	var rear := Vector3(-front.x, front.y, 0.0)
	lights.mount(root, VehicleProfiles.resolve({"lights": VehicleProfiles.two_wheeler_lights(front, rear)}, bounds))
	root.add_child(lights)
	root.set_meta("vehicle_lights", lights)
	VehicleAssetLibrary.configure_npc_shadows(root)
	return root


func _set_pedestrian_impact(pedestrian: Node3D, hit: bool) -> void:
	if hit == bool(pedestrian.get_meta("impact_active", false)):
		return
	pedestrian.set_meta("impact_active", hit)
	var pivot: Node3D = pedestrian.get_meta("impact_pivot")
	var previous: Tween = pivot.get_meta("impact_tween") if pivot.has_meta("impact_tween") else null
	if previous != null and previous.is_valid():
		previous.kill()
	var tween := pivot.create_tween().set_trans(Tween.TRANS_QUAD)
	pivot.set_meta("impact_tween", tween)
	if hit:
		var away := pedestrian.to_local(ego_vehicle.global_position)
		var direction := 1.0 if away.x <= 0.0 else -1.0
		tween.tween_property(pivot, "position", Vector3(direction * 0.32, 0.22, 0.0), 0.15).set_ease(Tween.EASE_OUT)
		tween.parallel().tween_property(pivot, "rotation:z", -direction * 0.63, 0.15)
		tween.tween_property(pivot, "position", Vector3(direction * 0.63, 0.17, 0.0), 0.30).set_ease(Tween.EASE_IN)
		tween.parallel().tween_property(pivot, "rotation:z", -direction * 1.48, 0.30)
	else:
		tween.tween_property(pivot, "position", Vector3.ZERO, 0.34).set_ease(Tween.EASE_OUT)
		tween.parallel().tween_property(pivot, "rotation", Vector3.ZERO, 0.34)


func has_entity(id: int) -> bool:
	return is_instance_valid(_entity_nodes.get(id))


func _front_camera_pose(target: Node3D) -> Transform3D:
	var bounds: AABB = target.get_meta("front_view_bounds", AABB(Vector3(-0.9, 0.0, -0.31), Vector3(1.8, 1.5, 0.62)))
	var eye := target.global_transform * Vector3(bounds.end.x - bounds.size.x * 0.17, bounds.end.y + 0.18, 0.0)
	var up := target.global_basis.y.normalized()
	var direction := (target.global_basis.x.normalized() - up * 0.10).normalized().rotated(up, -_free_look.x)
	direction = direction.rotated(direction.cross(up).normalized(), -_free_look.y)
	return Transform3D(Basis.looking_at(direction, up), eye)


func _update_camera(delta: float, ego_id: int = -1) -> void:
	if camera == null or ego_vehicle == null:
		return
	if ego_id >= 0:
		_ego_entity_id = ego_id
	if not _free_look_dragging:
		_free_look *= exp(-5.0 * delta)
		if _free_look.length_squared() < 0.000001:
			_free_look = Vector2.ZERO
	var target := _resolve_target_node(ego_id)
	if camera_mode != CameraMode.FREE_MAP and not is_instance_valid(target):
		return
	var target_node: Node3D = target if is_instance_valid(target) else ego_vehicle
	var fwd := target_node.global_transform.basis.x.normalized()
	var up := target_node.global_transform.basis.y.normalized()
	var target_xf := Transform3D.IDENTITY
	var target_fov := CHASE_FOV_DEG
	var target_near := 0.25
	if camera_mode == CameraMode.FREE_MAP:
		target_xf = _compute_map_camera_pose(delta, _ego_entity_id)
		target_fov = MAP_FOV_DEG
		target_near = clampf(map_altitude * 0.01, 0.3, 4.0)
	elif camera_mode == CameraMode.FIRST_PERSON:
		if is_ego_target() and ego_vehicle.driver_eye_mount != null:
			ego_vehicle.update_rearview_camera()
			var eye_pos := ego_vehicle.driver_eye_mount.global_position
			var direction := (fwd - up * 0.2).normalized().rotated(up, -_free_look.x)
			direction = direction.rotated(direction.cross(up).normalized(), -_free_look.y)
			target_xf = Transform3D(Basis.looking_at(direction, up), eye_pos)
			target_fov = driver_fov_deg
			target_near = 0.06
		else:
			target_xf = _front_camera_pose(target_node)
			target_fov = CHASE_FOV_DEG
			target_near = 0.06
	else:
		var chase_weight := 1.0 if delta <= 0.0 else (1.0 - exp(-12.0 * delta))
		_chase_distance = lerpf(_chase_distance, _chase_target_distance, chase_weight)
		var t := clampf(inverse_lerp(CHASE_MIN_DISTANCE, CHASE_MAX_DISTANCE, _chase_distance), 0.0, 1.0)
		var bounds: AABB = target_node.get_meta("front_view_bounds", AABB(Vector3(-2.2, 0.0, -0.95), Vector3(4.4, 1.55, 1.9)))
		var body_h := clampf(bounds.end.y, 1.3, 3.6)
		var chase_height := lerpf(maxf(1.65, body_h * 0.95), 6.8 + maxf(body_h - 1.6, 0.0), t)
		var pivot := target_node.global_position + Vector3.UP * lerpf(maxf(1.35, body_h * 0.82), maxf(1.15, body_h * 0.70), t)
		var target_offset := -fwd * _chase_distance + Vector3.UP * chase_height
		if _chase_offset == Vector3.ZERO:
			_chase_offset = target_offset
		_chase_offset = _chase_offset.lerp(target_offset, chase_weight)
		var orbit := _chase_offset.rotated(Vector3.UP, -_free_look.x)
		orbit = orbit.rotated(orbit.cross(Vector3.UP).normalized(), _free_look.y)
		var cam_pos := pivot + orbit
		var look_target := pivot + fwd.rotated(Vector3.UP, -_free_look.x) * 4.0
		target_xf = Transform3D(Basis.looking_at((look_target - cam_pos).normalized(), Vector3.UP), cam_pos)
		target_fov = CHASE_FOV_DEG

	if _cam_transition_active:
		_cam_transition_elapsed = minf(_cam_transition_elapsed + maxf(delta, 0.0), _cam_transition_duration)
		var u := _cam_transition_elapsed / maxf(_cam_transition_duration, 0.001)
		var ease_w := (4.0 * u * u * u) if u < 0.5 else (1.0 - pow(-2.0 * u + 2.0, 3.0) * 0.5)
		var from_xf := (_cam_from_local_target.global_transform * _cam_from_transform) if is_instance_valid(_cam_from_local_target) else _cam_from_transform
		var pos := from_xf.origin.lerp(target_xf.origin, ease_w)
		var rot := from_xf.basis.get_rotation_quaternion().slerp(target_xf.basis.get_rotation_quaternion(), ease_w)
		camera.global_transform = Transform3D(Basis(rot), pos)
		camera.fov = lerpf(_cam_from_fov, target_fov, ease_w)
		camera.near = lerpf(_cam_from_near, target_near, ease_w)
		if _cam_transition_elapsed >= _cam_transition_duration:
			_cam_transition_active = false
			camera.global_transform = target_xf
			camera.fov = target_fov
			camera.near = target_near
			if _cam_pending_cockpit_reveal:
				_cam_pending_cockpit_reveal = false
				if is_ego_cockpit() and ego_vehicle != null:
					ego_vehicle.set_cockpit_view(true)
					ego_vehicle.update_rearview_camera()
	else:
		camera.global_transform = target_xf
		camera.fov = target_fov
		camera.near = target_near

	# Keep precipitation world-aligned while the camera pitches and rolls.
	var anchor_pos := ego_vehicle.global_position if camera_mode == CameraMode.FREE_MAP else target_node.global_position
	var weather_center := camera.global_position.lerp(anchor_pos, 0.5) + fwd * 6.0
	weather_center.y = maxf(camera.global_position.y, anchor_pos.y) + 10.0
	_rain_particles.global_position = weather_center
	_snow_particles.global_position = weather_center
	_sand_particles.global_position = camera.global_position + Vector3(-11.0, 0.8, -2.5)
