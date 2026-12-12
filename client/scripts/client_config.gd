extends RefCounted

const Profiles := preload("res://scripts/vehicle_profiles.gd")

const WEATHER_PRESETS: Array[String] = ["Clear", "Fog", "Rain", "Snow", "Sandstorm"]
const LIGHT_BRIGHTNESS_KEYS := ["streetlight_brightness", "npc_headlight_brightness"]
const HEADLIGHT_MODES: Array[String] = ["Auto", "Off", "Low Beam", "High Beam"]
const QUALITY_PRESETS: Array[String] = ["low", "medium", "high", "ultra"]
const SHADOW_QUALITIES: Array[String] = ["off", "low", "medium", "high"]
const SIGNAL_ARROW_STYLES: Array[String] = ["auto", "left_and_circle", "left_and_straight"]
const QUALITY_DEFAULT_SHADOWS := {
	"low": "low",
	"medium": "medium",
	"high": "high",
	"ultra": "high",
}
const SANDSTORM_DEFAULTS := {"fog_visibility_m": 85.0, "precip_intensity": 0.85, "cloud_cover": 0.85}

const PEDESTRIAN_MODELS := {
	"MovaraNative": ["Movara Native", "Movara 原生"],
	"CollisionFreeSpeed": ["Collision-free speed", "净距限速"],
	"SocialForce": ["Social force", "社会力"],
}

const TRAFFIC_DEFAULTS := {
	"IdmStandard": [1.4, 2.5, 2.0, 3.0],
	"IdmCautious": [2.0, 3.2, 1.6, 2.6],
	"IdmAggressive": [0.9, 1.8, 2.8, 3.8],
	"Krauss": [1.0, 2.5, 2.4, 4.5],
	"Gipps": [1.0, 2.5, 1.6, 3.2],
	"CarlaTm": [0.85, 2.0, 2.7, 3.8],
	"MovaraNative": [1.5, 2.0, 1.8, 2.8],
}

const NATIVE_PARAMETERS := {
	"perception": {
		"range_m": ["Detection Range (m)", "探测距离（米）", 1.0, 500.0, 1.0],
		"fov_deg": ["Horizontal FOV", "水平视场角", 1.0, 360.0, 1.0],
		"sample_period_s": ["Sample Period (s)", "观测周期（秒）", 0.0, 2.0, 0.01],
		"reaction_delay_s": ["Reaction Delay (s)", "反应延迟（秒）", 0.0, 5.0, 0.01],
	},
	"braking": {
		"mass_kg": ["Total Mass (kg)", "总质量（千克）", 500.0, 10000.0, 10.0],
		"max_brake_force_n": ["Max Brake Force (N)", "最大制动力（牛）", 1000.0, 100000.0, 100.0],
		"tire_mu_dry": ["Dry Friction μ", "干地附着系数 μ", 0.05, 2.0, 0.01],
		"brake_response_time_s": ["Brake Response (s)", "制动响应（秒）", 0.0, 2.0, 0.01],
		"emergency_decel": ["Emergency Limit (m/s²)", "急刹请求上限 (m/s²)", 0.1, 20.0, 0.1],
	},
}

const COCKPIT_CALIBRATION_LIMITS := {
	"seat_offset_x": Vector2(-0.25, 0.25),
	"seat_offset_y": Vector2(-0.18, 0.18),
	"seat_offset_z": Vector2(-0.20, 0.20),
	"center_mirror_x": Vector2(-0.20, 0.20),
	"center_mirror_y": Vector2(-0.15, 0.15),
	"center_mirror_z": Vector2(-0.20, 0.20),
	"center_mirror_scale": Vector2(0.6, 1.6),
}

