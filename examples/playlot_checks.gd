extends RefCounted

## GSSimPlaylot against the plain loops game-playlot runs without it, on stand-ins for its props, players and doors.

const ROUNDS := 60
const LIMIT_SQ := 24.5


class Held:
	extends RefCounted
	var node: Node = null


class Spot:
	extends RefCounted
	var velocity := Vector3.ZERO


class Mover:
	extends RefCounted
	var state: Spot = null


class Walker:
	extends RefCounted
	var controller: Mover = null


static func run(check: Callable) -> void:
	if not GSSim.has(&"playlot"):
		return
	print("playlot")
	var native: Object = ClassDB.instantiate(&"GSSimPlaylot")
	var rng := RandomNumberGenerator.new()
	rng.seed = 17
	_bodies(check, native, rng)
	_walkers(check, native, rng)
	_ids(check, native, rng)
	_near(check, native, rng)
	_steps(check, native, rng)
	await _ropes(check, native)


static func _speed(rng: RandomNumberGenerator) -> Vector3:
	return Vector3(rng.randf_range(-5.0, 5.0), rng.randf_range(-3.0, 3.0), rng.randf_range(-5.0, 5.0))


static func _bodies(check: Callable, native: Object, rng: RandomNumberGenerator) -> void:
	var props: Array[Held] = []
	for i in 40:
		var held := Held.new()
		match i % 5:
			0: held.node = Node3D.new()
			1: held.node = null
			_: held.node = RigidBody3D.new()
		props.append(held)
	var wrong := 0
	var found := 0
	for round_at in ROUNDS:
		var want := PackedInt32Array()
		for i in props.size():
			var body := props[i].node as RigidBody3D
			if body == null:
				continue
			body.linear_velocity = _speed(rng)
			if body.linear_velocity.length_squared() > LIMIT_SQ:
				want.append(i)
		found += want.size()
		if native.fast_bodies(props, LIMIT_SQ) != want:
			wrong += 1
	check.call(wrong == 0 and found > 0, "playlot: the fast bodies are the script's (%d found)" % found)
	for held in props:
		if held.node != null:
			held.node.free()
	var freed: PackedInt32Array = native.fast_bodies(props, LIMIT_SQ)
	check.call(freed.size() == 32, "playlot: a freed body is handed back for the script to decide")


static func _walkers(check: Callable, native: Object, rng: RandomNumberGenerator) -> void:
	var players: Dictionary = {}
	for i in 24:
		var walker := Walker.new()
		walker.controller = Mover.new()
		walker.controller.state = Spot.new()
		players[StringName("u%d" % i)] = walker
	var wrong := 0
	var found := 0
	for round_at in ROUNDS:
		var want := PackedInt32Array()
		var at := 0
		for id: StringName in players.keys():
			var spot: Spot = (players[id] as Walker).controller.state
			spot.velocity = _speed(rng)
			if spot.velocity.length_squared() > LIMIT_SQ:
				want.append(at)
			at += 1
		found += want.size()
		if native.fast_walkers(players, LIMIT_SQ) != want:
			wrong += 1
	check.call(wrong == 0 and found > 0, "playlot: the fast walkers are the script's (%d found)" % found)
	(players[&"u3"] as Walker).controller = null
	check.call((native.fast_walkers(players, 1.0e9) as PackedInt32Array) == PackedInt32Array([3]), "playlot: a player that does not read is handed back")


static func _ids(check: Callable, native: Object, rng: RandomNumberGenerator) -> void:
	var wrong_due := 0
	var wrong_doors := 0
	var ends: Array[float] = [0.0, 1.0, 0.000009, 0.000011, 0.99999, 0.99998, 0.5]
	for round_at in ROUNDS:
		var expiry: Dictionary = {}
		var doors: Dictionary = {}
		var now := snappedf(rng.randf_range(0.0, 10.0), 0.5)
		var due := PackedInt64Array()
		var moving := PackedInt64Array()
		for i in 30:
			var id := rng.randi()
			if expiry.has(id):
				continue
			expiry[id] = snappedf(rng.randf_range(0.0, 10.0), 0.5)
			doors[id] = {"open": rng.randf() < 0.5, "t": ends[rng.randi() % ends.size()]}
			if now >= float(expiry[id]):
				due.append(id)
			if not is_equal_approx(float(doors[id]["t"]), 1.0 if bool(doors[id]["open"]) else 0.0):
				moving.append(id)
		if native.due(expiry, now) != due:
			wrong_due += 1
		if native.swinging(doors) != moving:
			wrong_doors += 1
	check.call(wrong_due == 0, "playlot: the due debris is the script's, in order")
	check.call(wrong_doors == 0, "playlot: the swinging doors are the script's, in order")
	check.call(native.swinging({7: {"open": true}, 8: {"open": true, "t": 1.0}}) == PackedInt64Array([7]), "playlot: a door that does not read is handed back")


static func _spot(rng: RandomNumberGenerator) -> Vector3:
	return Vector3(rng.randf_range(-6.0, 6.0), rng.randf_range(-2.0, 2.0), rng.randf_range(-6.0, 6.0))


