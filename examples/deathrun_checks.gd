extends RefCounted
## A trap course's nodes placed by GSSimCoursePose, the carry and wind it gives a player, and GSSimCourseBots.


static func run(check: Callable) -> void:
	if not GSSim.has(&"deathrun"):
		return
	print("deathrun")
	_pose(check)
	_steer(check)


static func _pose(check: Callable) -> void:
	var table: Variant = ClassDB.instantiate(&"GSSimTraps")
	table.add_trap(PackedFloat64Array([0.5, 0.25, 1.0, 0.25]), AABB(Vector3(-1.0, 0.0, -6.0), Vector3(2.0, 2.0, 2.0)))
	var node := Node3D.new()
	var pose: Variant = ClassDB.instantiate(&"GSSimCoursePose")
	pose.setup(table)
	pose.add_trap(2.0, 0.0, 0.5)
	check.call(pose.add_part(0, 0, node, false, true), "a part joins its trap")
	check.call(not pose.add_part(3, 0, node, false, true), "and no other")
	var never := PackedInt32Array([-1])
	var pressed := PackedInt32Array([64])
	check.call(pose.pose(0.0, never, 64) == PackedInt32Array([0, 2]), "at rest: no lamp, button ready")
	check.call(pose.pose(1.0, never, 64).is_empty(), "at rest it is not drawn again")
	check.call(pose.pose(1.05, pressed, 64) == PackedInt32Array([0, 1]), "the tell lights the lamp, the button is spent")
	var at := Vector3(1.0, 2.0, 3.0)
	check.call(pose.moved(0, at, false, 70, pressed, 64) == at, "nothing underfoot and no wind moves nobody")
	node.free()


static func _steer(check: Callable) -> void:
	var bots: Variant = ClassDB.instantiate(&"GSSimCourseBots")
	var rules := PackedFloat64Array([6.4, 20.0, 1.25, 10.0])
	var ids := PackedInt64Array([1, 2])
	var at := PackedVector3Array([Vector3.ZERO, Vector3(0.0, 0.0, -9.5)])
	var still := PackedVector3Array([Vector3.ZERO, Vector3.ZERO])
	var grounded := PackedByteArray([1, 1])
	var goals := PackedInt32Array([0, 0])
	check.call(bots.steer(ids, at, still, grounded, goals, Vector2i(1, 64), rules, 1, null).is_empty(), "no route, no steps")
	bots.add_point(Vector3(0.0, 0.0, -10.0), 1.0, 1)
	bots.add_point(Vector3(5.0, 0.0, -10.0), 1.0, 0)
	var steps: PackedFloat64Array = bots.steer(ids, at, still, grounded, goals, Vector2i(1, 64), rules, 1, null)
	# The script's own yaw, not a typed 0.0: straight ahead it is atan2(-0.0, 10.0) = -0.0, and packed arrays compare to the bit.
	var toward := Vector3(0.0, 0.0, -10.0)
	var yaw := rad_to_deg(atan2(-toward.x, -toward.z))
	check.call(steps == PackedFloat64Array([yaw, 1.0, 1.0, 0.0, yaw, 1.0, 1.0, 1.0]), "one runs on, one has arrived: %s" % steps)
	check.call(bots.steer(ids, at, still, grounded, PackedInt32Array([0]), Vector2i(1, 64), rules, 1, null).is_empty(),
			"arrays of unlike length are refused")
