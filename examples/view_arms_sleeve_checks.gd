extends RefCounted

## sim_selftest's checks of GSSimViewArms.sleeve_glove, sleeve_plane and hold_cuts, each against the script spelling here
## (gs-player-char's _sleeve_plane and _hold_cuts), bit for bit. Each check goes to the suite's [param check] (ok, what, detail).
## The whole arms' parity is gs-player-char's people_view_arms_native_checks.gd.
const FRAMES := 400
const LAP := 0.011
const LOW := -0.06
## reach_pass flags, as reach_pass_checks.gd's: the right arm alone.
const RIGHT := 1


static func run(check: Callable, host: Node) -> void:
	_plane_parity(check, host)
	_cuts_parity(check, host)


static func _plane_parity(check: Callable, host: Node) -> void:
	var arms: Object = ClassDB.instantiate(&"GSSimViewArms")
	var body := MeshInstance3D.new()
	host.add_child(body)
	var hand := Node3D.new()
	host.add_child(hand)
	var glove := _chain(host, [Vector3.ZERO, Vector3(0.0, 0.02, 0.0)])
	var bind := Transform3D(Basis(Vector3.RIGHT, 0.3), Vector3(0.0, 0.01, 0.0))
	check.call(arms.sleeve_plane(0, body, LAP) == Vector4.ZERO, "GSSimViewArms.sleeve_plane cuts nothing without a glove", "")
	var given: bool = arms.sleeve_glove(0, hand, glove, 1, bind, LOW)
	check.call(given and not arms.sleeve_glove(2, hand, glove, 1, bind, LOW), "GSSimViewArms.sleeve_glove takes the two arms", "")
	var rng := RandomNumberGenerator.new()
	rng.seed = 20261226
	var differ := 0
	var off := 0
	for i: int in FRAMES:
		body.global_transform = Transform3D(Basis(_dir(rng), rng.randf_range(-3.0, 3.0)), _dir(rng) * rng.randf_range(0.0, 60.0))
		hand.global_transform = Transform3D(Basis(_dir(rng), rng.randf_range(-3.0, 3.0)).scaled_local(Vector3.ONE * rng.randf_range(0.9, 1.1)),
				body.global_position + _dir(rng))
		glove.set_bone_pose_rotation(1, Quaternion(_dir(rng), rng.randf_range(-1.4, 1.4)))
		var got: Vector4 = arms.sleeve_plane(0, body, LAP)
		var mouth := hand.global_transform * (glove.get_bone_global_pose(1) * bind)
		var way := mouth.basis.y.normalized()
		var frame := body.global_transform
		var normal := frame.basis.transposed() * way
		differ += int(got != Vector4(normal.x, normal.y, normal.z, way.dot(mouth * Vector3(0.0, LOW, 0.0) - frame.origin) + LAP))
		# Any point across the mouth lies the lap short of the plane.
		var point := frame.affine_inverse() * (mouth * Vector3(rng.randf_range(-0.1, 0.1), LOW, rng.randf_range(-0.1, 0.1)))
		off += int(absf(Vector3(got.x, got.y, got.z).dot(point) - got.w + LAP) > 0.0001)
	check.call(differ == 0 and off == 0, "the sleeve's plane is the script's, square across the mouth",
			"%d of %d differ, %d off the mouth" % [differ, FRAMES, off])
	for node: Node in [body, hand, glove]:
		node.queue_free()


static func _cuts_parity(check: Callable, host: Node) -> void:
	var spots: Array[Vector3] = [Vector3.ZERO, Vector3(0.2, 1.45, 0.0), Vector3(0.3, 0.0, 0.0), Vector3(0.28, 0.0, 0.0)]
	var rigs: Array[Array] = []
	var none := Vector3(NAN, NAN, NAN)
	# The elbow in the mesh's space: the forearm's rest origin under the upper arm's bind.
	var elbow := Vector3(0.5, 1.45, 0.0)
	for side: int in 2:
		var skeleton := _chain(host, spots)
		var figure := Node3D.new()
		host.add_child(figure)
		var mesh := MeshInstance3D.new()
		var skin := Skin.new()
		for bone: int in 4:
			skin.add_bind(bone, skeleton.get_bone_global_rest(bone).affine_inverse())
		mesh.skin = skin
		figure.add_child(mesh)
		rigs.append([skeleton, figure, mesh, ClassDB.instantiate(&"GSSimViewArms")])
	rigs[1][3].hold_cuts(PackedInt32Array([1, -1]), PackedVector3Array([elbow, Vector3.ZERO]),
			PackedFloat64Array([0.6, 0.0]), PackedInt32Array([2, -1]))
	var rng := RandomNumberGenerator.new()
	rng.seed = 20261227
	var differ := 0
	var cut := 0
	for i: int in 120:
		var target := Vector3(0.2, 1.45, 0.0) + Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, -0.1)).normalized() \
				* rng.randf_range(0.3, 0.9)
		var binds: Array[Transform3D] = []
		for rig: Array in rigs:
			var skeleton: Skeleton3D = rig[0]
			var mesh: MeshInstance3D = rig[2]
			skeleton.set_bone_pose_rotation(1, Quaternion.IDENTITY)
			skeleton.set_bone_pose_rotation(2, Quaternion.IDENTITY)
			rig[3].reach_pass(skeleton, rig[1], mesh, PackedInt32Array([1, 2, 3, -1, -1, -1]), Transform3D.IDENTITY, Transform3D.IDENTITY,
					Transform3D.IDENTITY, PackedVector3Array([target, none, none, Vector3.ZERO, Vector3.ZERO, Vector3(0.2, -1.0, 0.1), none,
					Vector3.ZERO, Vector3.DOWN, Vector3.ZERO, Vector3.ZERO]),
					PackedFloat64Array([0.0, 0.0, 0.0, 0.05, 1.5, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]), RIGHT)
			binds.append(mesh.skin.get_bind_pose(1))
		var want := binds[0]
		var rest: Vector3 = (rigs[0][0] as Skeleton3D).get_bone_rest(2).origin
		var by := want * elbow - rest
		if by.length_squared() >= 0.000001 and by.dot(rest) > 0.0:
			want.origin -= by * 0.6
			cut += 1
		differ += int(binds[1] != want)
	check.call(differ == 0 and cut > 0, "GSSimViewArms.hold_cuts keeps the cut at the shoulder as the script does",
			"%d of 120 differ, %d stretched" % [differ, cut])
	for rig: Array in rigs:
		(rig[0] as Node).queue_free()
		(rig[1] as Node).queue_free()


static func _chain(host: Node, spots: Array) -> Skeleton3D:
	var skeleton := Skeleton3D.new()
	host.add_child(skeleton)
	for i: int in spots.size():
		skeleton.add_bone("b%d" % i)
		if i > 0:
			skeleton.set_bone_parent(i, i - 1)
		skeleton.set_bone_rest(i, Transform3D(Basis.IDENTITY, spots[i]))
		skeleton.set_bone_pose_position(i, spots[i])
	return skeleton


static func _dir(rng: RandomNumberGenerator) -> Vector3:
	return Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, 1)).normalized()
