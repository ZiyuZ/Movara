extends Node3D
class_name Scene3DView

const VehicleAssetLibrary := preload("res://scripts/vehicle_asset_library.gd")
const SpatialFrame := preload("res://scripts/spatial_frame.gd")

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
const NPC_HEADLIGHT_COLOR := Color("#fff2dc")

signal lighting_availability_changed
const STOPPED_COLOR := Color(0.937, 0.267, 0.267, 1.0)

var ego_vehicle: JoltEgoVehicle
var camera: Camera3D
var driver_cockpit_mode: bool = false

var _world_root: Node3D
var _entity_nodes: Dictionary = {} # entity_id -> Node3D
var _signal_lamps: Array[Dictionary] = []
var _glb_signal_nodes: Array[Dictionary] = [] # { group: String, color: String, node: Node3D }
var _ped_phase: float = 0.0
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
var _npc_lens_mesh: BoxMesh
var _streetlight_positions: Array[Vector3] = []
var _streetlights: Array[SpotLight3D] = []
var _streetlight_lens_sizes: Array[Vector2] = []
var _streetlight_lenses: MultiMeshInstance3D
var _light_refresh_timer := 0.0


func _ready() -> void:
	_setup_environment()
	_world_root = Node3D.new()
	_world_root.name = "WorldRoot"
	add_child(_world_root)

	ego_vehicle = JoltEgoVehicle.new()
	ego_vehicle.name = "JoltEgoVehicle"
	add_child(ego_vehicle)

	camera = Camera3D.new()
	camera.fov = 64.0
	camera.near = 0.08
	camera.far = 1500.0
	camera.position = Vector3(0.0, 22.0, 32.0)
	add_child(camera)
	_rain_particles = _make_precipitation(false)
	_snow_particles = _make_precipitation(true)
	_sand_particles = _make_sand_particles()
	_surface_cover_overlay = ShaderMaterial.new()
	_surface_cover_overlay.shader = SnowRoadShader
	_apply_atmosphere()


func set_environment_controls(settings: Dictionary) -> void:
	_sun_preset = settings["sun_preset"]
	_weather_preset = settings["weather_preset"]
	_sun_elevation = settings["sun_elevation_deg"]
	_streetlight_brightness = settings["streetlight_brightness"]
	_npc_headlight_brightness = settings["npc_headlight_brightness"]
	_fog_visibility = settings["fog_visibility_m"]
	_precip_intensity = settings["precip_intensity"]
	_cloud_cover = settings["cloud_cover"]
	_apply_atmosphere()
	sync_environment({})


func set_lighting_brightness(streetlights: float, npc_headlights: float) -> void:
	_streetlight_brightness = streetlights
	_npc_headlight_brightness = npc_headlights
	_update_streetlights()
	_update_npc_headlight_setting()


func set_driver_fov(value: float) -> void:
	driver_fov_deg = value
	if driver_cockpit_mode:
		camera.fov = value


func set_cockpit_calibration(seat_offset: Vector3, mirror_offset: Vector3, mirror_scale: float) -> void:
	ego_vehicle.set_cockpit_calibration(seat_offset, mirror_offset, mirror_scale)
	if driver_cockpit_mode:
		_update_camera(0.0)


func set_driver_cockpit_mode(enabled: bool) -> void:
	driver_cockpit_mode = enabled
	if ego_vehicle != null:
		ego_vehicle.set_cockpit_view(enabled)
	if camera != null:
		camera.keep_aspect = Camera3D.KEEP_HEIGHT
		camera.near = 0.04 if enabled else 0.05
		camera.fov = driver_fov_deg if enabled else 62.0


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

	var world_env := WorldEnvironment.new()
	world_env.environment = _env
	add_child(world_env)

	_sun = DirectionalLight3D.new()
	_sun.shadow_enabled = true
	_sun.shadow_bias = 0.08
	_sun.shadow_normal_bias = 1.5
	_sun.directional_shadow_max_distance = 180.0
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


