extends RefCounted

## GSSimZones, GSSimCourseLegs, GSSimCourseDeck and GSSimCourseWalk against the script they replace (mg-wipeout's
## `in_kill`, `teleport_at`, `checkpoint_at`, `transform_of`, `carry`, `tile_down` and its bots' `_leg_at`, `_next_point`
## and `_into_teleport`), on seeded pieces and paths. The game's `deck_verify` holds the rest of the deck to its script.

const ROUNDS := 200
const POINTS := 24
const LIFT := Vector3(0.0, 0.9, 0.0)
const REACH: Array[float] = [0.7, 0.6, 1.0]


static func run(check: Callable) -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 41
	if GSSim.has(&"zones"):
		print("zones")
		_zones(check, rng)
	if GSSim.has(&"course_legs"):
		print("legs")
		_legs(check, rng)
	if GSSim.has(&"course_deck"):
		print("deck")
		_deck(check, rng)
		_driven(check, rng)
	if GSSim.has(&"course_walk"):
		print("walk")
		_walk(check, rng)


static func _zones(check: Callable, rng: RandomNumberGenerator) -> void:
	var table: Object = ClassDB.instantiate(&"GSSimZones")
	var asked := 0
	var inside := 0
	var differ := 0
	for i in ROUNDS:
		table.clear()
		table.set_lift(1, LIFT)
		var groups: Array[Array] = [[], []]
		for n in rng.randi_range(1, 12):
			var group := rng.randi_range(0, 1)
			var at := _somewhere(rng, 6.0)
			var yaw := rng.randf_range(-360.0, 360.0) if rng.randf() < 0.7 else 90.0 * float(rng.randi_range(0, 3))
			var size := Vector3(rng.randf_range(0.5, 6.0), rng.randf_range(0.5, 4.0), rng.randf_range(0.5, 6.0))
			var low := -0.5 if group == 1 else size.y * 0.5 - 0.3
			var high := size.y if group == 1 else size.y * 0.5 + 1.0
			groups[group].append([at, yaw, size, low, high])
			table.add_zone(group, Basis(Vector3.UP, deg_to_rad(yaw)).inverse(), at, PackedFloat64Array([
				-size.x * 0.5, low, -size.z * 0.5, size.x * 0.5, high, size.z * 0.5]))
		var points := PackedVector3Array()
		for n in POINTS:
			points.append(_somewhere(rng, 7.0))
		# A zone's own corner: where rounding decides.
		for zone: Array in groups[0]:
			var size: Vector3 = zone[2]
			points.append(zone[0] + Basis(Vector3.UP, deg_to_rad(zone[1])) * Vector3(size.x * 0.5, size.y * 0.5, size.z * 0.5))
		var got: PackedInt32Array = table.first_in(points, PackedInt32Array([0, 1]))
		for p in points.size():
			for group in 2:
				var want := _first(groups[group], points[p] + LIFT if group == 1 else points[p])
				asked += 1
				inside += int(want >= 0)
				differ += int(got[p * 2 + group] != want)
	check.call(differ == 0, "first_in: the script's zone on %d asks (%d differ)" % [asked, differ])
	check.call(inside > asked / 50 and inside < asked, "the points reach both outcomes (%d of %d inside)" % [inside, asked])
	check.call(not table.add_zone(0, Basis.IDENTITY, Vector3.ZERO, PackedFloat64Array([1.0])), "bounds of one number are refused")


static func _first(zones: Array, point: Vector3) -> int:
	for i in zones.size():
		var zone: Array = zones[i]
		var size: Vector3 = zone[2]
		var local := Basis(Vector3.UP, deg_to_rad(zone[1])).inverse() * (point - (zone[0] as Vector3))
		if absf(local.x) <= size.x * 0.5 and absf(local.z) <= size.z * 0.5 and local.y >= float(zone[3]) and local.y <= float(zone[4]):
			return i
	return -1


static func _legs(check: Callable, rng: RandomNumberGenerator) -> void:
	var table: Object = ClassDB.instantiate(&"GSSimCourseLegs")
	var asked := 0
	var found := 0
	var differ := 0
	for i in ROUNDS:
		var from := PackedVector3Array()
		var to := PackedVector3Array()
		for n in rng.randi_range(0, 40):
			from.append(_somewhere(rng, 2.0))
			to.append(_somewhere(rng, 3.0))
		table.set_legs(0, from, to)
		for n in POINTS:
			var feet := _somewhere(rng, 2.0)
			var path := PackedVector3Array()
			for k in rng.randi_range(0, 8):
				path.append(_somewhere(rng, 3.0))
			var since := rng.randi_range(0, 3)
			var want := _leg_at(from, to, feet, path, since)
			asked += 1
			found += int(want >= 0)
			differ += int(int(table.leg_at(0, feet, path, PackedFloat64Array(REACH), since)) != want)
	check.call(differ == 0, "leg_at: the script's leg on %d asks (%d differ)" % [asked, differ])
	check.call(found > asked / 50 and found < asked, "the asks reach both outcomes (%d of %d found)" % [found, asked])


