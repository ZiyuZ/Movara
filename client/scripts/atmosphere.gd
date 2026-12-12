extends RefCounted
## Shared environment for the trial viewport and the main scene.

const ShaderSky := preload("res://scripts/atmosphere.gdshader")
static var _noise: ImageTexture


static func _noise_table() -> ImageTexture:
	if _noise == null:
		var rng := RandomNumberGenerator.new()
		rng.seed = 867
		var pixels := PackedByteArray()
		pixels.resize(256 * 256 * 2)
		for i in 256 * 256:
			var value := rng.randi() & 255
			pixels[i * 2] = value
			var previous := ((i - 37) & 255) + (((i >> 8) - 17) & 255) * 256
			pixels[previous * 2 + 1] = value
		_noise = ImageTexture.create_from_image(Image.create_from_data(256, 256, false, Image.FORMAT_RG8, pixels))
	return _noise


static func create_environment() -> Environment:
	var material := ShaderMaterial.new()
	material.shader = ShaderSky
	material.set_shader_parameter("noise_table", _noise_table())
	var sky := Sky.new()
	sky.sky_material = material
	sky.radiance_size = Sky.RADIANCE_SIZE_512
	sky.process_mode = Sky.PROCESS_MODE_QUALITY
	var env := Environment.new()
	env.background_mode = Environment.BG_SKY
	env.sky = sky
	env.ambient_light_source = Environment.AMBIENT_SOURCE_SKY
	env.ambient_light_sky_contribution = 0.75
	env.ambient_light_energy = 0.85
	env.tonemap_mode = Environment.TONE_MAPPER_AGX
	env.ssao_radius = 1.7
	env.ssao_intensity = 2.0
	env.glow_enabled = true
	env.glow_intensity = 0.24
	env.glow_strength = 0.75
	env.glow_hdr_threshold = 1.35
	env.glow_hdr_scale = 1.0
	return env


static func update(env: Environment, sun: DirectionalLight3D, state: Dictionary) -> void:
	sun.light_color = state.sun_color
	sun.light_energy = state.sun_energy
	sun.visible = state.sun_energy > 0.0
	sun.rotation_degrees = Vector3(-state.elevation, state.azimuth, 0.0)
	var material := env.sky.sky_material as ShaderMaterial
	material.set_shader_parameter("sun_direction", sun.basis.z)
	for key in ["sky_top", "sky_horizon", "ground_bottom", "ground_horizon", "sun_color",
			"sky_energy", "sun_energy", "cloud_cover"]:
		material.set_shader_parameter(key, state[key])


static func shadows(sun: DirectionalLight3D, quality: String) -> void:
	sun.shadow_enabled = quality != "off"
	if not sun.shadow_enabled:
		return
	var high := quality == "high"
	sun.shadow_bias = 0.035
	sun.shadow_normal_bias = 0.8
	sun.shadow_blur = 1.25 if high else 1.0
	sun.directional_shadow_mode = DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS if high else DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS
	sun.directional_shadow_split_1 = 0.075 if high else 0.16
	sun.directional_shadow_split_2 = 0.2
	sun.directional_shadow_split_3 = 0.45
	sun.directional_shadow_blend_splits = quality != "low"
	sun.directional_shadow_fade_start = 0.85
	sun.directional_shadow_max_distance = {"low": 85.0, "medium": 135.0, "high": 220.0}[quality]
