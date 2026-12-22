class_name BotTableChecks
extends RefCounted

## GSSimBotTable against the script it takes over (Fatal Contact's bot beat, written out here): seeded bots think, coast,
## wake, leave and come back over many ticks, and every view, button and recoil turn is the script's to the bit.

const BOTS := 40
const TICKS := 400
const RATE := 33.0
const ATTACK := 1
const MOVE_MASK := 6
const FIRE_MASK := 1


## One bot as the script keeps it.
class Held:
	var id := 0
	var every := 0
	var last := -1
	var from := Vector2.ZERO
	var to := Vector2.ZERO
	var stick := Vector2.ZERO
	var yaw := 0.0
	var pitch := 0.0
	var buttons := 0
	var slot := 0
	var fire_buttons := 0
	var fire_yaw := 0.0
	var fire_pitch := 0.0
	var fresh := true


static func run(check: Callable) -> void:
	print("bot table")
	var table: RefCounted = ClassDB.instantiate(&"GSSimBotTable")
	var recoiler: RefCounted = ClassDB.instantiate(&"GSSimBotCoast")
	var rng := RandomNumberGenerator.new()
	rng.seed = 20261221
	var bots: Array[Held] = []
	for i in BOTS:
		var h := Held.new()
		h.id = 100 + i * 3
		bots.append(h)
	table.call(&"roster", _ids(bots))
	var bad_split := 0
	var bad_coast := 0
	var bad_think := 0
	var coasts := 0
	var limits := 0
	for tick in TICKS:
		if tick % 50 == 49:
			# Another order, one bot replaced: the others keep what they carried.
			bots.append(bots.pop_front())
			var fresh := Held.new()
			fresh.id = 1000 + tick
			bots[3] = fresh
			table.call(&"roster", _ids(bots))
		var woken := PackedInt32Array([999999])
		for h in bots:
			if rng.randf() < 0.05:
				woken.append(h.id)
		var coasting: Array[int] = []
		var firing := PackedInt32Array()
		var thinking: Array[int] = []
		for i in bots.size():
			var h := bots[i]
			var gap := tick - h.last
			if h.every > 1 and h.last >= 0 and gap > 0 and gap < h.every and not woken.has(h.id):
				coasting.append(i)
				if h.fire_buttons & ATTACK != 0:
					firing.append(i)
			else:
				thinking.append(i)
		var got: PackedFloat64Array = table.call(&"begin", tick, true, woken, ATTACK)
		var want := PackedFloat64Array([coasting.size(), firing.size()])
		for i in coasting:
			want.append(i)
		for i in firing:
			want.append(i)
		var rows := got.slice(0, want.size())
		var thinks := PackedFloat64Array()
		for k in range(want.size(), got.size(), 3):
			thinks.append(got[k])
		if rows != want or Array(thinks) != thinking.map(func(i: int) -> float: return float(i)):
			bad_split += 1
			continue
		bad_coast += _coast(table, recoiler, rng, bots, coasting, firing, tick)
		coasts += coasting.size()
		var bad := _think(table, recoiler, rng, bots, thinking, tick)
		bad_think += bad.x
		limits += bad.y
	check.call(bad_split == 0, "the table splits coasting, firing and thinking bots as the script does over %d ticks" % TICKS, "%d ticks differ" % bad_split)
	check.call(bad_coast == 0 and coasts > 1000, "%d coasted commands are the script's to the bit" % coasts, "%d differ" % bad_coast)
	check.call(bad_think == 0 and limits > 50, "every decision comes out as the script's, %d of them turn-limited" % limits, "%d differ" % bad_think)
	_state(check, table, bots)


static func _ids(bots: Array[Held]) -> PackedInt32Array:
	var ids := PackedInt32Array()
	for h in bots:
		ids.append(h.id)
	return ids


static func _turn(a: float, b: float) -> float:
	return fposmod(b - a + 180.0, 360.0) - 180.0


## A random 18-value recoil row, and what GSSimBotCoast (held to the script by the game's own suite) turns it into.
static func _recoil(recoiler: RefCounted, rng: RandomNumberGenerator, tick: int, into: PackedFloat64Array) -> Vector2:
	var row := PackedFloat64Array([0.4, 6.0, 1.0, 0.1, 1.0, 1.5, rng.randf_range(0.2, 2.0), 1.0, rng.randf_range(0.1, 1.0), 1.0,
		0.4, 0.5, rng.randi_range(1, 9999), tick - rng.randi_range(1, 20), rng.randi_range(0, 12), rng.randf(), rng.randf(), 0.7])
	into.append_array(row)
	var got: PackedFloat64Array = recoiler.call(&"step", PackedFloat32Array(), PackedInt64Array(), row, tick, RATE)
	return Vector2(got[0], got[1])


