extends RefCounted

## GSSimGunWall in a room with one wall and one character: depth, the bound's same answer, and the drawn share.
## Its parity with the script it replaces is checked where the script lives (fc-weapons' selftest).

const ALL := 0xFFFFFFFF
const REACH := 0.6
const MARGIN := 0.03


static func _body(world: Node3D, body: CollisionObject3D, size: Vector3, at: Vector3) -> void:
	var shape := CollisionShape3D.new()
	var box := BoxShape3D.new()
	box.size = size
	shape.shape = box
	body.add_child(shape)
	body.position = at
	world.add_child(body)


static func run(check: Callable, host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimGunWall"):
		return
	print("gun_wall")
	var world := Node3D.new()
	host.add_child(world)
	_body(world, StaticBody3D.new(), Vector3(4.0, 4.0, 0.2), Vector3(0.0, 0.0, -1.1))
	_body(world, CharacterBody3D.new(), Vector3(0.2, 0.2, 0.2), Vector3(0.0, 0.0, -0.4))
	await host.get_tree().physics_frame
	await host.get_tree().physics_frame
	var space := world.get_world_3d().direct_space_state
	var gun: RefCounted = ClassDB.instantiate(&"GSSimGunWall")
	var none: Array[RID] = []
	var row := {"reach": 1.0, "margin": MARGIN, "max": 0.34, "floor_look": 40.0, "cast": 0.08, "spread": 0.1,
		"impulse": 1.0, "lean": 1.0}
	var near := Transform3D(Basis.IDENTITY, Vector3(0.0, 0.0, -0.5))
	var far := Transform3D(Basis.IDENTITY, Vector3(0.0, 0.0, 2.0))
	var hit: PackedFloat64Array = gun.call(&"probe", space, near, REACH, ALL, true, none, Vector3.FORWARD, row, 0.1, false)
	var bound: PackedFloat64Array = gun.call(&"probe", space, near, REACH, ALL, true, none, Vector3.FORWARD, row, 0.1, true)
	# The rays meet the wall at 0.5 m; the swept ball stops up to a step of the engine's motion search before it.
	var deep := hit[0] - (REACH + MARGIN - 0.5)
	check.call(deep > -0.001 and deep < 0.01 and hit[3] > 0.99 and hit[4] > 0.0, "the probe is as deep as the wall is near (%.4f m over, %s)" % [deep, hit])
	check.call(hit == bound, "the bound changes no answer")
	var open: PackedFloat64Array = gun.call(&"probe", space, far, REACH, ALL, true, none, Vector3.FORWARD, row, 0.1, true)
	check.call(open[0] == 0.0 and open[4] == 0.0, "open air is no depth")
	var pose := PackedFloat64Array([1.0, 1.0, 1.0, 0.0, 0.0])
	var muzzle := Vector3(0.1, -0.1, -0.55)
	var turned: Basis = gun.call(&"barrel_turn", space, near, muzzle, row, pose, ALL, true, none, true)
	var held: Basis = gun.call(&"barrel_turn", space, far, muzzle, row, pose, ALL, true, none, true)
	check.call(turned != Basis.IDENTITY and held == Basis.IDENTITY, "a wall turns the barrel and open air does not")
	var points := PackedVector3Array([Vector3(0.0, 0.0, -2.0)])
	var share: float = gun.call(&"world_share", space, Vector3.ZERO, points, ALL, true, none)
	var body: float = gun.call(&"world_share", space, Vector3.ZERO, points, ALL, false, none)
	check.call(absf(share - 0.5) < 0.001 and absf(body - 0.15) < 0.001, "the share is the wall's, or the character's when it counts")
	world.queue_free()