static func _leg_at(from: PackedVector3Array, to: PackedVector3Array, feet: Vector3, path: PackedVector3Array, since: int) -> int:
	for i in range(since, from.size()):
		var dx: float = from[i].x - feet.x
		var dz: float = from[i].z - feet.z
		if dx * dx + dz * dz < REACH[0] * REACH[0] and absf(from[i].y - feet.y) < REACH[2]:
			for point in path:
				if Vector2(point.x - to[i].x, point.z - to[i].z).length() < REACH[1] and absf(point.y - to[i].y) < REACH[2]:
					return i
	return -1


static func _somewhere(rng: RandomNumberGenerator, span: float) -> Vector3:
	return Vector3(rng.randf_range(-span, span), rng.randf_range(-1.0, 1.0), rng.randf_range(-span, span))


static func _deck(check: Callable, rng: RandomNumberGenerator) -> void:
	var deck: Object = ClassDB.instantiate(&"GSSimCourseDeck")
	var dt := 1.0 / 64.0
	var asked := 0
	var differ := 0
	for i in ROUNDS:
		deck.clear()
		deck.set_tick_rate(64)
		var from := _somewhere(rng, 20.0)
		var to := _somewhere(rng, 20.0)
		var yaw := Basis(Vector3.UP, deg_to_rad(rng.randf_range(-360.0, 360.0)))
		var period := rng.randf_range(1.0, 9.0)
		var phase := rng.randf()
		var speed := rng.randf_range(-120.0, 120.0)
		var added: bool = deck.add("mover", Transform3D(yaw, from), PackedFloat64Array([4.0, 1.0, 4.0, to.x, to.y, to.z, period, phase]))
		added = deck.add("turntable", Transform3D(yaw, from), PackedFloat64Array([6.0, speed, phase])) and added
		added = deck.add("tiles", Transform3D(yaw, from), PackedFloat64Array([4.0, 5.0, 2.0, 0.25, period, 0.4, float(i)])) and added
		check.call(added and deck.count() == 3, "three pieces are taken")
		for n in POINTS:
			var tick := rng.randi_range(0, 64 * 300)
			var t := float(tick) * dt
			var at := from + _somewhere(rng, 4.0)
			var now := [_mover(yaw, from, to, period, phase, t), _turntable(yaw, from, speed, phase, t)]
			var next := [_mover(yaw, from, to, period, phase, t + dt), _turntable(yaw, from, speed, phase, t + dt)]
			for piece in 2:
				asked += 2
				differ += int(deck.transform_at(piece, t) != now[piece])
				differ += int(deck.carry(piece, at, tick) != (next[piece] * now[piece].affine_inverse()) * at - at)
		# Asked for the first time, a grid gives every tile.
		var when := rng.randf_range(0.0, 300.0)
		var down := {}
		var triples: PackedFloat64Array = deck.tiles_changed(2, when)
		for k in range(0, triples.size(), 3):
			down[int(triples[k])] = triples[k + 1] > 0.0
		for index in 20:
			asked += 1
			var offset := float(_mix(i * 7919 + index * 104729) % 1000) / 1000.0
			differ += int(bool(down.get(index, false)) != (fposmod(when / period + offset, 1.0) < 0.4))
	check.call(differ == 0, "deck: the script's answer on %d asks (%d differ)" % [asked, differ])
	check.call(not deck.add("mover", Transform3D.IDENTITY, PackedFloat64Array([1.0])), "a mover of one number is refused")


