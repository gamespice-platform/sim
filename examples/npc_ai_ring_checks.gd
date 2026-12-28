extends RefCounted

## sim_selftest's checks of GSSimNpcAiRing against gs-npc-ai `GSNpcAiTactics` (mean_bearing, spread_bearings and
## ring_toward as `surround` runs them), restated here and compared to the bit over seeded rings.

const ROUNDS := 400


static func run(check: Callable) -> void:
	if not GSSim.has(&"npc_ai_ring"):
		return

	print("npc_ai_ring")
	var ring: Object = ClassDB.instantiate(&"GSSimNpcAiRing")
	var rng := RandomNumberGenerator.new()
	rng.seed = 2412
	var asked := 0
	var differ := 0

	for round_index in ROUNDS:
		var center := _at(rng, 60.0)
		var facing := Vector3.ZERO if round_index % 4 == 0 else Vector3.RIGHT.rotated(Vector3.UP, rng.randf_range(-PI, PI))
		var positions := PackedVector3Array()

		for i in rng.randi_range(1, 24):
			positions.append(center + _at(rng, 9.0))

		var shape := PackedFloat64Array([rng.randf(), rng.randf_range(0.5, 8.0), rng.randf_range(0.2, PI), rng.randf_range(0.0, 2.0)])

		for mine in positions.size():
			var here := center if round_index % 9 == 0 else positions[mine]
			var got: Vector3 = ring.call(&"place", center, positions, mine, here, facing, shape)
			asked += 1
			if var_to_bytes(got) != var_to_bytes(_place(center, positions, mine, here, facing, shape)):
				differ += 1

	check.call(differ == 0, "%d ring places equal the script's to the bit" % asked, str(differ))
	var pair := PackedVector3Array([Vector3.ONE, Vector3.ONE])
	var plain := PackedFloat64Array([0.0, 4.0, 0.5, 1.0])
	# Both wait on the bearing PI / 4: the first in the list takes the earlier half of the step, one outside the ring the middle.
	for spot: Array in [[0, -0.25, "a tie goes to the earlier waiter"], [1, 0.25, "and the later one takes the other side"],
			[-1, 0.0, "a waiter not in the ring is sent to the middle of the arc"]]:
		var got: Vector3 = ring.call(&"place", Vector3.ZERO, pair, spot[0], Vector3.ONE, Vector3.ZERO, plain)
		var heading: float = PI / 4.0 + spot[1]
		check.call(got.is_equal_approx(Vector3(cos(heading), 0.0, sin(heading)) * 4.0), spot[2], str(got))
	check.call(ring.call(&"place", Vector3.ZERO, pair, 0, Vector3.ONE, Vector3.ZERO, PackedFloat64Array()) == Vector3.INF,
		"a short shape is refused", "")


static func _at(rng: RandomNumberGenerator, reach: float) -> Vector3:
	return Vector3(rng.randf_range(-reach, reach), rng.randf_range(-2.0, 2.0), rng.randf_range(-reach, reach))


static func _place(center: Vector3, positions: PackedVector3Array, mine: int, here: Vector3, facing: Vector3, shape: PackedFloat64Array) -> Vector3:
	var sum := Vector2.ZERO
	for at in positions:
		var flat := Vector2(at.x - center.x, at.z - center.z)
		if flat.length_squared() > 0.0001:
			sum += flat.normalized()
	var focus := sum.angle() if sum.length_squared() > 0.0001 else 0.0
	if facing.length_squared() > 0.0001:
		focus = lerp_angle(focus, atan2(-facing.z, -facing.x), shape[0])

	var n := positions.size()
	var order: Array = []
	for i in n:
		var offset := positions[i] - center
		order.append([wrapf(atan2(offset.z, offset.x) - focus, -PI, PI), i])
	order.sort_custom(func(a: Array, b: Array) -> bool: return float(a[0]) < float(b[0]))
	var arc := minf(shape[2] * float(n - 1), TAU * 0.85)
	var gap := arc / float(n - 1) if n > 1 else 0.0
	var bearings := PackedFloat32Array()
	bearings.resize(n)
	for k in n:
		bearings[int(order[k][1])] = focus - arc * 0.5 + gap * float(k)

	var own_offset := here - center
	own_offset.y = 0.0
	var given := bearings[mine]
	var own := atan2(own_offset.z, own_offset.x) if own_offset.length_squared() > 0.0001 else given
	var heading := own + clampf(wrapf(given - own, -PI, PI), -shape[3], shape[3])
	return center + Vector3(cos(heading), 0.0, sin(heading)) * shape[1]
