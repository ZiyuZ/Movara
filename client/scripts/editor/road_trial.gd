extends Node
## Rust builds the network off-thread. All Godot objects stay on the main thread.
const Session := preload("res://scripts/client_session.gd")
const Project := preload("res://scripts/editor/road_project.gd")

signal started
signal failed(message: String)
signal discarded
signal frame

var session: Session
var paused := false
var candidate: Session
var _source: Project
var _revision := -1
var _elapsed := 0.0


func build(project: Project) -> void:
	if candidate or session:
		return
	_source = project
	_revision = project.revision
	candidate = Session.new()
	var error := candidate.bridge.begin_road_project(project.encode())
	if not error.is_empty():
		candidate = null
		_source = null
		failed.emit(error)


func cancel() -> void:
	_source = null
	session = null


func _process(_delta: float) -> void:
	if not candidate:
		return
	var error := candidate.bridge.poll_road_project()
	if error == "pending":
		return
	var ready := candidate
	candidate = null
	if _source == null:
		discarded.emit()
		return
	if _source.revision != _revision:
		_source = null
		failed.emit("")
		return
	_source = null
	if error.is_empty():
		error = ready.prepare()
	if not error.is_empty():
		failed.emit(error)
		return
	session = ready
	_elapsed = 0.0
	paused = false
	started.emit()
	frame.emit()


func _physics_process(delta: float) -> void:
	if session == null or paused:
		return
	const STEP := 0.02
	_elapsed = minf(_elapsed + delta, 3.0 * STEP)
	while _elapsed >= STEP:
		_elapsed -= STEP
		var bridge := session.bridge
		if bridge.step().is_empty() or bridge.is_halted():
			failed.emit(session.reason("Trial stopped"))
			return
		var data: Variant = JSON.parse_string(bridge.get_snapshot_json())
		if not data is Dictionary or not data.get("entities") is Array:
			failed.emit("Invalid trial snapshot")
			return
		session.remember()
		session.snapshot = data
	frame.emit()