func sync_environment(environment: Dictionary) -> void:
	var rain := _weather_preset == "Rain"
	var snow := _weather_preset == "Snow"
	var sandstorm := _weather_preset == "Sandstorm"
	var local_grip := 0.60 if sandstorm else 1.0 - _precip_intensity * (0.58 if snow else (0.32 if rain else 0.0))
	ego_vehicle.surface_friction_scale = float(environment.get("global_friction_scale", local_grip))
	var wetness := clampf(float(environment.get("road_wetness", _precip_intensity if rain else 0.0)), 0.0, 1.0)
	var cover := clampf(float(environment.get("snow_cover", _precip_intensity if snow else 0.0)), 0.0, 1.0)
	var sand := clampf(float(environment.get("sand_cover", _precip_intensity if sandstorm else 0.0)), 0.0, 1.0)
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
		mesh.material_overlay = _surface_cover_overlay if cover > 0.0 or sand > 0.0 else _cover_surfaces[mesh]
	for entry in _road_surfaces:
		var mesh: MeshInstance3D = entry["mesh"]
		var original: StandardMaterial3D = entry["original"]
		var wet: StandardMaterial3D = entry["wet"]
		wet.roughness = lerpf(original.roughness, 0.18, wetness)
		wet.albedo_color = original.albedo_color.darkened(wetness * 0.22)
		mesh.set_surface_override_material(entry["surface"], wet if wetness > 0.0 else entry["override"])


func _apply_atmosphere() -> void:
	if _sky_mat == null or _env == null or _sun == null:
		return

	var sky_top := Color(0.24, 0.48, 0.82, 1.0)
	var sky_hor := Color(0.68, 0.78, 0.88, 1.0)
	var gnd_hor := Color(0.55, 0.62, 0.68, 1.0)
	var sun_col := Color(1.0, 0.98, 0.94, 1.0)
	var sun_energy := 1.38
	var amb_energy := 0.85
	var sun_rot := Vector3(-56.0, 35.0, 0.0)
	var sandstorm := _weather_preset == "Sandstorm"

	match _sun_preset:
		"Morning":
			sky_top = Color(0.28, 0.52, 0.80, 1.0)
			sky_hor = Color(0.90, 0.82, 0.72, 1.0)
			gnd_hor = Color(0.66, 0.62, 0.58, 1.0)
			sun_col = Color(1.0, 0.92, 0.80, 1.0)
			sun_energy = 1.18
			amb_energy = 0.78
			sun_rot = Vector3(-22.0, -68.0, 0.0)
		"Golden":
			sky_top = Color(0.20, 0.30, 0.52, 1.0)
			sky_hor = Color(0.95, 0.58, 0.34, 1.0)
			gnd_hor = Color(0.55, 0.40, 0.32, 1.0)
			sun_col = Color(1.0, 0.72, 0.44, 1.0)
			sun_energy = 1.08
			amb_energy = 0.68
			sun_rot = Vector3(-13.0, 118.0, 0.0)
		"Dusk":
			sky_top = Color(0.08, 0.12, 0.24, 1.0)
			sky_hor = Color(0.24, 0.30, 0.46, 1.0)
			gnd_hor = Color(0.14, 0.16, 0.22, 1.0)
			sun_col = Color(0.56, 0.68, 0.92, 1.0)
			sun_energy = 0.42
			amb_energy = 0.46
			sun_rot = Vector3(-6.0, 138.0, 0.0)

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
	_sky_mat.sun_angle_max = lerpf(30.0, 65.0, _cloud_cover)
	_env.fog_enabled = _fog_visibility < 1999.5
	_env.fog_mode = Environment.FOG_MODE_EXPONENTIAL
	_env.fog_light_color = Color(0.75, 0.58, 0.36) if sandstorm else sky_hor
	_env.fog_density = 3.0 / _fog_visibility
	_env.fog_aerial_perspective = 0.55
	_update_precipitation(_rain_particles, _weather_preset == "Rain", 16.0, 22.0)
	_update_precipitation(_snow_particles, _weather_preset == "Snow", 1.5, 3.0)
	_update_precipitation(_sand_particles, sandstorm, 22.0, 34.0)

	_night_active = _sun_preset == "Night" or _sun_elevation < 2.0
	var ground_bottom := Color(0.14, 0.16, 0.19)
	if _night_active:
		sky_top = Color("#080e24").lerp(sky_top, 0.07)
		sky_hor = Color("#182641").lerp(sky_hor, 0.09)
		gnd_hor = Color("#101727").lerp(gnd_hor, 0.05)
		ground_bottom = Color("#080d16")
		sun_energy = 0.0
		amb_energy = 0.23
	_sky_mat.energy_multiplier = 0.22 if _night_active else 1.0
	_env.fog_sky_affect = 0.18 if _night_active else 1.0
	_env.fog_light_energy = 0.45 if _night_active else 1.0
	_sun.visible = not _night_active
	ego_vehicle.set_headlights_enabled(_night_active)
	_update_streetlights()
	_update_npc_headlight_setting()
	lighting_availability_changed.emit()
	_sky_mat.sky_top_color = sky_top
	_sky_mat.sky_horizon_color = sky_hor
	_sky_mat.ground_bottom_color = ground_bottom
	_sky_mat.ground_horizon_color = gnd_hor
	_env.ambient_light_energy = amb_energy
	_sun.light_color = sun_col
	_sun.light_energy = sun_energy
	sun_rot.x = -_sun_elevation
	_sun.rotation_degrees = sun_rot


