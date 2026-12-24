extends RefCounted

## GSSimAirPose against the script it stands in for (GameSpice Player Char's `GSHumanoidPoseMath._air_pose`): bit for bit.

const PARENTS: PackedInt32Array = [-1, 0, 1, 2, 3, 2, 5, 0, 0, 7, 0, 0]
## Thigh, knee, foot and pole of each leg: the feet hang off the root, the left one with a toe under it.
const BONES: PackedInt32Array = [3, 4, 7, 8, 5, 6, 10, 11]
const TOES := 0.6
const ROUNDS := 200


static func run(check: Callable) -> void:
	if not GSSim.has(&"air_pose"):
		return
	print("air_pose")
	var native: Object = ClassDB.instantiate(&"GSSimAirPose")
	var rng := RandomNumberGenerator.new()
	rng.seed = 1224
	var same := 0
	for i in ROUNDS:
		var rest := _globals(_random(rng))
		var locals := _random(rng)
		var legs := Vector4(rng.randf_range(-90, 90), rng.randf_range(-120, 90), rng.randf_range(-90, 90), rng.randf_range(-120, 90))
		var bones := BONES.duplicate()
		if i % 5 == 1:
			bones[rng.randi_range(0, 7)] = -1
		same += int(native.call(&"pose", locals, rest, PARENTS, bones, legs, TOES) == _pose(locals, rest, bones, legs))
	check.call(same == ROUNDS, "pose: the script's, bit for bit (%d of %d)" % [same, ROUNDS])
	var some := _random(rng)
	var short: Array = native.call(&"pose", some, some.slice(1), PARENTS, BONES, Vector4.ONE, TOES)
	check.call(short.is_empty(), "pose: lists that do not fit give nothing")
	var stray: Array = native.call(&"pose", some, some, PARENTS, PackedInt32Array([3, 4, 7, 99, 5, 6, 10, 11]), Vector4.ONE, TOES)
	check.call(stray.is_empty(), "pose: a bone the rig lacks gives nothing")


static func _random(rng: RandomNumberGenerator) -> Array:
	var out := []
	for i in PARENTS.size():
		var axis := Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, 1)).normalized()
		out.append(Transform3D(Basis(axis, rng.randf_range(-3, 3)), Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, 1))))
	return out


static func _globals(locals: Array) -> Array:
	var out := []
	for i in locals.size():
		out.append(locals[i] if PARENTS[i] < 0 else (out[PARENTS[i]] as Transform3D) * (locals[i] as Transform3D))
	return out


static func _pose(locals: Array, rest: Array, bones: PackedInt32Array, legs: Vector4) -> Array:
	var g := _globals(locals)
	for right in 2:
		var knee := bones[right * 4 + 1]
		var foot := bones[right * 4 + 2]
		if knee < 0 or foot < 0:
			continue
		var thigh := deg_to_rad(legs[right * 2])
		var shin := deg_to_rad(legs[right * 2 + 1])
		var lower: float = (rest[foot].origin - rest[knee].origin).length()
		_place(g, bones.slice(right * 4, right * 4 + 4), Vector3(0.0, -cos(thigh), sin(thigh)), Vector3(0.0, -cos(shin), sin(shin)), lower)
		_move(g, foot, _about(g[foot].origin, Basis(Vector3.RIGHT, -shin * TOES)))
	var out := []
	for i in g.size():
		out.append(g[i] if PARENTS[i] < 0 else (g[PARENTS[i]] as Transform3D).affine_inverse() * (g[i] as Transform3D))
	return out


static func _place(g: Array, leg: PackedInt32Array, thigh_dir: Vector3, shin_dir: Vector3, shin: float) -> void:
	if leg[0] < 0:
		return
	var shin_was: Vector3 = g[leg[2]].origin - g[leg[1]].origin
	var knee_was: Vector3 = g[leg[1]].origin
	var foot_was: Vector3 = g[leg[2]].origin
	var turned := _turn(g, leg[0], g[leg[1]].origin - g[leg[0]].origin, thigh_dir)
	var _k := _turn(g, leg[1], turned * shin_was, shin_dir)
	var ankle: Vector3 = g[leg[1]].origin + shin_dir.normalized() * shin
	_move(g, leg[2], Transform3D(Basis.IDENTITY, ankle - foot_was))
	if leg[3] >= 0:
		_move(g, leg[3], Transform3D(Basis.IDENTITY, g[leg[1]].origin - knee_was))


static func _turn(g: Array, bone: int, from: Vector3, to: Vector3) -> Basis:
	var a := from.normalized()
	var b := to.normalized()
	if a.is_zero_approx() or b.is_zero_approx() or a.is_equal_approx(b):
		return Basis.IDENTITY
	var turn := Basis(Quaternion(a, b))
	_move(g, bone, _about(g[bone].origin, turn))
	return turn


static func _move(g: Array, bone: int, by: Transform3D) -> void:
	for i in g.size():
		var j := i
		while j >= 0 and j != bone:
			j = PARENTS[j]
		if j == bone:
			g[i] = by * (g[i] as Transform3D)


static func _about(at: Vector3, basis: Basis) -> Transform3D:
	return Transform3D(Basis.IDENTITY, at) * Transform3D(basis, Vector3.ZERO) * Transform3D(Basis.IDENTITY, -at)
