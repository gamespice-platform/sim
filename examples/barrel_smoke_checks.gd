extends RefCounted

## sim_selftest's checks of GSSimBarrelSmoke. Each goes to the suite's [param check] (ok, what, detail).

const FRAME := 1.0 / 60.0


static func run(host: Node, check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimBarrelSmoke"):
		return
	var smoke: Object = ClassDB.instantiate(&"GSSimBarrelSmoke")
	var view := _mesh()
	var world := _mesh()
	smoke.call(&"configure", PackedFloat64Array([0.1, 0.1, 0.5, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0]))
	smoke.call(&"bind", view, world)
	var gun := Node3D.new()
	host.add_child(gun)
	var camera := Camera3D.new()
	host.add_child(camera)
	var muzzle := Transform3D(Basis.IDENTITY, Vector3(0, 0, -1))
	smoke.call(&"fired", gun, muzzle, 0, true, 1.0, true)
	smoke.call(&"frame", FRAME, camera)
	check.call(smoke.call(&"heat", gun) > 0.0 and smoke.call(&"count", true) == 0, "barrel smoke: one shot warms a barrel and leaves no smoke")
	for i in range(9):
		smoke.call(&"fired", gun, muzzle, 0, true, 1.0, true)
	for i in range(30):
		smoke.call(&"frame", FRAME, camera)
	var puffs: int = smoke.call(&"count", true)
	check.call(smoke.call(&"heat", gun) < 0.0 and puffs > 0, "barrel smoke: a hot barrel smokes with nothing fired", str(puffs))
	check.call(view.visible_instance_count == puffs and world.visible_instance_count <= 0, "barrel smoke: each layer is drawn in its own mesh",
			"%d %d" % [view.visible_instance_count, world.visible_instance_count])
	smoke.call(&"tune", 1.0, 4, Vector3.ZERO)
	for i in range(30):
		smoke.call(&"frame", FRAME, camera)
	check.call(smoke.call(&"count", true) <= 4, "barrel smoke: a limit holds", str(smoke.call(&"count", true)))
	var left := 1
	for i in range(60 * 30):
		left = smoke.call(&"frame", FRAME, camera)
	check.call(left == 0 and smoke.call(&"heat", gun) == 0.0 and view.visible_instance_count == 0, "barrel smoke: a cold barrel owes no more frames", str(left))
	smoke.call(&"fired", null, muzzle, 1, false, 1.0, false)
	check.call(smoke.call(&"count", false) > 0, "barrel smoke: a shot with no gun model still leaves its puff")
	smoke.call(&"fired", gun, muzzle, 0, true, 1.0, true)
	gun.free()
	smoke.call(&"frame", FRAME, camera)
	smoke.call(&"clear")
	check.call(smoke.call(&"count", false) == 0, "barrel smoke: a freed gun is no error, and clear forgets the rest")
	camera.free()


static func _mesh() -> MultiMesh:
	var mesh := MultiMesh.new()
	mesh.transform_format = MultiMesh.TRANSFORM_3D
	mesh.use_colors = true
	mesh.mesh = QuadMesh.new()
	return mesh
