extends SceneTree

const Inspector := preload("res://scripts/ui/native_inspector.gd")
const UiStrings := preload("res://scripts/ui/ui_strings.gd")
const STRAIGHT := """<OpenDRIVE><header revMajor="1" revMinor="8"/>
<road id="1" length="300" junction="-1">
<planView><geometry s="0" x="0" y="0" hdg="0" length="300"><line/></geometry></planView>
<lanes><laneSection s="0"><right><lane id="-1" type="driving">
<width sOffset="0" a="3.5" b="0" c="0" d="0"/>
</lane></right></laneSection></lanes></road></OpenDRIVE>"""


func _initialize() -> void:
	_verify.call_deferred()


func _verify() -> void:
	var bridge := MovaraBridge.new()
	var path := ProjectSettings.globalize_path("res://../.cache/native-inspection.xodr")
	var road := FileAccess.open(path, FileAccess.WRITE)
	if road == null or not road.store_string(STRAIGHT):
		printerr("Cannot create ", path)
		quit(1)
		return
	road.close()
	if not bridge.load_opendrive_map(path, 2, 0.02, 42) or not bridge.set_traffic_model("MovaraNative") or not bridge.set_native_config('{"perception":{"range_m":5,"reaction_delay_s":0.2}}'):
		printerr(bridge.last_error())
		quit(1)
		return
	# The leader hits cargo first. The following ego then hits the locked leader.
	var initial: Dictionary = JSON.parse_string(bridge.get_snapshot_json())
	var leader: Dictionary = initial.entities[1]
	var id := int(leader.id)
	var pos: Dictionary = leader.pose.position
	var hazard := bridge.spawn_hazard_at_godot_pos("FallenCargo",
		bridge.core_pos_to_godot(pos.x + 15.1, pos.y, pos.z), 0.0)
	var first: Dictionary = {}
	for i in 150:
		if bridge.step().is_empty():
			printerr(bridge.last_error())
			quit(1)
			return
		if i == 80:
			first = JSON.parse_string(bridge.get_native_inspection_json(id, true))

	var host := Control.new()
	root.add_child(host)
	host.size = Vector2(1120, 632)
	var inspector := Inspector.new()
	host.add_child(inspector)
	inspector.build(UiStrings.new(), null)
	inspector.inspect(id)
	var snapshot: Dictionary = JSON.parse_string(bridge.get_snapshot_json())
	inspector.update_data(bridge, snapshot, false)
	var saved: Dictionary = JSON.parse_string(bridge.get_native_inspection_json(id, true))
	var rear: Dictionary = JSON.parse_string(bridge.get_native_inspection_json(bridge.get_ego_entity_id(), true))
	if first.impact == null or rear.impact == null or rear.impact.other_id != id or rear.impact.time_s <= first.impact.time_s:
		printerr("Expected a second impact from behind")
		quit(1)
		return
	var lock: Dictionary = snapshot.entities[1].motion_status.AccidentStopped
	if (saved != first or saved.impact.contact_id != lock.contact_id or saved.impact.speed <= 0
			or saved.step == null or saved.step.native.brake_start_s == null
			or inspector.target_id != hazard or not inspector._impact.button_pressed):
		printerr("Missing pre-impact state")
		quit(1)
		return
	inspector._impact.button_pressed = false
	inspector._impact.pressed.emit()
	inspector.update_data(bridge, snapshot, false)
	if (not inspector.perception.is_empty() or inspector.target_id != -1 or inspector.occluder_id != -1
			or not inspector._targets.disabled or inspector._values.sight.text != "Observation paused"):
		printerr("Live inspection shows stale observations after collision")
		quit(1)
		return
	if inspector._values.speed.text != "0.00 m/s" or not bridge.reset() or JSON.parse_string(bridge.get_native_inspection_json(id, true)).impact != null:
		printerr("Stale impact after returning to live data or resetting")
		quit(1)
		return
	print("Verified native vehicle inspection")
	quit()
