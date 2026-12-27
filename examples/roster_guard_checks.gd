extends RefCounted

## sim_selftest's checks of the turns GSSimRosterGuns ends for spawn-protected players, and of the sides GSSimHullWorld
## reads from a scoreboard. Each check goes to the suite's [param check] (ok, what, detail).


class Command extends RefCounted:
	var move := Vector2.ZERO
	var buttons: int = 0
	var slot: int = 0


class Health extends Node:
	var invulnerable := false
	var invulnerable_until_tick: int = -1


class Rig extends Node:
	var _last_tick: int = 0
	var _previous_command := Command.new()


class Player extends Node3D:
	var health := Health.new()
	var weapons := Rig.new()
	var _command := Command.new()
	var fire_weapon: int = 7
	var _late_behind_now: int = 7
	var protected_view := false
	var invulnerable_view := false

	func _init() -> void:
		add_child(health)
		add_child(weapons)


class Record extends RefCounted:
	var team: int = 0


const TICK := 50


static func run(check: Callable) -> void:
	if ClassDB.class_has_method(&"GSSimRosterGuns", &"finish_guarded"):
		_guarded(check)
	if ClassDB.class_has_method(&"GSSimHullWorld", &"sides_from"):
		_sides(check)


static func _guarded(check: Callable) -> void:
	var native: Object = ClassDB.instantiate(&"GSSimRosterGuns")
	native.call(&"setup", func(_p: Object) -> bool: return true)
	# 1 unprotected, 2 stands protected, 3 walks, 4 is past the reach, 5 is held by the game and past it, 6 the script's.
	var ids := PackedInt64Array([1, 2, 3, 4, 5, 6])
	var players: Array[Player] = []
	var moves: Array[Command] = []
	for id in ids:
		var player := Player.new()
		player.position = Vector3(float(id), 0.0, 0.0)
		player.health.invulnerable_until_tick = TICK if id > 1 else TICK - 1
		player._command.buttons = id
		players.append(player)
		moves.append(Command.new())
	players[4].health.invulnerable = true
	moves[2].move = Vector2(0.0, 1.0)
	var tree := Engine.get_main_loop() as SceneTree
	for player in players:
		tree.root.add_child(player)
	var anchors: Dictionary[int, Vector3] = {4: Vector3.ZERO, 5: Vector3.ZERO}
	var left: Variant = native.call(&"finish_guarded", ids, players, moves, TICK, {6: true}, {})
	check.call(left == PackedInt32Array([5]), "finish_guarded leaves only the script's row", str(left))
	var ended := players.slice(0, 5).all(func(p: Player) -> bool:
		return p.fire_weapon == 0 and p.weapons._last_tick == TICK and p.weapons._previous_command.buttons == p._command.buttons)
	check.call(ended and players[5].fire_weapon == 7, "finish_guarded ends the protected turns", "")
	var over: Variant = native.call(&"note_guarded", anchors, TICK, 2, 3.0, true)
	check.call(over == PackedInt64Array([3, 4, 5]), "note_guarded names whose protection is over", str(over))
	check.call(anchors.get(2) == Vector3(2.0, 0.0, 0.0) and not anchors.has(3), "note_guarded anchors a first tick", str(anchors))
	var views := players.map(func(p: Player) -> Array: return [p.protected_view, p.invulnerable_view])
	check.call(views == [[false, false], [true, true], [false, false], [false, false], [false, true], [false, false]],
			"note_guarded writes both views", str(views))
	var again: Variant = native.call(&"note_guarded", anchors, TICK, 2, 3.0, true)
	check.call(again == PackedInt64Array(), "note_guarded holds nobody twice", str(again))
	# The default rule: nothing ends it, and the bubble is off. Then the time is up between the two calls.
	native.call(&"finish_guarded", ids, players, moves, TICK, {}, {})
	players[1].health.invulnerable_until_tick = -1
	over = native.call(&"note_guarded", anchors, TICK, 0, 0.0, false)
	check.call(over == PackedInt64Array() and not anchors.has(2) and not players[1].invulnerable_view
			and players[2].invulnerable_view and not players[2].protected_view, "note_guarded without a break rule", str([over, anchors]))
	for player in players:
		player.free()


static func _sides(check: Callable) -> void:
	var native: Object = ClassDB.instantiate(&"GSSimHullWorld")
	var records: Dictionary[String, Record] = {}
	for id: int in [1, 2, 3]:
		var record := Record.new()
		record.team = 1 if id < 3 else 2
		records[str(id)] = record
	check.call(native.call(&"sides_from", records, false, true) == false, "sides_from needs a begun world", "")
	# Slots 0 and 1 are team 1, 2 is team 2, 3 is on no record; everybody stands within reach of the first.
	var rows := PackedFloat64Array()
	for i in 4:
		rows.append_array([float(i), 0.0, 0.0, 0.4, 1.8, 3.0])
	native.call(&"begin", PackedInt64Array([1, 2, 3, 4]), rows, Callable(), 100.0)
	var all := (native.call(&"gather", 0, 0.0, 0.0, 0.0) as Array).size()
	var filed: Variant = native.call(&"sides_from", records, false, true)
	var others := (native.call(&"gather", 0, 0.0, 0.0, 0.0) as Array).size()
	native.call(&"sides_from", {}, false, true)
	var solo := (native.call(&"gather", 0, 0.0, 0.0, 0.0) as Array).size()
	check.call([all, filed, others, solo] == [3, true, 2, 3], "sides_from files the scoreboard's teams", str([all, filed, others, solo]))