const MIRROR_PROPERTIES := {
	"yaw_deg": ["Yaw", "偏航角", 0.0, -25.0, 25.0, 1.0, "°"],
	"pitch_deg": ["Pitch", "俯仰角", 0.0, -20.0, 20.0, 1.0, "°"],
	"fov_deg": ["FOV", "视野", 58.0, 35.0, 85.0, 1.0, "°"],
	"roll_deg": ["Roll", "滚转角", 0.0, -20.0, 20.0, 0.5, "°"],
	"flip_h": ["Horizontal Mirror", "水平镜像", true],
}
const CENTER_MIRROR_PROPERTIES := {
	"center_mirror_x": ["Forward X", "前后 X", 0.0, -0.20, 0.20, 0.01, "m"],
	"center_mirror_y": ["Height Y", "高度 Y", 0.0, -0.15, 0.15, 0.01, "m"],
	"center_mirror_z": ["Lateral Z", "横向 Z", 0.0, -0.20, 0.20, 0.01, "m"],
	"center_mirror_scale": ["Scale", "缩放", 1.0, 0.6, 1.6, 0.05, "×"],
}
const CLUSTER_PROPERTIES := {
	"show_speed": ["Speed", "车速", true],
	"show_gear": ["Gear", "挡位", true],
	"show_turn_signals": ["Turn Signals", "转向灯", true],
	"show_lights": ["Headlights", "车灯", true],
	"brightness": ["Brightness", "亮度", 1.0, 0.35, 1.0, 0.05, "%"],
}
const CLUSTER_CALIBRATION_PROPERTIES := {
	"offset_x": ["Forward X", "前后 X", 0.0, -0.12, 0.12, 0.001, "m"],
	"offset_y": ["Height Y", "高度 Y", 0.0, -0.12, 0.12, 0.001, "m"],
	"offset_z": ["Lateral Z", "横向 Z", 0.0, -0.15, 0.15, 0.001, "m"],
	"tilt_deg": ["Tilt", "倾角", 0.0, -35.0, 35.0, 0.5, "°"],
	"width_scale": ["Width Scale", "宽度缩放", 1.0, 0.65, 1.4, 0.025, "×"],
	"height_scale": ["Height Scale", "高度缩放", 1.0, 0.65, 1.4, 0.025, "×"],
}
const CAMERA_PROPERTIES := {
	"seat_offset_x": ["Forward X", "前后 X", 0.0, -0.25, 0.25, 0.01, "m"],
	"seat_offset_y": ["Height Y", "高度 Y", 0.0, -0.18, 0.18, 0.01, "m"],
	"seat_offset_z": ["Lateral Z", "横向 Z", 0.0, -0.20, 0.20, 0.01, "m"],
	"vertical_fov_deg": ["Vertical FOV", "竖直视野", 64.0, 45.0, 90.0, 1.0, "°"],
}
const LAYOUT_SPECS := {
	"mirror_left": ["Left Mirror", "左后视镜", Vector4(0, 1, 18, -18), Vector2(244, 114), Vector2(112, 55), Vector2(620, 330), MIRROR_PROPERTIES],
	"mirror_right": ["Right Mirror", "右后视镜", Vector4(1, 1, -18, -18), Vector2(244, 114), Vector2(112, 55), Vector2(620, 330), MIRROR_PROPERTIES],
	"mirror_center": ["Center Mirror", "中后视镜", Vector4(0.5, 0, 0, 18), Vector2(276, 86), Vector2(112, 48), Vector2(620, 330), MIRROR_PROPERTIES],
	"windshield_hud": ["Windshield HUD", "前挡抬头显示", Vector4(0.5, 0.55, 0, 0), Vector2(208, 54), Vector2(120, 38), Vector2(524, 190), {
		"opacity": ["Opacity", "透明度", 1.0, 0.3, 1.0, 0.01, "%"],
		"scale": ["Scale", "缩放", 1.0, 0.7, 1.5, 0.05, "×"],
		"show_speed": ["Speed", "车速", true], "show_gear": ["Gear", "档位", true], "show_turn_signals": ["Turn Signals", "转向灯", true],
	}],
	"telemetry": ["Status Overlay", "状态浮层", Vector4(1, 0, -18, 18), Vector2(380, 34), Vector2(145, 28), Vector2(920, 160), {
		"opacity": ["Opacity", "透明度", 1.0, 0.3, 1.0, 0.01, "%"],
		"detailed": ["Detailed", "详细模式", false],
	}],
	"event_feed": ["Event Feed", "事件气泡", Vector4(0, 1, 14, -14), Vector2(366, 226), Vector2(190, 90), Vector2(660, 410), {
		"lifetime_s": ["Lifetime", "停留时长", 11.0, 3.0, 30.0, 0.5, "s"],
		"fade_s": ["Fade", "淡出时长", 3.0, 0.5, 8.0, 0.5, "s"],
		"max_items": ["Visible Bubbles", "可见条数", 5.0, 1.0, 8.0, 1.0, ""],
	}],
	"key_hints": ["Key Hints", "操作提示", Vector4(1, 1, -14, -12), Vector2(680, 29), Vector2(160, 27), Vector2(1280, 140), {}],
}

