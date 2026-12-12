extends SubViewportContainer
## Isolated visual projection. No Jolt vehicle, input authority or simulation clock.

const Atmosphere := preload("res://scripts/atmosphere.gd")
const Semantic := preload("res://scripts/semantic_scene.gd")
const SignalState := preload("res://scripts/signal_state.gd")
const SpatialFrame := preload("res://scripts/spatial_frame.gd")
const Vehicles := preload("res://scripts/vehicle_asset_library.gd")
const Gesture := preload("res://scripts/map_gesture.gd")

const LIGHTING := [
	{
		"sky_top": Color("#1264b8"), "sky_horizon": Color("#c8deef"),
		"sun_color": Color("#fff0dc"), "sun_energy": 1.65,
		"cloud_cover": 0.2, "elevation": 32.0, "azimuth": 131.0,
	},
	{
		"sky_top": Color("#405886"), "sky_horizon": Color("#ffb27a"),
		"sun_color": Color("#ffb56f"), "sun_energy": 1.25,
		"cloud_cover": 0.22, "elevation": 12.0, "azimuth": 118.0,
	},
	{
		"sky_top": Color("#8095aa"), "sky_horizon": Color("#cbdae5"),
		"sun_color": Color("#d4e2f5"), "sun_energy": 0.35,
		"cloud_cover": 0.87, "elevation": 40.0, "azimuth": 131.0,
	},
]

var _sun := DirectionalLight3D.new()
var _camera := Camera3D.new()
var _world := SubViewport.new()
var _gesture := Gesture.new()
var _vehicles := {}
var _signals := SignalState.new()
var _bulbs: Array[Dictionary] = []
var _network: Dictionary
var _lanes: SignalState.SignalLanes
var _center := Vector3.ZERO
var _yaw := 0.0
var _pitch := 0.65
var _distance := 50.0
var _street := false


func build(network: Dictionary, config: Dictionary, models: Node3D = null) -> void:
	stretch = true
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	_world.own_world_3d = true
	_world.msaa_3d = Viewport.MSAA_4X
	_world.screen_space_aa = Viewport.SCREEN_SPACE_AA_FXAA
	_world.gui_disable_input = true
	add_child(_world)
	var scene := Semantic.new().generate(network, config, 6120.0)
	_network = network
	for lens: MeshInstance3D in scene.find_children("*", "MeshInstance3D", true, false):
		if Semantic.Asset.role(lens) != Semantic.Role.SIGNAL:
			continue
		var bulb := Semantic.Asset.signal_data(lens).duplicate()
		bulb.position = SpatialFrame.map_transform(lens).origin
		bulb.junction_id = -1
		bulb.on = lens
		var material := SignalState.material_for(bulb.color)
		material.emission_energy_multiplier = 2.6
		lens.material_override = material
		_bulbs.append(bulb)
	if models:
		scene.add_child(models)
	Semantic.Details.add_trees(scene, config, {"props": [], "vegetation_instances": 0, "vegetation_batches": 0})
	_world.add_child(scene)
	Atmosphere.shadows(_sun, "high")
	scene.add_child(_sun)
	_camera.environment = Atmosphere.create_environment()
	_camera.environment.ssao_enabled = true
	set_lighting(0)
	_camera.far = 30000
	scene.add_child(_camera)
	var low := Semantic._world(network.bounds_min)
	var high := Semantic._world(network.bounds_max)
	_center = (low + high) * 0.5
	_distance = clampf(low.distance_to(high) * 0.55, 16, 15000)
	_update_camera()
	visibility_changed.connect(_gesture.reset)


func set_lighting(index: int) -> void:
	var state: Dictionary = LIGHTING[index].merged({
		"ground_bottom": Color("#81906a"), "ground_horizon": Color("#b9c5c7"), "sky_energy": 1.0,
	})
	_sun.shadow_opacity = 0.35 if index == 2 else 1.0
	Atmosphere.update(_camera.environment, _sun, state)


func present(snapshot: Dictionary, bridge: MovaraBridge) -> void:
	if not _bulbs.is_empty():
		if _lanes == null:
			_lanes = SignalState.SignalLanes.new()
			_lanes.load_network(bridge, _network)
		if _signals.sync(bridge, snapshot, _bulbs, _lanes):
			for bulb in _bulbs:
				bulb.on.visible = bulb.color == _signals.target(bulb)
	var current := {}
	for entity in snapshot.entities:
		if not entity.footprint.has("Rectangle"):
			continue
		var id := int(entity.id)
		var node: Node3D = _vehicles.get(id)
		if node == null:
			node = Node3D.new()
			var material := StandardMaterial3D.new()
			material.albedo_color = Tactical2DView.EGO_COLOR if entity.kind == "EgoVehicle" else Tactical2DView.NPC_COLOR
			var shape: Dictionary = entity.footprint.Rectangle
			Vehicles.add_simple_body(node, shape.length, shape.width, material)
			_world.add_child(node)
		var p: Dictionary = entity.pose.position
		node.position = bridge.core_pos_to_godot(p.x, p.y, p.z)
		node.quaternion = bridge.core_quat_to_godot(entity.pose.yaw, 0, 0)
		current[id] = node
	for id in _vehicles:
		if not current.has(id):
			_vehicles[id].queue_free()
	_vehicles = current


func street_view(network: Dictionary) -> void:
	# The polyline is already ordered in the travel direction.
	var lane: Dictionary = network.driving_lanes[network.entry_lanes[0]]
	for index in network.entry_lanes:
		var candidate: Dictionary = network.driving_lanes[index]
		if candidate.key.road_id == lane.key.road_id and candidate.road_s_direction > 0:
			lane = candidate
			break
	var start := Semantic._world(lane.polyline[0])
	var direction := (Semantic._world(lane.polyline[1]) - start).normalized()
	var eye := start + direction + Vector3.UP * 1.7
	_camera.look_at_from_position(eye, eye + direction + Vector3.UP * 0.08)
	_street = true
	_gesture.reset()


func orbit_view() -> void:
	_street = false
	_gesture.reset()
	_update_camera()


func _street_input(action: int) -> void:
	match action:
		Gesture.Action.ZOOM:
			var forward := -_camera.basis.z
			_camera.position += Vector3(forward.x, 0, forward.z).normalized() * _gesture.zoom_steps * 2.0
		Gesture.Action.ROTATE:
			_camera.rotation.y -= _gesture.motion.x * 0.005
			_camera.rotation.x = clampf(_camera.rotation.x - _gesture.motion.y * 0.005, -1.5, 1.5)
		_:
			return
	accept_event()


func _update_camera() -> void:
	var offset := Vector3(0, sin(_pitch), cos(_pitch)).rotated(Vector3.UP, _yaw)
	_camera.look_at_from_position(_center + offset * _distance, _center)


func _gui_input(event: InputEvent) -> void:
	var action := _gesture.feed(event)
	if _street:
		_street_input(action)
		return
	match action:
		Gesture.Action.ZOOM:
			_distance = clampf(_distance * pow(0.85, _gesture.zoom_steps), 3, 15000)
		Gesture.Action.ROTATE:
			_yaw -= _gesture.motion.x * 0.006
			_pitch = clampf(_pitch + _gesture.motion.y * 0.006, 0.12, 1.55)
		Gesture.Action.BEGIN_PAN, Gesture.Action.PAN:
			var delta := Vector3(_gesture.motion.x, 0, _gesture.motion.y / sin(_pitch))
			_center -= delta.rotated(Vector3.UP, _yaw) * _distance * 2 * tan(deg_to_rad(_camera.fov * 0.5)) / size.y
		_:
			return
	_update_camera()
	accept_event()
