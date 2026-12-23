extends RefCounted

## GSSimCrowdStep against the script it replaces (game-hide-n-seek's and game-murder-mystery's `_step_round_people`
## and `_nearest_to`, and `_company` for the latter's `_crowd`, `_pick_victim` and `_witnesses`), and GSSimBodySight.set_bodies_looking against `set_bodies`, on seeded random crowds.

const CROWDS := 400
const IN_PLAY := 1
const WATCHING := 2


static func run(check: Callable) -> void:
	if not GSSim.has(&"crowd_step"):
		return
	print("crowd_step")
	var rng := RandomNumberGenerator.new()
	rng.seed = 23
	var table: Object = ClassDB.instantiate(&"GSSimCrowdStep")
	table.set_rules(1.1, 1.5, 2.0)
	var steps := 0
	var bad_steps := 0
	var turned := 0
	var bad_nearest := 0
	for crowd in CROWDS:
		var n := rng.randi_range(1, 24)
		var at := PackedVector3Array()
		var flags := PackedInt32Array()
		for i in n:
			at.append(Vector3(rng.randf_range(-2.0, 2.0), rng.randf_range(0.0, 2.0), rng.randf_range(-2.0, 2.0)))
			flags.append((IN_PLAY if rng.randf() < 0.85 else 0) | (WATCHING if rng.randf() < 0.1 else 0) | 8 * rng.randi_range(0, 1))
		if not table.load(at, flags, IN_PLAY | WATCHING, IN_PLAY):
			bad_steps += 1
			continue
		for i in n:
			var move := Vector2(rng.randf_range(-1.0, 1.0), rng.randf_range(-1.0, 1.0)).limit_length(1.0)
			if rng.randf() < 0.1:
				move *= 0.05
			var yaw := rng.randf_range(-400.0, 400.0)
			var want := _step(at, flags, i, move, yaw)
			var got: Vector2 = table.step(i, move, yaw)
			steps += 1
			bad_steps += int(got.x != want.x or got.y != want.y)
			turned += int(want != move)
		var from := Vector3(rng.randf_range(-2.0, 2.0), 0.0, rng.randf_range(-2.0, 2.0))
		var skip := PackedInt32Array([rng.randi_range(-1, n), rng.randi_range(-1, n)])
		bad_nearest += int(int(table.nearest(from, skip)) != _nearest(at, flags, from, skip))
	check.call(bad_steps == 0, "step: the script's move to the bit on %d asks (%d differ)" % [steps, bad_steps])
	check.call(turned > steps / 10 and turned < steps, "the crowds reach both outcomes (%d of %d moves turned)" % [turned, steps])
	check.call(bad_nearest == 0, "nearest: the script's person on %d crowds (%d differ)" % [CROWDS, bad_nearest])
	if table.has_method(&"knot"):
		_company(check, table, rng)
	if ClassDB.class_has_method(&"GSSimBodySight", &"set_bodies_looking"):
		_looking(check, rng)


## knot, victim and around against game-murder-mystery's `_crowd`, `_pick_victim` and `_witnesses`: flag 4 is a
## fellow murderer, flag 8 a gun.
static func _company(check: Callable, table: Object, rng: RandomNumberGenerator) -> void:
	table.set_costs(9.0, 25.0, 10.0, 60.0)
	var asks := 0
	var nobody := 0
	var bad := PackedInt32Array([0, 0, 0])
	for crowd in CROWDS:
		var n := rng.randi_range(1, 24)
		var at := PackedVector3Array()
		var flags := PackedInt32Array()
		for i in n:
			at.append(Vector3(rng.randf_range(-30.0, 30.0), rng.randf_range(0.0, 6.0), rng.randf_range(-30.0, 30.0)))
			flags.append((IN_PLAY if rng.randf() < 0.85 else 0) | (WATCHING if rng.randf() < 0.1 else 0) | 4 * rng.randi_range(0, 1) | 8 * rng.randi_range(0, 1))
		table.load(at, flags, IN_PLAY | WATCHING, IN_PLAY)
		for i in n:
			asks += 1
			var desperate := rng.randf() < 0.5
			var victim := _victim(at, flags, i, desperate)
			nobody += int(victim < 0)
			bad[0] += int(table.knot(i, 10.0) != _knot(at, flags, i))
			bad[1] += int(int(table.victim(i, 4, 8, desperate)) != victim)
			var reach := rng.randf_range(1.0, 40.0)
			var near := PackedInt32Array()
			for j in _others(flags, i, 4):
				if at[j].distance_to(at[i]) <= reach and flags[j] & 8 != 0:
					near.append(j)
			bad[2] += int(table.around(i, reach, 8, 4) != near)
	check.call(bad[0] == 0, "knot: the script's place on %d asks (%d differ)" % [asks, bad[0]])
	check.call(bad[1] == 0 and nobody < asks / 2, "victim: the script's person on %d asks, nobody on %d (%d differ)" % [asks, nobody, bad[1]])
	check.call(bad[2] == 0, "around: the script's people on %d asks (%d differ)" % [asks, bad[2]])