const SIGNAL_STRATEGIES := {
	"FixedTime": ["Fixed Time", "固定配时"],
	"Actuated": ["Actuated", "感应控制"],
	"GreenWave": ["Green Wave", "干道绿波"],
	"MaxPressure": ["Max Pressure", "最大压力"],
}
const SIGNAL_PARAMETERS := {
	"min_green_s": ["Min Green (s)", "最短绿灯（秒）", 4.0, 90.0, 0.1],
	"max_green_s": ["Max Green (s)", "最长绿灯（秒）", 4.0, 90.0, 0.1],
	"yellow_s": ["Yellow (s)", "黄灯（秒）", 1.0, 8.0, 0.1],
	"all_red_s": ["All-Red (s)", "全红（秒）", 0.0, 5.0, 0.1],
	"gap_out_s": ["Gap-Out (s)", "感应间隙（秒）", 0.1, 90.0, 0.1],
	"progression_speed_mps": ["Wave Speed (m/s)", "绿波车速（米/秒）", 1.0, 90.0, 0.01],
}

const DEFAULT_REMOTE_ADDRESS := "127.0.0.1:17890"

const DEFAULTS := {
	"window": {"width": 1600, "height": 900, "maximized": false},
	"ui": {"language": "en", "theme": "light", "show_telemetry": true, "show_key_hints": false,
		"auto_hide_titlebar": false, "auto_hide_titlebar_in_3d": false, "flat_2d_only": false, "scene_details": true, "lane_guides": false},
	"audio": {"enabled": true, "master_volume": 0.6},
	"cockpit": {
		"ego_model": "lexus_rx450h",
		"cluster": {"show_speed": true, "show_gear": true, "show_turn_signals": true, "show_lights": true, "brightness": 1.0},
		"vertical_fov_deg": 64.0,
		"headlight_mode": "Auto",
		"hide_steering_wheel": false, "virtual_side_mirrors": false, "windshield_hud": false,
		"immersive_driving": true, "show_telemetry": false, "show_key_hints": false, "show_sim_bubbles": false,
	},
	"cockpit_overrides": {},
	"connection": {
		"show_launcher": true, "remote_address": DEFAULT_REMOTE_ADDRESS,
		"startup_view": "map", "start_paused": false,
		"last_map": "", "last_traffic_model": "IdmStandard", "pedestrian_model": "MovaraNative",
		"launch_durations": {},
	},
	"traffic": {
		"time_headway_s": 1.4, "min_gap_m": 2.5, "max_accel": 2.0, "comfort_decel": 3.0,
		"heterogeneity": 0.35, "keep_clear": true, "target_vehicle_count": 24,
		"dawdle": 0.15, "leader_decel_est": 3.5, "speed_diff_pct": 0.0,
		"ignore_lights_ratio": 0.0, "lane_change_aggression": 1.4,
	},
	"perception": {
		"range_m": 120.0, "fov_deg": 360.0, "sample_period_s": 0.0, "reaction_delay_s": 0.0,
	},
	"braking": {
		"mass_kg": 1450.0, "max_brake_force_n": 12000.0, "tire_mu_dry": 1.0,
		"brake_response_time_s": 0.16, "emergency_decel": 9.0,
	},
	"signal_controller": {
		"strategy": "FixedTime", "min_green_s": 4.0, "max_green_s": 30.0,
		"yellow_s": 3.0, "all_red_s": 1.0, "gap_out_s": 2.0, "progression_speed_mps": 13.89,
	},
	"environment": {
		"streetlight_brightness": 1.0, "npc_headlight_brightness": 1.0,
		"sun_elevation_deg": 56.0, "fog_visibility_m": 2000.0, "precip_intensity": 0.0,
		"cloud_cover": 0.15, "sun_preset": "Noon", "weather_preset": "Clear",
	},
	"graphics": {
		"quality_preset": "medium",
		"shadow_quality": "medium",
		"signal_arrow_style": "auto",
	},
}

var path: String
var values: Dictionary = DEFAULTS.duplicate(true)



