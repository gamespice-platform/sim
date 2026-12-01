extends RefCounted

## sim_selftest's checks of GSSimViewArms.reach_arm. Each check goes to the suite's [param check] (ok, what, detail).


## GSSimViewArms.reach_arm on a three-bone arm built here: the hand it writes to the skeleton lands on every target in reach,
## stops a full arm short of one past it, and the same call from the same pose twice poses the same. The script reach it replaces lives on
## gs-player-char's GSPlayerViewArms node, so its bit parity is proved there (tools/view_arms_bench.tscn --native 0|1 digests).
const REACH_CASES := 500


static func run(check: Callable, host: Node) -> void:
	var skeleton := Skeleton3D.new()
	host.add_child(skeleton)
	var spots: Array[Vector3] = [Vector3.ZERO, Vector3(0.2, 1.45, 0.0), Vector3(0.3, 0.0, 0.0), Vector3(0.28, 0.0, 0.0)]
	for i: int in spots.size():
		skeleton.add_bone("b%d" % i)
		if i > 0:
			skeleton.set_bone_parent(i, i - 1)
		skeleton.set_bone_rest(i, Transform3D(Basis.IDENTITY, spots[i]))
		skeleton.set_bone_pose_position(i, spots[i])
	var shoulder := spots[1]
	var full := 0.58
	var native: Object = ClassDB.instantiate(&"GSSimViewArms")
	var bones := PackedInt32Array([1, 2, 3])
	var far_box := AABB(Vector3(100, 100, 100), Vector3.ONE)
	var state := PackedFloat64Array([0.0, 0.0, -1.0, 0.0, 0.0])
	var rng := RandomNumberGenerator.new()
	rng.seed = 20261201
	var landed := 0
	var short := 0
	var same := 0
	var first_miss := ""
	for i: int in REACH_CASES:
		var dir := Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, -0.1)).normalized()
		var past := i % 5 == 0
		var target := shoulder + dir * full * (rng.randf_range(1.1, 1.6) if past else rng.randf_range(0.3, 0.95))
		var vecs := PackedVector3Array([target, target, Vector3(0, -1, 0), Vector3(0, -1, 0), Vector3.UP])
		skeleton.reset_bone_poses()
		var out: PackedFloat64Array = native.reach_arm(skeleton, bones, Transform3D.IDENTITY, Transform3D.IDENTITY, Transform3D.IDENTITY,
				far_box, vecs, 0, 0.0, state)
		var hand := skeleton.get_bone_global_pose(3).origin
		skeleton.reset_bone_poses()
		var again: PackedFloat64Array = native.reach_arm(skeleton, bones, Transform3D.IDENTITY, Transform3D.IDENTITY, Transform3D.IDENTITY,
				far_box, vecs, 0, 0.0, state)
		if again == out and skeleton.get_bone_global_pose(3).origin == hand:
			same += 1
		var gap := hand.distance_to(target)
		if past:
			if absf(gap - (shoulder.distance_to(target) - full)) < 0.002 and absf(out[7] - gap) < 0.001:
				short += 1
			elif first_miss == "":
				first_miss = "case %d past reach: gap %.4f, returned %.4f" % [i, gap, out[7]]
		elif gap < 0.001 and out[7] < 0.001:
			landed += 1
		elif first_miss == "":
			first_miss = "case %d in reach: hand %s target %s, returned gap %.4f" % [i, hand, target, out[7]]
	var past_cases := REACH_CASES / 5
	check.call(landed == REACH_CASES - past_cases, "%d targets in reach: the written hand lands on each" % (REACH_CASES - past_cases), first_miss)
	check.call(short == past_cases, "%d targets past reach: the hand stops a full arm along the line, gap returned" % past_cases, first_miss)
	check.call(same == REACH_CASES, "the same reach from the rest pose twice poses and returns the same", "%d of %d" % [same, REACH_CASES])
	skeleton.queue_free()