func _update_precipitation(particles: GPUParticles3D, active: bool, slow: float, fast: float) -> void:
	particles.amount_ratio = _precip_intensity
	var motion := particles.process_material as ParticleProcessMaterial
	var speed := lerpf(0.7, 1.12, _precip_intensity)
	motion.initial_velocity_min = slow * speed
	motion.initial_velocity_max = fast * speed
	particles.visible = active and _precip_intensity > 0.0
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


func _add_npc_lenses(vehicle: Node3D, length: float, width: float, height: float) -> void:
	if _npc_lens_mesh == null:
		_npc_lens_mesh = BoxMesh.new()
		_npc_lens_mesh.size = Vector3(0.04, 0.10, 0.24)
		var material := StandardMaterial3D.new()
		material.albedo_color = NPC_HEADLIGHT_COLOR.darkened(0.66)
		_npc_lens_mesh.material = material
		VehicleAssetLibrary.set_lamp_emission([material], NPC_HEADLIGHT_COLOR, 3.8 * _npc_headlight_brightness if _npc_headlights_active() else 0.0)
	var lenses := Node3D.new()
	lenses.position = Vector3(length * 0.5 + 0.02, height, 0.0)
	lenses.visible = _npc_headlights_active()
	vehicle.add_child(lenses)
	vehicle.set_meta("headlight_lenses", lenses)
	for side in [-1.0, 1.0]:
		var lens := MeshInstance3D.new()
		lens.mesh = _npc_lens_mesh
		lens.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		lens.position.z = side * width * 0.39
		lenses.add_child(lens)


func _update_npc_headlight_setting() -> void:
	var active := _npc_headlights_active()
	if _npc_lens_mesh != null:
		VehicleAssetLibrary.set_lamp_emission([_npc_lens_mesh.material], NPC_HEADLIGHT_COLOR, 3.8 * _npc_headlight_brightness if active else 0.0)
	for node: Node3D in _entity_nodes.values():
		if node.has_meta("headlight_lenses"):
			(node.get_meta("headlight_lenses") as Node3D).visible = active
	_update_npc_headlight_pool()


func _update_npc_headlight_pool() -> void:
	var nearby: Array[Node3D] = []
	if _npc_headlights_active():
		var origin := ego_vehicle.global_position
		for node: Node3D in _entity_nodes.values():
			if node.has_meta("headlight_lenses") and origin.distance_squared_to(node.global_position) <= NPC_HEADLIGHT_RADIUS_SQUARED:
				nearby.append(node)
		nearby.sort_custom(func(a: Node3D, b: Node3D) -> bool:
			return origin.distance_squared_to(a.global_position) < origin.distance_squared_to(b.global_position))
	var count := mini(nearby.size(), NPC_HEADLIGHT_LIMIT)
	while _npc_headlights.size() < count:
		var light := SpotLight3D.new()
		light.light_color = NPC_HEADLIGHT_COLOR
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
			var mount := nearby[index].get_meta("headlight_lenses") as Node3D
			var aim := Basis.looking_at(Vector3(1.0, -0.12, 0.0))
			light.global_transform = mount.global_transform * Transform3D(aim, Vector3.ZERO)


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
	return {"ok": true, "doc": doc, "state": state}


func mount_parsed_glb(parsed: Dictionary) -> Dictionary:
	clear_entities()
	for child in _world_root.get_children():
		_world_root.remove_child(child)
		child.queue_free()
	_signal_lamps.clear()
	_glb_signal_nodes.clear()
	_streetlight_positions.clear()
	_streetlight_lens_sizes.clear()
	_streetlight_lenses = null
	_update_streetlights()
	lighting_availability_changed.emit()
	_road_surfaces.clear()
	_ring_road_material = null
	_cover_surfaces.clear()
	_road_wetness = -1.0

	if not bool(parsed.get("ok", false)):
		return {"ok": false, "error": String(parsed.get("error", "parse failed")), "collider_meshes": 0}

	var doc: GLTFDocument = parsed["doc"]
	var state: GLTFState = parsed["state"]
	var scene_node := doc.generate_scene(state)
	if scene_node == null:
		return {"ok": false, "error": "GLTFDocument.generate_scene returned null", "collider_meshes": 0}

	_world_root.add_child(scene_node)

	var flipped_fixed := scene_node is Node3D and SpatialFrame.normalize_map_root(scene_node as Node3D)

	var collider_count := _attach_road_colliders(scene_node)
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


