extends RefCounted

## GSSimMovers against the script it replaces (GameSpice Map's [code]GSMapMoverNode._travel_at[/code] and
## [code]GSMapMoverSweep.any_near[/code]), on seeded doors, spinners and trains.

const ROUNDS := 200
const MOVERS := 12
const BODIES := 8


static func run(check: Callable) -> void:
	if not GSSim.has(&"movers"):
		return
	print("movers")
	var rng := RandomNumberGenerator.new()
	rng.seed = 47
	var table: Object = ClassDB.instantiate(&"GSSimMovers")
	table.resize(MOVERS)
	var travel_differ := 0
	var due_differ := 0
	var due := 0
	var still := 0
	for i in ROUNDS:
		var rate: int = [64, 66, 100, 20][i % 4]
		var tick := rng.randi_range(0, 4000)
		var rows: Array[PackedFloat64Array] = []
		for m in MOVERS:
			rows.append(_row(rng, tick))
			table.set_mover(m, rows[m])
		var feet := PackedVector3Array()
		var heights := PackedFloat32Array()
		var radii := PackedFloat32Array()
		for b in BODIES:
			feet.append(Vector3(rng.randf_range(-20, 20), rng.randf_range(-3, 3), rng.randf_range(-20, 20)))
			heights.append(rng.randf_range(1.0, 2.0))
			radii.append(rng.randf_range(0.2, 0.6))
		var ride := 0.15 if i % 3 != 0 else 0.0
		var pushes := i % 5 != 0
		var travels: PackedFloat64Array = table.travels(tick, rate)
		var expected := PackedInt32Array()
		for m in MOVERS:
			var now := _travel(rows[m], tick, rate)
			travel_differ += int(travels[m] != now)
			if now == _travel(rows[m], tick - 1, rate):
				still += 1
			elif _any_near(rows[m], feet, heights, radii, ride, pushes):
				expected.append(m)
		due += expected.size()
		due_differ += int(table.due(tick, rate, feet, heights, radii, ride, pushes) != expected)
	check.call(due > 100 and still > 100, "movers are pushing and standing still (%d and %d)" % [due, still])
	check.call(travel_differ == 0, "every mover's travel is the script's to the bit (%d differ)" % travel_differ)
	check.call(due_differ == 0, "the movers with somebody to push are the script's (%d rounds differ)" % due_differ)


static func _row(rng: RandomNumberGenerator, tick: int) -> PackedFloat64Array:
	var kind := rng.randi_range(0, 2)
	var speed := rng.randf_range(-3.0, 3.0)
	return PackedFloat64Array([kind, rng.randi_range(0, 1), rng.randf(), tick - rng.randi_range(0, 300),
			rng.randf_range(0.0, 5.0), rng.randf_range(-4.0, 4.0), speed, speed if rng.randf() < 0.3 else 0.0,
			rng.randf_range(-0.5, 2.0), rng.randf_range(-1.0, 30.0), rng.randi_range(0, 1),
			-1.0 if kind == 2 else rng.randf_range(0.0, 3.0), rng.randf_range(1.0, 1.2), rng.randf_range(0.5, 4.0),
			rng.randf_range(-20.0, 20.0), rng.randi_range(-2, 2), rng.randi_range(-20, 20)])


static func _travel(m: PackedFloat64Array, tick: int, rate: int) -> float:
	var dt := float(tick - int(m[3])) / float(rate)
	match int(m[0]):
		1:
			if m[8] <= 0.0 or m[7] == m[6]:
				return m[5] + m[6] * dt
			var dv := m[6] - m[7]
			var tr := absf(dv) / m[8]
			if dt >= tr:
				return m[5] + m[7] * tr + dv * 0.5 * tr + m[6] * (dt - tr)
			return m[5] + m[7] * dt + signf(dv) * m[8] * dt * dt * 0.5
		2:
			var s := m[5] + m[6] * float(tick - int(m[3])) / float(rate)
			if m[9] <= 0.0:
				return 0.0
			return fposmod(s, m[9]) if m[10] == 1.0 else clampf(s, 0.0, m[9])
	if m[2] == m[1] or m[4] <= 0.0:
		return m[2]
	var step := dt / m[4]
	return m[2] if step >= absf(m[2] - m[1]) else m[1] + signf(m[2] - m[1]) * step


static func _any_near(m: PackedFloat64Array, feet: PackedVector3Array, heights: PackedFloat32Array,
		radii: PackedFloat32Array, ride: float, pushes: bool) -> bool:
	if m[11] < 0.0:
		return true
	var centre := Vector3(m[14], m[15], m[16])
	for i in feet.size():
		var far := 0.0
		if ride > 0.0:
			far = m[12] * (m[13] + radii[i] + ride + 0.06)
		if pushes:
			far = maxf(far, m[12] * (m[13] + radii[i] * 1.415 + 0.01) + heights[i] + 0.05)
		far += m[11]
		if feet[i].distance_squared_to(centre) <= far * far:
			return true
	return false
