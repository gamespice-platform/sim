extends RefCounted

## sim_selftest's checks of GSSimViewArms.aim_hands, seat_hands and sway, each against the script spelling here, bit for bit
## over random grips. Each check goes to the suite's [param check] (ok, what, detail). GSPlayerViewArms' own parity is
## gs-player-char's people_view_arms_native_checks.gd.
const FRAMES := 400


static func run(check: Callable, host: Node) -> void:
	var arms: Object = ClassDB.instantiate(&"GSSimViewArms")
	var rng := RandomNumberGenerator.new()
	rng.seed = 20261225
	_sway(check, arms, rng)
	_aim(check, arms, rng)
	_seat(check, arms, rng, host)


static func _sway(check: Callable, arms: Object, rng: RandomNumberGenerator) -> void:
	var differ := 0
	for i: int in FRAMES:
		var phase := rng.randf_range(0.0, 900.0)
		var run := rng.randf()
		var step := run * 0.012
		var want := Vector3(cos(phase) * step * 0.5, sin(phase * 0.5) * 0.004 + absf(sin(phase)) * step, 0.0)
		if arms.sway(phase, run, 0.004, 0.012) != want:
			differ += 1
	check.call(differ == 0, "the walk sway is the script's", "%d of %d differ" % [differ, FRAMES])


static func _aim(check: Callable, arms: Object, rng: RandomNumberGenerator) -> void:
	var wrists := 0
	var fists := 0
	var free := 0
	for i: int in FRAMES:
		var view := _view(rng)
		var points := PackedVector3Array()
		points.resize(17)
		points[0] = view * _near(rng)
		points[1] = view * _near(rng)
		for at: int in [2, 3, 4, 5, 7, 8, 9, 10]:
			points[at] = _dir(rng)
		for at: int in [6, 11, 12, 14, 15, 16]:
			points[at] = _dir(rng) * 0.1
		points[13] = Vector3.INF if i % 5 == 0 else _near(rng)
		var numbers := PackedFloat64Array([0.9, 1.1, 0.8, 0.3, 1.5, 1.0 / 60.0, rng.randf() * 1.2, rng.randf()])
		var s := 0.9 * view.basis.get_scale().y
		var right := points[0] - _frame(points, 2) * (points[6] * s * 1.1)
		var c := points[11]
		var left := points[1] - _frame(points, 7) * (Vector3(-c.x, c.y, c.z) * s * 0.8)
		right = _deep(view, right, 0.3)
		left = _deep(view, left, 0.3)
		var out: PackedVector3Array = arms.aim_hands(view, points, numbers, 3)
		if out[0] != right or out[1] != left or out[2] != right or out[3].is_finite():
			wrists += 1
		out = arms.aim_hands(view, points, numbers, 5)
		var local := view.affine_inverse() * right
		var rest := points[13].lerp(local, 1.0 - exp(-1.5 * numbers[5])) if points[13].is_finite() else local
		var r := clampf(numbers[6], 0.0, 1.0)
		var swing := -sin(TAU * numbers[7]) * r
		var breath := points[12] * 0.5
		if out[2] != view * (local - points[14] * swing + breath) or out[4] != rest \
				or out[3] != view * (Vector3(-rest.x, rest.y, rest.z) + points[14] * swing + breath):
			fists += 1
		out = arms.aim_hands(view, points, numbers, 9)
		if out[1].is_finite() or out[3] != view * (points[15] + points[16] * -sin(TAU * numbers[7]) * r + Vector3(0.0, -0.3, 0.1) * (1.0 - r)):
			free += 1
	check.call(wrists == 0, "both wrists go where the script puts them", "%d of %d differ" % [wrists, FRAMES])
	check.call(fists == 0, "the unarmed fists rest and pump as the script's", "%d of %d differ" % [fists, FRAMES])
	check.call(free == 0, "the free fist pumps as the script's", "%d of %d differ" % [free, FRAMES])


