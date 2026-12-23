extends RefCounted

## GSSimPlaylot against the plain loops game-playlot runs without it, on stand-ins for its props, players and doors.

const ROUNDS := 60
const LIMIT_SQ := 24.5


class Held:
	extends RefCounted
	var node: Node = null


class Spot:
	extends RefCounted
	var velocity := Vector3.ZERO


class Mover:
	extends RefCounted
	var state: Spot = null


class Walker:
	extends RefCounted
	var controller: Mover = null


static func run(check: Callable) -> void:
	if not GSSim.has(&"playlot"):
		return
	print("playlot")
	var native: Object = ClassDB.instantiate(&"GSSimPlaylot")
	var rng := RandomNumberGenerator.new()
	rng.seed = 17
	_bodies(check, native, rng)
	_walkers(check, native, rng)
	_ids(check, native, rng)


static func _speed(rng: RandomNumberGenerator) -> Vector3:
	return Vector3(rng.randf_range(-5.0, 5.0), rng.randf_range(-3.0, 3.0), rng.randf_range(-5.0, 5.0))


static func _bodies(check: Callable, native: Object, rng: RandomNumberGenerator) -> void:
	var props: Array[Held] = []
	for i in 40:
		var held := Held.new()
		match i % 5:
			0: held.node = Node3D.new()
			1: held.node = null
			_: held.node = RigidBody3D.new()
		props.append(held)
	var wrong := 0
	var found := 0
	for round_at in ROUNDS:
		var want := PackedInt32Array()
		for i in props.size():
			var body := props[i].node as RigidBody3D
			if body == null:
				continue
			body.linear_velocity = _speed(rng)
			if body.linear_velocity.length_squared() > LIMIT_SQ:
				want.append(i)
		found += want.size()
		if native.fast_bodies(props, LIMIT_SQ) != want:
			wrong += 1
	check.call("playlot: the fast bodies are the script's (%d found)" % found, wrong == 0 and found > 0)
	for held in props:
		if held.node != null:
			held.node.free()
	var freed: PackedInt32Array = native.fast_bodies(props, LIMIT_SQ)
	check.call("playlot: a freed body is handed back for the script to decide", freed.size() == 32)


static func _walkers(check: Callable, native: Object, rng: RandomNumberGenerator) -> void:
	var players: Dictionary = {}
	for i in 24:
		var walker := Walker.new()
		walker.controller = Mover.new()
		walker.controller.state = Spot.new()
		players[StringName("u%d" % i)] = walker
	var wrong := 0
	var found := 0
	for round_at in ROUNDS:
		var want := PackedInt32Array()
		var at := 0
		for id: StringName in players.keys():
			var spot: Spot = (players[id] as Walker).controller.state
			spot.velocity = _speed(rng)
			if spot.velocity.length_squared() > LIMIT_SQ:
				want.append(at)
			at += 1
		found += want.size()
		if native.fast_walkers(players, LIMIT_SQ) != want:
			wrong += 1
	check.call("playlot: the fast walkers are the script's (%d found)" % found, wrong == 0 and found > 0)
	(players[&"u3"] as Walker).controller = null
	check.call("playlot: a player that does not read is handed back", (native.fast_walkers(players, 1.0e9) as PackedInt32Array) == PackedInt32Array([3]))


static func _ids(check: Callable, native: Object, rng: RandomNumberGenerator) -> void:
	var wrong_due := 0
	var wrong_doors := 0
	var ends: Array[float] = [0.0, 1.0, 0.000009, 0.000011, 0.99999, 0.99998, 0.5]
	for round_at in ROUNDS:
		var expiry: Dictionary = {}
		var doors: Dictionary = {}
		var now := snappedf(rng.randf_range(0.0, 10.0), 0.5)
		var due := PackedInt64Array()
		var moving := PackedInt64Array()
		for i in 30:
			var id := rng.randi()
			if expiry.has(id):
				continue
			expiry[id] = snappedf(rng.randf_range(0.0, 10.0), 0.5)
			doors[id] = {"open": rng.randf() < 0.5, "t": ends[rng.randi() % ends.size()]}
			if now >= float(expiry[id]):
				due.append(id)
			if not is_equal_approx(float(doors[id]["t"]), 1.0 if bool(doors[id]["open"]) else 0.0):
				moving.append(id)
		if native.due(expiry, now) != due:
			wrong_due += 1
		if native.swinging(doors) != moving:
			wrong_doors += 1
	check.call("playlot: the due debris is the script's, in order", wrong_due == 0)
	check.call("playlot: the swinging doors are the script's, in order", wrong_doors == 0)
	check.call("playlot: a door that does not read is handed back", native.swinging({7: {"open": true}, 8: {"open": true, "t": 1.0}}) == PackedInt64Array([7]))
