extends RefCounted

## GSSimTraps against the script it replaces (game-deathrun's `lethal_at`, `push_at`, `carry`, `_note_reach` and
## `route_progress`), on seeded courses of traps.

const ROUNDS := 120
const POINTS := 24
const RADIUS := 0.35
const AXES: Array[Vector3] = [Vector3.RIGHT, Vector3.UP, Vector3.BACK]


static func run(check: Callable) -> void:
	if not GSSim.has(&"traps"):
		return
	print("traps")
	var rng := RandomNumberGenerator.new()
	rng.seed = 43
	var asked := 0
	var killed := 0
	var reached := 0
	var pushed := 0
	var carried := 0
	var differ := PackedInt32Array([0, 0, 0, 0, 0])
	for i in ROUNDS:
		var table: Object = ClassDB.instantiate(&"GSSimTraps")
		var rate: int = [64, 66, 100, 0][i % 4]
		var tick := rng.randi_range(0, 4000)
		var traps := _course(rng, table)
		var fired := PackedInt32Array()
		for trap in traps:
			fired.append(-1 if rng.randf() < 0.2 else tick - rng.randi_range(-3, 300))
		var kills: Array[Array] = []
		for n in 2:
			var frame := Transform3D(_yaw(rng), _somewhere(rng, 7.0))
			kills.append([frame, _size(rng)])
			table.add_kill(frame, kills[n][1])
		var feet := PackedVector3Array()
		var low := PackedByteArray()
		for n in POINTS:
			feet.append(_somewhere(rng, 6.0))
			low.append(rng.randi_range(0, 1))
		var got: PackedInt32Array = table.watch(feet, low, tick, fired, rate)
		for p in POINTS:
			var lethal := _lethal(traps, kills, fired, feet[p], low[p] == 1, tick, rate)
			var reach := _reach(traps, fired, feet[p], tick, rate)
			var push := _push(traps, fired, feet[p], low[p] == 1, tick, rate)
			asked += 1
			killed += int(lethal != -1)
			reached += int(reach >= 0)
			pushed += int(push != Vector3.ZERO)
			differ[0] += int(got[p * 2] != lethal)
			differ[1] += int(got[p * 2 + 1] != reach)
			differ[2] += int(table.push_at(feet[p], low[p] == 1, tick, fired, rate) != push)
			var trap := rng.randi_range(0, traps.size() - 1)
			var part := rng.randi_range(0, traps[trap]["parts"].size() - 1)
			var moved := _carry(traps, fired, trap, part, feet[p], tick, rate)
			carried += int(moved != Vector3.ZERO)
			differ[3] += int(table.carry_part(trap, part, feet[p], tick, fired, rate) != moved)
		var route := PackedVector3Array()
		for n in rng.randi_range(0, 40):
			route.append(_somewhere(rng, 30.0))
		table.set_route(route)
		for at in feet:
			differ[4] += int(table.progress(at) != _progress(route, at))
	check.call(differ[0] == 0, "watch: the script's killer on %d asks (%d differ)" % [asked, differ[0]])
	check.call(differ[1] == 0, "watch: the script's reach on %d asks (%d differ)" % [asked, differ[1]])
	check.call(differ[2] == 0, "push_at: the script's push on %d asks (%d differ)" % [asked, differ[2]])
	check.call(differ[3] == 0, "carry_part: the script's carry on %d asks (%d differ)" % [asked, differ[3]])
	check.call(differ[4] == 0, "progress: the script's route point on %d asks (%d differ)" % [asked, differ[4]])
	check.call(mini(mini(killed, reached), mini(pushed, carried)) > 0 and killed < asked,
		"the bodies reach every outcome (%d killed, %d reached, %d pushed, %d carried)" % [killed, reached, pushed, carried])
	_movers(check, rng)
	var empty: Object = ClassDB.instantiate(&"GSSimTraps")
	check.call(empty.add_trap(PackedFloat64Array([1.0]), AABB()) == -1, "a timing of one number is refused")
	check.call(not empty.add_part(Transform3D.IDENTITY, PackedVector3Array([Vector3.ONE, Vector3.ZERO, Vector3.ZERO]),
		0.0, true, false), "a part without a trap is refused")


