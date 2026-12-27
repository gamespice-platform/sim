extends RefCounted

## Every other native method that takes a Dictionary reads a typed one (a game's `Dictionary[String, Variant]`) as it
## reads an untyped one, and writes back into it: a typed one must not abort the process.


static func run(check: Callable) -> void:
	print("typed dictionaries")
	if GSSim.has(&"weapon"):
		check.call(_weapon(true) == _weapon(false), "weapon: tick, idle, spread, recoil, fire and the idle batch on a typed state")
		check.call(_weapon(false)[0] != _weapon(false)[1], "weapon: the state is read")
	if GSSim.has(&"player_state") and ClassDB.class_has_method(&"GSSimPlayerState", &"lend_spread"):
		check.call(_loan(true) == _loan(false), "lend_spread and take_spread: a typed state is read and written back")
		check.call((_loan(false)[2] as Dictionary).has("bloom"), "take_spread writes the lent state")
	if ClassDB.class_has_method(&"GSSimPresentLod", &"write_feet"):
		check.call(_feet(true) == _feet(false), "write_feet: typed behaviours and feet are read and written")
		check.call((_feet(false)[1] as Dictionary).size() == 2, "write_feet writes the feet")
	if GSSim.has(&"grid2d"):
		check.call(_forage(true) == _forage(false), "forage_judged: typed pieces")
		check.call(_forage(false) != _forage(false, false), "forage_judged: the pieces are read")
	if GSSim.has(&"interp"):
		check.call(_interp(true) == _interp(false), "interp push and bind_mirror: typed values and pairs")
		check.call((_interp(false)[0] as Dictionary).size() > 0, "interp push: the values are sampled")
	if GSSim.has(&"pvs"):
		check.call(_pvs(true) == [true, 3] and _pvs(false) == [true, 3], "pvs load: a typed set", str([_pvs(true), _pvs(false)]))
	if GSSim.has(&"map_vis"):
		check.call(_map(true) and _map(false), "load_map: a typed map")
	if GSSim.has(&"predict"):
		var predictor: Object = ClassDB.instantiate(&"GSSimPredictor")
		var values := _dict({&"position": Vector3.ONE}, true)
		check.call(predictor.call(&"reconcile", 1, RefCounted.new(), 0, 0, 1, values, 2, 0.1, 0) is int, "reconcile: typed values")
	if ClassDB.class_exists(&"GSSimWorld"):
		var typed := _world(true)
		var plain := _world(false)
		check.call(typed == plain, "world: typed rules, types, guards and pickups", str([typed, plain]))
		check.call(plain.slice(0, 6) == [true, true, true, true, true, true], "world: the rules are understood", str(plain))

	if ClassDB.class_exists(&"GSSimObjectives"):
		_objectives(check)
	if ClassDB.class_exists(&"GSSimSnapshotBatch"):
		_rows(check)
	if ClassDB.class_exists(&"GSSimBotMind"):
		check.call(_walk(true) == _walk(false), "bot ways: typed route and ladder answers", str([_walk(true), _walk(false)]))
		check.call((_walk(false)[0] as PackedFloat64Array)[1] < -0.9, "bot ways: the route is walked")


static func _dict(plain: Dictionary, typed: bool) -> Dictionary:
	if not typed:
		return plain.duplicate()
	var strict: Dictionary[Variant, Variant] = {}
	strict.assign(plain)
	return strict


## A state after each call, with what the call returned.
static func _weapon(typed: bool) -> Array:
	var twin: Object = ClassDB.instantiate(&"GSSimWeaponSpread")
	twin.call(&"set_tuning", PackedFloat64Array([1.0, 2.0, 5.0, 3.0, 0.5, 0.4, 2.0, 0.01, 2.0, 4.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]))
	twin.call(&"set_frame", PackedFloat64Array(), true, 64)
	var posture := PackedFloat64Array([3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 10.0, -100.0])
	var recoil := PackedFloat64Array([64.0, 0.5, 1.0, 1.0, 5.0, 2.0, 1.0, 0.5, 0.5, 7.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0])
	var strict: Dictionary[String, Variant] = {}
	if typed:
		strict.assign({"since_use": 1, "bloom": 0.7})
	var state: Dictionary = strict if typed else {"since_use": 1, "bloom": 0.7}
	var out: Array = [twin.call(&"spread", state, posture), twin.call(&"spread", _dict({}, typed), posture)]
	out.append_array([twin.call(&"tick", state, posture), state.duplicate()])
	out.append_array([twin.call(&"idle", state, posture, false), state.duplicate()])
	out.append_array([twin.call(&"recoil", state, posture, recoil, Vector3.FORWARD), state.duplicate()])
	var pellets: Array[Vector3] = []
	out.append_array([twin.call(&"fire", state, posture, recoil, Vector3.FORWARD, 1, 0, 3, false, pellets), state.duplicate()])
	var batch: Object = ClassDB.instantiate(&"GSSimWeaponIdleBatch")
	var row := posture.duplicate()
	row.append(0.0)
	var taker := Taker.new()
	out.append_array([batch.call(&"run", [twin, state, taker, 0, false], row, 10), taker.shown, state.duplicate()])
	# A typed copy compares by content.
	for i in out.size():
		if out[i] is Dictionary:
			out[i] = _plain(out[i])
	return out


