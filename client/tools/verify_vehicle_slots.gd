extends SceneTree
## Selectors are consumed before duplicating the prototype.

const Profiles := preload("res://scripts/vehicle_profiles.gd")
const Rig := preload("res://scripts/vehicle_light_rig.gd")
const Library := preload("res://scripts/vehicle_asset_library.gd")


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var source := Node3D.new()
	var mesh := MeshInstance3D.new()
	mesh.name = "SteeringWheel"
	mesh.mesh = BoxMesh.new()
	var mat := StandardMaterial3D.new()
	mat.resource_name = "Body"
	mesh.mesh.material = mat
	source.add_child(mesh)
	var profile := Profiles.resolve({
		"cockpit": {"wheel_parts": ["SteeringWheel"], "glass": ["*|Body"]},
		"lights": {"brake": {"surfaces": ["SteeringWheel|Body"]}},
	}, mesh.get_aabb())
	Profiles.bind_prototype(source, profile)
	mesh.name = "Unrelated"
	mat.resource_name = "Glass"
	var instance := source.duplicate() as Node3D
	source.free()
	var part := instance.get_child(0) as MeshInstance3D
	var rig := Rig.new()
	rig.mount(instance, profile)
	var paint: Array[StandardMaterial3D] = []
	Library.new()._bind_instance_paint(instance, paint)
	var ok: bool = part.has_meta(&"steering_part") and part.get_meta(&"vehicle_slots", {}).get(0, {}).has("glass") \
		and rig._materials.brake.size() == 1 and paint.size() == 1
	rig.free()
	instance.free()
	if "--local" in OS.get_cmdline_user_args():
		var library := Library.new()
		for id: String in library.cockpit_models():
			var vehicle := library.instantiate_vehicle(id)
			if vehicle.is_empty():
				printerr("Cannot load ", id)
				ok = false
				continue
			root.add_child(vehicle.node)
			await process_frame
			var wheels := 0
			var slots := 0
			for child in vehicle.node.find_children("*", "Node3D", true, false):
				if child.has_meta(&"steering_part"):
					wheels += 1
				if child.has_meta(&"vehicle_slots"):
					slots += 1
			print(id, " wheel parts ", wheels, " slotted meshes ", slots)
			ok = ok and wheels > 0 and slots > 0
			vehicle.node.queue_free()
			await process_frame
	print("Vehicle slots: ", "PASS" if ok else "FAIL")
	quit(0 if ok else 1)
