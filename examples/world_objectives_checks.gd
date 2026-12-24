extends RefCounted

## sim_selftest's checks of GSSimWorld.begin_objectives: the living it reads off the player table and the motor rows are
## those `GSSimObjectives.begin` is handed. Each check goes to the suite's [param check] (ok, what, detail).

const DictChecks := preload("res://examples/dict_checks.gd")
const PLAYERS := 24
const MOTOR_COLUMNS := 32
## A kind with an area and one with followers, as [code]dict_checks.gd[/code] numbers them.
const KINDS: Array[int] = [5, 4]


static func run(check: Callable) -> void:
	# No library: only the script half runs. A library without the method still fails below.
	if not ClassDB.class_exists(&"GSSimWorld"):
		return
	if not ClassDB.class_has_method(&"GSSimWorld", &"begin_objectives"):
		check.call(false, "GSSimWorld has begin_objectives", "")
		return
	var tick: Object = ClassDB.instantiate(&"GSSimServerTick")
	tick.call(&"configure", 0, 0.4)
	var motor: Object = tick.call(&"motor")
	var state: Object = tick.call(&"state")
	var rng := RandomNumberGenerator.new()
	rng.seed = 1224
	var ids := PackedInt64Array()
	var keys := PackedStringArray()
	var living := PackedStringArray()
	var at := PackedVector3Array()
	var rowless := {}
	for i in PLAYERS:
		var id := 500 + i * 3
		var slot: int = state.call(&"add", id)
		var where := Vector3(rng.randf_range(-6.0, 6.0), rng.randf_range(-1.0, 1.0), rng.randf_range(-6.0, 6.0))
		if i % 6 == 5:
			rowless[id] = where
		else:
			var cols := PackedFloat64Array()
			var _r := cols.resize(MOTOR_COLUMNS)
			for c in 3:
				cols[c] = where[c]
			var row: int = motor.call(&"slot_add", ClassDB.instantiate(&"GSSimFpsBody"), ClassDB.instantiate(&"GSSimMotorState"), PackedFloat64Array())
			motor.call(&"slot_push", row, cols)
			motor.call(&"slot_key", row, slot)
		var alive := i % 4 != 0
		state.call(&"write_vitals", slot, alive, 100.0 if alive else 0.0, 100.0, 0.0, 1)
		var _i := ids.append(id)
		var _k := keys.append(str(id))
		if alive:
			var _l := living.append(str(id))
			var _a := at.append(where)
	var asked: Array[int] = []
	var ask := func(id: int) -> Vector3:
		asked.append(id)
		return rowless.get(id, Vector3.INF)

	for kind in KINDS:
		var def := DictChecks._Def.new()
		def.kind = kind
		var live := DictChecks._Live.new()
		live.followers = {"h": {"state": 1, "at": Vector3(3.0, 0.0, 0.0), "leader": living[2]}}
		var native: Object = ClassDB.instantiate(&"GSSimObjectives")
		native.call(&"set_defs", [def])
		native.call(&"set_live", true, false)
		var want: PackedInt32Array = native.call(&"begin", [live], living, at)
		var world: Object = ClassDB.instantiate(&"GSSimWorld")
		world.call(&"bind_players", state)
		world.call(&"set_objectives", native)
		var zeros := PackedInt64Array()
		var _z := zeros.resize(PLAYERS * 3)
		check.call(world.call(&"set_participants", ids, keys, zeros), "kind %d: the world takes the participants" % kind, "")
		asked.clear()
		var got: PackedInt32Array = world.call(&"begin_objectives", [live], ask)
		check.call(native.call(&"ready") and got == want and not want.is_empty(),
			"kind %d: begin_objectives names the places begin does (%d)" % [kind, want.size()], "%s against %s" % [got, want])
		var named: PackedStringArray = native.call(&"keys_at", got)
		var same := named.size() == got.size()
		for i in mini(named.size(), got.size()):
			same = same and named[i] == living[got[i]]
		check.call(same, "kind %d: keys_at names them" % kind, str(named))
		check.call(asked.size() > 0 and asked.all(func(id: int) -> bool: return rowless.has(id)),
			"kind %d: only the living without a motor row are asked for" % kind, str(asked))
		# Somebody the table does not know: the caller's own list has to be used.
		var more := ids.duplicate()
		more[0] = 9999
		world.call(&"set_participants", more, keys, zeros)
		var none: PackedInt32Array = world.call(&"begin_objectives", [live], ask)
		check.call(none.is_empty() and not native.call(&"ready"), "kind %d: a participant with no row leaves it not ready" % kind, str(none))
