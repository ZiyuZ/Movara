shader_type spatial;
render_mode blend_mix, depth_draw_never;

uniform float snow_cover : hint_range(0.0, 1.0);
uniform float sand_cover : hint_range(0.0, 1.0) = 0.0;
varying vec2 world_xz;

void vertex() {
	world_xz = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xz;
}

float hash_cell(vec2 cell) {
	return fract(sin(dot(cell, vec2(127.1, 311.7))) * 43758.5453);
}

float noise(vec2 point) {
	vec2 cell = floor(point);
	vec2 weight = smoothstep(vec2(0.0), vec2(1.0), fract(point));
	return mix(mix(hash_cell(cell), hash_cell(cell + vec2(1.0, 0.0)), weight.x),
		mix(hash_cell(cell + vec2(0.0, 1.0)), hash_cell(cell + vec2(1.0)), weight.x), weight.y);
}

void fragment() {
	float coverage = noise(world_xz * 0.52) * 0.72 + noise(world_xz * 3.0) * 0.28;
	ALBEDO = mix(vec3(0.57, 0.66, 0.74), vec3(0.86, 0.92, 0.97), coverage);
	ROUGHNESS = 0.92;
	ALPHA = smoothstep(0.18, 0.65, coverage + snow_cover - 0.52) * 0.92;
	if (sand_cover > 0.0) {
		vec2 drift = world_xz * vec2(0.30, 0.86);
		float deposits = noise(drift) * 0.76 + noise(drift * 5.0) * 0.24;
		ALBEDO = vec3(0.74, 0.60, 0.41) * mix(0.87, 1.11, deposits);
		ROUGHNESS = 0.94;
		ALPHA = smoothstep(0.47, 0.68, deposits + 0.34 * sand_cover - 0.22) * sand_cover * 0.92;
	}
}