static func _movers(check: Callable, rng: RandomNumberGenerator) -> void:
	var differ := 0
	var asked := 0
	for i in ROUNDS:
		var table: Object = ClassDB.instantiate(&"GSSimTraps")
		var yaw := _yaw(rng)
		var from := _somewhere(rng, 9.0)
		var to := _somewhere(rng, 9.0)
		var period := rng.randf_range(1.0, 9.0)
		var phase := rng.randf()
		var speed := rng.randf_range(-180.0, 180.0)
		table.add_slide(yaw, from, to, period, phase)
		table.add_turntable(yaw, from, speed, phase)
		var frames := func(t: float) -> Array[Transform3D]:
			var weight := 0.5 - 0.5 * cos(TAU * (t / period + phase))
			return [Transform3D(yaw, from.lerp(to, weight)),
				Transform3D(yaw * Basis(Vector3.UP, deg_to_rad(phase + speed * t)), from)]
		var tick := rng.randi_range(0, 9000)
		var dt := 1.0 / 64.0
		var now: Array[Transform3D] = frames.call(float(tick) * dt)
		var next: Array[Transform3D] = frames.call(float(tick) * dt + dt)
		var native: Array[Transform3D] = table.mover_frames(float(tick) * dt)
		var at := _somewhere(rng, 9.0)
		for m in 2:
			asked += 2
			differ += int(native[m] != now[m])
			differ += int(table.carry_mover(m, at, tick, 64) != (next[m] * now[m].affine_inverse()) * at - at)
	check.call(differ == 0, "movers: the script's frame and carry on %d asks (%d differ)" % [asked, differ])


static func _course(rng: RandomNumberGenerator, table: Object) -> Array[Dictionary]:
	var traps: Array[Dictionary] = []
	for n in rng.randi_range(1, 8):
		var timing := {"delay": rng.randf_range(0.0, 0.8), "out": rng.randf_range(0.0, 0.6),
			"hold": -1.0 if rng.randf() < 0.2 else rng.randf_range(0.0, 2.0), "back": rng.randf_range(0.0, 1.0)}
		var zone := AABB(_somewhere(rng, 6.0), _size(rng))
		var parts: Array[Dictionary] = []
		table.add_trap(PackedFloat64Array([timing["delay"], timing["out"], timing["hold"], timing["back"]]), zone)
		for m in rng.randi_range(1, 4):
			var part := {"rest": Transform3D(_yaw(rng) * Basis(Vector3.RIGHT, deg_to_rad(rng.randf_range(-90.0, 90.0))),
				_somewhere(rng, 6.0)), "size": _size(rng), "spin": 0.0 if rng.randf() < 0.5 else rng.randf_range(-400.0, 400.0),
				"move": _somewhere(rng, 3.0), "push": Vector3.ZERO if rng.randf() < 0.5 else _somewhere(rng, 9.0),
				"lethal": rng.randf() < 0.6, "switched": rng.randf() < 0.3, "axis": rng.randi_range(-1, 2),
				"pivot": _somewhere(rng, 6.0), "degrees": rng.randf_range(-180.0, 180.0)}
			parts.append(part)
			table.add_part(part["rest"], PackedVector3Array([part["size"], part["move"], part["push"]]),
				part["spin"], part["lethal"], part["switched"])
			if part["axis"] >= 0:
				table.turn_part(AXES[part["axis"]], part["pivot"], part["degrees"])
		traps.append({"timing": timing, "zone": zone, "parts": parts})
	return traps


static func _extension(timing: Dictionary, seconds: float) -> float:
	if seconds < 0.0:
		return 0.0
	var t: float = seconds - timing["delay"]
	if t <= 0.0:
		return 0.0
	if t < timing["out"]:
		return smoothstep(0.0, 1.0, t / maxf(timing["out"], 0.0001))
	t -= timing["out"]
	if timing["hold"] < 0.0 or t < timing["hold"]:
		return 1.0
	t -= timing["hold"]
	if t < timing["back"]:
		return 1.0 - smoothstep(0.0, 1.0, t / maxf(timing["back"], 0.0001))
	return 0.0


static func _duration(timing: Dictionary) -> float:
	return INF if timing["hold"] < 0.0 else timing["delay"] + timing["out"] + timing["hold"] + timing["back"]


static func _since(fired: PackedInt32Array, index: int, seconds: float, rate: int) -> float:
	return -1.0 if fired[index] < 0 else seconds - float(fired[index]) / float(maxi(rate, 1))


static func _frame(part: Dictionary, timing: Dictionary, since: float) -> Transform3D:
	var e := _extension(timing, since)
	var running: float = 0.0 if since < 0.0 else clampf(since - timing["delay"], 0.0, _duration(timing) - timing["delay"])
	var at: Transform3D = part["rest"]
	if not is_zero_approx(part["spin"]) and running > 0.0:
		at.basis = at.basis * Basis(Vector3.UP, deg_to_rad(part["spin"] * running))
	if part["axis"] >= 0:
		var pivot: Vector3 = part["pivot"]
		var rotation := Basis(AXES[part["axis"]], deg_to_rad(part["degrees"] * e))
		at = Transform3D(rotation, pivot - rotation * pivot) * at
	at.origin += part["move"] * e
	return at