static func _plain(from: Dictionary) -> Dictionary:
	var out := {}
	for key: Variant in from:
		out[str(key)] = from[key]
	return out


static func _loan(typed: bool) -> Array:
	var twin: Object = ClassDB.instantiate(&"GSSimWeaponSpread")
	twin.call(&"set_tuning", PackedFloat64Array([1.0, 2.0, 5.0, 3.0, 0.5, 0.4, 2.0, 0.01, 2.0, 4.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]))
	var table: Object = ClassDB.instantiate(&"GSSimPlayerState")
	var slot: int = table.call(&"add", 7)
	var serial: int = table.call(&"lend_spread", slot, twin, _dict({"since_use": 5, "bloom": 0.5}, typed), false, 64)
	var back := _dict({"motion": 9.0}, typed)
	var shown: PackedFloat64Array = table.call(&"take_spread", slot, serial, twin, back)
	return [serial > 0, shown, _plain(back)]


static func _feet(typed: bool) -> Array:
	var behaviours := {}
	for i in 2:
		var b := Behaviour.new()
		b.net_position = Vector3(i + 1.0, 0.0, 0.0)
		b.identity = Ident.new()
		b.identity.net_id = 10 + i
		behaviours[i] = b
	var feet := _dict({}, typed)
	var lod: Object = ClassDB.instantiate(&"GSSimPresentLod")
	var written: int = lod.call(&"write_feet", _dict(behaviours, typed), feet)
	return [written, _plain(feet)]


static func _forage(typed: bool, held := true) -> PackedFloat64Array:
	var grid: Object = ClassDB.instantiate(&"GSSimGrid2D")
	grid.call(&"place_sized", 1, Vector2(10.0, 0.0), 3.0)
	var piece := Piece.new()
	var pieces := _dict({1: piece} if held else {}, typed)
	return grid.call(&"forage_judged", Vector2.ZERO, 100.0, -1, true, pieces, 1, 10.0, 1.25, 1.25)


static func _interp(typed: bool) -> Array:
	var interp: Object = ClassDB.instantiate(&"GSSimInterpolator")
	interp.call(&"push", 1, 10, _dict({&"position": Vector3.ZERO}, typed))
	interp.call(&"push", 1, 12, _dict({&"position": Vector3.ONE}, typed))
	var node := Node3D.new()
	var behaviour := Behaviour.new()
	interp.call(&"bind_mirror", behaviour, node, PackedStringArray(), _dict({&"position": &"net_position"}, typed), &"net_position")
	var out: Array = [interp.call(&"sample", 1, 11.0, 4.0), interp.call(&"mirror_count")]
	node.free()
	return out


static func _pvs(typed: bool) -> Array:
	var pvs: Object = ClassDB.instantiate(&"GSSimPvs")
	var loaded: bool = pvs.call(&"load", _dict({"serial": 3, "planes": PackedFloat32Array(), "nodes": PackedInt32Array(),
		"head": -1, "leaf_cluster": PackedInt32Array([0]), "rows": PackedByteArray([1]), "row_bytes": 1,
		"clusters": 1, "bounds": AABB(Vector3.ZERO, Vector3.ONE)}, typed))
	return [loaded, pvs.call(&"serial")]


static func _map(typed: bool) -> bool:
	var vis: Object = ClassDB.instantiate(&"GSSimMapVis")
	return vis.call(&"load_map", _dict({"planes": PackedFloat32Array([1.0, 0.0, 0.0, 0.0]), "nodes": PackedInt32Array([0, -1, -1]),
		"leaf_cluster": PackedInt32Array([0]), "cluster_area": PackedInt32Array([0]),
		"pvs_offsets": PackedInt32Array([0]), "pvs": PackedByteArray([1]), "head": 0,
		"portals": PackedInt32Array()}, typed))


