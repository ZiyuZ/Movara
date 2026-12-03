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

float fbm(vec2 p) {
	float v = 0.0;
	float amp = 0.55;
	mat2 rot = mat2(vec2(0.80, -0.60), vec2(0.60, 0.80));
	for (int i = 0; i < 3; i++) {
		v += amp * noise(p);
		p = rot * p * 2.13 + vec2(17.3, 9.2);
		amp *= 0.48;
	}
	return v;
}

void fragment() {
	float coverage = fbm(world_xz * 0.38);
	ALBEDO = mix(vec3(0.57, 0.66, 0.74), vec3(0.86, 0.92, 0.97), coverage);
	ROUGHNESS = 0.92;
	ALPHA = smoothstep(0.18, 0.72, coverage + snow_cover - 0.50) * 0.90;
	if (sand_cover > 0.0) {
		// Domain-warped 3-octave world-space fBm for seamless wind-blown sand drifts
		vec2 warp = vec2(fbm(world_xz * 0.09), fbm(world_xz * 0.09 + vec2(31.7, 14.3)));
		float drift = fbm(world_xz * vec2(0.14, 0.24) + warp * 1.4);
		float grain = noise(world_xz * 2.8);
		ALBEDO = mix(vec3(0.56, 0.45, 0.31), vec3(0.71, 0.58, 0.40), drift * 0.7 + grain * 0.3);
		ROUGHNESS = 0.96;
		ALPHA = smoothstep(0.26, 0.78, drift + 0.25 * sand_cover - 0.14) * sand_cover * 0.68;
	}
}
