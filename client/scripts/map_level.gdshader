shader_type canvas_item;

// Only road meshes store their elevation in UV.x and set UV.y to 2.
uniform vec4 focus_a;
uniform vec4 focus_b;
varying vec2 world_m;

void vertex() {
	world_m = VERTEX;
}

float fade(vec4 focus, float height) {
	float local = 1.0 - smoothstep(24.0, 65.0, distance(world_m, focus.xy));
	float other_level = smoothstep(1.5, 3.0, abs(height - focus.z));
	return local * other_level * focus.w;
}

void fragment() {
	if (UV.y > 1.5) {
		COLOR.a *= 1.0 - 0.85 * (fade(focus_a, UV.x) + fade(focus_b, UV.x));
	}
}