## Two tables of the same bodies, one given aims and one given looks, answer every pair alike.
static func _looking(check: Callable, rng: RandomNumberGenerator) -> void:
	const N := 24
	var aimed: Object = ClassDB.instantiate(&"GSSimBodySight")
	var looking: Object = ClassDB.instantiate(&"GSSimBodySight")
	var differ := 0
	var seen := 0
	for crowd in 40:
		var at := PackedVector3Array()
		var eyes := PackedVector3Array()
		var aims := PackedVector3Array()
		var looks := PackedFloat64Array()
		var still := PackedVector3Array()
		var crouch := PackedFloat64Array()
		var flags := PackedInt32Array()
		var sides := PackedInt32Array()
		for i in N:
			at.append(Vector3(rng.randf_range(-20.0, 20.0), 0.0, rng.randf_range(-20.0, 20.0)))
			eyes.append(at[i] + Vector3(0.0, 1.6, 0.0))
			var yaw := rng.randf_range(-360.0, 360.0)
			var pitch := rng.randf_range(-89.0, 89.0)
			var y := deg_to_rad(yaw)
			var p := deg_to_rad(pitch)
			aims.append(Vector3(-sin(y) * cos(p), sin(p), -cos(y) * cos(p)))
			looks.append(yaw)
			looks.append(pitch)
			still.append(Vector3.ZERO)
			crouch.append(0.0)
			flags.append(1)
			sides.append(i % 2)
		for table: Object in [aimed, looking]:
			table.set_rules(2.0, 6.0, 0.6)
		if not aimed.set_bodies(at, eyes, aims, still, crouch, flags, sides) \
				or not looking.set_bodies_looking(at, eyes, looks, still, crouch, flags, sides):
			differ += 1
			continue
		for w in N:
			for o in N:
				var want: bool = aimed.sees(w, o, 100.0, 30.0)
				differ += int(looking.sees(w, o, 100.0, 30.0) != want)
				seen += int(want)
	check.call(differ == 0 and seen > 0, "set_bodies_looking: the same bodies in sight as with aims (%d seen, %d differ)" % [seen, differ])


static func _in_play(flag: int) -> bool:
	return flag & (IN_PLAY | WATCHING) == IN_PLAY


static func _others(flags: PackedInt32Array, me: int, skip: int) -> PackedInt32Array:
	var out := PackedInt32Array()
	for i in flags.size():
		if i != me and _in_play(flags[i]) and flags[i] & skip == 0:
			out.append(i)
	return out


static func _knot(at: PackedVector3Array, flags: PackedInt32Array, me: int) -> Vector3:
	var others := _others(flags, me, 0)
	var best := Vector3.INF
	var best_n := 0
	var best_d := INF
	for a in others:
		var centre := Vector3.ZERO
		var n := 0
		for b in others:
			if at[a].distance_to(at[b]) < 10.0:
				centre += at[b]
				n += 1
		centre /= float(maxi(n, 1))
		var d := centre.distance_to(at[me])
		if n > best_n or (n == best_n and d < best_d):
			best = centre
			best_n = n
			best_d = d
	return best


static func _victim(at: PackedVector3Array, flags: PackedInt32Array, me: int, desperate: bool) -> int:
	var others := _others(flags, me, 4)
	var best := -1
	var best_cost := INF
	for i in others:
		var company := 0
		for j in others:
			if j != i and at[j].distance_to(at[i]) < 9.0:
				company += 1
		var cost := at[me].distance_to(at[i]) + 25.0 * float(company)
		if flags[i] & 8 != 0:
			cost -= 10.0
		if not desperate and company > 1:
			cost += 60.0
		if cost < best_cost:
			best_cost = cost
			best = i
	return best


static func _step(at: PackedVector3Array, flags: PackedInt32Array, me: int, move: Vector2, yaw_degrees: float) -> Vector2:
	if move.length() < 0.1:
		return move
	var yaw := deg_to_rad(yaw_degrees)
	var forward := Vector3(-sin(yaw), 0.0, -cos(yaw))
	var right := Vector3(cos(yaw), 0.0, -sin(yaw))
	var push := Vector3.ZERO
	for i in at.size():
		if i == me or not _in_play(flags[i]):
			continue
		var off := at[me] - at[i]
		off.y = 0.0
		var d := off.length()
		if d < 1.1 and d > 0.001 and absf(at[me].y - at[i].y) < 1.5:
			push += off / d * (1.1 - d)
	if push == Vector3.ZERO:
		return move
	var world := forward * move.y + right * move.x
	var heading := world.normalized()
	var against := push.dot(heading)
	if against < 0.0:
		push -= heading * against
	world += push * 2.0
	return Vector2(world.dot(right), world.dot(forward)).limit_length(1.0)


static func _nearest(at: PackedVector3Array, flags: PackedInt32Array, from: Vector3, skip: PackedInt32Array) -> int:
	var best := -1
	var best_d := INF
	for i in at.size():
		if skip.has(i) or not _in_play(flags[i]):
			continue
		var d := at[i].distance_to(from)
		if d < best_d:
			best_d = d
			best = i
	return best