## What each setter answers; the first six need no bound player state.
static func _world(typed: bool) -> Array:
	var world: Object = ClassDB.instantiate(&"GSSimWorld")
	var kind := {"falloff_start": 0.0, "falloff_end": 1.0, "falloff_floor": 1.0, "armour_share": 0.5, "armour_wear": 1.0,
		"self_scale": 1.0, "friendly_scale": 1.0, "uses_hit_groups": true, "knockback_per_point": 0.0, "lethal_is_final": false}
	var types: Array = [_dict(kind, typed)]
	if typed:
		var strict: Array[Dictionary] = []
		strict.assign(types)
		types = strict
	var out: Array = [
		world.call(&"set_turn_rules", _dict({"settle_slack": 1, "sprint_blocks_aim": true, "sprint_blocks_fire": true,
			"sprint_shot_follows_barrel": false}, typed)),
		world.call(&"set_damage_types", types, PackedFloat64Array()),
		world.call(&"set_projectiles", _dict({"gravity": 9.8, "damping": 0.0, "bounce": 0.5, "friction": 0.5,
			"rest_speed": 0.1, "max_bounces": 2}, typed), PackedFloat64Array()),
		world.call(&"set_zones", _dict({"pulse": 0.5, "pulse_ticks": 32, "supply_ticks": 64, "damage_type": 0}, typed),
			PackedFloat64Array(), PackedFloat64Array()),
		world.call(&"set_stomps", _dict({"enabled": true, "damage": 10.0, "min_speed": 1.0, "head_tolerance": 0.2,
			"same_team": false, "bounce": 4.0, "cooldown_ticks": 8, "damage_type": 0, "weapon": 0}, typed)),
		world.call(&"add_pickup", _dict({"id": 1, "gives": 1, "amount": 25.0, "at": Vector3.ZERO, "radius": 1.0,
			"height": 1.0}, typed)),
	]
	# Unbound, so both answer false; the dictionaries are still read.
	out.append(world.call(&"add_player", 1, _dict({"rate": 64, "max_slots": 4, "slot_capacity": 1,
		"fire_buffer_seconds": 0.1, "auto_switch_on_empty": true}, typed)))
	out.append(world.call(&"set_target", 1, 0, _dict({}, typed), PackedInt64Array()))
	return out


static func _objectives(check: Callable) -> void:
	var def := _Def.new()
	var strict_owned: Dictionary[int, Array] = {2: [&"point"]}
	def.requires_owned = strict_owned
	var native: Object = ClassDB.instantiate(&"GSSimObjectives")
	check.call(native.set_defs([def]), "a def with a typed requires_owned is read")

	# Holdout writes its clocks back, rescue its followers: kinds 5 and 4.
	var plain := _Live.new()
	plain.followers = {"h": {"state": 1, "at": Vector3(3.0, 0.0, 0.0), "leader": "a"}}
	var strict := _Live.new()
	var clocks: Dictionary[int, int] = {1: 50}
	strict.clocks = clocks
	var one: Dictionary[String, Variant] = {"state": 1, "at": Vector3(3.0, 0.0, 0.0), "leader": "a"}
	var followers: Dictionary[String, Dictionary] = {"h": one}
	strict.followers = followers
	for kind: int in [5, 4]:
		var was_plain := var_to_str([plain.clocks, plain.followers])
		var ran_plain := _tick(kind, plain)
		var ran_strict := _tick(kind, strict)
		var what := "holdout clocks" if kind == 5 else "rescue followers"
		check.call(ran_plain and var_to_str([plain.clocks, plain.followers]) != was_plain, "%s: the untyped tick writes" % what)
		check.call(ran_strict, "%s: typed live dictionaries are read" % what)
		var same: bool = strict.clocks.size() == plain.clocks.size() and strict.clocks.get(1) == plain.clocks.get(1)
		var got: Dictionary = strict.followers.get("h", {})
		var want: Dictionary = plain.followers.get("h", {})
		for key: String in ["state", "at", "leader"]:
			same = same and got.get(key) == want.get(key)
		check.call(same, "%s: written into typed dictionaries as into untyped" % what)


static func _tick(kind: int, live: _Live) -> bool:
	var def := _Def.new()
	def.kind = kind
	var native: Object = ClassDB.instantiate(&"GSSimObjectives")
	if not native.set_defs([def]):
		return false
	native.set_live(true, false)
	var places: PackedInt32Array = native.begin([live], PackedStringArray(["a"]), PackedVector3Array([Vector3.ZERO]))
	if not native.ready():
		return false
	for place: int in places:
		native.set_rows(PackedInt32Array([place]), PackedInt32Array([1, 1, 1, 1]))
	return native.run_from(0, 1) >= 0