func _init(file_path: String = "") -> void:
	path = file_path if not file_path.is_empty() else (
		ProjectSettings.globalize_path("res://..").simplify_path().path_join(".local/config/client.json")
	)
	values["layout"] = _read_layout({})


static func layout_defaults(id: String) -> Dictionary:
	var spec: Array = LAYOUT_SPECS[id]
	var placement: Vector4 = spec[2]
	var dimensions: Vector2 = spec[3]
	var result := {"anchor_x": placement.x, "anchor_y": placement.y, "offset_x": placement.z, "offset_y": placement.w,
		"width": dimensions.x, "height": dimensions.y, "auto_dock": true}
	for key in spec[6]:
		result[key] = spec[6][key][2]
	if id == "mirror_center":
		result["fov_deg"] = 52.0
	if id == "windshield_hud":
		result["style"] = "minimal"
	if id in ["event_feed", "key_hints"]:
		result["dock_direction"] = "above"
	return result


static func _finite_number(value: Variant, fallback: float) -> float:
	return float(value) if (value is float or value is int) and is_finite(float(value)) else fallback


func _read_layout(parsed: Dictionary) -> Dictionary:
	var saved: Dictionary = parsed["layout"] if parsed.get("layout") is Dictionary else {}
	var old_ui: Dictionary = parsed["ui"] if parsed.get("ui") is Dictionary else {}
	var old_cockpit: Dictionary = parsed["cockpit"] if parsed.get("cockpit") is Dictionary else {}
	var result := {}
	for id in LAYOUT_SPECS:
		var values_for_id := layout_defaults(id)
		var fields: Variant = saved.get(id)
		var spec: Array = LAYOUT_SPECS[id]
		if fields is Dictionary:
			for key in values_for_id:
				var value: Variant = fields.get(key)
				var fallback: Variant = values_for_id[key]
				if fallback is float:
					values_for_id[key] = _finite_number(value, fallback)
				elif typeof(value) == typeof(fallback):
					values_for_id[key] = value
			if not fields.has("auto_dock"):
				values_for_id["auto_dock"] = not bool(fields.get("custom_position", fields.has("offset_x") or fields.has("offset_y")))
		elif id.begins_with("mirror_"):
			var previous_scale := clampf(_finite_number(old_cockpit.get("virtual_mirror_scale"), 1.0), 0.6, 1.6)
			values_for_id["width"] *= previous_scale
			values_for_id["height"] *= previous_scale
		elif id == "event_feed":
			values_for_id["lifetime_s"] = _finite_number(old_ui.get("bubble_lifetime_s"), 11.0)
			values_for_id["fade_s"] = _finite_number(old_ui.get("bubble_fade_s"), 3.0)
		for axis in ["x", "y"]:
			values_for_id["anchor_" + axis] = clampf(values_for_id["anchor_" + axis], 0.0, 1.0)
			values_for_id["offset_" + axis] = clampf(values_for_id["offset_" + axis], -10000.0, 10000.0)
		values_for_id["width"] = clampf(values_for_id["width"], spec[4].x, spec[5].x)
		values_for_id["height"] = clampf(values_for_id["height"], spec[4].y, spec[5].y)
		for key in spec[6]:
			var property: Array = spec[6][key]
			if property.size() > 3:
				values_for_id[key] = clampf(values_for_id[key], property[3], property[4])
		if values_for_id.has("dock_direction") and values_for_id["dock_direction"] not in ["above", "beside"]:
			values_for_id["dock_direction"] = "above"
		result[id] = values_for_id
	return result