func _collect_glb_signal_bulbs(node: Node) -> void:
	if node is MeshInstance3D:
		var m := node as MeshInstance3D
		var lower := m.name.to_lower()
		var bulb_color := ""
		var is_on := false
		if "light_red_on" in lower:
			bulb_color = "Red"
			is_on = true
		elif "light_yellow_on" in lower:
			bulb_color = "Yellow"
			is_on = true
		elif "light_green_on" in lower:
			bulb_color = "Green"
			is_on = true
		if is_on and m.mesh != null:
			var grp := SpatialFrame.signal_group_from_flat_mesh(m)
			var em := StandardMaterial3D.new()
			var col := _signal_color(bulb_color)
			em.albedo_color = col
			em.emission_enabled = true
			em.emission = col
			em.emission_energy_multiplier = 2.6
			m.material_override = em
			_glb_signal_nodes.append({
				"group": grp,
				"color": bulb_color,
				"node": m,
			})
	for child in node.get_children():
		_collect_glb_signal_bulbs(child)


func load_roadrunner_glb(asset_path: String) -> Dictionary:
	return mount_parsed_glb(parse_glb_to_state(asset_path))


func _attach_road_colliders(node: Node) -> int:
	var count := 0
	if node is MeshInstance3D:
		var mesh_inst := node as MeshInstance3D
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
		if is_drivable and mesh_inst.mesh != null:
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
			count += 1
	for child in node.get_children():
		count += _attach_road_colliders(child)
	return count


func build_from_map(bridge: MovaraBridge, map_data: Dictionary) -> void:
	clear_entities()
	for child in _world_root.get_children():
		child.queue_free()
	_signal_lamps.clear()
	_glb_signal_nodes.clear()
	_streetlight_positions.clear()
	_streetlight_lens_sizes.clear()
	_streetlight_lenses = null
	_update_streetlights()
	lighting_availability_changed.emit()
	_road_surfaces.clear()
	_ring_road_material = null
	_cover_surfaces.clear()
	_road_wetness = -1.0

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
		var lamp_mat := StandardMaterial3D.new()
		lamp_mat.emission_enabled = true
		lamp_mat.emission_energy_multiplier = 2.2
		lamp.mesh = sphere
		lamp.material_override = lamp_mat
		lamp.position = pos + Vector3(0.0, 4.75, 0.0)
		_world_root.add_child(lamp)
		_signal_lamps.append({
			"group": String(sig["group"]),
			"mat": lamp_mat,
		})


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


