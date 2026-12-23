extends RefCounted

## sim_selftest's checks of GSSimPrey against gs-npc's scripts, restated here: the candidate columns, the
## targets an attack reaches (`_targets_within` of the monsters' brain) and the reclaim check's nearest.

const ROUNDS := 200


static func run(check: Callable, host: Node) -> void:
	if not GSSim.has(&"prey"):
		return

	print("prey")
	var prey: Object = ClassDB.instantiate(&"GSSimPrey")
	_gather(check, prey)
	_group(check, prey, host)
	_loops(check, prey)


static func _gather(check: Callable, prey: Object) -> void:
	var list: Array = [
		{"id": &"a", "position": Vector3(1.0, 2.0, 3.0)},
		{"id": "b", "position": Vector3.ZERO, "faction": "player", "loudness": 4},
	]
	check.call(prey.call(&"gather", list, &"player", 12.0), "rows of one faction are gathered", "")
	check.call(prey.call(&"names") == [&"a", &"b"], "with their ids", str(prey.call(&"names")))
	check.call(prey.call(&"positions") == PackedVector3Array([Vector3(1.0, 2.0, 3.0), Vector3.ZERO]), "their places", "")
	check.call(prey.call(&"loudness") == PackedFloat64Array([12.0, 4.0]), "and their loudness", str(prey.call(&"loudness")))
	var names: Array = prey.call(&"names")
	list[0]["position"] = Vector3.ONE
	prey.call(&"gather", list, &"player", 12.0)
	check.call(is_same(names, prey.call(&"names")), "the same ids keep their array", "")
	check.call(not prey.call(&"gather", [list[0], {"id": &"c", "position": Vector3.ZERO, "faction": &"red"}], &"player", 12.0),
		"rows of two factions are refused", "")
	check.call(not prey.call(&"gather", [{"id": &"c"}], &"player", 12.0), "a row without a place is refused", "")
	check.call(prey.call(&"names") == [&"a", &"b"], "a refusal leaves the columns", str(prey.call(&"names")))
	list.pop_back()
	prey.call(&"gather", list, &"player", 12.0)
	check.call(prey.call(&"names") == [&"a"] and names.size() == 2, "other ids get another array", "")


static func _group(check: Callable, prey: Object, host: Node) -> void:
	var body := Node3D.new()
	body.name = "Walker"
	var flat := Node2D.new()

	for node: Node in [body, flat]:
		node.add_to_group(&"prey_checks")
		host.add_child(node)

	body.global_position = Vector3(3.0, 0.0, 1.0)
	check.call(prey.call(&"gather_group", host.get_tree(), &"prey_checks", &"player", 12.0)
		and prey.call(&"names") == [&"Walker"]
		and prey.call(&"positions") == PackedVector3Array([body.global_position]), "a group's 3D nodes are gathered", str(prey.call(&"names")))
	body.free()
	flat.free()


static func _loops(check: Callable, prey: Object) -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 2207
	var differ := 0
	var far := 0

	for i in ROUNDS:
		var positions := PackedVector3Array()

		for k in rng.randi_range(0, 24):
			positions.append(Vector3(rng.randf_range(-9.0, 9.0), rng.randf_range(-5.0, 5.0), rng.randf_range(-9.0, 9.0)))

		var from := Vector3(rng.randf_range(-2.0, 2.0), 0.3, rng.randf_range(-2.0, 2.0))
		var forward := Vector3(rng.randf_range(-1.0, 1.0), 0.4, rng.randf_range(-1.0, 1.0))
		var cone := -2.0 if i % 3 == 0 else rng.randf_range(-1.0, 1.0)
		var hits: PackedInt32Array = prey.call(&"within", positions, from, forward, 6.0, 3.5, cone)
		var away: PackedFloat64Array = prey.call(&"distances")
		var wanted := _within(positions, from, forward, 6.0, 3.5, cone)

		if hits.size() != wanted.size():
			differ += 1
			continue

		for k in hits.size():
			if hits[k] != int(wanted[k].y) or away[k] != wanted[k].x:
				differ += 1

		var nearest := INF

		for at in positions:
			nearest = minf(nearest, from.distance_squared_to(at))

		if (prey.call(&"nearest_sq", PackedVector3Array([from]), positions) as PackedFloat64Array)[0] != nearest:
			far += 1

	check.call(differ == 0, "%d attacks reach the script's targets in its order" % ROUNDS, str(differ))
	check.call(far == 0, "the nearest is the script's to the bit", str(far))


## The script's loop, as (distance, index), nearest first.
static func _within(positions: PackedVector3Array, from: Vector3, forward: Vector3, radius: float, height: float, cone: float) -> PackedVector2Array:
	var out := PackedVector2Array()
	var ahead := Vector3(forward.x, 0.0, forward.z).normalized()

	for i in positions.size():
		var at := positions[i]
		var d := Vector2(from.x - at.x, from.z - at.z).length()

		if d > radius or absf(at.y - from.y) > height:
			continue
		if cone > -1.5 and d > 0.5 and ahead.dot(Vector3(at.x - from.x, 0.0, at.z - from.z).normalized()) < cone:
			continue

		out.append(Vector2(d, i))

	out.sort()
	return out
