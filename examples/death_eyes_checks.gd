extends RefCounted

## GSSimDeathEyes against the same steps in script, to the bit: a posed bone and a rolling body, by a wall.

const MARGIN := 0.12
const ALL := 0xFFFFFFFF


static func run(check: Callable, host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimDeathEyes"):
		return
	print("death_eyes")
	var world := Node3D.new()
	host.add_child(world)
	var wall := StaticBody3D.new()
	var shape := CollisionShape3D.new()
	var box := BoxShape3D.new()
	box.size = Vector3(8.0, 8.0, 0.2)
	shape.shape = box
	wall.add_child(shape)
	wall.position = Vector3(0.0, 0.0, -0.6)
	world.add_child(wall)
	var skeleton := Skeleton3D.new()
	var bone := skeleton.add_bone("Head")
	skeleton.set_bone_rest(bone, Transform3D(Basis.IDENTITY, Vector3(0.0, 0.3, 0.0)))
	skeleton.reset_bone_poses()
	world.add_child(skeleton)
	await host.get_tree().physics_frame
	await host.get_tree().physics_frame
	var space := world.get_world_3d().direct_space_state
	var query := PhysicsRayQueryParameters3D.create(Vector3.ZERO, Vector3.ONE, ALL)
	var eyes: RefCounted = ClassDB.instantiate(&"GSSimDeathEyes")
	var rng := RandomNumberGenerator.new()
	rng.seed = 7
	var differ := 0
	var held := 0
	for i in 400:
		skeleton.transform = _random(rng)
		skeleton.set_bone_pose_rotation(bone, _random(rng).basis.get_rotation_quaternion())
		var offset := _random(rng)
		var before := _random(rng)
		var last := _random(rng)
		var fraction := rng.randf()
		var which := bone if i % 2 == 0 else -1
		var native: Transform3D = eyes.call(&"eye", skeleton, which, offset, before, last, fraction, space, query)
		var at: Transform3D = (skeleton.global_transform * skeleton.get_bone_global_pose(bone)) if which >= 0 \
			else before.interpolate_with(last, fraction)
		var out := at * offset
		query.from = at.origin
		query.to = out.origin
		var hit := space.intersect_ray(query)
		if not hit.is_empty():
			held += 1
			var point: Vector3 = hit["position"]
			var way := out.origin - at.origin
			out.origin = at.origin + way.normalized() * maxf((point - at.origin).length() - MARGIN, 0.0)
		if var_to_bytes(native) != var_to_bytes(out):
			differ += 1
	check.call(differ == 0 and held > 0, "the eye is the script's to the bit (%d of 400 differ, %d held off the wall)" % [differ, held])
	wall.position = Vector3(0.0, -0.1, 0.0)
	box.size = Vector3(8.0, 0.2, 8.0)
	await host.get_tree().physics_frame
	await host.get_tree().physics_frame
	var look := func(anchor: Skeleton3D, which: int, view: Transform3D) -> Transform3D:
		var offset := view if which >= 0 else Transform3D.IDENTITY
		return eyes.call(&"eye", anchor, which, offset, view, view, 1.0, space, query)
	_floor(check, look, skeleton, bone)
	await _shelf(check, look, skeleton, world)
	_trunk(check, look, skeleton, world, eyes)
	world.queue_free()


static func _floor(check: Callable, look: Callable, skeleton: Skeleton3D, bone: int) -> void:
	skeleton.transform = Transform3D(Basis.IDENTITY, Vector3(0.0, -0.35, 0.0))
	skeleton.set_bone_pose_rotation(bone, Quaternion.IDENTITY)
	var face_down := Transform3D(Basis(Vector3.RIGHT, -PI * 0.45), Vector3.ZERO)
	var lying: Transform3D = look.call(skeleton, bone, face_down)
	check.call(lying.origin.y > 0.19, "a head under the floor still looks from over it (%.2f m)" % lying.origin.y)
	check.call(-lying.basis.z.y > -0.27 and lying.basis.is_conformal(),
		"and looks along the floor, not into it (down %.2f)" % lying.basis.z.y)
	skeleton.transform = Transform3D(Basis.IDENTITY, Vector3(0.0, 1.5, 0.0))
	var falling: Transform3D = look.call(skeleton, bone, face_down)
	check.call(falling.basis.is_equal_approx(face_down.basis), "a head in the air keeps its view")
	# A face planted on the floor turns through straight down and beyond.
	skeleton.transform = Transform3D(Basis.IDENTITY, Vector3(0.0, -0.1, 0.0))
	var upright := true
	var furthest := 0.0
	var was := Quaternion.IDENTITY
	for degrees in range(0, 141, 2):
		var turned := Transform3D(Basis(Vector3.RIGHT, -deg_to_rad(float(degrees))), Vector3.ZERO)
		var seen: Transform3D = look.call(skeleton, bone, turned)
		var now := seen.basis.get_rotation_quaternion()
		upright = upright and seen.basis.y.y > 0.0 and seen.basis.is_conformal()
		if degrees > 0:
			furthest = maxf(furthest, rad_to_deg(was.angle_to(now)))
		was = now
	check.call(upright and furthest < 5.0, "a face tipping past straight down keeps its view up and steady (%.1f deg)" % furthest)


static func _shelf(check: Callable, look: Callable, skeleton: Skeleton3D, world: Node3D) -> void:
	var shelf := StaticBody3D.new()
	var plank := CollisionShape3D.new()
	var slab := BoxShape3D.new()
	slab.size = Vector3(4.0, 0.05, 4.0)
	plank.shape = slab
	shelf.add_child(plank)
	shelf.position = Vector3(0.0, 0.45, 0.0)
	world.add_child(shelf)
	await world.get_tree().physics_frame
	await world.get_tree().physics_frame
	var under := Transform3D(Basis.IDENTITY, Vector3(0.0, 0.2, 0.0))
	var below: Transform3D = look.call(skeleton, -1, under)
	check.call(below.origin.y < 0.42, "an eye under a shelf stays under it (%.2f m)" % below.origin.y)
	shelf.free()


static func _trunk(check: Callable, look: Callable, skeleton: Skeleton3D, world: Node3D, eyes: RefCounted) -> void:
	var trunk := Skeleton3D.new()
	trunk.add_bone("Hips")
	trunk.add_bone("Neck")
	trunk.set_bone_rest(1, Transform3D(Basis.IDENTITY, Vector3(0.0, 0.6, 0.0)))
	trunk.reset_bone_poses()
	trunk.position = Vector3(0.0, 1.5, 0.0)
	world.add_child(trunk)
	eyes.call(&"keep_out", trunk)
	var inside := Transform3D(Basis.IDENTITY, Vector3(0.1, 1.8, 0.0))
	var pushed: Transform3D = look.call(skeleton, -1, inside)
	check.call(pushed.origin.is_equal_approx(Vector3(0.3, 1.8, 0.0)),
		"an eye inside its own trunk is put beside it (%s)" % pushed.origin)
	var collar := Transform3D(Basis.IDENTITY, Vector3(0.1, 2.25, 0.0))
	var over: Transform3D = look.call(skeleton, -1, collar)
	check.call(over.origin.is_equal_approx(Vector3(0.3, 2.25, 0.0)),
		"and one just over the open neck is put beside it (%s)" % over.origin)
	var clear_of := Transform3D(Basis.IDENTITY, Vector3(0.5, 1.8, 0.0))
	var left: Transform3D = look.call(skeleton, -1, clear_of)
	check.call(left.origin.is_equal_approx(clear_of.origin), "and one clear of it stays (%s)" % left.origin)
	trunk.free()
	var after: Transform3D = look.call(skeleton, -1, inside)
	check.call(after.origin.is_equal_approx(inside.origin), "a body that is gone holds nothing out")


static func _random(rng: RandomNumberGenerator) -> Transform3D:
	var turn := Basis.from_euler(Vector3(rng.randf_range(-3.0, 3.0), rng.randf_range(-3.0, 3.0), rng.randf_range(-3.0, 3.0)))
	return Transform3D(turn, Vector3(rng.randf_range(-0.5, 0.5), rng.randf_range(-0.5, 0.5), rng.randf_range(-0.5, 0.5)))