static func _seat(check: Callable, arms: Object, rng: RandomNumberGenerator, host: Node) -> void:
	var skeleton := Skeleton3D.new()
	host.add_child(skeleton)
	for bone: int in 2:
		skeleton.add_bone("b%d" % bone)
	skeleton.set_bone_parent(1, 0)
	var hands: Array[Node3D] = [Node3D.new(), Node3D.new()]
	for hand: Node3D in hands:
		host.add_child(hand)
	var differ := 0
	var shrunk := 0
	for i: int in FRAMES:
		var view := _view(rng)
		skeleton.global_transform = view
		skeleton.set_bone_pose_position(0, _near(rng) * 0.5)
		skeleton.set_bone_pose_position(1, _near(rng) * 0.5)
		var points := PackedVector3Array()
		for at: int in 8:
			points.append(_dir(rng))
		var fold := rng.randf()
		var cycle := rng.randf()
		var life: float = arms.seat_hands(skeleton, hands[0], hands[1], view, Vector2i(0, 1), points,
				PackedFloat64Array([0.9, 1.1, 0.8, fold, cycle, 1.0]))
		var s := 0.9 * view.basis.get_scale().y
		var sizes: Array[float] = [s * 1.1, s * maxf(1.0 - smoothstep(0.0, 1.0, fold), 0.001) * lerpf(1.0, 0.55, cycle) * 0.8]
		var most_life := 0.0
		for slot: int in 2:
			var at := skeleton.global_transform * skeleton.get_bone_global_pose(slot).origin
			var most := maxf((view.affine_inverse() * at).length(), 0.001) / 0.4 * view.basis.get_scale().y
			if sizes[slot] > most:
				most_life = maxf(most_life, sizes[slot] / most)
			if hands[slot].global_transform != Transform3D(_frame(points, slot * 4) * minf(sizes[slot], most), at):
				differ += 1
		if life != most_life:
			differ += 1
		shrunk += int(life > 0.0)
	check.call(differ == 0 and shrunk > 0, "the hands sit on the wrists as the script's", "%d differ, %d frames shrunk one" % [differ, shrunk])
	for node: Node in [hands[0], hands[1], skeleton]:
		node.queue_free()


static func _dir(rng: RandomNumberGenerator) -> Vector3:
	return Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, 1)).normalized()


## A point in front of the eye, near enough that some need moving out.
static func _near(rng: RandomNumberGenerator) -> Vector3:
	return Vector3(rng.randf_range(-0.3, 0.3), rng.randf_range(-0.3, 0.1), rng.randf_range(-0.7, -0.1))


static func _view(rng: RandomNumberGenerator) -> Transform3D:
	return Transform3D(Basis(_dir(rng), rng.randf_range(-3, 3)).scaled(Vector3.ONE * rng.randf_range(0.5, 1.5)), _dir(rng) * 20.0)


static func _deep(view: Transform3D, p: Vector3, least: float) -> Vector3:
	var depth := -(view.affine_inverse() * p).z
	return p + -view.basis.z.normalized() * (least - depth) if depth < least else p


## GSViewHandPoses.frame of [param points] from [param at]: forward, up, palm, fingers.
static func _frame(points: PackedVector3Array, at: int) -> Basis:
	var f := points[at].normalized()
	var u := points[at + 1].normalized() - f * points[at + 1].normalized().dot(f)
	if u.length() < 0.1:
		var ref := Vector3.UP if absf(f.y) < 0.9 else Vector3.BACK
		u = ref - f * ref.dot(f)
	u = u.normalized()
	if not f.is_normalized() or not u.is_normalized():
		return Basis.IDENTITY
	var r := f.cross(u)
	var p := points[at + 2]
	var palm := (r * p.x + u * p.y + f * p.z).normalized()
	var g := points[at + 3]
	var along := r * g.x + u * g.y + f * g.z
	var fingers := (along - palm * along.dot(palm)).normalized()
	if not fingers.is_normalized():
		fingers = (f - palm * f.dot(palm)).normalized()
	return Basis(fingers.cross(palm), fingers, palm)
