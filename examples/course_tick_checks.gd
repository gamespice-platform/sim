extends RefCounted

## GSSimCourseTick's reads over a roster against the script loops they stand in for, on made-up players. The map, weapon
## and event halves are held by game-airdrift's `headless_course_tick`, on the real ones.

const PLAYERS := 9
const TICKS := 400


class State extends RefCounted:
	var _f := PackedFloat64Array()


class Stats extends RefCounted:
	var jumps := 0
	var perfect_jumps := 0
	var strafes := 0
	var max_speed := 0.0


class Tunables extends RefCounted:
	var max_speed := 0.0


class Controller extends RefCounted:
	var state := State.new()
	var stats := Stats.new()
	var tunables := Tunables.new()


class Player extends RefCounted:
	var controller := Controller.new()
	var base_tunables := Tunables.new()
	var is_bot := false


static func run(check: Callable) -> void:
	if not GSSim.has(&"course_tick"):
		return
	print("course tick")
	var native: Object = ClassDB.instantiate(&"GSSimCourseTick")
	var rng := RandomNumberGenerator.new()
	rng.seed = 77
	var players := {}
	for i in PLAYERS:
		var made := Player.new()
		made.is_bot = i % 4 == 3
		made.base_tunables.max_speed = 6.0 + i
		made.controller.state._f.resize(48)
		players[StringName("p%d" % i)] = made
	_standing(check, native, players, rng)
	_sample(check, native, players, rng)
	native.call(&"base_speeds", players)
	var back := true
	for made: Player in players.values():
		back = back and made.controller.tunables.max_speed == made.base_tunables.max_speed
	check.call(back, "every top speed is put back to its base")


static func _place(made: Player) -> Vector3:
	var f := made.controller.state._f
	return Vector3(f[0], f[1], f[2])


static func _standing(check: Callable, native: Object, players: Dictionary, rng: RandomNumberGenerator) -> void:
	var want := PackedVector3Array()
	var ids: Array = players.keys()
	for made: Player in players.values():
		for k in 6:
			made.controller.state._f[k] = rng.randf_range(-90.0, 90.0)
		var f := made.controller.state._f
		want.append(Vector3(f[0], f[1], f[2]))
		want.append(Vector3(f[3], f[4], f[5]))
	ids.append(&"nobody")
	want.append(Vector3.ZERO)
	want.append(Vector3.ZERO)
	check.call(native.call(&"standing", ids, players) == want, "places and speeds, and zeros for nobody")


## The loop of `airdrift_progress.gd` `sample`, written out: the same records in the same order, and the same dictionaries.
static func _sample(check: Callable, native: Object, players: Dictionary, rng: RandomNumberGenerator) -> void:
	var mine: Array[Dictionary] = [{}, {}, {}, {}]
	for id: StringName in players:
		if id != &"p1":
			mine[3][id] = 0.0
	var theirs: Array[Dictionary] = []
	for d in mine:
		theirs.append(d.duplicate(true))
	var apart := -1
	var filed := 0
	for t in TICKS:
		for made: Player in players.values():
			var stats := made.controller.stats
			stats.jumps = 0 if rng.randf() < 0.01 else stats.jumps + int(rng.randf() < 0.1)
			stats.strafes += int(rng.randf() < 0.2)
			stats.perfect_jumps += int(rng.randf() < 0.05)
			stats.max_speed = maxf(stats.max_speed, rng.randf_range(0.0, 20.0))
			made.controller.state._f[0] += rng.randf_range(-0.4, 0.4)
			made.controller.state._f[2] += rng.randf_range(-0.4, 0.4)
		var want := _script_sample(players, mine, 1.0 / 64.0)
		var got: Array = native.call(&"sample", players, theirs[0], theirs[1], theirs[2], theirs[3], 1.0 / 64.0)
		@warning_ignore("integer_division")
		filed += want.size() / 3
		for d: Dictionary in [mine[3], theirs[3]]:
			for id: StringName in d:
				d[id] = d[id] - floorf(d[id])
		if apart < 0 and var_to_bytes([want, mine]) != var_to_bytes([got, theirs]):
			apart = t
	check.call(apart < 0 and filed > 0, "%d figures filed over %d ticks as the script does (first apart: %d)" % [filed, TICKS, apart])


static func _script_sample(players: Dictionary, d: Array[Dictionary], delta: float) -> Array:
	var out := []
	for id: StringName in players:
		var made: Player = players[id]
		if made.is_bot:
			continue
		var stats := made.controller.stats
		var held: Dictionary = d[0].get(id, {})
		var now := [float(stats.jumps), float(stats.perfect_jumps), float(stats.strafes)]
		for i in 3:
			var key: String = ["jumps", "perfect", "strafes"][i]
			var before := float(held.get(key, 0.0))
			held[key] = now[i]
			var more: float = now[i] - before if now[i] >= before else now[i]
			if more > 0.0:
				out.append_array([id, i, more])
		if stats.max_speed > float(held.get("top", 0.0)):
			held["top"] = stats.max_speed
			out.append_array([id, 3, stats.max_speed])
		d[0][id] = held
		var at := _place(made)
		if d[1].has(id):
			var was: Vector3 = d[1][id]
			var gone := Vector2(at.x - was.x, at.z - was.z).length()
			if gone > 0.0 and gone < 0.5:
				var owed := float(d[2].get(id, 0.0)) + gone
				if owed >= 1.0:
					out.append_array([id, 4, owed])
					owed = 0.0
				d[2][id] = owed
		d[1][id] = at
		if d[3].has(id):
			d[3][id] = float(d[3][id]) + delta
			if d[3][id] >= 1.0:
				out.append_array([id, 5, d[3][id]])
	return out
