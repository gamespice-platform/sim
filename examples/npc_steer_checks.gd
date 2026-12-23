extends RefCounted

## sim_selftest's checks of GSSimNpcSteer against gs-npc `GSNpcBrain.steer_toward` and `face`, restated here:
## twin bodies, one steered by the call and one by the script, compared to the bit after every step.

const FLOOR_LAYER := 1 << 19
const STEPS := 40
const BODIES := 12


static func run(check: Callable, host: Node) -> void:
	if not GSSim.has(&"npc_steer"):
		return

	print("npc_steer")
	var steer: Object = ClassDB.instantiate(&"GSSimNpcSteer")
	var world := Node3D.new()
	host.add_child(world)
	_floor(world)
	var rng := RandomNumberGenerator.new()
	rng.seed = 1515
	var mine: Array = []
	var theirs: Array[Node3D] = []

	for i in BODIES:
		var at := Vector3(rng.randf_range(-20.0, 20.0), rng.randf_range(0.0, 3.0), rng.randf_range(-20.0, 20.0))
		mine.append(_body(world, i % 3, at))
		theirs.append(_body(world, i % 3, at))

	var differ := 0
	var steered := 0

	for step in STEPS:
		var targets := PackedVector3Array()
		var speeds := PackedFloat64Array()
		var deltas := PackedFloat64Array()

		for i in BODIES:
			targets.append(Vector3(rng.randf_range(-20.0, 20.0), rng.randf_range(-2.0, 2.0), rng.randf_range(-20.0, 20.0)))
			speeds.append(rng.randf_range(0.5, 9.0))
			deltas.append(rng.randf_range(0.004, 0.2))

		steered += int(steer.call(&"steer", mine, targets, speeds, deltas))

		for i in BODIES:
			_steer(theirs[i], targets[i], speeds[i], deltas[i])
			if var_to_bytes(_state(mine[i])) != var_to_bytes(_state(theirs[i])):
				differ += 1

	check.call(steered == STEPS * BODIES, "the call steers every body", str(steered))
	check.call(differ == 0, "%d native steps equal the script's to the bit" % (STEPS * BODIES), str(differ))
	var still: Vector3 = mine[2].global_position
	var one := PackedFloat64Array([1.0])
	check.call(steer.call(&"steer", [mine[2]], PackedVector3Array([still + Vector3.UP]), one, one) == 0
		and mine[2].global_position == still, "a target overhead moves nothing", str(mine[2].global_position))
	check.call(steer.call(&"steer", [null], PackedVector3Array([still]), one, one) == 0, "a null body is passed over", "")
	check.call(steer.call(&"steer", [mine[2]], PackedVector3Array(), one, one) == -1, "lists of different length are refused", "")

	if steer.has_method(&"steer_any"):
		_flat(check, steer, world, rng)

	host.remove_child(world)
	world.queue_free()


## `steer_any` on 2D twins, with a 3D body in the list.
static func _flat(check: Callable, steer: Object, world: Node3D, rng: RandomNumberGenerator) -> void:
	var solid := Node3D.new()
	world.add_child(solid)
	var mine: Array = [solid]
	var theirs: Array[Node2D] = []

	for i in BODIES * 2:
		var body: Node2D = CharacterBody2D.new() if i % 3 == 0 else (RigidBody2D.new() if i % 3 == 1 else Node2D.new())

		if body is PhysicsBody2D:
			(body as PhysicsBody2D).collision_layer = 0
			(body as PhysicsBody2D).collision_mask = 0

		body.position = Vector2(i / 2.0, 3.0) if i < BODIES else mine[i - BODIES + 1].position
		world.add_child(body)

		if i < BODIES:
			mine.append(body)
		else:
			theirs.append(body)

	var differ := 0
	var steered := 0

	for step in STEPS:
		var targets := PackedVector3Array([Vector3(90.0, 0.0, 90.0)])
		var speeds := PackedFloat64Array([1.0])
		var deltas := PackedFloat64Array([0.01])

		for i in BODIES:
			targets.append(Vector3(rng.randf_range(-20.0, 20.0), rng.randf_range(-2.0, 2.0), rng.randf_range(-20.0, 20.0)))
			speeds.append(rng.randf_range(0.5, 90.0))
			deltas.append(rng.randf_range(0.004, 0.2))

		steered += int(steer.call(&"steer_any", mine, targets, speeds, deltas))

		for i in BODIES:
			_steer_flat(theirs[i], targets[i + 1], speeds[i + 1], deltas[i + 1])
			if var_to_bytes(_state_flat(mine[i + 1])) != var_to_bytes(_state_flat(theirs[i])):
				differ += 1

	check.call(steered == STEPS * (BODIES + 1), "2D and 3D bodies are steered in one list", str(steered))
	check.call(differ == 0, "%d native 2D steps equal the script's to the bit" % (STEPS * BODIES), str(differ))
	var one := PackedFloat64Array([1.0])
	check.call(steer.call(&"steer", [mine[1]], PackedVector3Array([Vector3(50.0, 0.0, 50.0)]), one, one) == 0,
		"steer passes a 2D body over", "")


