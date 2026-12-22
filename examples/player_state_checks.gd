extends RefCounted

## sim_selftest's checks of GSSimPlayerState and GSSimServerTick.begin_state. Each check goes to the suite's
## [param check] (ok, what, detail).

const PLAYERS := 40
const MOTOR_COLUMNS := 32


## Players with and without a motor row, one of them dead, in a roster order that is not the slot order.
static func run(check: Callable) -> void:
	var tick: Object = ClassDB.instantiate(&"GSSimServerTick")
	tick.call(&"configure", 0, 0.4)
	var motor: Object = tick.call(&"motor")
	var state: Object = tick.call(&"state")
	check.call(state == tick.call(&"state"), "GSSimServerTick.state answers one shared table", "")
	var rng := RandomNumberGenerator.new()
	rng.seed = 1221
	var roster := PackedInt64Array()
	var rows := PackedFloat64Array()
	var want := PackedFloat64Array()
	var last_motor := -1
	for i: int in PLAYERS:
		var id := 1000 + i * 7
		var slot: int = state.call(&"add", id)
		var cols := PackedFloat64Array()
		cols.resize(MOTOR_COLUMNS)
		for c: int in 6:
			cols[c] = rng.randf_range(-50.0, 50.0)
		cols[12] = rng.randf_range(-180.0, 180.0)
		var motor_slot := -1
		if i % 4 != 3:
			motor_slot = motor.call(&"slot_add", ClassDB.instantiate(&"GSSimFpsBody"),
					ClassDB.instantiate(&"GSSimMotorState"), PackedFloat64Array())
			motor.call(&"slot_push", motor_slot, cols)
			motor.call(&"slot_key", motor_slot, slot)
			last_motor = motor_slot
		var alive := i % 5 != 0
		var health := float(rng.randi_range(1, 100)) if alive else 0.0
		var team := i % 3
		var weapon := rng.randi_range(0, 30)
		state.call(&"write", slot, _const(&"COL_TEAM"), team)
		state.call(&"write_vitals", slot, alive, health, 200.0, 25.0, 90 + i)
		state.call(&"write_from", slot, _const(&"COL_EYE_HEIGHT"), PackedFloat64Array([1.6, 1.25, -3.5]))
		state.call(&"write", slot, _const(&"COL_WEAPON"), weapon)
		# Only a player with no motor row is sensed where these say.
		var own := [i, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
		state.call(&"write_from", slot, _const(&"COL_POSITION"), PackedFloat64Array(own))
		var has_motor := motor_slot >= 0
		var at: Array = [cols[0], cols[1], cols[2], cols[3], cols[4], cols[5], cols[12]] if has_motor else own
		var sense: Array = [id, 1.0 if alive else 0.0, 1.0 if has_motor else 0.0, team, health / 200.0, 1.6, 1.25]
		sense.append_array(at)
		sense.append_array([-3.5, 0.0, 0.0])
		roster.insert(0, slot)
		rows = PackedFloat64Array([id, motor_slot, 1.0 if alive else 0.0, health, weapon]) + rows
		want = PackedFloat64Array(sense) + want
	check.call(state.call(&"set_roster", roster), "GSSimPlayerState takes the roster", "")
	var got: PackedFloat64Array = state.call(&"senses")
	check.call(got == want, "GSSimPlayerState.senses: %d players joined with their motor rows" % PLAYERS, _first(got, want))

	tick.call(&"begin", rows)
	var from_rows: PackedFloat64Array = tick.call(&"table")
	var begun: int = tick.call(&"begin_state")
	var from_state: PackedFloat64Array = tick.call(&"table")
	check.call(begun == PLAYERS and not from_rows.is_empty() and from_state == from_rows,
			"GSSimServerTick.begin_state begins the table begin(rows) does", _first(from_state, from_rows))

	state.call(&"reset_counters")
	state.call(&"write", 0, _const(&"COL_TEAM"), state.call(&"value", 0, _const(&"COL_TEAM")))
	check.call(int(state.call(&"writes")) == 0, "writing the value a row holds is not a write", "")
	check.call(not state.call(&"write", PLAYERS, 0, 1.0) and not state.call(&"set_roster", PackedInt64Array([PLAYERS])),
			"a slot with no row is refused", "")

	_lane_rows(state, roster, check)
	_regen(state, roster[0], check)

	# A freed motor row and a removed player.
	var keyed := roster[1]
	motor.call(&"slot_remove", last_motor)
	var stride: int = _const(&"SENSE_STRIDE")
	got = state.call(&"senses")
	check.call(got[stride + 2] == 0.0 and got[stride + 7] == float(PLAYERS - 2),
			"a player whose motor row is gone is sensed from its own columns", str(got.slice(stride, 2 * stride)))
	check.call(state.call(&"remove", keyed) and int(state.call(&"count")) == PLAYERS - 1
			and (state.call(&"senses") as PackedFloat64Array).size() == (PLAYERS - 1) * stride,
			"a removed player leaves the roster", "")


## [method GSSimPlayerState.run_lanes] over random lane rows and commands against one GSSimWeaponLanes.lane per player.
static func _lane_rows(state: RefCounted, roster: PackedInt64Array, check: Callable) -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 41
	var one: RefCounted = ClassDB.instantiate(&"GSSimWeaponLanes")
	var before: PackedInt32Array = state.call(&"run_lanes", 0)
	one.call(&"set_rules", 1, 14, 3, 2, 1, 4)
	state.call(&"set_lane_rules", 1, 14, 3, 2, 1, 4)
	var bad := 0
	var seen := {}
	for tick: int in range(400):
		if tick == 200:
			one.call(&"set_wide", true)
			var _w: Variant = state.call(&"set_lane_wide", true)
		var want := PackedInt32Array()
		for slot: int in roster:
			var busy := rng.randi_range(0, 9)
			var row := PackedInt64Array([1, 0, rng.randi_range(1, 2), 5 if busy == 0 else -1, 1 if busy == 1 else 0, 0,
					3 if busy == 2 else -1, -1, tick + rng.randi_range(-1, 3), 1, tick, 1, rng.randi_range(1, 4),
					1 if busy == 3 else 0, rng.randi_range(0, 1)])
			var buttons := rng.randi_range(0, 2)
			var wanted := rng.randi_range(0, 1)
			var prev := rng.randi_range(-1, 1)
			var cool := rng.randi_range(0, 3) > 0
			state.call(&"write_lane", slot, row)
			state.call(&"write_command", slot, buttons, wanted, prev, cool)
			var _a := want.append(one.call(&"lane", row, tick, buttons, wanted, prev, tick, false, false, cool))
			seen[want[-1]] = true
		if state.call(&"run_lanes", tick) != want:
			bad += 1
	check.call(bad == 0 and seen.size() == 4 and before.count(-1) == roster.size(),
			"GSSimPlayerState.run_lanes: 400 ticks of lanes, half of them wide, as GSSimWeaponLanes answers them",
			"%d ticks differ, %d kinds seen" % [bad, seen.size()])


## Health regeneration against `GSHealth.tick`'s own lines, and no step before the tick `regen_at` names.
static func _regen(state: Object, slot: int, check: Callable) -> void:
	var delta := 1.0 / 66.0
	state.call(&"write_vitals", slot, true, 41.7, 100.0, 0.0, 1000)
	state.call(&"write_regen", slot, 7.3, 330, 60.0)
	check.call(int(state.call(&"regen_at", slot)) == 1330, "GSSimPlayerState.regen_at names the first tick past the delay", "")
	var health := 41.7
	var bad := 0
	for tick: int in range(990, 1700):
		var due: bool = tick >= int(state.call(&"regen_at", slot))
		var before := health
		if tick - 1000 >= 330 and health < 60.0:
			health = minf(60.0, health + 7.3 * delta)
		if float(state.call(&"step_regen", slot, tick, delta)) != health or (health != before and not due):
			bad += 1
	check.call(bad == 0 and health == 60.0 and int(state.call(&"regen_at", slot)) > 1 << 60,
			"GSSimPlayerState.step_regen steps as GSHealth.tick does, and a full player is never due", "%d ticks differ" % bad)


static func _const(constant: StringName) -> int:
	return ClassDB.class_get_integer_constant(&"GSSimPlayerState", constant)


static func _first(got: PackedFloat64Array, want: PackedFloat64Array) -> String:
	if got.size() != want.size():
		return "%d values, want %d" % [got.size(), want.size()]
	for i: int in want.size():
		if got[i] != want[i]:
			return "value %d: %s, want %s" % [i, got[i], want[i]]
	return ""