static func _coast(table: RefCounted, recoiler: RefCounted, rng: RandomNumberGenerator, bots: Array[Held], coasting: Array[int],
		firing: PackedInt32Array, tick: int) -> int:
	var recoil := PackedFloat64Array()
	var turned: Dictionary[int, Vector2] = {}
	for i in firing:
		turned[i] = _recoil(recoiler, rng, tick, recoil)
	var want := PackedFloat64Array()
	var fresh := PackedFloat64Array()
	for k in coasting.size():
		var h := bots[coasting[k]]
		var fraction := float(tick - h.last + 1) / float(h.every)
		h.yaw = h.from.x + _turn(h.from.x, h.to.x) * fraction
		h.pitch = h.from.y + (h.to.y - h.from.y) * fraction
		var off: Vector2 = turned.get(coasting[k], Vector2.ZERO)
		want.append_array([h.yaw - off.y, h.pitch - off.x, h.buttons, h.fire_buttons])
		if h.fresh:
			fresh.append_array([k, h.stick.x, h.stick.y, h.slot, h.fire_yaw, h.fire_pitch])
			h.fresh = false
	want.append_array(fresh)
	var got: PackedFloat64Array = table.call(&"coast", tick, RATE, firing, recoil)
	return 0 if got == want else 1


## The bots of [param thinking] decide at random; returns how many ticks differ (0 or 1) and how many turns were limited.
static func _think(table: RefCounted, recoiler: RefCounted, rng: RandomNumberGenerator, bots: Array[Held], thinking: Array[int], tick: int) -> Vector2i:
	var ints := PackedInt64Array()
	var floats := PackedFloat64Array()
	var recoil := PackedFloat64Array()
	var want := PackedFloat64Array()
	var limits := 0
	for i in thinking:
		var h := bots[i]
		var flags := rng.randi_range(0, 63)
		var every := rng.randi_range(2, 6)
		var body := Vector2(rng.randf_range(-400.0, 400.0), rng.randf_range(-89.0, 89.0))
		var rate := rng.randf_range(2.0, 20.0)
		h.stick = Vector2(rng.randf_range(-1.0, 1.0), rng.randf_range(-1.0, 1.0))
		h.yaw = rng.randf_range(-400.0, 400.0)
		h.pitch = rng.randf_range(-89.0, 89.0)
		h.buttons = rng.randi_range(0, 7)
		h.slot = rng.randi_range(0, 5)
		h.fire_buttons = rng.randi_range(0, 3)
		h.fire_yaw = h.yaw
		h.fire_pitch = h.pitch
		ints.append_array([i, flags, every, h.buttons, h.slot, h.fire_buttons])
		floats.append_array([h.stick.x, h.stick.y, h.yaw, h.pitch, h.fire_yaw, h.fire_pitch, body.x, body.y, rate])
		var limited := false
		if flags & 1:
			h.to = Vector2(h.yaw, h.pitch)
			h.from = body
			h.yaw = body.x + _turn(body.x, h.to.x) / float(every)
			h.pitch = body.y + (h.to.y - body.y) / float(every)
		elif flags & 2 and h.last >= 0 and tick - h.last > 1:
			h.yaw = body.x + clampf(_turn(body.x, h.yaw), -rate, rate)
			h.pitch = body.y + clampf(h.pitch - body.y, -rate, rate)
			limited = true
			limits += 1
			if flags & 4:
				h.fire_yaw = h.yaw
				h.fire_pitch = h.pitch
		h.every = every if flags & 1 else 0
		h.last = tick
		h.fresh = true
		if flags & 16:
			h.buttons = 0
			h.fire_buttons = 0
		elif flags & 8:
			h.buttons &= MOVE_MASK
			h.fire_buttons &= FIRE_MASK
		var off := _recoil(recoiler, rng, tick, recoil) if flags & 32 else Vector2.ZERO
		want.append_array([h.yaw - off.y, h.pitch - off.x, h.yaw, h.pitch, 1.0 if limited else 0.0])
	var got: PackedFloat64Array = table.call(&"finish", tick, RATE, ints, floats, MOVE_MASK, FIRE_MASK, recoil)
	return Vector2i(0 if got == want else 1, limits)


## A bot leaves with its state and comes back with it, and arrays that do not line up change nothing.
static func _state(check: Callable, table: RefCounted, bots: Array[Held]) -> void:
	var id := bots[0].id
	var kept: PackedFloat64Array = table.call(&"export_bot", id)
	check.call(kept.size() == 17 and kept[1] == float(bots[0].last) and kept[8] == bots[0].yaw, "export_bot gives the state the bot carries", str(kept))
	var other: RefCounted = ClassDB.instantiate(&"GSSimBotTable")
	other.call(&"roster", PackedInt32Array([-1, id]))
	var took: bool = other.call(&"import_row", 1, kept)
	check.call(took and other.call(&"export_bot", id) == kept, "import_row takes it back whole", "taken %s" % took)
	check.call(not other.call(&"import_row", 2, kept) and not other.call(&"import_row", 1, PackedFloat64Array([1.0]))
		and (other.call(&"export_bot", 7) as PackedFloat64Array).is_empty(), "a wrong row, a short state and an unknown bot are refused", "")
	table.call(&"roster", PackedInt32Array())
	check.call((table.call(&"export_bot", id) as PackedFloat64Array).is_empty(), "a bot off the roster is forgotten", "")
