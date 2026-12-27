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


class Alive extends Node:
	var alive := true


class Steered extends RefCounted:
	var state := RefCounted.new()
	var current_command := RefCounted.new()


## A player whose keys were at rest last tick.
class Rested extends Node:
	var controller := Steered.new()
	var health := Alive.new()
	var ladder := RefCounted.new()
	var input_idle := true
	var input_held := 0

	func _init() -> void:
		add_child(health)

	func pre_head(_tick: int, _command: Object, _out: PackedFloat64Array, _at: int) -> void:
		pass


class Fire extends RefCounted:
	var buttons := 0


static func run(check: Callable) -> void:
	if ClassDB.class_exists(&"GSSimRosterFill"):
		var asked := _asked()
		check.call(asked == [0, 0, 1, 1], "an idle player's two- and four-part command rows skip the script input, a pressed key does not", str(asked))
	for lane: StringName in [&"GSSimRosterFill", &"GSSimRosterLeave"]:
		if not ClassDB.class_exists(lane):
			continue
		# A failed native call ends the pass before it answers.
		var done: Variant = _fill() if lane == &"GSSimRosterFill" else _leave()
		check.call(done == true, "%s takes the next player into a freed one's row" % lane, str(done))


## How often the roster fill asked the script for an input: a bare pair, a netted row (its view lag and base after the
## pair), that row with a key down, and with nobody known to be at rest.
static func _asked() -> Array[int]:
	var native: Object = ClassDB.instantiate(&"GSSimRosterFill")
	native.call(&"setup", func(_p: Object) -> bool: return false, GDScript.new(), 0, 1)
	var player := Rested.new()
	native.call(&"roster", {1: player}, [1], [null])
	var out: Array[int] = []
	for row: Array in [[0, 2, true], [0, 4, true], [1, 4, true], [0, 4, false]]:
		var fire := Fire.new()
		fire.buttons = row[0]
		var pair: Array = [RefCounted.new(), fire]
		if row[1] == 4:
			pair.append_array([0.5, 7])
		var calls: Array[int] = [0]
		var input := func(_i: int) -> int:
			calls[0] += 1
			return 0
		native.call(&"roster", {1: player}, [1], [player.controller])
		var _n: Variant = native.call(&"heads", [1], [pair], null, input, row[2], 1)
		out.append(calls[0])
	native.call(&"clear")
	player.free()
	return out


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
