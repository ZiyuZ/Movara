extends SubViewportContainer
## Isolated visual projection. No Jolt vehicle, input authority or simulation clock.

const Semantic := preload("res://scripts/semantic_scene.gd")
const Vehicles := preload("res://scripts/vehicle_asset_library.gd")
const Gesture := preload("res://scripts/map_gesture.gd")

var _camera := Camera3D.new()
var _world := SubViewport.new()
var _gesture := Gesture.new()
var _vehicles := {}
var _center := Vector3.ZERO
var _yaw := 0.0
var _pitch := 0.65
var _distance := 50.0


func build(network: Dictionary, config: Dictionary) -> void:
	stretch = true
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	_world.own_world_3d = true
	_world.msaa_3d = Viewport.MSAA_2X
	_world.gui_disable_input = true
	add_child(_world)
	var scene := Semantic.new().generate(network, config)
	Semantic.Details.add_trees(scene, config, {"props": [], "vegetation_instances": 0, "vegetation_batches": 0})
	# Extend the visual background beyond the horizon of the orbit camera.
	var ground: PlaneMesh = scene.get_node("Landscape").mesh
	ground.size += Vector2(6000, 6000)
	_world.add_child(scene)
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-48, -35, 0)
	sun.shadow_enabled = true
	scene.add_child(sun)
	var env := Environment.new()
	env.background_mode = Environment.BG_SKY
	env.sky = Sky.new()
	var sky := ProceduralSkyMaterial.new()
	sky.ground_bottom_color = Color("#81906a")
	sky.ground_horizon_color = Color("#b9c5c7")
	env.sky.sky_material = sky
	_camera.environment = env
	_camera.far = 30000
	scene.add_child(_camera)
	var low := Semantic._world(network.bounds_min)
	var high := Semantic._world(network.bounds_max)
	_center = (low + high) * 0.5
	_distance = clampf(low.distance_to(high) * 0.55, 16, 15000)
	_update_camera()
	visibility_changed.connect(_gesture.reset)


func present(snapshot: Dictionary, bridge: MovaraBridge) -> void:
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


func _update_camera() -> void:
	var offset := Vector3(0, sin(_pitch), cos(_pitch)).rotated(Vector3.UP, _yaw)
	_camera.look_at_from_position(_center + offset * _distance, _center)


func _gui_input(event: InputEvent) -> void:
	match _gesture.feed(event):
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
