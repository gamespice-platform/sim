extends RefCounted

## GSSimDecks against the lines mg-smash-copter runs without it: one deck's spring, bit for bit, and a bridge's share.

const TICK := 1.0 / 60.0
const RULES: Array[float] = [6.0, 900.0, 1.4, 0.28, 0.6, 20.0, 0.8, 0.5]


static func run(check: Callable) -> void:
	if not GSSim.has(&"decks"):
		return
	print("decks")
	var native: Object = ClassDB.instantiate(&"GSSimDecks")
	var held: int = native.call(&"set_layout",
		PackedVector3Array([Vector3(0, 10, 0), Vector3(0, 10, 20), Vector3(0, 10, 10)]),
		PackedFloat64Array([5.0, 5.0, 5.0]),
		PackedVector2Array([Vector2(5, 5), Vector2(5, 5), Vector2(1.5, 5)]),
		PackedVector2Array([Vector2.ZERO, Vector2.ZERO, Vector2(5, 15)]),
		PackedInt32Array([-1, -1, -1, -1, 0, 1]))
	check.call(held == 3, "it holds a row per deck")
	_check_loads(native, check)
	_check_spring(native, check)
	_check_bots(native, check)


static func _check_loads(native: Object, check: Callable) -> void:
	var out: Array = native.call(&"loads", _level(), PackedInt32Array([0, 0, 0]), PackedFloat64Array([0, 0, 0]),
		PackedInt32Array([2]), PackedVector3Array([Vector3(0, 10, 7.5)]), PackedFloat64Array([100.0, 0.0]),
		PackedVector3Array([Vector3(2, 10.5, 0), Vector3(2, 14, 0)]), PackedFloat64Array([40.0, 40.0]),
		PackedFloat64Array([0.5, 7.0, 1.0, 1.8]))
	var masses: PackedFloat64Array = out[1]
	check.call(masses == PackedFloat64Array([115.0, 25.0, 100.0]), "a bridge shares its load, and a prop near a deck weighs on it")
	var short: Array = native.call(&"loads", PackedVector2Array(), PackedInt32Array(), PackedFloat64Array(),
		PackedInt32Array(), PackedVector3Array(), PackedFloat64Array(), PackedVector3Array(), PackedFloat64Array(),
		PackedFloat64Array())
	check.call(short.is_empty(), "missing rows are refused")


static func _check_spring(native: Object, check: Callable) -> void:
	var torque := Vector2(4.0, 1.5) * 300.0
	var lean := Vector2.ZERO
	var velocity := Vector2.ZERO
	var leans := _level()
	var velocities := _level()
	var numbers := PackedFloat64Array()
	numbers.resize(12)
	numbers[9] = 300.0
	var same := true
	var leant := false
	var tipped := false
	for tick in 240:
		var push := torque / RULES[1]
		push -= lean * RULES[0]
		push -= velocity * RULES[2]
		velocity += push * TICK
		lean += velocity * TICK
		var out: Array = native.call(&"step", leans, PackedInt32Array([0, 0, 0]), velocities,
			PackedVector2Array([torque, Vector2.ZERO, Vector2.ZERO]), numbers, PackedFloat64Array(RULES), TICK)
		leans = out[1]
		velocities = out[2]
		var after: PackedFloat64Array = out[3]
		for i in 9:
			numbers[i] = after[i]
		same = same and leans[0] == lean and velocities[0] == velocity
		var normals: PackedVector3Array = out[4]
		same = same and normals[0] == Vector3(sin(lean.x), 1.0, sin(lean.y)).normalized()
		var events: PackedInt32Array = out[6]
		tipped = tipped or lean.length() >= RULES[3]
		leant = leant or not events.is_empty()
	check.call(same, "a loaded deck leans as the script leans it, bit for bit")
	check.call(leant == tipped, "a deck says it leant too far exactly when it did")


static func _check_bots(native: Object, check: Callable) -> void:
	var out: Array = native.call(&"bots", _level(), PackedInt32Array([0, 1, 0]),
		PackedVector3Array([Vector3(4, 10, 0), Vector3(0, 10, 18)]), PackedInt32Array([0, 1]),
		PackedInt32Array([0, 0, 0, 1, 1, 1]), 0.02, PackedVector3Array(), PackedFloat64Array())
	var walks: PackedVector3Array = out[0]
	var rows: PackedInt32Array = out[2]
	check.call(walks == PackedVector3Array([Vector3(-4, 0, 0), Vector3(0, 0, 2)]), "bots walk to the middle of their deck")
	check.call(rows == PackedInt32Array([0, -1, 3, -1]), "one on a falling deck jumps, and nobody is hunted before the showdown")


static func _level() -> PackedVector2Array:
	return PackedVector2Array([Vector2.ZERO, Vector2.ZERO, Vector2.ZERO])
