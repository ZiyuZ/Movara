extends RefCounted

const WEATHER_PRESETS: Array[String] = ["Clear", "Fog", "Rain", "Snow", "Sandstorm"]
const SANDSTORM_DEFAULTS := {"fog_visibility_m": 85.0, "precip_intensity": 0.85, "cloud_cover": 0.85}

const TRAFFIC_DEFAULTS := {
	"IdmStandard": [1.4, 2.5, 2.0, 3.0],
	"IdmCautious": [2.0, 3.2, 1.6, 2.6],
	"IdmAggressive": [0.9, 1.8, 2.8, 3.8],
	"Krauss": [1.0, 2.5, 2.4, 4.5],
	"Gipps": [1.0, 2.5, 1.6, 3.2],
}

const COCKPIT_CALIBRATION_LIMITS := {
	"seat_offset_x": Vector2(-0.25, 0.25),
	"seat_offset_y": Vector2(-0.18, 0.18),
	"seat_offset_z": Vector2(-0.20, 0.20),
	"center_mirror_x": Vector2(-0.20, 0.20),
	"center_mirror_y": Vector2(-0.15, 0.15),
	"center_mirror_z": Vector2(-0.20, 0.20),
	"center_mirror_scale": Vector2(0.6, 1.6),
	"virtual_mirror_scale": Vector2(0.6, 1.6),
}

const DEFAULTS := {
	"window": {"width": 1600, "height": 900, "maximized": false},
	"ui": {"bubble_lifetime_s": 11.0, "bubble_fade_s": 3.0, "language": "en", "show_telemetry": true},
	"cockpit": {
		"vertical_fov_deg": 64.0,
		"hide_steering_wheel": false, "virtual_side_mirrors": false, "windshield_hud": false,
		"immersive_driving": true, "show_telemetry": false, "show_key_hints": false, "show_sim_bubbles": false,
		"seat_offset_x": 0.0, "seat_offset_y": 0.0, "seat_offset_z": 0.0,
		"center_mirror_x": 0.0, "center_mirror_y": 0.0, "center_mirror_z": 0.0,
		"center_mirror_scale": 1.0, "virtual_mirror_scale": 1.0,
	},
	"connection": {
		"show_launcher": true, "remote_address": "127.0.0.1:17890",
		"last_map": "", "last_traffic_model": "IdmStandard",
	},
	"traffic": {
		"time_headway_s": 1.4, "min_gap_m": 2.5, "max_accel": 2.0, "comfort_decel": 3.0,
		"heterogeneity": 0.35, "keep_clear": true,
	},
	"environment": {
		"sun_elevation_deg": 56.0, "fog_visibility_m": 2000.0, "precip_intensity": 0.0,
		"cloud_cover": 0.15, "sun_preset": "Noon", "weather_preset": "Clear",
	},
}

var path: String
var values: Dictionary = DEFAULTS.duplicate(true)


func _init(file_path: String = "") -> void:
	path = file_path if not file_path.is_empty() else (
		ProjectSettings.globalize_path("res://..").simplify_path().path_join(".local/config/client.json")
	)


