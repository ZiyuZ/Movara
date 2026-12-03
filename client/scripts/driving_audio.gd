extends AudioStreamPlayer

const MIX_RATE := 22050.0
const STEP := 1.0 / MIX_RATE
const TICK_DURATION := 0.042

var _playback: AudioStreamGeneratorPlayback
var _rng := RandomNumberGenerator.new()
var _frames := PackedVector2Array()
var _engine_phase := 0.0
var _engine_frequency := 48.0
var _speed_target := 0.0
var _running := false
var _engine_gain := 0.0
var _rain_target := 0.0
var _wind_target := 0.0
var _rain_gain := 0.0
var _wind_gain := 0.0
var _wind_noise := 0.0
var _rain_noise := 0.0
var _blink_lit := false
var _tick_elapsed := TICK_DURATION
var _tick_pitch := 1700.0
var _cue_elapsed := 1.0
var _collision_cue := false


func _ready() -> void:
	var generator := AudioStreamGenerator.new()
	generator.mix_rate = MIX_RATE
	generator.buffer_length = 0.085
	stream = generator
	_rng.randomize()
	set_process(false)


func configure(enabled: bool, volume: float) -> void:
	if not enabled or volume <= 0.0:
		stop()
		_playback = null
		set_process(false)
		return
	volume_db = linear_to_db(volume)
	if not playing:
		_tick_elapsed = TICK_DURATION
		_cue_elapsed = 1.0
		play()
		_playback = get_stream_playback() as AudioStreamGeneratorPlayback
		set_process(_playback != null)


func update_driving(speed: float, running: bool, blink_lit: bool, weather: String, intensity: float) -> void:
	_speed_target = clampf(speed, 0.0, 42.0)
	_running = running
	_rain_target = intensity if running and weather == "Rain" else 0.0
	_wind_target = intensity if running and weather == "Sandstorm" else 0.0
	if running and blink_lit != _blink_lit:
		_tick_elapsed = 0.0
		_tick_pitch = 1750.0 if blink_lit else 1350.0
	_blink_lit = blink_lit


func play_cue(collision: bool) -> void:
	_collision_cue = collision
	_cue_elapsed = 0.0


func _process(_delta: float) -> void:
	var count := _playback.get_frames_available()
	_frames.resize(count)
	for index in count:
		var sample := _next_sample()
		_frames[index] = Vector2(sample, sample)
	if count > 0:
		_playback.push_buffer(_frames)


func _next_sample() -> float:
	_engine_frequency = lerpf(_engine_frequency, 46.0 + _speed_target * 2.25, 0.0011)
	_engine_gain = lerpf(_engine_gain, 0.032 if _running else 0.0, 0.0014)
	_engine_phase = fmod(_engine_phase + TAU * _engine_frequency * STEP, TAU)
	var sample := (sin(_engine_phase) + 0.22 * sin(2.0 * _engine_phase)) * _engine_gain

	_rain_gain = lerpf(_rain_gain, _rain_target * 0.078, 0.001)
	_wind_gain = lerpf(_wind_gain, _wind_target * 0.36, 0.001)
	if _rain_gain + _wind_gain > 0.0001:
		var noise := _rng.randf_range(-1.0, 1.0)
		_rain_noise = lerpf(_rain_noise, noise, 0.20)
		_wind_noise = lerpf(_wind_noise, noise, 0.016)
		sample += _rain_gain * (noise - _rain_noise * 0.8) + _wind_gain * _wind_noise

	if _tick_elapsed < TICK_DURATION:
		var tick := _tick_elapsed
		sample += 0.095 * exp(-tick * 150.0) * sin(TAU * _tick_pitch * tick)
		if tick >= 0.012:
			var release := tick - 0.012
			sample += 0.045 * exp(-release * 170.0) * sin(TAU * 760.0 * release)
		_tick_elapsed += STEP

	if _cue_elapsed < 0.26:
		var t := _cue_elapsed
		var pitch := 148.0 if _collision_cue else (520.0 if t < 0.09 else 690.0)
		var beat := t if _collision_cue or t < 0.09 else t - 0.09
		var attack := minf(beat * 200.0, 1.0)
		sample += 0.145 * attack * exp(-beat * 24.0) * sin(TAU * pitch * beat)
		_cue_elapsed += STEP
	return clampf(sample, -0.8, 0.8)