func native_config() -> Dictionary:
	var perception: Dictionary = values["perception"].duplicate()
	perception["fov_rad"] = deg_to_rad(float(perception["fov_deg"]))
	perception.erase("fov_deg")
	return {"perception": perception, "braking": values["braking"]}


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
	if ui["theme"] not in ["light", "dark"]:
		ui["theme"] = "light"
	var audio: Dictionary = merged["audio"]
	audio["master_volume"] = clampf(audio["master_volume"], 0.0, 1.0)
	var connection: Dictionary = merged["connection"]
	if String(connection["remote_address"]).is_empty() or String(connection["remote_address"]).get_slice(":", 0) == "127.0.0.0":
		connection["remote_address"] = DEFAULT_REMOTE_ADDRESS
	var old_connection: Variant = parsed.get("connection")
	if old_connection is Dictionary:
		if not old_connection.has("last_map") and old_connection.get("local_map_id") is String:
			connection["last_map"] = old_connection["local_map_id"]
		if not old_connection.has("last_traffic_model") and old_connection.get("traffic_model") is String:
			connection["last_traffic_model"] = old_connection["traffic_model"]
		var sv := String(old_connection.get("startup_view", connection["startup_view"])).to_lower()
		if sv == "2d":
			connection["startup_view"] = "map"
		elif sv == "3d":
			connection["startup_view"] = "driving"
		elif sv in ["map", "driving", "flat_2d"]:
			connection["startup_view"] = sv
		else:
			connection["startup_view"] = "map"
	if connection["startup_view"] not in ["map", "driving", "flat_2d"]:
		connection["startup_view"] = "map"
	if connection["pedestrian_model"] not in PEDESTRIAN_MODELS:
		connection["pedestrian_model"] = "MovaraNative"
	if connection["last_traffic_model"] not in TRAFFIC_DEFAULTS:
		connection["last_traffic_model"] = "IdmStandard"
	var cockpit: Dictionary = merged["cockpit"]
	if cockpit["headlight_mode"] not in HEADLIGHT_MODES:
		cockpit["headlight_mode"] = "Auto"
	var old_cockpit: Variant = parsed.get("cockpit")
	if old_cockpit is Dictionary and not old_cockpit.has("vertical_fov_deg"):
		var prior: Variant = old_cockpit.get("driver_fov_deg")
		if (prior is int or prior is float) and is_finite(float(prior)):
			cockpit["vertical_fov_deg"] = prior
	cockpit["vertical_fov_deg"] = clampf(cockpit["vertical_fov_deg"], 45.0, 90.0)
	merged["cockpit_overrides"] = _read_cockpit_overrides(parsed, cockpit["ego_model"])
	var saved_cluster: Dictionary = cockpit["cluster"]
	var cluster: Dictionary = DEFAULTS["cockpit"]["cluster"].duplicate()
	for key in CLUSTER_PROPERTIES:
		var value: Variant = saved_cluster.get(key)
		if cluster[key] is bool and value is bool:
			cluster[key] = value
		elif key == "brightness":
			cluster[key] = clampf(_finite_number(value, 1.0), 0.35, 1.0)
	cockpit["cluster"] = cluster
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
	traffic["target_vehicle_count"] = clampi(roundi(float(traffic["target_vehicle_count"]) / 2.0) * 2, 8, 80)
	traffic["dawdle"] = clampf(traffic["dawdle"], 0.0, 1.0)
	traffic["leader_decel_est"] = clampf(traffic["leader_decel_est"], 1.0, 8.0)
	traffic["speed_diff_pct"] = clampf(traffic["speed_diff_pct"], -0.30, 0.40)
	traffic["ignore_lights_ratio"] = clampf(traffic["ignore_lights_ratio"], 0.0, 1.0)
	traffic["lane_change_aggression"] = clampf(traffic["lane_change_aggression"], 0.2, 2.5)
	for section in NATIVE_PARAMETERS:
		for key in NATIVE_PARAMETERS[section]:
			var spec: Array = NATIVE_PARAMETERS[section][key]
			merged[section][key] = clampf(merged[section][key], spec[2], spec[3])
	var controller: Dictionary = merged["signal_controller"]
	if not SIGNAL_STRATEGIES.has(controller["strategy"]):
		controller["strategy"] = "FixedTime"
	for key in SIGNAL_PARAMETERS:
		var spec: Array = SIGNAL_PARAMETERS[key]
		controller[key] = clampf(controller[key], spec[2], spec[3])
	controller["max_green_s"] = maxf(controller["max_green_s"], controller["min_green_s"])
	controller["gap_out_s"] = minf(controller["gap_out_s"], controller["max_green_s"])
	var environment: Dictionary = merged["environment"]
	if environment["weather_preset"] not in WEATHER_PRESETS:
		environment["weather_preset"] = "Clear"
	for key in LIGHT_BRIGHTNESS_KEYS:
		environment[key] = clampf(_finite_number(environment[key], 1.0), 0.0, 2.0)
	environment["sun_elevation_deg"] = clampf(environment["sun_elevation_deg"], -15.0, 80.0)
	environment["fog_visibility_m"] = clampf(environment["fog_visibility_m"], 30.0, 2000.0)
	environment["precip_intensity"] = clampf(environment["precip_intensity"], 0.0, 1.0)
	environment["cloud_cover"] = clampf(environment["cloud_cover"], 0.0, 1.0)
	var graphics: Dictionary = merged["graphics"]
	if graphics["quality_preset"] not in QUALITY_PRESETS:
		graphics["quality_preset"] = "medium"
	if graphics["shadow_quality"] not in SHADOW_QUALITIES:
		graphics["shadow_quality"] = "medium"
	merged["layout"] = _read_layout(parsed)
	values = merged
	return OK


