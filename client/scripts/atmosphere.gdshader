shader_type sky;

// RGB values in linear light. The light vector points from the observer to the sun.
uniform vec3 sky_top : source_color;
uniform vec3 sky_horizon : source_color;
uniform vec3 ground_horizon : source_color;
uniform vec3 ground_bottom : source_color;
uniform vec3 sun_color : source_color;
uniform vec3 sun_direction;
uniform float sky_energy;
uniform float sun_energy;
uniform float cloud_cover;
uniform sampler2D noise_table : filter_linear, repeat_enable;

// Adjacent z slices share a lattice translated by (37,17). One filtered read
// interpolates x and y for both slices, then we interpolate along z.
float noise3(vec3 p) {
	vec3 cell = floor(p);
	vec3 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	vec2 uv = cell.xy + vec2(37.0, 17.0) * cell.z + f.xy;
	vec2 pair = textureLod(noise_table, (uv + 0.5) / 256.0, 0.0).rg;
	return mix(pair.r, pair.g, f.z);
}

float density(vec3 p) {
	float bulk = 0.55 * noise3(p) + 0.27 * noise3(p * 2.06) + 0.13 * noise3(p * 4.15)
		+ 0.07 * noise3(p * 8.28) + 0.035 * noise3(p * 16.6);
	float edge = 0.18 * pow(abs(p.y - 0.5) * 2.0, 2.0);
	return clamp((bulk + cloud_cover * 0.48 - 0.71 + 0.24 * (noise3(p * 0.31) - 0.5) - edge) * 6.0, 0.0, 1.0);
}

vec3 atmosphere(vec3 ray) {
	if (ray.y < 0.0) {
		vec3 low = mix(sky_horizon, ground_horizon, smoothstep(0.0, 0.06, -ray.y));
		return mix(low, ground_bottom, smoothstep(0.0, 0.6, -ray.y));
	}
	float mu = max(dot(ray, sun_direction), 0.0);
	vec3 direct = sun_color * sun_energy;
	vec3 air = mix(sky_top, sky_horizon, exp(-4.0 * ray.y));
	float disk = 1.0 - smoothstep(0.003, 0.007, length(ray - sun_direction));
	air += direct * (0.14 * pow(mu, 6.0) + 0.28 * pow(mu, 48.0) + 0.72 * pow(mu, 450.0) + 9.0 * disk);
	float fade = smoothstep(0.01, 0.27, ray.y) * smoothstep(0.0, 0.1, cloud_cover);
	if (fade == 0.0) {
		return air;
	}
	// Integrate from the flat cloud base up through sunlit billows.
	vec3 step_dir = ray / ray.y;
	vec3 point = vec3(step_dir.x * 3.2 + 7.2, 0.0, step_dir.z * 3.2 + 3.4);
	vec3 cloud = vec3(0.0);
	float transmission = 1.0;
	for (int i = 0; i < 24; i++) {
		vec3 p = point + step_dir * ((float(i) + 0.5) / 24.0);
		float amount = density(p);
		if (amount > 0.001) {
			float shade = exp(-2.2 * density(p + sun_direction * 0.22) - density(p + sun_direction * 0.44));
			vec3 light = sky_horizon * (0.44 + p.y * 0.7) + direct * (0.08 + 1.15 * shade);
			float opacity = 1.0 - exp(-amount * 0.36 / max(ray.y, 0.32));
			cloud += transmission * opacity * light;
			transmission *= 1.0 - opacity;
			if (transmission < 0.01) {
				break;
			}
		}
	}
	return mix(air, cloud + transmission * air, fade);
}

void sky() {
	if (AT_CUBEMAP_PASS) {
		COLOR = atmosphere(EYEDIR) * sky_energy;
	} else {
		COLOR = textureLod(RADIANCE, EYEDIR, 0.0).rgb;
	}
}
