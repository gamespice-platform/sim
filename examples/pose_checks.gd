extends RefCounted

## sim_selftest's checks of GSSimPoseBlend: a recorded row against the engine's own reads, and record -> apply
## putting the pose back. Each check goes to the suite's [param check] (ok, what, detail).

const BONES := 5


static func run(check: Callable) -> void:
	var poser: Object = ClassDB.instantiate(&"GSSimPoseBlend")
	var skeleton := _skeleton()
	var model := Node3D.new()
	model.transform = Transform3D(Basis(Vector3(0.3, 1.0, -0.2).normalized(), 0.7).scaled_local(Vector3(1.0, 1.1, 0.9)), Vector3(1.5, -2.25, 3.125))
	var roots := PackedInt32Array([0, 1])
	var want := _expected(skeleton, model, roots)

	var row: PackedFloat32Array = poser.call(&"record", skeleton, model, roots)
	check.call(row.to_byte_array() == want.to_byte_array(), "GSSimPoseBlend.record is the drawn pose, to the bit", "%s != %s" % [row, want])

	var drawn := model.transform
	model.transform = Transform3D.IDENTITY
	for i in BONES:
		skeleton.set_bone_pose_rotation(i, Quaternion.IDENTITY)
		skeleton.set_bone_pose_position(i, Vector3.ZERO)
	check.call(bool(poser.call(&"apply", skeleton, model, row, row, 0.0, roots)) and model.transform.is_equal_approx(drawn)
			and skeleton.get_bone_pose_position(1).is_equal_approx(Vector3(0.1, 1.0, 0.0)),
		"apply puts a recorded row back", str(model.transform))

	check.call((poser.call(&"record", null, model, roots) as PackedFloat32Array).is_empty(), "no skeleton records nothing")
	check.call((poser.call(&"record", skeleton, model, PackedInt32Array([BONES])) as PackedFloat32Array).is_empty(), "a root outside the skeleton records nothing")
	skeleton.free()
	model.free()


static func _skeleton() -> Skeleton3D:
	var skeleton := Skeleton3D.new()
	for i in BONES:
		skeleton.add_bone("b%d" % i)
		if i > 0:
			skeleton.set_bone_parent(i, i - 1)
		skeleton.set_bone_pose_rotation(i, Quaternion(Vector3(1.0, 0.5 * i, -0.25).normalized(), 0.3 + 0.4 * i))
		skeleton.set_bone_pose_position(i, Vector3(0.1 * i, 1.0, 0.0))
	return skeleton


## The layout GSHumanoidPoseRecord.record writes, read bone by bone.
static func _expected(skeleton: Skeleton3D, model: Node3D, roots: PackedInt32Array) -> PackedFloat32Array:
	var out := PackedFloat32Array([skeleton.get_bone_count()])
	var t := model.transform
	for v: Vector3 in [t.basis.x, t.basis.y, t.basis.z, t.origin]:
		out.append_array(PackedFloat32Array([v.x, v.y, v.z]))
	for i in skeleton.get_bone_count():
		var q := skeleton.get_bone_pose_rotation(i)
		out.append_array(PackedFloat32Array([q.x, q.y, q.z, q.w]))
	for i in roots:
		var p := skeleton.get_bone_pose_position(i)
		out.append_array(PackedFloat32Array([p.x, p.y, p.z]))
	return out
