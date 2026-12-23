extends RefCounted

## GSSimZones and GSSimCourseLegs against the script they replace (mg-wipeout's `in_kill`, `teleport_at`, `checkpoint_at`
## and its bots' `_leg_at`), on seeded turned boxes and paths.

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
