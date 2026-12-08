extends RefCounted

const APPROACHES := ["North", "South", "East", "West"]


static func colors(junction: Dictionary) -> Dictionary:
	match String(junction.get("phasing_scheme", junction.get("timing", {}).get("phasing_scheme", "TwoPhase"))):
		"ProtectedLeft":
			return {
				"NorthSouth": junction.get("north_south_left", "Red"),
				"EastWest": junction.get("east_west_left", "Red"),
			}
		"SplitApproach":
			var result := {}
			for approach: String in APPROACHES:
				result[approach] = junction.get(approach.to_lower() + "_approach", "Red")
			return result
	return {}
