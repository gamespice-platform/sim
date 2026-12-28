extends RefCounted

## GSSimHunger over stand-ins for game-hungario's monsters and pieces: what each stage reads and writes, and its
## searches against a plain one. The whole tick against the game's own scripts is that repo's `headless_native_tick`.

const ROUNDS := 80
const RUSH := 1 << 1
const MAW := 1 << 2
const PROTECTED := 1 << 6
const BURST := 1 << 7
const RIDER := 1 << 0
const MERGE_READY := 1 << 5
const EDIBLE := 1000000
const OVERLAP := 0.9
const RATIO := 1.25
const MAW_RATIO := 0.8


class Spot:
	extends RefCounted
	var position := Vector2.ZERO
	var velocity := Vector2.ZERO
	var facing := 0.0
	var radius := 0.0
	var mass := 0.0
	var active := true
	var flags := 0
	var admin := 0
	var tick := 0


class Bit:
	extends RefCounted
	var id := 0
	var owner_id := 0
	var merge_tick := 0
	var drawn_from := Vector2.ZERO
	var drawn_two_back := Vector2.ZERO
	var state := Spot.new()


class Beast:
	extends RefCounted
	var id := 0
	var flags := 0
	var effects := {}
	var pieces: Array[Bit] = []


## A [code]GS2DCommand[/code]'s fields.
class Told:
	extends RefCounted
	var move := Vector2.ZERO
	var aim := Vector2.ZERO
	var reach := 0.0
	var buttons := 0


static func run(check: Callable) -> void:
	if not GSSim.has(&"hunger"):
		return
	print("hunger")
	var native: Object = ClassDB.instantiate(&"GSSimHunger")
	_roam(native, check)
	var rng := RandomNumberGenerator.new()
	rng.seed = 71
	var differ := PackedInt32Array([0, 0, 0])
	var hunting := 0
	var feeding := 0
	for _round in ROUNDS:
		var beasts := _beasts(rng)
		var tick := rng.randi_range(0, 60)
		var hunter := _hunter(beasts, tick)
		hunting += int(hunter >= 0)
		var placed: Object = ClassDB.instantiate(&"GSSimGrid2D")
		for beast in beasts:
			for bit in beast.pieces:
				placed.call(&"place_sized", bit.id, bit.state.position, bit.state.radius)
		var pairs: PackedInt64Array = native.call(&"prey_pairs", placed, beasts, tick, OVERLAP, RATIO, MAW_RATIO, EDIBLE)
		differ[0] += int((-1 if pairs.is_empty() else pairs[0]) != hunter)
		var grid: Object = ClassDB.instantiate(&"GSSimGrid2D")
		var food := PackedVector2Array()
		for i in 30:
			food.append(Vector2(rng.randf_range(-400.0, 400.0), rng.randf_range(-400.0, 400.0)))
			grid.call(&"place_sized", EDIBLE + i, food[i], 3.0)
		var meals := _meals(beasts, food)
		feeding += meals.size()
		differ[1] += int(_coded(native.call(&"meals", grid, beasts, OVERLAP, EDIBLE)) != meals)
		var masses := PackedFloat64Array()
		var bits := PackedInt64Array()
		for beast in beasts:
			_mark(beast, tick, masses, bits)
		var swept: PackedFloat64Array = native.call(&"sweep", beasts, tick)
		var wrote := PackedInt64Array()
		for beast in beasts:
			wrote.append(beast.flags)
			for bit in beast.pieces:
				wrote.append(bit.state.flags)
		differ[2] += int(swept != masses or wrote != bits)
	check.call(differ[0] == 0 and hunting > 0 and hunting < ROUNDS, "the first hunter is the plain search's (%d of %d rounds had one, %d differ)" % [hunting, ROUNDS, differ[0]])
	check.call(differ[1] == 0 and feeding > 0, "the meals are the plain search's (%d, %d rounds differ)" % [feeding, differ[1]])
	check.call(differ[2] == 0, "sweep writes the flags and adds the masses up (%d rounds differ)" % differ[2])