func _read_cockpit_overrides(parsed: Dictionary, selected_model: String) -> Dictionary:
	var result := {}
	var saved: Variant = parsed.get("cockpit_overrides", {})
	if saved is Dictionary:
		for model_id: String in saved:
			if saved[model_id] is Dictionary:
				result[model_id] = _clean_model_calibration(saved[model_id])
	if not result.has(selected_model) and parsed.get("cockpit") is Dictionary:
		var legacy: Dictionary = parsed["cockpit"]
		for key in COCKPIT_CALIBRATION_LIMITS:
			if legacy.has(key):
				result[selected_model] = _clean_model_calibration(legacy)
				break
	return result


func _clean_model_calibration(saved: Dictionary) -> Dictionary:
	var calibration := _model_calibration_defaults()
	for key in COCKPIT_CALIBRATION_LIMITS:
		var limits: Vector2 = COCKPIT_CALIBRATION_LIMITS[key]
		calibration[key] = clampf(_finite_number(saved.get(key), calibration[key]), limits.x, limits.y)
	var cluster: Dictionary = calibration["cluster"]
	var old_cluster: Variant = saved.get("cluster")
	if old_cluster is Dictionary:
		for key in CLUSTER_CALIBRATION_PROPERTIES:
			var spec: Array = CLUSTER_CALIBRATION_PROPERTIES[key]
			var value: Variant = old_cluster.get(key)
			if value == null and key in ["width_scale", "height_scale"]:
				value = old_cluster.get("scale")
			cluster[key] = clampf(_finite_number(value, spec[2]), spec[3], spec[4])
		if old_cluster.get("style") in Profiles.CLUSTER_STYLES:
			cluster["style"] = old_cluster["style"]
	return calibration


func model_calibration(model_id: String, default_style: String) -> Dictionary:
	var overrides: Dictionary = values["cockpit_overrides"]
	if not overrides.has(model_id):
		overrides[model_id] = _model_calibration_defaults()
	var calibration: Dictionary = overrides[model_id]
	if not calibration["cluster"].has("style"):
		calibration["cluster"]["style"] = default_style
	return calibration


func reset_model_calibration(model_id: String) -> void:
	values["cockpit_overrides"].erase(model_id)


func _model_calibration_defaults() -> Dictionary:
	var calibration := {"cluster": {}}
	for key in COCKPIT_CALIBRATION_LIMITS:
		calibration[key] = 1.0 if key == "center_mirror_scale" else 0.0
	for key in CLUSTER_CALIBRATION_PROPERTIES:
		calibration["cluster"][key] = CLUSTER_CALIBRATION_PROPERTIES[key][2]
	return calibration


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
	var err := DirAccess.rename_absolute(temporary_path, path)
	return sync_boot_window_override() if err == OK else err


func sync_boot_window_override() -> Error:
	if DisplayServer.get_name() == "headless":
		return OK
	var win: Dictionary = values["window"]
	var mode := DisplayServer.WINDOW_MODE_MAXIMIZED if win["maximized"] else DisplayServer.WINDOW_MODE_WINDOWED
	var content := "[display]\n\nwindow/size/viewport_width=%d\nwindow/size/viewport_height=%d\nwindow/size/mode=%d\n" % [win["width"], win["height"], mode]
	var target := ProjectSettings.globalize_path("user://override.cfg")
	if FileAccess.file_exists(target) and FileAccess.get_file_as_string(target) == content:
		return OK
	var temporary := target + ".tmp"
	var file := FileAccess.open(temporary, FileAccess.WRITE)
	if file == null:
		return FileAccess.get_open_error()
	var written := file.store_string(content)
	file.close()
	if not written:
		return ERR_FILE_CANT_WRITE
	return DirAccess.rename_absolute(temporary, target)
