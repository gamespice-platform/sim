extends RefCounted

## sim_selftest's checks of GSSimViewArms.reach_pass. Each check goes to the suite's [param check] (ok, what, detail).


## The whole reach on a three-bone arm built here against the same reach made of the staged calls (stretch, then reach_arm) on a twin,
## bit for bit through near and far targets, and reach_release puts every stretched bone back. The script it replaces lives on
## gs-player-char's GSPlayerViewArms, so its parity is proved there (people_view_arms_native_checks.gd).
const FRAMES := 300
const REACH := 1


static func run(check: Callable, host: Node) -> void:
	var whole := _arm(host)
	var staged := _arm(host)
	var figure := Node3D.new()
	host.add_child(figure)
	var pass_arms: Object = ClassDB.instantiate(&"GSSimViewArms")
	var stage_arms: Object = ClassDB.instantiate(&"GSSimViewArms")
	var bones := PackedInt32Array([1, 2, 3])
	var both := PackedInt32Array([1, 2, 3, -1, -1, -1])
	var pole := Vector3(0.2, -1.0, 0.1)
	var none := Vector3(NAN, NAN, NAN)
	var state := PackedFloat64Array([0.0, 0.0, -1.0, 0.0, 0.0])
	var rng := RandomNumberGenerator.new()
	rng.seed = 20261224
	var differ := 0
	var stretched := 0
	for i: int in FRAMES:
		var target := Vector3(0.2, 1.45, 0.0) + Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, -0.1)).normalized() \
				* rng.randf_range(0.3, 0.9)
		staged.reset_bone_poses()
		stage_arms.stretch(staged, bones, Transform3D.IDENTITY, target, PackedFloat64Array([0.05, 0.05, 1.5]))
		var want: PackedFloat64Array = stage_arms.reach_arm(staged, bones, Transform3D.IDENTITY, Transform3D.IDENTITY, Transform3D.IDENTITY,
				AABB(), PackedVector3Array([target, target, pole, Vector3.DOWN, Vector3.UP]), 5, 0.05, state)
		whole.set_bone_pose_rotation(1, Quaternion.IDENTITY)
		whole.set_bone_pose_rotation(2, Quaternion.IDENTITY)
		var out: Array = pass_arms.reach_pass(whole, figure, null, both, Transform3D.IDENTITY, Transform3D.IDENTITY, Transform3D.IDENTITY,
				PackedVector3Array([target, none, none, Vector3.ZERO, Vector3.ZERO, pole, none, Vector3(state[1], state[2], state[3]),
				Vector3.DOWN, Vector3.ZERO, Vector3.ZERO]),
				PackedFloat64Array([0.0, 0.0, 0.0, 0.05, 1.5, 1.0, 1.0, 0.0, 0.0, 1.0, state[0], state[4], 0.0, 0.0]), REACH)
		var got: PackedFloat64Array = out[0]
		var same := got.slice(3, 11) == want.slice(0, 8)
		for bone: int in whole.get_bone_count():
			same = same and whole.get_bone_pose(bone) == staged.get_bone_pose(bone)
		differ += int(not same)
		stretched += int(got[22] > 0.0)
		state = PackedFloat64Array([want[1], want[3], want[4], want[5], want[6]])
	check.call(differ == 0, "GSSimViewArms.reach_pass poses as its staged calls do", "%d of %d frames differ" % [differ, FRAMES])
	check.call(stretched > 0 and stretched < FRAMES, "the targets lie both within and past the arm", "%d stretched" % stretched)
	pass_arms.reach_release(whole)
	var back := true
	for bone: int in whole.get_bone_count():
		back = back and whole.get_bone_pose_position(bone) == whole.get_bone_rest(bone).origin
	check.call(back, "GSSimViewArms.reach_release puts the stretch back", "")
	for node: Node in [whole, staged, figure]:
		node.queue_free()


static func _arm(host: Node) -> Skeleton3D:
	var skeleton := Skeleton3D.new()
	host.add_child(skeleton)
	var spots: Array[Vector3] = [Vector3.ZERO, Vector3(0.2, 1.45, 0.0), Vector3(0.3, 0.0, 0.0), Vector3(0.28, 0.0, 0.0)]
	for i: int in spots.size():
		skeleton.add_bone("b%d" % i)
		if i > 0:
			skeleton.set_bone_parent(i, i - 1)
		skeleton.set_bone_rest(i, Transform3D(Basis.IDENTITY, spots[i]))
		skeleton.set_bone_pose_position(i, spots[i])
	return skeleton
