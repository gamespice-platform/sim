extends RefCounted

## sim_selftest's checks that the roster passes let go of a player freed since the last tick, as one that left the match
## is: his row is the next player's. Each check goes to the suite's [param check] (ok, what, detail).


class Player extends Node:
	var controller := RefCounted.new()
	var health := Node.new()
	var ladder := RefCounted.new()
	var state_row := RefCounted.new()
	var weapons := Node.new()
	var _command := RefCounted.new()

	func _init() -> void:
		add_child(health)
		add_child(weapons)


static func run(check: Callable) -> void:
	for lane: StringName in [&"GSSimRosterFill", &"GSSimRosterLeave"]:
		if not ClassDB.class_exists(lane):
			continue
		# A failed native call ends the pass before it answers.
		var done: Variant = _fill() if lane == &"GSSimRosterFill" else _leave()
		check.call(done == true, "%s takes the next player into a freed one's row" % lane, str(done))


static func _fill() -> Variant:
	var native: Object = ClassDB.instantiate(&"GSSimRosterFill")
	native.call(&"setup", func(_p: Object) -> bool: return false, GDScript.new(), 0, 0)
	var gone := Player.new()
	var next := Player.new()
	var controllers := [null]
	native.call(&"roster", {1: gone}, [1], controllers)
	var first: bool = controllers[0] == gone.controller
	gone.free()
	native.call(&"roster", {2: next}, [2], controllers)
	var second: bool = controllers[0] == next.controller
	next.free()
	return first and second


static func _leave() -> Variant:
	var native: Object = ClassDB.instantiate(&"GSSimRosterLeave")
	native.call(&"setup", func(_p: Object) -> bool: return false, 0)
	var gone := Player.new()
	var next := Player.new()
	var words := PackedInt32Array([0])
	var fits := PackedFloat64Array()
	# A player that is not plain is the script's: index 0.
	var first: Variant = native.call(&"take", {1: gone}, [1], [null], words, 0, 0, 1, fits, 0, null)
	gone.free()
	var second: Variant = native.call(&"take", {2: next}, [2], [null], words, 0, 0, 2, fits, 0, null)
	next.free()
	return first == 0 and second == 0