static func _roam(native: Object, check: Callable) -> void:
	var rules := PackedFloat64Array([4.0, 0.5, 1.0, 0.0, 0.2, 0.0, 0.0, 100.0, 1.0, 0.0, 5.0, 100.0, 1.0, 1.0, 1200.0])
	var field := Rect2(-500.0, -500.0, 1000.0, 1000.0)
	check.call(not native.call(&"set_place", PackedFloat64Array([1.0]), field, field, true, PackedVector3Array(), 0.5), "short rules are refused")
	check.call(native.call(&"set_place", rules, field, field, true, PackedVector3Array(), 0.5), "whole rules are taken")
	var bit := Bit.new()
	bit.state.mass = 100.0
	bit.drawn_from = Vector2(-3.0, 0.0)
	# Nobody's piece, told to go right at 300 away, 200 a second, half a second.
	var told := Told.new()
	told.aim = Vector2.RIGHT
	told.reach = 300.0
	check.call(native.call(&"roam_piece", bit, null, told, {}, 200.0, 7) and bit.state.position == Vector2(100.0, 0.0) and bit.state.velocity == Vector2(200.0, 0.0) and bit.state.radius == 40.0 and bit.state.tick == 7, "a piece moves at its top speed")
	check.call(bit.drawn_two_back == Vector2(-3.0, 0.0) and bit.drawn_from == Vector2.ZERO, "and remembers where it was drawn")
	check.call(not native.call(&"roam_piece", RefCounted.new(), null, told, {}, 200.0, 8) and bit.state.position == Vector2(100.0, 0.0) and bit.state.tick == 7, "a piece that does not read moves nobody")


static func _beasts(rng: RandomNumberGenerator) -> Array[Beast]:
	var out: Array[Beast] = []
	var next := 1
	for i in rng.randi_range(2, 5):
		var beast := Beast.new()
		beast.id = i + 1
		for flag: int in [RUSH, MAW, PROTECTED]:
			if rng.randf() < 0.25:
				beast.effects[flag] = rng.randi_range(0, 60)
		for _piece in rng.randi_range(0, 4):
			var bit := Bit.new()
			bit.id = next
			next += 1
			bit.owner_id = beast.id
			bit.merge_tick = rng.randi_range(0, 60)
			bit.state.mass = float(rng.randi_range(2, 12)) * 20.0
			bit.state.radius = 4.0 * sqrt(bit.state.mass)
			bit.state.position = Vector2(rng.randf_range(-400.0, 400.0), rng.randf_range(-400.0, 400.0))
			bit.state.flags = BURST if rng.randf() < 0.3 else 0
			beast.pieces.append(bit)
		out.append(beast)
	return out


static func _has(beast: Beast, flag: int, tick: int) -> bool:
	return int(beast.effects.get(flag, 0)) > tick


## Ids are handed out in order, so the first found is the lowest.
static func _hunter(beasts: Array[Beast], tick: int) -> int:
	for eater in beasts:
		if _has(eater, PROTECTED, tick):
			continue
		var ratio := RATIO * (MAW_RATIO if _has(eater, MAW, tick) else 1.0)
		for bit in eater.pieces:
			for prey in beasts:
				if prey == eater or _has(prey, PROTECTED, tick):
					continue
				for meal in prey.pieces:
					if bit.state.mass >= meal.state.mass * ratio and bit.state.position.distance_to(meal.state.position) <= bit.state.radius * OVERLAP:
						return bit.id
	return -1


## Each piece and food in reach as one number, sorted.
static func _meals(beasts: Array[Beast], food: PackedVector2Array) -> PackedInt64Array:
	var out := PackedInt64Array()
	for beast in beasts:
		for bit in beast.pieces:
			for i in food.size():
				if bit.state.position.distance_to(food[i]) <= bit.state.radius * OVERLAP:
					out.append(bit.id * EDIBLE + EDIBLE + i)
	out.sort()
	return out


static func _coded(pairs: PackedInt64Array) -> PackedInt64Array:
	var out := PackedInt64Array()
	for at in range(0, pairs.size(), 2):
		out.append(pairs[at] * EDIBLE + pairs[at + 1])
	out.sort()
	return out


static func _mark(beast: Beast, tick: int, masses: PackedFloat64Array, bits: PackedInt64Array) -> void:
	var flags := 0
	for flag: int in [RUSH, MAW, PROTECTED]:
		if _has(beast, flag, tick):
			flags |= flag
	bits.append(flags)
	var total := 0.0
	var rider: Bit = null
	for bit in beast.pieces:
		total += bit.state.mass
		if rider == null or bit.state.mass > rider.state.mass:
			rider = bit
	for bit in beast.pieces:
		bits.append(flags | (bit.state.flags & BURST) | (RIDER if bit == rider else 0) | (MERGE_READY if tick >= bit.merge_tick else 0))
	masses.append(total)