func sync_snapshot(
	bridge: MovaraBridge,
	snapshot: Dictionary,
	delta: float,
	prev_snapshot: Dictionary = {},
	alpha: float = 1.0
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
	_ped_phase += delta * 7.5
	_blinker_clock += delta
	var blink_on := fmod(_blinker_clock, 0.9) < 0.45
	_prev_by_id.clear()
	for pe in prev_snapshot.get("entities", []):
		_prev_by_id[int(pe["id"])] = pe

	var sigs: Dictionary = snapshot.get("signals", {})
	var ns_str := String(sigs.get("north_south", "Red"))
	var ew_str := String(sigs.get("east_west", "Red"))
	var ns_col := _signal_color(ns_str)
	var ew_col := _signal_color(ew_str)
	for lamp_info in _signal_lamps:
		var mat: StandardMaterial3D = lamp_info["mat"]
		var col := ns_col if lamp_info["group"] == "NorthSouth" else ew_col
		mat.albedo_color = col
		mat.emission = col
	for bulb in _glb_signal_nodes:
		var target_color := ns_str if bulb["group"] == "NorthSouth" else ew_str
		var n: Node3D = bulb["node"]
		if is_instance_valid(n):
			n.visible = (bulb["color"] == target_color)

	var a := clampf(alpha, 0.0, 1.0)
	var snap_vehicles := bridge.is_opendrive_mode()
	var seen: Dictionary = {}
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

		if snap_vehicles and (kind == "BackgroundVehicle" or (kind == "EgoVehicle" and not ego_vehicle.manual_enabled)):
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
			_update_camera(delta)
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

		node.global_transform = Transform3D(Basis(g_rot), g_pos)
		if kind == "Pedestrian":
			_set_pedestrian_impact(node, impact_ids.has(id))

		if kind == "BackgroundVehicle":
			var light_rig: Dictionary = node.get_meta("light_rig", {})
			VehicleAssetLibrary.apply_light_signals(
				light_rig,
				bool(e.get("brake_light", false)),
				bool(e.get("left_blinker", false)),
				bool(e.get("right_blinker", false)),
				blink_on
			)
			# Never mutate 3D vehicle paint on contact; status alerts belong on viewport HUD.
		elif node.has_meta("pedestrian_visual"):
			var visual: Node3D = node.get_meta("pedestrian_visual")
			var speed := float(e.get("speed", 0.0)) if not stopped else 0.0
			var stride := sin(_ped_phase + float(id))
			visual.position.y = absf(stride) * minf(speed * 0.008, 0.024)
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
			var speed := float(e.get("speed", 0.0))
			var left_leg: Node3D = node.get_meta("left_leg")
			var right_leg: Node3D = node.get_meta("right_leg")
			var swing := sin(_ped_phase + float(id)) * clampf(speed * 0.35, 0.0, 0.6)
			left_leg.rotation.z = swing
			right_leg.rotation.z = -swing

	for existing_id in _entity_nodes.keys():
		if not seen.has(existing_id):
			var orphan: Node3D = _entity_nodes[existing_id]
			orphan.queue_free()
			_entity_nodes.erase(existing_id)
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
				root.set_meta("light_rig", rig)
				var vehicle_bounds: AABB = rig["bounds"]
				_add_npc_lenses(root, vehicle_bounds.size.x, vehicle_bounds.size.z, clampf(vehicle_bounds.size.y * 0.39, 0.55, 0.95))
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

		var brake_mat := StandardMaterial3D.new()
		brake_mat.albedo_color = Color(0.32, 0.05, 0.05, 1.0)
		var brake_bar := MeshInstance3D.new()
		var brake_mesh := BoxMesh.new()
		brake_mesh.size = Vector3(0.08, 0.14, w * 0.58)
		brake_bar.mesh = brake_mesh
		brake_bar.material_override = brake_mat
		brake_bar.position = Vector3(-l * 0.505, 0.66, 0.0)
		root.add_child(brake_bar)

		var left_mat := StandardMaterial3D.new()
		left_mat.albedo_color = Color(0.36, 0.24, 0.06, 1.0)
		var right_mat := StandardMaterial3D.new()
		right_mat.albedo_color = Color(0.36, 0.24, 0.06, 1.0)
		for side_info in [[-1.0, left_mat], [1.0, right_mat]]:
			var side_sign: float = side_info[0]
			var smat: StandardMaterial3D = side_info[1]
			for x_sign in [-1.0, 1.0]:
				var lamp := MeshInstance3D.new()
				var lm := BoxMesh.new()
				lm.size = Vector3(0.10, 0.14, 0.22)
				lamp.mesh = lm
				lamp.material_override = smat
				lamp.position = Vector3(x_sign * l * 0.505, 0.66, side_sign * w * 0.38)
				root.add_child(lamp)

		_add_npc_lenses(root, l, w, 0.66)
		root.set_meta("light_rig", {
			"brake_mats": [brake_mat],
			"left_blinker_mats": [left_mat],
			"right_blinker_mats": [right_mat],
			"body_mats": [],
		})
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


func _update_camera(delta: float) -> void:
	if camera == null or ego_vehicle == null:
		return
	var fwd := ego_vehicle.global_transform.basis.x.normalized()
	var up := ego_vehicle.global_transform.basis.y.normalized()
	if driver_cockpit_mode and ego_vehicle.driver_eye_mount != null:
		ego_vehicle.update_rearview_camera()
		camera.global_position = ego_vehicle.driver_eye_mount.global_position
		camera.look_at(camera.global_position + fwd * 20.0 - up * 4.0, up)
	else:
		var target_pos := ego_vehicle.global_position - fwd * 11.5 + Vector3(0.0, 6.0, 0.0)
		camera.global_position = camera.global_position.lerp(target_pos, clampf(delta * 10.0, 0.0, 1.0))
		camera.look_at(ego_vehicle.global_position + fwd * 4.0 + Vector3(0.0, 1.2, 0.0), Vector3.UP)

	# Keep precipitation world-aligned while the camera pitches and rolls.
	var weather_center := camera.global_position.lerp(ego_vehicle.global_position, 0.5) + fwd * 6.0
	weather_center.y = maxf(camera.global_position.y, ego_vehicle.global_position.y) + 10.0
	_rain_particles.global_position = weather_center
	_snow_particles.global_position = weather_center
	_sand_particles.global_position = camera.global_position + Vector3(-11.0, 0.8, -2.5)
