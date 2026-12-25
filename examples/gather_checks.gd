extends RefCounted

## GSSimBotContacts.gather_stock: players, states and arsenals of the stock scripts give the same records and weapon rows as
## their methods do, without a call, and a script that extends one is still asked.

const PLAYERS := 24


class Health:
	var health := 100.0
	var max_health := 100.0
	var alive := true


class State:
	var pitch := 0.0
	var asked := 0
	var _f := PackedFloat64Array()

	func columns() -> PackedFloat64Array:
		asked += 1
		return _f


class ShiftedState:
	extends State

	func columns() -> PackedFloat64Array:
		var out := super.columns().duplicate()
		out[0] += 1000.0
		return out


class Controller:
	var state: State = null


class Slot:
	var rounds := 0


class Arsenal:
	var asked := 0
	var _revision_box: Array = [0, false, null, -1]
	var _slots: Dictionary = {}
	var _current := 0

	func revision() -> int:
		asked += 1
		return int(_revision_box[0])

	func current() -> Slot:
		asked += 1
		return _slots.get(_current, null)


## Counts its own changes, so its base's counter says nothing.
class OwnArsenal:
	extends Arsenal
	var own := 0

	func revision() -> int:
		asked += 1
		return own


class Player:
	var team := 0
	var health: Health = Health.new()
	var controller: Controller = Controller.new()
	var arsenal: Arsenal = Arsenal.new()
	var global_position := Vector3.ZERO
	var asked := 0

	func is_alive() -> bool:
		asked += 1
		return health.alive


class Ghost:
	extends Player

	func is_alive() -> bool:
		asked += 1
		return false


static func run(check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimBotContacts") or not ClassDB.class_has_method(&"GSSimBotContacts", &"gather_stock"):
		return
	print("gather_stock")
	var called: Object = ClassDB.instantiate(&"GSSimBotContacts")
	var native: Object = ClassDB.instantiate(&"GSSimBotContacts")
	native.gather_stock(Player, State, Arsenal)
	var rng := RandomNumberGenerator.new()
	rng.seed = 101
	var players: Array = []
	var contacts: Array = []
	var width: int = int(native.stride()) - 6
	for i in PLAYERS:
		var p: Player = Ghost.new() if i == 3 else Player.new()
		p.controller.state = ShiftedState.new() if i == 5 else State.new()
		p.controller.state._f.resize(width)
		if i == 7:
			p.arsenal = OwnArsenal.new()
		for s in 3:
			p.arsenal._slots[s] = Slot.new()
		if i == 9:
			p.controller = null
		if i == 11:
			p.arsenal = null
		players.append(p)
		contacts.append(GSBotContact.new())
	var bad := 0
	var moved := 0
	for tick in 60:
		_step(players, rng)
		_gather(called, players, contacts, tick > 0)
		_gather(native, players, contacts, tick > 0)
		var rows: PackedInt32Array = native.gather_arm_rows()
		moved += rows.size()
		bad += int(called.gather_records() != native.gather_records() or called.gather_arm_rows() != rows)
	check.call(bad == 0 and moved > PLAYERS, "stock scripts give the records and weapon rows their methods give", "%d ticks differ, %d rows" % [bad, moved])
	for p: Player in players:
		_forget(p)
	_gather(native, players, contacts, true)
	var asked := 0
	for i in PLAYERS:
		if i != 3 and i != 5 and i != 7:
			asked += _asked(players[i])
	check.call(asked == 0, "a stock object's methods are not called", str(asked))
	check.call(players[3].asked == 1 and players[5].controller.state.asked == 1 and players[7].arsenal.asked == 2, "a script that extends one is asked")
	var stride: int = native.stride()
	var records: PackedFloat64Array = native.gather_records()
	check.call(records[5 * stride + 6] == players[5].controller.state._f[0] + 1000.0, "an override's columns are the ones used")
	players[7].arsenal.own += 1
	_gather(native, players, contacts, true)
	# Row 11 has no arsenal, so no change count: it is worked out every call.
	check.call(native.gather_arm_rows() == PackedInt32Array([7, 11]), "an override's change count is the one used", str(native.gather_arm_rows()))
	players[0].arsenal = OwnArsenal.new()
	players[0].arsenal.own = 5
	_gather(native, players, contacts, true)
	_forget(players[0])
	_gather(native, players, contacts, true)
	check.call(players[0].arsenal.asked == 2, "an arsenal put in a stock one's place is judged by its own script")


static func _gather(sim: Object, players: Array, contacts: Array, keep: bool) -> void:
	sim.gather(players, contacts, true, 1.6, 1.2, false, true, keep)


static func _step(players: Array, rng: RandomNumberGenerator) -> void:
	for p: Player in players:
		p.team = rng.randi_range(0, 2)
		p.health.alive = rng.randf() < 0.8
		p.health.health = rng.randf_range(0.0, 100.0)
		p.global_position = Vector3(rng.randf(), rng.randf(), rng.randf())
		if p.controller != null:
			p.controller.state.pitch = rng.randf_range(-89.0, 89.0)
			for c in 6:
				p.controller.state._f[c] = rng.randf_range(-50.0, 50.0)
		if p.arsenal != null:
			if rng.randf() < 0.2:
				p.arsenal._revision_box[0] += 1
			if rng.randf() < 0.1:
				p.arsenal._current = rng.randi_range(0, 3)
			if rng.randf() < 0.05:
				p.arsenal._slots = {1: Slot.new()}


static func _forget(p: Player) -> void:
	p.asked = 0
	if p.controller != null:
		p.controller.state.asked = 0
	if p.arsenal != null:
		p.arsenal.asked = 0


static func _asked(p: Player) -> int:
	return p.asked + (p.controller.state.asked if p.controller != null else 0) + (p.arsenal.asked if p.arsenal != null else 0)