static func _lethal(traps: Array[Dictionary], kills: Array[Array], fired: PackedInt32Array, feet: Vector3, low: bool,
		tick: int, rate: int) -> int:
	var t := float(tick) / float(maxi(rate, 1))
	var top := feet + Vector3(0.0, (0.9 if low else 1.8) - RADIUS, 0.0)
	var bottom := feet + Vector3(0.0, RADIUS, 0.0)
	for index in traps.size():
		var timing: Dictionary = traps[index]["timing"]
		var since := _since(fired, index, t, rate)
		var e := _extension(timing, since)
		if fired[index] < 0 or e <= 0.0:
			continue
		for part: Dictionary in traps[index]["parts"]:
			if not part["lethal"] or (part["switched"] and e < 0.5):
				continue
			if _touches(bottom, top, _frame(part, timing, since), part["size"]):
				return index
	for box in kills:
		if _touches(bottom, top, box[0], box[1]):
			return -2
	return -1


static func _touches(bottom: Vector3, top: Vector3, frame: Transform3D, size: Vector3) -> bool:
	var inverse := frame.affine_inverse()
	var half := size * 0.5
	for step in 5:
		var local := inverse * bottom.lerp(top, float(step) / 4.0)
		var clamped := Vector3(clampf(local.x, -half.x, half.x), clampf(local.y, -half.y, half.y),
			clampf(local.z, -half.z, half.z))
		if local.distance_to(clamped) <= RADIUS:
			return true
	return false


static func _reach(traps: Array[Dictionary], fired: PackedInt32Array, feet: Vector3, tick: int, rate: int) -> int:
	for index in traps.size():
		var zone: AABB = traps[index]["zone"]
		if fired[index] >= 0 and float(tick - fired[index]) / float(maxi(rate, 1)) < _duration(traps[index]["timing"]) \
				and zone.has_point(feet + Vector3(0.0, 0.5, 0.0)):
			return index
	return -1


static func _push(traps: Array[Dictionary], fired: PackedInt32Array, feet: Vector3, low: bool, tick: int,
		rate: int) -> Vector3:
	var dt := 1.0 / float(maxi(rate, 1))
	var middle := feet + Vector3(0.0, (0.9 if low else 1.8) * 0.5, 0.0)
	var total := Vector3.ZERO
	for index in traps.size():
		var timing: Dictionary = traps[index]["timing"]
		var since := _since(fired, index, float(tick) * dt, rate)
		if fired[index] < 0 or _extension(timing, since) < 0.5:
			continue
		for part: Dictionary in traps[index]["parts"]:
			var push: Vector3 = part["push"]
			if push == Vector3.ZERO:
				continue
			var local := _frame(part, timing, since).affine_inverse() * middle
			var half: Vector3 = part["size"] * 0.5
			if absf(local.x) <= half.x and absf(local.y) <= half.y and absf(local.z) <= half.z:
				total += push * dt
	return total


static func _carry(traps: Array[Dictionary], fired: PackedInt32Array, trap: int, part: int, at: Vector3, tick: int,
		rate: int) -> Vector3:
	var dt := 1.0 / float(maxi(rate, 1))
	var t := float(tick) * dt
	var timing: Dictionary = traps[trap]["timing"]
	var spec: Dictionary = traps[trap]["parts"][part]
	var now := _frame(spec, timing, _since(fired, trap, t, rate))
	var next := _frame(spec, timing, _since(fired, trap, t + dt, rate))
	return (next * now.affine_inverse()) * at - at


static func _progress(route: PackedVector3Array, point: Vector3) -> int:
	var best := -1
	var nearest := INF
	for index in route.size():
		var at := route[index]
		var distance := Vector2(at.x - point.x, at.z - point.z).length() + 2.0 * absf(at.y - point.y)
		if distance < nearest:
			nearest = distance
			best = index
	return best


static func _yaw(rng: RandomNumberGenerator) -> Basis:
	return Basis(Vector3.UP, deg_to_rad(rng.randf_range(-360.0, 360.0)))


static func _size(rng: RandomNumberGenerator) -> Vector3:
	return Vector3(rng.randf_range(0.2, 6.0), rng.randf_range(0.2, 4.0), rng.randf_range(0.2, 6.0))


static func _somewhere(rng: RandomNumberGenerator, reach: float) -> Vector3:
	return Vector3(rng.randf_range(-reach, reach), rng.randf_range(-reach * 0.5, reach * 0.5), rng.randf_range(-reach, reach))
