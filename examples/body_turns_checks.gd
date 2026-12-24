extends RefCounted

## GSSimBodyTurns against the script it stands in for (gs-combat's native bodies): who stands, and whose rig is sent again.

const ROW := 20
const TURN_AT := 7


static func run(check: Callable, host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimBodyTurns"):
		return
	print("body_turns")
	var turns: RefCounted = ClassDB.instantiate(&"GSSimBodyTurns")
	var bodies: Array[Node3D] = []
	var sets: Array = []
	for i in 3:
		var body := Node3D.new()
		var held := Node3D.new()
		held.position = Vector3(0.1 * i, 0.2, -0.3)
		held.rotation.y = 0.4 * i
		body.add_child(held)
		host.add_child(body)
		bodies.append(body)
		sets.append(held)
	check.call(not turns.call(&"set_bodies", sets, PackedByteArray([0, 1])), "a list that does not match is refused")
	check.call(turns.call(&"set_bodies", sets + [null], PackedByteArray([0, 1, 0, 0])), "a row may be nobody's")
	check.call(turns.call(&"check") == -1, "upright bodies stand")
	var rows := PackedFloat64Array()
	rows.resize(4 * ROW)
	rows.fill(9.0)
	check.call((turns.call(&"turned", rows) as PackedFloat64Array).is_empty(), "nobody turned")
	bodies[1].rotation.y = 1.0
	check.call((turns.call(&"turned", rows) as PackedFloat64Array).is_empty(), "nor one whose boxes stand on its axis")
	bodies[2].rotation.y = 2.1
	bodies[2].position = Vector3(5.0, 0.0, 1.0)
	var want := rows.duplicate()
	var t: Transform3D = Transform3D(bodies[2].global_basis, Vector3.ZERO) * (sets[2] as Node3D).transform
	var at := 2 * ROW + TURN_AT
	for r in 3:
		for c in 3:
			want[at + r * 3 + c] = t.basis[c][r]
		want[at + 9 + r] = t.origin[r]
	var got: PackedFloat64Array = turns.call(&"turned", rows)
	check.call(got == want, "a turned body's rig is the script's to the bit, and no other row moved")
	check.call((turns.call(&"turned", rows) as PackedFloat64Array).is_empty(), "and goes over once")
	check.call(turns.call(&"check") == -1, "a turn about the vertical stands")
	bodies[1].rotation = Vector3(0.2, 0.0, 0.0)
	check.call(turns.call(&"check") == 1, "one that leans does not")
	bodies[1].rotation = Vector3.ZERO
	bodies[0].scale = Vector3(1.2, 1.0, 1.0)
	check.call(turns.call(&"check") == 0, "nor one that is scaled")
	bodies[0].scale = Vector3.ONE
	bodies[2].free()
	check.call(turns.call(&"check") == 2, "nor one that is gone")
	bodies[0].free()
	bodies[1].free()
