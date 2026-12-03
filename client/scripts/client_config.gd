extends RefCounted

const DEFAULTS := {
	"window": {"width": 1600, "height": 900, "maximized": false},
	"ui": {"bubble_lifetime_s": 11.0, "bubble_fade_s": 3.0, "language": "en", "show_telemetry": true},
	"cockpit": {"driver_fov_deg": 72.0, "hide_steering_wheel": false, "virtual_side_mirrors": false, "windshield_hud": false},
	"connection": {
		"show_launcher": true, "remote_address": "127.0.0.1:17890",
		"local_map_id": "map.built_in_ring", "traffic_model": "IdmStandard",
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
	var cockpit: Dictionary = merged["cockpit"]
	cockpit["driver_fov_deg"] = clampf(cockpit["driver_fov_deg"], 60.0, 100.0)
	var environment: Dictionary = merged["environment"]
	environment["sun_elevation_deg"] = clampf(environment["sun_elevation_deg"], 5.0, 80.0)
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
