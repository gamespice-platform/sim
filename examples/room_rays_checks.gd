extends RefCounted

## GSSimRoomRays before one wall: distances, misses, the wrapping cursor and an excluded body.
## Its parity with the script it replaces is checked where the script lives (gs-audio's steps_native_parity).

const FAR := 40.0


static func run(check: Callable, host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimRoomRays"):
		return
	print("room_rays")
	var wall := StaticBody3D.new()
	var shape := CollisionShape3D.new()
	var box := BoxShape3D.new()
	box.size = Vector3(4.0, 4.0, 0.2)
	shape.shape = box
	wall.add_child(shape)
	wall.position = Vector3(500.0, 0.0, -5.1)
	host.add_child(wall)
	await host.get_tree().physics_frame
	await host.get_tree().physics_frame
	var space: PhysicsDirectSpaceState3D = wall.get_world_3d().direct_space_state
	var rays: RefCounted = ClassDB.instantiate(&"GSSimRoomRays")
	var none: Array[RID] = []
	var but: Array[RID] = [wall.get_rid()]
	var at := Vector3(500.0, 0.0, 0.0)
	var dirs := PackedVector3Array([Vector3.UP, Vector3.FORWARD, Vector3.BACK])
	var got: PackedFloat64Array = rays.call(&"cast", space, at, dirs, 1, 4, FAR, 1, none)
	check.call(got.size() == 4 and absf(got[0] - 5.0) < 0.001 and got[1] == -1.0 and got[2] == -1.0 and got[3] == got[0],
		"the rays go on from the cursor and wrap")
	var past: PackedFloat64Array = rays.call(&"cast", space, at, dirs, 1, 1, FAR, 1, but)
	check.call(past == PackedFloat64Array([-1.0]), "an excluded body is not heard")
	check.call((rays.call(&"cast", space, at, PackedVector3Array(), 0, 4, FAR, 1, none) as PackedFloat64Array).is_empty(), "no directions, no rays")
	wall.queue_free()
