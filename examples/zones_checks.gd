extends RefCounted

## GSSimCourseZones and GSSimHullVolumes against the scripts they stand in for (game-airdrift's
## `event_at` and the box tests of its map mechanics), on seeded points and boxes.

const POINTS := 4000
const FLOOR := -18.3
const FALL := 45.7
const TOLERANCE := 0.057


static func run(check: Callable) -> void:
	if not GSSim.has(&"course_zones") or not GSSim.has(&"hull_volumes"):
		return
	print("zones")
	_course(check)
	_volumes(check)


## Whole numbers half the time, so points land exactly on faces.
static func _point(rng: RandomNumberGenerator, span: float) -> Vector3:
	var p := Vector3(rng.randf_range(-span, span), rng.randf_range(-span, span), rng.randf_range(-span, span))
	return p.round() if rng.randf() < 0.5 else p


static func _course(check: Callable) -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 41
	var native: Object = ClassDB.instantiate(&"GSSimCourseZones")
	native.begin(FALL)
	var zones: Array[Array] = []  # [goal, sphere, from, to, radius]
	for i in 24:
		var from := _point(rng, 18.0)
		var to := from + _point(rng, 4.0) + Vector3.ONE * 3.0
		var radius := rng.randf_range(0.5, 3.0)
		var row := [i % 3 == 0, i % 4 == 0, from, to, radius]
		zones.append(row)
		if row[1]:
			native.add_sphere(row[0], from, radius)
		else:
			native.add_box(row[0], from, to)
	var at := PackedVector3Array()
	var moving := PackedVector3Array()
	for i in POINTS:
		at.append(_point(rng, 20.0))
		moving.append(Vector3(0.0, rng.randf_range(-50.0, 10.0), 0.0))
	var events: PackedByteArray = native.events(at, moving, FLOOR)
	var wrong := 0
	var seen := {}
	for i in POINTS:
		var want := _event(zones, at[i], moving[i])
		seen[want] = true
		if events.size() != POINTS or events[i] != want or native.event_of(at[i], moving[i], FLOOR) != want:
			wrong += 1
	check.call(seen.size() == 4, "the points meet every course event")
	check.call(wrong == 0, "course events match the script (%d differ)" % wrong)
	check.call(native.events(at, PackedVector3Array(), FLOOR).is_empty(), "lists of two lengths answer nothing")


static func _event(zones: Array[Array], p: Vector3, v: Vector3) -> int:
	if p.y < FLOOR:
		return 3
	if v.y < -FALL:
		return 2
	for goal: bool in [true, false]:
		for z: Array in zones:
			if z[0] == goal and _inside(z, p):
				return 1 if goal else 2
	return 0


static func _inside(z: Array, p: Vector3) -> bool:
	var from: Vector3 = z[2]
	var to: Vector3 = z[3]
	var radius: float = z[4]
	if z[1]:
		return p.distance_squared_to(from) <= radius * radius
	return p.x >= from.x and p.y >= from.y and p.z >= from.z and p.x < to.x and p.y < to.y and p.z < to.z


static func _volumes(check: Callable) -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 43
	var native: Object = ClassDB.instantiate(&"GSSimHullVolumes")
	native.begin(TOLERANCE)
	var kinds: Array[Array] = [[], [], []]  # each [box, stand]
	for i in 36:
		var box := AABB(_point(rng, 9.0), _point(rng, 2.0) + Vector3.ONE * 2.5)
		var stand := i % 3 == 1 or i % 6 == 2
		kinds[i % 3].append([box, stand])
		native.add_box(i % 3, box, stand)
	check.call(native.count() == 36 and not native.add_box(32, AABB(), false), "every volume is held, no kind past the last")
	var wrong := 0
	var met := 0
	for i in POINTS:
		var feet := _point(rng, 10.0)
		if i % 2 == 0:
			var under: AABB = kinds[1][rng.randi() % kinds[1].size()][0]
			feet.y = under.end.y + rng.randf_range(-0.1, 0.1)
		var hull := AABB(feet - Vector3(0.4, 0.04, 0.4), Vector3(0.8, 1.87, 0.8))
		var bits: int = native.touches(hull, feet, 0.4)
		for kind in 3:
			var first := -1
			var hits := PackedInt32Array()
			for k in kinds[kind].size():
				var box: AABB = kinds[kind][k][0]
				var stand: bool = kinds[kind][k][1]
				var on := _standing_on(box, feet, 0.4) if stand else box.intersects(hull)
				if on and not stand:
					hits.append(k)
				if on and first < 0:
					first = k
			met += 1 if first >= 0 else 0
			if (bits & (1 << kind) != 0) != (first >= 0) or native.first_on(kind, hull, feet, 0.4) != first \
					or native.hits(kind, hull) != hits:
				wrong += 1
	check.call(met > 100, "the bodies meet volumes (%d)" % met)
	check.call(wrong == 0, "touched and stood-on volumes match the script (%d differ)" % wrong)


static func _standing_on(box: AABB, feet: Vector3, reach: float) -> bool:
	if absf(feet.y - box.end.y) > TOLERANCE:
		return false
	return feet.x > box.position.x - reach and feet.x < box.end.x + reach \
		and feet.z > box.position.z - reach and feet.z < box.end.z + reach