func load_settings() -> Error:
	if not FileAccess.file_exists(path):
		return ERR_FILE_NOT_FOUND
	var file := FileAccess.open(path, FileAccess.READ)
	if file == null:
		return FileAccess.get_open_error()
	var parsed: Variant = JSON.parse_string(file.get_as_text())
	file.close()
	if not parsed is Dictionary:
		return ERR_PARSE_ERROR

	var merged := DEFAULTS.duplicate(true)
	var saved_environment: Variant = parsed.get("environment")
	if saved_environment is Dictionary and saved_environment.get("weather_preset") == "Sandstorm":
		merged["environment"].merge(SANDSTORM_DEFAULTS, true)
	for section in merged:
		var fields: Variant = parsed.get(section)
		if not fields is Dictionary:
			continue
		for key in merged[section]:
			var default: Variant = merged[section][key]
			var value: Variant = fields.get(key, default)
			if default is float or default is int:
				if (value is float or value is int) and is_finite(float(value)):
					merged[section][key] = value
			elif typeof(value) == typeof(default):
				merged[section][key] = value

	var window: Dictionary = merged["window"]
	window["width"] = clampi(int(window["width"]), 1120, 10000)
	window["height"] = clampi(int(window["height"]), 680, 10000)
	var ui: Dictionary = merged["ui"]
	if ui["language"] not in ["en", "zh"]:
		ui["language"] = "en"
	ui["bubble_lifetime_s"] = clampf(ui["bubble_lifetime_s"], 1.0, 300.0)
	ui["bubble_fade_s"] = clampf(ui["bubble_fade_s"], 0.0, ui["bubble_lifetime_s"])
	var connection: Dictionary = merged["connection"]
	var old_connection: Variant = parsed.get("connection")
	if old_connection is Dictionary:
		if not old_connection.has("last_map") and old_connection.get("local_map_id") is String:
			connection["last_map"] = old_connection["local_map_id"]
		if not old_connection.has("last_traffic_model") and old_connection.get("traffic_model") is String:
			connection["last_traffic_model"] = old_connection["traffic_model"]
	if connection["last_traffic_model"] not in ["IdmStandard", "IdmCautious", "IdmAggressive", "Krauss", "Gipps"]:
		connection["last_traffic_model"] = "IdmStandard"
	var cockpit: Dictionary = merged["cockpit"]
	var old_cockpit: Variant = parsed.get("cockpit")
	if old_cockpit is Dictionary and not old_cockpit.has("vertical_fov_deg"):
		var prior: Variant = old_cockpit.get("driver_fov_deg")
		if (prior is int or prior is float) and is_finite(float(prior)):
			cockpit["vertical_fov_deg"] = prior
	cockpit["vertical_fov_deg"] = clampf(cockpit["vertical_fov_deg"], 45.0, 90.0)
	for key in COCKPIT_CALIBRATION_LIMITS:
		var limits: Vector2 = COCKPIT_CALIBRATION_LIMITS[key]
		cockpit[key] = clampf(cockpit[key], limits.x, limits.y)
	var traffic: Dictionary = merged["traffic"]
	if not parsed.has("traffic"):
		var prior_values: Array = TRAFFIC_DEFAULTS[connection["last_traffic_model"]]
		traffic["time_headway_s"] = prior_values[0]
		traffic["min_gap_m"] = prior_values[1]
		traffic["max_accel"] = prior_values[2]
		traffic["comfort_decel"] = prior_values[3]
	traffic["time_headway_s"] = clampf(traffic["time_headway_s"], 0.4, 4.0)
	traffic["min_gap_m"] = clampf(traffic["min_gap_m"], 0.8, 8.0)
	traffic["max_accel"] = clampf(traffic["max_accel"], 0.5, 6.0)
	traffic["comfort_decel"] = clampf(traffic["comfort_decel"], 1.0, 8.0)
	traffic["heterogeneity"] = clampf(traffic["heterogeneity"], 0.0, 1.0)
	var environment: Dictionary = merged["environment"]
	if environment["weather_preset"] not in WEATHER_PRESETS:
		environment["weather_preset"] = "Clear"
	environment["sun_elevation_deg"] = clampf(environment["sun_elevation_deg"], -15.0, 80.0)
	environment["fog_visibility_m"] = clampf(environment["fog_visibility_m"], 30.0, 2000.0)
	environment["precip_intensity"] = clampf(environment["precip_intensity"], 0.0, 1.0)
	environment["cloud_cover"] = clampf(environment["cloud_cover"], 0.0, 1.0)
	values = merged
	return OK


func save_settings() -> Error:
	var error := DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	if error != OK:
		return error
	var temporary_path := path + ".tmp"
	var file := FileAccess.open(temporary_path, FileAccess.WRITE)
	if file == null:
		return FileAccess.get_open_error()
	var written := file.store_string(JSON.stringify(values, "\t") + "\n")
	file.close()
	if not written:
		return ERR_FILE_CANT_WRITE
	return DirAccess.rename_absolute(temporary_path, path)
