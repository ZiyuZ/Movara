extends RefCounted

const MAX_FRAME_BYTES := 16 * 1024 * 1024
const TIMEOUT_MS := 3000

var last_error := ""
var _peer := StreamPeerTCP.new()
var _welcome := false


func close() -> void:
	_peer.disconnect_from_host()
	_welcome = false


func connect_server(address: String, tree: SceneTree) -> bool:
	if _welcome and _peer.get_status() == StreamPeerTCP.STATUS_CONNECTED:
		return true
	close()
	last_error = ""
	var parts := address.rsplit(":", true, 1)
	if parts.size() != 2 or not parts[1].is_valid_int():
		last_error = "Invalid server address"
		return false
	var error := _peer.connect_to_host(parts[0].trim_prefix("[").trim_suffix("]"), int(parts[1]))
	if error != OK:
		last_error = error_string(error)
		return false
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while Time.get_ticks_msec() < deadline:
		_peer.poll()
		if _peer.get_status() != StreamPeerTCP.STATUS_CONNECTING:
			break
		await tree.process_frame
	if _peer.get_status() != StreamPeerTCP.STATUS_CONNECTED:
		close()
		last_error = "Scenario event connection failed"
		return false
	_peer.set_no_delay(true)
	var response := await _request({"Hello": {"client_name": "godot-debug-events", "role": "Controller"}}, tree)
	var welcome: Dictionary = response.get("Welcome", {})
	_welcome = int(welcome.get("protocol_version", 0)) == 1 and welcome.get("faulted") == null
	if not _welcome:
		close()
		if last_error.is_empty():
			last_error = str(welcome.get("faulted", "Invalid scenario event handshake"))
	return _welcome


func register_scenario_events(events: Array, tree: SceneTree) -> bool:
	return (await _request({"register_scenario_events": {"events": events}}, tree)).has("CommandAck")


func trigger_scenario_event_now(event_id: String, tree: SceneTree) -> bool:
	return (await _request({"trigger_scenario_event_now": {"event_id": event_id}}, tree)).has("CommandAck")


func cancel_scenario_event(event_id: String, tree: SceneTree) -> bool:
	return (await _request({"cancel_scenario_event": {"event_id": event_id}}, tree)).has("CommandAck")


func _request(message: Dictionary, tree: SceneTree) -> Dictionary:
	last_error = ""
	var payload := JSON.stringify(message).to_utf8_buffer()
	var size := payload.size()
	if size == 0 or size > MAX_FRAME_BYTES:
		last_error = "Invalid scenario event frame size"
		return {}
	var frame := PackedByteArray([(size >> 24) & 255, (size >> 16) & 255, (size >> 8) & 255, size & 255])
	frame.append_array(payload)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	var sent := 0
	while sent < frame.size() and Time.get_ticks_msec() < deadline:
		_peer.poll()
		if _peer.get_status() != StreamPeerTCP.STATUS_CONNECTED:
			break
		var written := _peer.put_partial_data(frame.slice(sent))
		if int(written[0]) != OK:
			break
		sent += int(written[1])
		if sent < frame.size():
			await tree.process_frame
	if sent == frame.size():
		var header := await _read(4, deadline, tree)
		if header.size() == 4:
			var length := (header[0] << 24) | (header[1] << 16) | (header[2] << 8) | header[3]
			if length > 0 and length <= MAX_FRAME_BYTES:
				var body := await _read(length, deadline, tree)
				var response: Variant = JSON.parse_string(body.get_string_from_utf8())
				if response is Dictionary and (response.has("CommandAck") or response.has("Welcome") or response.has("Error")):
					if response.has("Error"):
						last_error = str(response["Error"].get("message", "Scenario event rejected"))
					return response
	close()
	last_error = "Scenario event connection closed or returned an invalid response"
	return {}


func _read(length: int, deadline: int, tree: SceneTree) -> PackedByteArray:
	var data := PackedByteArray()
	while data.size() < length and Time.get_ticks_msec() < deadline:
		_peer.poll()
		if _peer.get_status() != StreamPeerTCP.STATUS_CONNECTED:
			break
		var available := mini(length - data.size(), _peer.get_available_bytes())
		if available > 0:
			var received := _peer.get_partial_data(available)
			if int(received[0]) != OK:
				break
			data.append_array(received[1])
		else:
			await tree.process_frame
	return data
