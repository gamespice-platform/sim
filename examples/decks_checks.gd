extends RefCounted

## GSSimDecks over deck objects like mg-smash-copter's: one deck's spring against its formula, bit for bit, and a
## bridge's share of a load.

const TICK := 1.0 / 60.0
const STEP_RULES: Array[float] = [6.0, 900.0, 1.4, 0.28, 0.6, 20.0, 0.8, 0.5]
const LOAD_RULES: Array[float] = [0.5, 7.0, 1.0, 1.8]


## What the native side reads and writes of a deck.
class Deck extends RefCounted:
	var state := 0
	var lean := Vector2.ZERO
	var lean_velocity := Vector2.ZERO
	var sink := 0.0
	var sink_velocity := 0.0
	var falling_for := 0.0
	var load_torque := Vector2.ZERO
	var load_mass := 0.0
	var body: Node3D = null
	var previous_normal := Vector3.UP
	var previous_sink := 0.0
	var _normal := Vector3.UP
	var _normal_lean := Vector2.ZERO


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


static func _check_loads(native: Object, check: Callable) -> void:
	var decks: Array[Deck] = [Deck.new(), Deck.new(), Deck.new()]
	native.call(&"load_all", decks, [PackedInt32Array([2]), PackedVector3Array([Vector3(0, 10, 7.5)]),
		PackedFloat64Array([100.0, 0.0]), PackedVector3Array([Vector3(2, 10.5, 0), Vector3(2, 14, 0)]),
		PackedFloat64Array([40.0, 40.0])], PackedFloat64Array(LOAD_RULES))
	check.call(decks[0].load_mass == 115.0 and decks[1].load_mass == 25.0 and decks[2].load_mass == 100.0,
		"a bridge shares its load, and a prop near a deck weighs on it")
	native.call(&"clear_loads", decks)
	check.call(decks[0].load_mass == 0.0 and decks[0].load_torque == Vector2.ZERO, "a cleared deck carries nothing")


static func _check_spring(native: Object, check: Callable) -> void:
	var torque := Vector2(4.0, 1.5) * 300.0
	var lean := Vector2.ZERO
	var velocity := Vector2.ZERO
	var decks: Array[Deck] = [Deck.new(), Deck.new(), Deck.new()]
	var same := true
	var leant := false
	var tipped := false
	for tick in 240:
		var push := torque / STEP_RULES[1]
		push -= lean * STEP_RULES[0]
		push -= velocity * STEP_RULES[2]
		velocity += push * TICK
		lean += velocity * TICK
		decks[0].load_torque = torque
		decks[0].load_mass = 300.0
		var events: PackedInt32Array = native.call(&"step_all", decks, PackedFloat64Array(STEP_RULES), TICK)
		same = same and decks[0].lean == lean and decks[0].lean_velocity == velocity
		same = same and decks[0]._normal == Vector3(sin(lean.x), 1.0, sin(lean.y)).normalized()
		tipped = tipped or lean.length() >= STEP_RULES[3]
		leant = leant or not events.is_empty()
	check.call(same, "a loaded deck leans by the formula, bit for bit")
	check.call(leant == tipped, "a deck says it leant too far exactly when it did")
