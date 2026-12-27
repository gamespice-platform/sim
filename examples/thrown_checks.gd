extends RefCounted

## GSSimRoundView and GSSimKnifeView against the scripts they replace (FC's `fc_projectile_view.gd` present and
## gs-weapon's `GSWeaponKnives._draw`), on seeded random flights.

const ROUNDS := 60
const FRAMES := 40
const EASE := 0.18
const SPREAD := 0.4
const BACK := 0.25
const NEAR := 1.8


static func run(check: Callable, host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimRoundView"):
		return
	print("thrown")
	var rng := RandomNumberGenerator.new()
	rng.seed = 41
	var world := Node3D.new()
	host.add_child(world)
	var camera := Camera3D.new()
	world.add_child(camera)
	camera.make_current()
	_rounds(check, rng, world, camera)
	_knives(check, rng, world)
	if ClassDB.class_exists(&"GSSimRounds"):
		_drawn_set(check, world, camera)
	world.queue_free()


static func _round_node(world: Node3D) -> Array[Node3D]:
	var node := Node3D.new()
	var trail := CPUParticles3D.new()
	trail.emission_shape = CPUParticles3D.EMISSION_SHAPE_BOX
	trail.emission_box_extents = Vector3(0.02, 0.02, SPREAD)
	var light := OmniLight3D.new()
	node.add_child(trail)
	node.add_child(light)
	world.add_child(node)
	return [node, trail, light]


static func _rounds(check: Callable, rng: RandomNumberGenerator, world: Node3D, camera: Camera3D) -> void:
	var bad := 0
	var hidden := 0
	for i in ROUNDS:
		var a := _round_node(world)
		var b := _round_node(world)
		var fused := i % 3 == 0
		var view: Object = ClassDB.instantiate(&"GSSimRoundView")
		view.call(&"bind", b[0], b[1], SPREAD, BACK)
		var at := Vector3(rng.randf_range(-2, 2), rng.randf_range(-2, 2), rng.randf_range(-2, 2))
		var velocity := Vector3(rng.randf_range(-40, 40), rng.randf_range(-40, 40), rng.randf_range(-40, 40))
		if i % 7 == 0:
			velocity = Vector3(0.0, -30.0, 0.01)
		var held: Array = []
		if i % 4 != 0:
			held = [Vector3(rng.randf(), rng.randf(), rng.randf()), 0.0]
			a[2].visible = false
			b[2].visible = false
			view.call(&"ease", held[0], EASE, b[2])
		camera.position = at + Vector3(rng.randf_range(-2, 2), 0.0, 0.0)
		for n in FRAMES:
			var delta := rng.randf_range(0.002, 0.03)
			var resting := fused and n > 30
			_step(a, held, at, velocity, fused, resting, n == 0, delta, camera)
			view.call(&"step", at, velocity, fused, resting, n == 0, NEAR, delta)
			if a[0].global_transform != b[0].global_transform or a[0].visible != b[0].visible or a[2].visible != b[2].visible \
					or a[1].position != b[1].position \
					or (a[1] as CPUParticles3D).emission_box_extents != (b[1] as CPUParticles3D).emission_box_extents:
				bad += 1
			hidden += int(not a[0].visible)
			velocity.y -= 9.8 * delta
			at += velocity * delta
	check.call(bad == 0, "round: %d of %d frames differ from the script" % [bad, ROUNDS * FRAMES])
	check.call(hidden > 0, "some rounds hide at the eye (%d frames)" % hidden)


## GSSimRounds over GSSimFlights: a new row is asked for, placed as GSSimRoundView places it, and leaves only its smoke.
static func _drawn_set(check: Callable, world: Node3D, camera: Camera3D) -> void:
	const LINGER := 1.1
	var flights: Object = ClassDB.instantiate(&"GSSimFlights")
	var rounds: Object = ClassDB.instantiate(&"GSSimRounds")
	rounds.call(&"setup", SPREAD, BACK, NEAR, LINGER)
	var told: Array = []
	rounds.connect(&"fresh", func(id: int) -> void: told.append(id))
	rounds.connect(&"knocked", func(_at: Vector3, heard: float, _away: Vector3) -> void: told.append(heard))
	rounds.connect(&"parked", func(node: Node3D) -> void: told.append(node))
	camera.position = Vector3(0.0, 0.0, 0.5)
	var at := Vector3(1.0, 2.0, 3.0)
	var velocity := Vector3(0.0, 0.0, -20.0)
	flights.call(&"add", 7, at, velocity, PackedInt64Array([0, 0, 1000]), 0.0, false)
	rounds.call(&"step", flights, 0.01)
	check.call(told == [7], "drawn set: a new row is asked for")
	var a := _round_node(world)
	var b := _round_node(world)
	var view: Object = ClassDB.instantiate(&"GSSimRoundView")
	view.call(&"bind", a[0], a[1], SPREAD, BACK)
	view.call(&"ease", Vector3(0.2, 0.0, 0.0), EASE, null)
	view.call(&"step", at, velocity, false, false, true, NEAR, 0.01)
	rounds.call(&"add", flights, 7, b[0], b[1], Vector3(0.2, 0.0, 0.0), EASE, null, 0.01)
	check.call(a[0].global_transform == b[0].global_transform and rounds.call(&"count") == 1, "drawn set: placed as one round is")
	at += Vector3(0.0, 0.0, -1.0)
	flights.call(&"set_position", 7, at)
	view.call(&"step", at, velocity, false, false, false, NEAR, 0.05)
	told.clear()
	rounds.call(&"step", flights, 0.05)
	check.call(told.is_empty(), "drawn set: a flying round says nothing")
	check.call(a[0].global_transform == b[0].global_transform and a[1].position == b[1].position, "drawn set: and moves as one round does")
	flights.call(&"remove", 7)
	rounds.call(&"step", flights, 0.05)
	check.call(told.is_empty() and b[1].visible and not b[2].visible and rounds.call(&"count") == 0,
		"drawn set: a landed round keeps only its smoke")
	rounds.call(&"step", null, LINGER)
	check.call(told == [b[0]] and b[2].visible, "drawn set: and is given back whole")


static func _step(r: Array[Node3D], held: Array, at: Vector3, velocity: Vector3, fused: bool, resting: bool, fresh: bool, delta: float, camera: Camera3D) -> void:
	var node := r[0]
	var was := node.global_position
	var offset := Vector3.ZERO
	if not held.is_empty():
		held[1] = float(held[1]) + delta
		if held[1] >= EASE:
			r[2].visible = true
			held.clear()
		else:
			offset = (held[0] as Vector3) * (1.0 - float(held[1]) / EASE)
	node.global_position = at + offset
	var trail := r[1] as CPUParticles3D
	var half := maxf(SPREAD, (0.0 if fresh else was.distance_to(node.global_position)) * 0.5)
	if absf(trail.emission_box_extents.z - half) >= 0.02:
		trail.emission_box_extents = Vector3(0.02, 0.02, half)
		trail.position.z = BACK + half
	node.visible = fused or held.is_empty() or camera.global_position.distance_squared_to(node.global_position) >= NEAR * NEAR
	if not fused and velocity.length_squared() > 0.01:
		node.look_at(at + velocity, Vector3.RIGHT if absf(velocity.normalized().dot(Vector3.UP)) > 0.99 else Vector3.UP)
	elif not resting:
		node.rotate_x(minf(velocity.length() * delta * 1.4, 0.5))


static func _knives(check: Callable, rng: RandomNumberGenerator, world: Node3D) -> void:
	var view: Object = ClassDB.instantiate(&"GSSimKnifeView")
	var holder := Node3D.new()
	var model := Node3D.new()
	holder.add_child(model)
	world.add_child(holder)
	var bad := 0
	for i in 500:
		var facing := Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, 1))
		if i % 9 == 0:
			facing = Vector3(0.001, -1.0, 0.0) if i % 2 == 0 else Vector3.ZERO
		var at := Vector3(rng.randf_range(-90, 90), rng.randf_range(-9, 9), rng.randf_range(-90, 90))
		var c := Vector3(rng.randf_range(-0.2, 0.2), rng.randf_range(-0.2, 0.2), rng.randf_range(-0.2, 0.2))
		var spun := rng.randf_range(0.0, 200.0)
		view.call(&"fly", holder, model, at, facing, c, spun)
		var f := (facing if facing.length() > 0.01 else Vector3.FORWARD).normalized()
		var want := Transform3D(Basis.looking_at(f, Vector3.UP if absf(f.dot(Vector3.UP)) < 0.98 else Vector3.RIGHT), at)
		var turned := Transform3D(Basis(Vector3.RIGHT, -spun), Vector3.ZERO) * Transform3D(Basis.IDENTITY, -c)
		if holder.global_transform != want or model.transform != turned:
			bad += 1
	check.call(bad == 0, "knife: %d of 500 poses differ from the script" % bad)