## Every kind of moving node posed at once, against the lines the script poses each with.
static func _driven(check: Callable, rng: RandomNumberGenerator) -> void:
	var deck: Object = ClassDB.instantiate(&"GSSimCourseDeck")
	var differ := 0
	var refused := 0
	for i in ROUNDS:
		deck.clear()
		var nodes: Array[Node3D] = []
		for n in 5:
			nodes.append(Node3D.new())
		for n in 4:
			nodes[4].add_child(Node3D.new())
		var from := _somewhere(rng, 20.0)
		var to := _somewhere(rng, 20.0)
		var degrees := rng.randf_range(-360.0, 360.0)
		var yaw := Basis(Vector3.UP, deg_to_rad(degrees))
		var period := rng.randf_range(1.0, 9.0)
		var phase := rng.randf()
		var speed := rng.randf_range(-120.0, 120.0)
		var duty := rng.randf_range(0.0, 1.0)
		var belt := Vector3(3.0, rng.randf_range(0.2, 2.0), rng.randf_range(3.0, 12.0))
		deck.add("mover", Transform3D(yaw, from), PackedFloat64Array([4.0, 1.0, 4.0, to.x, to.y, to.z, period, phase]))
		refused += int(not deck.drive(0, nodes[0], "piece", PackedFloat64Array()))
		refused += int(not deck.drive(0, nodes[1], "spinner", PackedFloat64Array([speed, phase])))
		refused += int(not deck.drive(0, nodes[2], "pendulum", PackedFloat64Array([speed, period, phase])))
		refused += int(not deck.drive(0, nodes[3], "pusher", PackedFloat64Array([from.x, from.y, from.z, degrees, 3.0, period, phase, duty])))
		refused += int(not deck.drive(0, nodes[4], "slats", PackedFloat64Array([belt.y, belt.z, speed * 0.05])))
		for n in 8:
			var t := rng.randf_range(0.0, 300.0)
			deck.pose(t)
			var arms := Node3D.new()
			arms.rotation = Vector3(0.0, deg_to_rad(phase + speed * t), 0.0)
			var arm := Node3D.new()
			arm.rotation = Vector3(0.0, 0.0, deg_to_rad(speed) * sin(TAU * (t / period + phase)))
			var out := _ram(t, period, phase, duty) * 3.0
			differ += int(nodes[0].transform != _mover(yaw, from, to, period, phase, t))
			differ += int(nodes[1].transform != arms.transform)
			differ += int(nodes[2].transform != arm.transform)
			differ += int(nodes[3].transform != Transform3D(yaw, from + yaw * Vector3(0.0, 0.0, -out)))
			var spacing := belt.z / 4.0
			var run := fposmod(speed * 0.05 * t, spacing)
			for k in 4:
				var z := fposmod(-belt.z * 0.5 + float(k) * spacing - run + belt.z * 0.5, belt.z) - belt.z * 0.5
				differ += int((nodes[4].get_child(k) as Node3D).position != Vector3(0.0, belt.y * 0.5 + 0.03, z))
			arms.free()
			arm.free()
		for node in nodes:
			node.free()
	check.call(refused == 0, "every kind of moving node is taken (%d refused)" % refused)
	check.call(differ == 0, "pose: the script's place for every node (%d differ)" % differ)
	# Its nodes are gone by now, as after a course is torn down.
	deck.pose(1.0)
	var spare := Node3D.new()
	check.call(not deck.drive(0, spare, "spinner", PackedFloat64Array([1.0])), "a spinner of one number is refused")
	check.call(not deck.drive(99, spare, "piece", PackedFloat64Array()), "a piece that is not there is refused")
	spare.free()


static func _ram(t: float, period: float, phase: float, duty: float) -> float:
	var u := fposmod(t / period + phase, 1.0)
	duty = clampf(duty, 0.1, 0.8)
	if u < 0.08:
		return smoothstep(0.0, 1.0, u / 0.08)
	if u < duty:
		return 1.0
	var back := minf(0.2, 1.0 - duty)
	return 1.0 - smoothstep(0.0, 1.0, (u - duty) / back) if u < duty + back else 0.0


static func _mover(yaw: Basis, from: Vector3, to: Vector3, period: float, phase: float, t: float) -> Transform3D:
	return Transform3D(yaw, from.lerp(to, 0.5 - 0.5 * cos(TAU * (t / period + phase))))


static func _turntable(yaw: Basis, at: Vector3, speed: float, phase: float, t: float) -> Transform3D:
	return Transform3D(yaw * Basis(Vector3.UP, deg_to_rad(phase + speed * t)), at)


static func _mix(value: int) -> int:
	var x := (value ^ 0x5bd1e995) & 0x7fffffff
	x = ((x >> 15) ^ x) * 0x2c1b3c6d & 0x7fffffff
	x = ((x >> 12) ^ x) * 0x297a2d39 & 0x7fffffff
	return ((x >> 15) ^ x) & 0x7fffffff


static func _walk(check: Callable, rng: RandomNumberGenerator) -> void:
	var walk: Object = ClassDB.instantiate(&"GSSimCourseWalk")
	var asked := 0
	var found := 0
	var differ := 0
	for i in ROUNDS:
		var path := PackedVector3Array()
		var from := PackedVector3Array()
		var to := PackedVector3Array()
		for n in rng.randi_range(0, 6):
			path.append(_somewhere(rng, 2.0))
		for n in rng.randi_range(1, 6):
			from.append(_somewhere(rng, 4.0) if rng.randf() < 0.8 else Vector3.INF)
			to.append(_somewhere(rng, 4.0))
		walk.set_path(path)
		check.call(walk.set_teleports(from, to), "two lists of one length are taken")
		for n in POINTS:
			var feet := _somewhere(rng, 2.0)
			var target := to[rng.randi_range(0, to.size() - 1)] + _somewhere(rng, 0.4)
			var want := Vector3.INF
			for p in path:
				if Vector2(p.x - feet.x, p.z - feet.z).length() > 0.6 or absf(p.y - feet.y) > 1.0:
					want = p
					break
			var pad := -1
			for k in from.size():
				if from[k] != Vector3.INF and from[k].distance_to(target) > 3.0 \
						and Vector2(from[k].x - feet.x, from[k].z - feet.z).length() < 2.0 and to[k].distance_to(target) < 1.0:
					pad = k
					break
			asked += 2
			found += int(pad >= 0)
			differ += int(walk.next_point(feet) != want) + int(walk.teleport_at(target, feet) != pad)
	check.call(differ == 0, "walk: the script's answer on %d asks (%d differ)" % [asked, differ])
	check.call(found > 0, "the feet reach a teleport (%d of %d)" % [found, asked / 2])
	check.call(not walk.set_teleports(PackedVector3Array([Vector3.ZERO]), PackedVector3Array()), "lists of two lengths are refused")