## The state mirror's rows as typed arrays: taken, as a call that answers rather than one that is refused.
static func _rows(check: Callable) -> void:
	var batch: Object = ClassDB.instantiate(&"GSSimSnapshotBatch")
	var rows: Array[Array] = [[&"a", &"b"]]
	var behaviour := RefCounted.new()
	var node := Node3D.new()
	check.call(batch.call(&"register", 1, rows, null) is bool, "register: typed parts")
	check.call(batch.call(&"register_predicted", 1, rows) is bool, "register_predicted: typed parts")
	check.call(batch.call(&"bind_state_copies", 1, behaviour, rows) is bool, "bind_state_copies: typed rows")
	check.call(batch.call(&"bind_state_mirror", 1, behaviour, RefCounted.new(), node, &"tick", rows, 1.0) is bool,
		"bind_state_mirror: typed guard rows")
	node.free()


## `[walk_to's row, ride_told]` for a route leading north over a ladder while the goal lies east.
static func _walk(typed: bool) -> Array:
	var route := {"points": PackedVector3Array([Vector3.ZERO, Vector3(0.0, 0.0, -9.0)]), "rides": PackedInt32Array([3, -1])}
	var ladder := {"box": AABB(Vector3.ZERO, Vector3.ONE), "to": Vector3(0.0, 3.0, 0.0)}
	if typed:
		var strict_route: Dictionary[String, Variant] = {}
		strict_route.assign(route)
		route = strict_route
		var strict_ladder: Dictionary[String, Variant] = {}
		strict_ladder.assign(ladder)
		ladder = strict_ladder
	var mind: Object = ClassDB.instantiate(&"GSSimBotMind")
	mind.set_ways(
		func(_from: Vector3, _to: Vector3) -> Dictionary: return route,
		func(_ride: int) -> Dictionary: return ladder)
	var row: PackedFloat64Array = mind.walk_to(Vector3.ZERO, Vector3(9.0, 0.0, 0.0), false, 0.0)
	return [row, mind.ride_told()]


## One object standing for both a def and its live objective, holding only what the native reader asks for.
class _Def:
	var id := &"point"
	var kind := 0
	var area: _Area = _Area.new()
	var flag_capture_area: Object = null
	var rescue_area: _Area = _Area.new()
	var initial_team := 1
	var wins_round := false
	var capture_ticks := 100
	var capture_required_to_start := 1
	var capture_required := 1
	var capture_scales_with_players := true
	var bomb_plant_ticks := 1
	var bomb_fuse_ticks := 1
	var bomb_defuse_ticks := 1
	var bomb_defuse_kit_ticks := 1
	var bomb_defuse_radius := 1.0
	var bomb_pickup_radius := 1.0
	var payload_speed := 1.0
	var payload_push_radius := 1.0
	var payload_recede_ticks := 1
	var flag_return_ticks := 1
	var flag_touch_returns := false
	var flag_requires_own_at_home := false
	var flag_touch_radius := 1.0
	var flag_capture_at_own_stand := false
	var flag_pickup_delay_ticks := 0
	var rescue_touch_radius := 3.0
	var rescue_follow_distance := 1.0
	var rescue_required := 0
	var holdout_ticks := 100
	var holdout_requires_presence := true
	var holdout_all_teams := false
	var capturable_by := PackedInt32Array()
	var payload_path := PackedVector3Array()
	var payload_gradient := PackedInt32Array()
	var payload_checkpoints := PackedFloat32Array()
	var rescue_starts := PackedVector3Array([Vector3.ZERO])
	var rescue_followers: Array = ["h"]
	var requires_owned: Dictionary = {}
	var holdout_owner_of := &""


class _Area:
	var shape := 3
	var centre := Vector3.ZERO
	var radius := 5.0
	var half_height := 5.0
	var half_extents := Vector3.ONE


class _Live:
	var phase := 1
	var owner_team := 1
	var tick := 0
	var locked := false
	var clocks: Dictionary = {1: 50}
	var followers: Dictionary = {}
	var _leader := 0
	var _rescued := 0
	var _last_fraction := -1.0


class Taker:
	extends RefCounted
	var shown := 0.0

	func idle_native_took(value: float) -> void:
		shown = value


class Ident:
	extends RefCounted
	var net_id := 0

	func is_predicted() -> bool:
		return false


class Behaviour:
	extends RefCounted
	var identity: Ident = null
	var net_position := Vector3.ZERO


class Grown:
	extends RefCounted
	var mass := 100.0


class Piece:
	extends RefCounted
	var owner_id := 2
	var state := Grown.new()