static func _near(check: Callable, native: Object, rng: RandomNumberGenerator) -> void:
	var root := (Engine.get_main_loop() as SceneTree).root
	var props: Array[Held] = []
	var nodes: Array[Node3D] = []
	for i in 30:
		var held := Held.new()
		if i % 6 != 0:
			held.node = RigidBody3D.new()
			root.add_child(held.node)
			nodes.append(held.node as Node3D)
		props.append(held)
	var wrong := 0
	var found := 0
	for round_at in ROUNDS:
		for node in nodes:
			node.global_position = _spot(rng)
		var centre := nodes[round_at % nodes.size()]
		var bodies := PackedInt32Array()
		for i in props.size():
			var body := props[i].node as RigidBody3D
			if body == null:
				continue
			var away := body.global_position - centre.global_position
			away.y = 0.0
			if away.length() >= 0.01 and away.length() <= 4.0:
				bodies.append(i)
		var spots := PackedVector3Array()
		for node in nodes:
			if node != centre and node.global_position.distance_to(centre.global_position) <= 2.4:
				spots.append(node.global_position)
		found += bodies.size() + spots.size()
		if native.near_bodies(props, centre.global_position, 4.0) != bodies or native.near_nodes(nodes, centre, 2.4) != spots:
			wrong += 1
	check.call(wrong == 0 and found > 0, "playlot: what is in reach is the script's (%d found)" % found)
	for node in nodes:
		node.free()


static func _steps(check: Callable, native: Object, rng: RandomNumberGenerator) -> void:
	var root := (Engine.get_main_loop() as SceneTree).root
	var mine := RigidBody3D.new()
	var theirs := RigidBody3D.new()
	root.add_child(mine)
	root.add_child(theirs)
	var wrong := 0
	for round_at in ROUNDS * 4:
		var direction := _spot(rng)
		if round_at % 8 == 0:
			direction = [Vector3.FORWARD, Vector3.BACK, Vector3.UP, Vector3(0.005, 1.0, 0.0)][(round_at / 8) % 4]
		var speed := rng.randf_range(0.0, 8.0)
		var grip := rng.randf_range(0.0, 200.0)
		mine.linear_velocity = _spot(rng)
		theirs.linear_velocity = mine.linear_velocity
		mine.angular_velocity = Vector3.ONE
		theirs.angular_velocity = Vector3.ONE
		var flat := Vector3(direction.x, 0.0, direction.z)
		var moves := flat.length_squared() >= 0.0001
		if moves:
			var goal := flat.normalized() * speed
			var blend := clampf(grip * 0.0078125, 0.0, 1.0)
			var now := theirs.linear_velocity
			theirs.linear_velocity = Vector3(lerpf(now.x, goal.x, blend), now.y, lerpf(now.z, goal.z, blend))
			theirs.angular_velocity = Vector3.ZERO
			theirs.global_transform.basis = Basis(Quaternion(Vector3.FORWARD, flat.normalized()))
		if native.drive(mine, direction, speed, 0.0078125, grip) != moves or native.look_at(mine, direction) != moves:
			wrong += 1
		elif mine.linear_velocity != theirs.linear_velocity or mine.angular_velocity != theirs.angular_velocity or mine.global_transform != theirs.global_transform:
			wrong += 1
	check.call(wrong == 0, "playlot: an NPC's step is the script's, to the bit (%d differ)" % wrong)
	mine.free()
	theirs.free()


## By hand: a 2 kg body a metre past a 2 m rope, leaving at 1 m/s, is pulled back by 3 N s (see the crate's test).
static func _ropes(check: Callable, native: Object) -> void:
	var body := RigidBody3D.new()
	body.mass = 2.0
	body.gravity_scale = 0.0
	var tree := Engine.get_main_loop() as SceneTree
	tree.root.add_child(body)
	# The physics server takes a new mass at its next step; until then an impulse meets 1 kg.
	await tree.physics_frame
	await tree.physics_frame
	var state := PhysicsServer3D.body_get_direct_state(body.get_rid())
	check.call(is_equal_approx(state.inverse_mass, 0.5), "playlot: the physics server has the 2 kg body (%s)" % state.inverse_mass)
	body.global_position = Vector3(3.0, 0.0, 0.0)
	body.linear_velocity = Vector3(1.0, 0.0, 0.0)
	check.call(not native.hold_rope(body, null, Vector3.ZERO, Vector3.ZERO, 3.0, 0.25, 0.5), "playlot: a slack rope pulls nothing")
	check.call(native.hold_rope(body, null, Vector3.ZERO, Vector3.ZERO, 2.0, 0.25, 0.5), "playlot: a stretched rope pulls")
	# Asked of the physics server: the node keeps its old velocity until the next physics step.
	var pulled := state.linear_velocity
	check.call(pulled.is_equal_approx(Vector3(-0.5, 0.0, 0.0)), "playlot: a rope's pull is the script's (%s)" % pulled)
	body.freeze = true
	check.call(not native.hold_rope(body, null, Vector3.ZERO, Vector3.ZERO, 2.0, 0.25, 0.5), "playlot: a frozen body is not pulled")
	body.free()