static func _state_flat(body: Node2D) -> Array:
	var speed := Vector2.ZERO

	if body is CharacterBody2D:
		speed = (body as CharacterBody2D).velocity
	elif body is RigidBody2D:
		speed = (body as RigidBody2D).linear_velocity

	return [body.global_transform, speed]


## `GSNpcBrain.steer_toward`'s 2D half, then `face`.
static func _steer_flat(body: Node2D, to: Vector3, speed: float, delta: float) -> void:
	var direction := to - Vector3(body.global_position.x, 0.0, body.global_position.y)
	direction.y = 0.0

	if direction.length() < 0.001:
		return

	direction = direction.normalized()
	var flat := Vector2(direction.x, direction.z)

	if body is RigidBody2D:
		(body as RigidBody2D).linear_velocity = flat * speed
	elif body is CharacterBody2D:
		(body as CharacterBody2D).velocity = flat * speed
		(body as CharacterBody2D).move_and_slide()
	else:
		body.global_position += flat * speed * delta

	body.global_rotation = flat.angle()


## A floor on a layer of its own, so nothing else in the suite's world is stood on.
static func _floor(world: Node3D) -> void:
	var ground := StaticBody3D.new()
	ground.collision_layer = FLOOR_LAYER
	ground.collision_mask = 0
	var shape := CollisionShape3D.new()
	var box := BoxShape3D.new()
	box.size = Vector3(200.0, 1.0, 200.0)
	shape.shape = box
	ground.add_child(shape)
	ground.position.y = -1.5
	world.add_child(ground)


## A walker, a rigid body or a plain node; on no layer, so twins pass through one another.
static func _body(world: Node3D, kind: int, at: Vector3) -> Node3D:
	var body: Node3D = CharacterBody3D.new() if kind == 0 else (RigidBody3D.new() if kind == 1 else Node3D.new())

	if body is PhysicsBody3D:
		(body as PhysicsBody3D).collision_layer = 0
		(body as PhysicsBody3D).collision_mask = FLOOR_LAYER
		var shape := CollisionShape3D.new()
		shape.shape = SphereShape3D.new()
		body.add_child(shape)

	body.position = at
	world.add_child(body)
	return body


static func _state(body: Node3D) -> Array:
	var speed := Vector3.ZERO

	if body is CharacterBody3D:
		speed = (body as CharacterBody3D).velocity
	elif body is RigidBody3D:
		speed = (body as RigidBody3D).linear_velocity

	return [body.global_transform, speed]


## `GSNpcBrain.steer_toward`'s 3D half, then `face`.
static func _steer(body: Node3D, to: Vector3, speed: float, delta: float) -> void:
	var direction := to - body.global_position
	direction.y = 0.0

	if direction.length() < 0.001:
		return

	direction = direction.normalized()

	if body is CharacterBody3D:
		var walker := body as CharacterBody3D
		var wanted := direction * speed
		walker.velocity.x = wanted.x
		walker.velocity.z = wanted.z

		if not walker.is_on_floor():
			walker.velocity.y -= 9.8 * delta
		else:
			walker.velocity.y = 0.0

		walker.move_and_slide()
	elif body is RigidBody3D:
		var rigid := body as RigidBody3D
		var pushed := direction * speed
		rigid.linear_velocity = Vector3(pushed.x, rigid.linear_velocity.y, pushed.z)
	else:
		body.global_position += direction * speed * delta

	var origin := body.global_position
	var target := origin + direction.normalized()

	if origin.is_finite() and not target.is_equal_approx(origin):
		body.look_at(target, Vector3.UP)
