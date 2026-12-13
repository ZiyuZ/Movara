extends ConfirmationDialog
## The caller keeps the active draft until confirmation. No command is replayed.

const Project := preload("res://scripts/editor/road_project.gd")
const Strings := preload("res://scripts/ui/ui_strings.gd")
const Canvas := preload("res://scripts/editor/road_canvas.gd")

var candidate := {}
var _before := {}
var _map := Canvas.new()
var _original := CheckButton.new()
var _summary := Label.new()
var _changes := ItemList.new()


func setup(strings: Strings) -> void:
	title = strings.text("Review scene edits", "预览工程修改")
	ok_button_text = strings.text("Apply edits", "应用修改")
	cancel_button_text = strings.text("Cancel", "取消")
	var panel := VBoxContainer.new()
	add_child(panel)
	var header := HBoxContainer.new()
	panel.add_child(header)
	_summary.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_child(_summary)
	_original.text = strings.text("Show original", "查看原稿")
	_original.toggled.connect(_compare)
	header.add_child(_original)
	var body := HBoxContainer.new()
	body.size_flags_vertical = Control.SIZE_EXPAND_FILL
	panel.add_child(body)
	_map.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_map.inspecting = true
	_map.resized.connect(_map.fit_roads)
	body.add_child(_map)
	_changes.custom_minimum_size.x = 250
	body.add_child(_changes)
	var note := Label.new()
	note.text = strings.text("One undo restores the draft. Test the network with F5 after applying.", "整批可一步撤销。应用后按 F5 编译并试跑。")
	panel.add_child(note)


func present(project: Project, data: Dictionary, strings: Strings) -> void:
	candidate = data
	_before = {"roads": project.roads, "models": project.models, "details": project.details, "grid": project.grid}
	_original.set_pressed_no_signal(false)
	_changes.clear()
	var counts := {"add": 0, "set": 0, "delete": 0}
	var signs := {"add": "+", "set": "~", "delete": "−"}
	for item: Dictionary in data.changes:
		counts[item.action] += 1
		var fields := ", ".join(item.get("fields", []))
		var line := "%s  %s  %s   %s" % [signs[item.action], item.kind, str(item.id), fields]
		var index := _changes.add_item(line)
		_changes.set_item_tooltip(index, line)
	_summary.text = strings.text("%d added    %d changed    %d deleted", "新增 %d    修改 %d    删除 %d") % [counts.add, counts.set, counts.delete]
	get_ok_button().disabled = data.changes.is_empty()
	_compare(false)
	popup_centered_clamped(Vector2i(900, 550))


func _compare(original: bool) -> void:
	var data := _before if original else candidate
	_map.grid = data.grid
	_map.models = data.models
	_map.details = data.details
	_map.set_model(data.roads, 0)
	_map.fit_roads()
