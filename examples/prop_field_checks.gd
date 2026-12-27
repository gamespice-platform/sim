extends RefCounted

## GSSimPropField on real bodies: a push, a shot, a barrel that sets off the next, the packets, a client's copy and a new
## round; and GSSimTraceMirror's moving bodies, which a moved prop must be found by. The rules are the crate's own tests.

const HIGH := Vector3(0.0, 400.0, 0.0)
const TICK := 1.0 / 60.0
const EXPLODE := {"damage": 150.0, "radius": 6.0, "force": 12.0}


static func run(check: Callable, host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimPropField"):
		return
	print("prop field")
	var world := Node3D.new()
	host.add_child(world)
	_box(world, StaticBody3D.new(), HIGH + Vector3(0.0, -0.5, 0.0), Vector3(80.0, 1.0, 80.0))
	await _play(check, host, world)
	if ClassDB.class_has_method(&"GSSimTraceMirror", &"add_mover"):
		_movers(check, world)
		await _rest(check, host, world)
	if ClassDB.class_has_method(&"GSSimPropField", &"crowd") and ClassDB.class_exists(&"GSSimHordeBodies"):
		_crowd(check, world)
	world.queue_free()


static func _box(world: Node3D, body: PhysicsBody3D, at: Vector3, size: Vector3) -> PhysicsBody3D:
	var shape := CollisionShape3D.new()
	var box := BoxShape3D.new()
	box.size = size
	shape.shape = box
	body.add_child(shape)
	body.position = at
	world.add_child(body)
	return body


static func _field(world: Node3D, client: bool) -> Array:
	var field: Object = ClassDB.instantiate(&"GSSimPropField")
	if client:
		field.call(&"follow")
	var bodies: Array[RigidBody3D] = []
	for i in 4:
		var body := _box(world, RigidBody3D.new(), HIGH + Vector3([0.0, 10.0, 13.0, -20.0][i], 0.4, 0.0), Vector3.ONE * 0.8) as RigidBody3D
		if client:
			body.collision_layer = 0
			body.collision_mask = 0
		var def := {"mass": 20.0, "health": 30.0, "half": Vector3.ONE * 0.4}
		if i == 1 or i == 2:
			def["explode"] = EXPLODE
		field.call(&"add", body, def)
		bodies.append(body)
	return [field, bodies]


static func _ticks(host: Node, field: Object, count: int, feet: PackedVector3Array, velocity: Vector3) -> Array[String]:
	var told: Array[String] = []
	for i in count:
		await host.get_tree().physics_frame
		var speeds := PackedVector3Array([velocity])
		if int(field.call(&"step", TICK, feet, speeds, PackedFloat64Array([0.4]), PackedFloat64Array([1.8]), Vector3.ZERO)) > 0:
			for e: Dictionary in field.call(&"events"):
				told.append("%s %d by %d" % [e["what"], e["id"], e["by"]])
	return told


static func _play(check: Callable, host: Node, world: Node3D) -> void:
	var made := _field(world, false)
	var field: Object = made[0]
	var bodies: Array[RigidBody3D] = made[1]
	var copied := _field(world, true)
	var copy: Object = copied[0]
	var shown: Array[RigidBody3D] = copied[1]
	var nobody := PackedVector3Array()
	await _ticks(host, field, 60, nobody, Vector3.ZERO)
	check.call(int(field.call(&"count")) == 4 and int(field.call(&"awake")) == 0, "props lie asleep until touched", str(field.call(&"awake")))
	for i in 40:
		await _ticks(host, field, 1, PackedVector3Array([HIGH + Vector3(-1.2 + i / 30.0, 0.0, 0.0)]), Vector3(2.0, 0.0, 0.0))
	check.call(bodies[0].position.x > 0.2, "a person pushes a prop along", str(bodies[0].position))
	var bytes: PackedByteArray = field.call(&"snapshot")
	check.call(int(copy.call(&"receive", bytes)) >= 0, "a joiner takes the snapshot", str(bytes.size()))
	for i in 20:
		copy.call(&"play", 0.05)
	check.call(shown[0].position.distance_to(bodies[0].position) < 0.1, "and has the prop where it went", "%s vs %s" % [shown[0].position, bodies[0].position])
	check.call(int(copy.call(&"receive", PackedByteArray([250, 1, 2]))) == -1, "a packet that is not one is refused", "")

	var there: bool = field.call(&"shot", 3, bodies[3].position + Vector3(0.0, 0.1, 0.4), Vector3.FORWARD, 10.0, 7)
	await _ticks(host, field, 5, nobody, Vector3.ZERO)
	check.call(there and bodies[3].position.z < -0.005 and is_equal_approx(field.call(&"health_of", 3), 20.0), "a shot costs health and pushes along its way",
			"%s, health %s" % [bodies[3].position, field.call(&"health_of", 3)])
	field.call(&"hurt", 1, 500.0, 9)
	var told: Array[String] = await _ticks(host, field, 60, nobody, Vector3.ZERO)
	check.call(told.has("exploded 1 by 9") and told.has("exploded 2 by 9"), "a barrel sets off the next, both to the shooter's credit", str(told))
	check.call(not bodies[1].visible and bodies[1].collision_layer == 0 and field.call(&"is_gone", 1), "a prop that is gone is solid to nothing", str(bodies[1].collision_layer))
	bytes = field.call(&"pack_events")
	copy.call(&"receive", bytes)
	var heard: Array[String] = []
	for i in 20:
		copy.call(&"play", 0.05)
		for e: Dictionary in copy.call(&"events"):
			heard.append("%s %d" % [e["what"], e["id"]])
	check.call(heard.has("exploded 1") and heard.has("exploded 2") and not shown[1].visible, "a client hears of both", str(heard))
	field.call(&"reset")
	await _ticks(host, field, 2, nobody, Vector3.ZERO)
	check.call(bodies[1].visible and bodies[1].collision_layer != 0 and absf(bodies[0].position.x) < 0.05, "a new round has them all back", str(bodies[0].position))


static func _movers(check: Callable, world: Node3D) -> void:
	var mirror: Object = ClassDB.instantiate(&"GSSimTraceMirror")
	mirror.call(&"build")
	var body := _box(world, RigidBody3D.new(), HIGH + Vector3(0.0, 20.0, 0.0), Vector3.ONE) as RigidBody3D
	body.freeze = true
	var from := HIGH + Vector3(0.0, 20.0, 5.0)
	var to := HIGH + Vector3(0.0, 20.0, -5.0)
	check.call(mirror.call(&"add_mover", body) and not mirror.call(&"add_mover", body), "a body goes into the mirror once", "")
	mirror.call(&"sync_dynamic")
	var met := not bool(mirror.call(&"clear", from, to, 1))
	body.position.x += 3.0
	mirror.call(&"sync_dynamic")
	var left: bool = mirror.call(&"clear", from, to, 1)
	var there := not bool(mirror.call(&"clear", from + Vector3(3.0, 0.0, 0.0), to + Vector3(3.0, 0.0, 0.0), 1))
	check.call(met and left and there, "a ray meets it where it is now", "%s %s %s" % [met, left, there])
	body.collision_layer = 0
	mirror.call(&"sync_dynamic")
	check.call(mirror.call(&"clear", from + Vector3(3.0, 0.0, 0.0), to + Vector3(3.0, 0.0, 0.0), 1), "one with no layer stops nothing", "")
	body.collision_layer = 1
	mirror.call(&"sync_dynamic")
	var taken: bool = mirror.call(&"remove_mover", body)
	mirror.call(&"sync_dynamic")
	check.call(taken and mirror.call(&"clear", from + Vector3(3.0, 0.0, 0.0), to + Vector3(3.0, 0.0, 0.0), 1), "one that is taken out is gone from it", str(taken))


## Props long at rest are not asked every tick, yet whatever stirs one shows at once.
static func _rest(check: Callable, host: Node, world: Node3D) -> void:
	var made := _field(world, false)
	var field: Object = made[0]
	var bodies: Array[RigidBody3D] = made[1]
	var mirror: Object = ClassDB.instantiate(&"GSSimTraceMirror")
	mirror.call(&"build")
	for body in bodies:
		mirror.call(&"add_mover", body)
	var nobody := PackedVector3Array()
	for i in 60:
		await _ticks(host, field, 1, nobody, Vector3.ZERO)
		mirror.call(&"sync_dynamic")
	var barrel := bodies[1].position
	var side := Vector3(0.0, 0.0, 3.0)
	var met := not bool(mirror.call(&"clear", barrel + side, barrel - side, 1))
	field.call(&"hurt", 1, 500.0, 9)
	await _ticks(host, field, 1, nobody, Vector3.ZERO)
	mirror.call(&"sync_dynamic")
	check.call(met and mirror.call(&"clear", barrel + side, barrel - side, 1), "a rested barrel that blew up stops no ray from that tick on", str(met))
	field.call(&"reset")
	mirror.call(&"sync_dynamic")
	check.call(not mirror.call(&"clear", barrel + side, barrel - side, 1), "and stops them again as the round starts", "")
	for i in 60:
		await _ticks(host, field, 1, nobody, Vector3.ZERO)
		mirror.call(&"sync_dynamic")
	var ball := _box(world, RigidBody3D.new(), bodies[3].position + Vector3(0.0, 0.1, 2.0), Vector3.ONE * 0.6) as RigidBody3D
	ball.mass = 60.0
	ball.linear_velocity = Vector3(0.0, 0.0, -10.0)
	var woke := -1
	var heard := -1
	for i in 60:
		await _ticks(host, field, 1, nobody, Vector3.ZERO)
		if woke < 0 and not bodies[3].sleeping:
			woke = i
		if heard < 0 and int(field.call(&"awake")) > 0:
			heard = i
	check.call(woke >= 0 and heard >= 0 and heard - woke <= 1, "one that another body knocks awake is read at once", "woke %d, read %d" % [woke, heard])
	ball.queue_free()


## A zombie walking at a prop that does not give, and one with nothing in its way.
static func _crowd(check: Callable, world: Node3D) -> void:
	var field: Object = _field(world, false)[0]
	var npcs: Array[RefCounted] = [RefCounted.new(), RefCounted.new()]
	var bodies: Array[CharacterBody3D] = []
	for z: float in [0.75, 6.0]:
		var body: CharacterBody3D = preload("res://examples/horde_bodies_checks.gd").Body.new()
		world.add_child(body)
		body.global_position = HIGH + Vector3(0.0, 0.0, z)
		body.set(&"wish", Vector3(0.0, 0.0, -2.0))
		bodies.append(body)
	var horde: Object = ClassDB.instantiate(&"GSSimHordeBodies")
	horde.call(&"enrol", npcs, bodies, PackedByteArray([1, 1]), PackedFloat64Array([0.1, 0.1]), 0.45)
	field.call(&"crowd", horde, TICK, 30.0, 1.0)
	check.call(not (bodies[0].get(&"prop_barred") as Vector3).is_finite(), "a zombie at a prop waits before it strikes", str(bodies[0].get(&"prop_barred")))
	for i in 30:
		field.call(&"crowd", horde, TICK, 30.0, 1.0)
	var health: float = field.call(&"health_of", 0)
	check.call((bodies[0].get(&"prop_barred") as Vector3).is_finite() and health < 29.0 and health > 0.0, "then tears at it", str(health))
	check.call(not (bodies[1].get(&"prop_barred") as Vector3).is_finite(), "one with nothing in its way does not", "")
	for i in 90:
		field.call(&"crowd", horde, TICK, 30.0, 1.0)
	check.call(field.call(&"is_gone", 0) and not (bodies[0].get(&"prop_barred") as Vector3).is_finite(), "until it breaks, and walks on", str(field.call(&"health_of", 0)))
	for body in bodies:
		body.free()
