extends RefCounted
## The vendored binding's short object check (rust/vendor/godot-core/README.gs-sim.md) against upstream's: both must read
## the same places from live players and pass over the same freed, null and bodiless ones.


class State:
	extends RefCounted
	var position := Vector3.ZERO


class Controller:
	extends RefCounted
	var state: State = null


class Player:
	extends Object
	var controller: Controller = null


static func run(check: Callable) -> void:
	if not ClassDB.class_has_method(&"GSSimCell", &"set_checks_as_upstream"):
		return
	check.call(not ClassDB.class_call_static(&"GSSimCell", &"checks_as_upstream"), "binding: the short object check is the default")
	var made: Array[Player] = []
	var players := {}
	for i: int in 6:
		var p := Player.new()
		made.append(p)
		players[i] = p
		if i == 1:
			continue
		p.controller = Controller.new()
		if i == 2:
			continue
		p.controller.state = State.new()
		p.controller.state.position = Vector3(i, i * 0.5, -i)
	players[6] = {"position": Vector3(7, 8, 9)}
	players[7] = null
	made[4].free()
	var short := _read(players)
	ClassDB.class_call_static(&"GSSimCell", &"set_checks_as_upstream", true)
	check.call(ClassDB.class_call_static(&"GSSimCell", &"checks_as_upstream"), "binding: the upstream check can be asked for")
	var upstream := _read(players)
	ClassDB.class_call_static(&"GSSimCell", &"set_checks_as_upstream", false)
	check.call(not ClassDB.class_call_static(&"GSSimCell", &"checks_as_upstream"), "binding: the short check is back")
	check.call(short == upstream, "binding: both checks read the same players", "%s / %s" % [short, upstream])
	var want := PackedVector3Array([Vector3.ZERO, Vector3.ZERO, Vector3.ZERO, Vector3(3, 1.5, -3), Vector3.ZERO, Vector3(5, 2.5, -5), Vector3(7, 8, 9), Vector3.ZERO])
	check.call(short[1] == want, "binding: freed, null and bodiless players have no place", str(short[1]))
	for i: int in made.size():
		if i != 4:
			made[i].free()


static func _read(players: Dictionary) -> Array:
	var reads: Object = ClassDB.instantiate(&"GSSimRosterReads")
	return [reads.call(&"standing", players), reads.call(&"standing_at")]
