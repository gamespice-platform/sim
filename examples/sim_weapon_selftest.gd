extends Node

## gs-sim's weapon suite (`godot --headless --path . res://examples/sim_weapon_selftest.tscn`): GSSimWeaponIdleBatch against GSSimWeaponSpread.idle, same inputs, same answers.
## Needs GameSpice Weapon linked and the library installed; without either it says so and passes.

var _passed := 0
var _failed := 0


func _ready() -> void:
	GSLog.set_level(GSLog.Level.ERROR)
	_run.call_deferred()


func _run() -> void:
	print("gs-sim weapon self-test")
	var native := GSSim.has(&"weapon")
	if OS.get_environment("GS_SIM_REQUIRE_NATIVE") == "1":
		_check(native, "the library is loaded (GS_SIM_REQUIRE_NATIVE=1)")
	if native:
		_test_weapon_parity()
	print("")
	print("%d passed, %d failed" % [_passed, _failed])
	get_tree().quit(1 if _failed > 0 else 0)


func _check(ok: bool, what: String, detail: String = "") -> void:
	if ok:
		_passed += 1
		print("  ok    %s" % what)
	else:
		_failed += 1
		print("  FAIL  %s%s" % [what, "" if detail == "" else " (%s)" % detail])


## GameSpice Weapon's addon, linked for the weapon parity test (see README); absent, the test is skipped. Loaded by path, so
## this file parses without it.
const WEAPON_DIR := "res://addons/gs_weapon/"

## Random weapons (tuning, tick rate, rules) and context ticks per weapon.
const WEAPON_CASES := 300
const WEAPON_TICKS := 120


## The arsenal side a behaviour reads: `spread_rules`, `crosshair_cone` and `tick_rate`.
class WeaponArsenal:
	extends RefCounted
	var spread_rules: Variant = null
	var crosshair_cone: bool = false
	var tick_rate: Variant = 0


## The random weapons, then `GSSimWeaponIdleBatch` beside `GSSimWeaponSpread.idle`: same state, same cone. GameSpice
## Weapon has no script tick to compare with any more (its hitscan runs on this library).
func _test_weapon_parity() -> void:
	print("weapon")
	if not ResourceLoader.exists(WEAPON_DIR + "behaviour/gs_weapon_hitscan.gd"):
		print("  skip  %s not linked" % WEAPON_DIR)
		return
	if not GSSim.has(&"weapon_idle"):
		_check(false, "GSSimWeaponIdleBatch is loaded")
		return
	var rng := RandomNumberGenerator.new()
	rng.seed = 20261116
	var seen := {&"ticks": 0, &"same": 0, &"declines": 0, &"rested": 0, &"first_miss": ""}
	for i: int in WEAPON_CASES:
		_idle_case(rng, i, seen)
	var ticks: int = seen[&"ticks"]
	_check(seen[&"same"] == ticks, "%d batched idle ticks: GSSimWeaponIdleBatch leaves the state and tells the behaviour what idle() answers" % ticks, seen[&"first_miss"])
	_check(seen[&"declines"] == ticks, "an untuned entry declines every tick and is left untouched (%d of %d)" % [seen[&"declines"], ticks])
	_check(seen[&"rested"] > ticks / 10 and seen[&"rested"] < ticks * 3 / 4, "the ticks both rest and compute (%d of %d rested)" % [seen[&"rested"], ticks])


## One random weapon for WEAPON_TICKS idle ticks: the batch runs beside idle(), an untuned twin first (declined,
## untouched), then the real one at row 1. Counts into [param seen].
func _idle_case(rng: RandomNumberGenerator, i: int, seen: Dictionary) -> void:
	var batch: Object = ClassDB.instantiate(&"GSSimWeaponIdleBatch")
	var untuned: Object = ClassDB.instantiate(&"GSSimWeaponSpread")
	var untouched := {&"since_use": 3}
	var took := _Took.new()
	var w := _weapon_case(rng)
	var native: Object = w[1]
	var arsenal: Object = w[2]
	var ctx: Object = load(WEAPON_DIR + "core/gs_weapon_context.gd").new()
	var mirror := {}
	var batched := {}
	var hold := 0
	var cone: bool = arsenal.spread_rules != null and arsenal.crosshair_cone
	for t: int in WEAPON_TICKS:
		if hold <= 0:
			hold = _idle_posture(rng, ctx, w[0], t)
		hold -= 1
		ctx.tick = t
		if rng.randf() < 0.04:
			var bloom := float(mirror.get(&"bloom", 0.0)) + rng.randf_range(0.0, 1.5)
			for d: Dictionary in [mirror, batched]:
				d[&"since_use"] = 0
				d[&"bloom"] = bloom
		var still := _weapon_still(ctx, arsenal)
		var got: float = native.idle(mirror, _weapon_row(ctx), still and not cone)
		var entries := [untuned, untouched, took, 0, true, native, batched, took, 1, not cone]
		var flags := _idle_batch_step(batch, entries, ctx, still, got, mirror)
		seen[&"ticks"] += 1
		seen[&"declines"] += flags & 1
		seen[&"rested"] += 1 if got == -2.0 else 0
		if flags & 2:
			seen[&"same"] += 1
		elif seen[&"first_miss"] == "":
			seen[&"first_miss"] = "case %d tick %d: batch shown %s, idle %s, state %s" % [i, t, took.shown, got, _weapon_state_diff(mirror, batched)]


## A fresh idle posture for [method _idle_case]: half the time settled (standing still, maybe hurt),
## else a random one; never aiming. Returns how many ticks to hold it.
func _idle_posture(rng: RandomNumberGenerator, ctx: Object, h: Object, t: int) -> int:
	if rng.randf() < 0.5:
		ctx.speed = 0.0
		ctx.airborne = false
		ctx.crouched = false
		ctx.sliding = false
		ctx.sprinting = false
		ctx.wall_running = false
		ctx.hurt_tick = t - rng.randi_range(0, 80) if rng.randf() < 0.3 else -1
	else:
		_weapon_posture(rng, ctx, h)
	ctx.aiming = false
	return rng.randi_range(1, 30)


## One GSSimWeaponIdleBatch run of [param entries] (an untuned twin at row 0, the real one at row 1) beside idle()'s
## answer [param got] and state [param mirror]. Bit 1: the untuned entry declined untouched; bit 2: the real one
## left the state idle() did and told its behaviour the same cone.
func _idle_batch_step(batch: Object, entries: Array, ctx: Object, still: bool, got: float, mirror: Dictionary) -> int:
	var rows := PackedFloat64Array([0, 0, 0, 0, 0, 0, 0, 0, 0, 1])
	rows.append_array(_weapon_row(ctx))
	rows.append(1.0 if still else 0.0)
	var took: Object = entries[2]
	took.shown = -9.0
	var declined: PackedInt32Array = batch.run(entries, rows, 10)
	var flags := 1 if declined == PackedInt32Array([0]) and entries[1] == {&"since_use": 3} else 0
	var want := got if got != -1.0 else -9.0
	if _weapon_state_diff(mirror, entries[6]) == "" and took.shown == want:
		flags |= 2
	return flags


## Stands in for a behaviour told GSSimWeaponIdleBatch's answer.
class _Took:
	var shown := -9.0

	func idle_native_took(v: float) -> void:
		shown = v


## The game's `idle_still` for [param ctx]: settled (no speed, grounded, standing, no slide, sprint or wall run) and no
## flinch left at the arsenal's rate (at least 64).
func _weapon_still(ctx: Object, arsenal: Object) -> bool:
	if ctx.speed != 0.0 or ctx.airborne or ctx.crouched or ctx.sliding or ctx.sprinting or ctx.wall_running:
		return false
	if ctx.hurt_tick < 0 or ctx.tick < ctx.hurt_tick:
		return true
	return ctx.tick - ctx.hurt_tick > ceili(0.4 * float(maxi(int(arsenal.tick_rate), 64)))


## One random weapon: a hitscan behaviour on a def with random ballistics (fields or class presets), on an arsenal with
## a random tick rate, rules (none, off or on) and crosshair setting, and the native twin set from the same numbers.
func _weapon_case(rng: RandomNumberGenerator) -> Array:
	var b: Object = load(WEAPON_DIR + "tuning/gs_weapon_ballistics.gd").new()
	b.spread = rng.randf_range(0.0, 3.0)
	b.spread_moving = rng.randf_range(0.0, 8.0)
	b.spread_speed_ref = [0.1, 3.0, 6.0, rng.randf_range(0.5, 12.0)][rng.randi_range(0, 3)]
	b.spread_airborne = rng.randf_range(0.0, 10.0)
	b.spread_crouched = rng.randf_range(0.2, 1.0)
	b.bloom = 0.0 if rng.randf() < 0.15 else rng.randf_range(0.05, 1.0)
	b.bloom_max = rng.randf_range(0.5, 6.0)
	b.bloom_recovery = rng.randf_range(0.01, 0.5)
	b.accuracy_class = ["", "rifle", "smg", "lmg", "sniper", "shotgun", "pistol"][rng.randi_range(0, 6)]
	b.bloom_delay_ticks = -1 if rng.randf() < 0.5 else rng.randi_range(0, 20)
	b.settle_ticks = -1 if rng.randf() < 0.5 else rng.randi_range(0, 12)
	for f: StringName in [&"spread_aim", &"spread_hip", &"spread_sprint", &"spread_slide", &"spread_flinch", &"bloom_crouch"]:
		b.set(f, -1.0 if rng.randf() < 0.5 else rng.randf_range(0.0, 2.0))
	var def: Object = load(WEAPON_DIR + "core/gs_weapon_def.gd").new()
	def.id = StringName(["ak", "mp5", "awp", "deagle", "m3", "x"][rng.randi_range(0, 5)])
	def.tuning = b
	def.authored_tick_rate = [0, 64, 128][rng.randi_range(0, 2)]
	def.use_interval_ticks = rng.randi_range(0, 20)
	var arsenal := WeaponArsenal.new()
	arsenal.tick_rate = [0, 33, 64, 128][rng.randi_range(0, 3)]
	arsenal.crosshair_cone = rng.randf() < 0.5
	var pick := rng.randi_range(0, 2)
	if pick > 0:
		var r: Object = load(WEAPON_DIR + "math/gs_weapon_spread_rules.gd").new()
		r.enabled = pick == 2
		r.scale = rng.randf_range(0.5, 2.0)
		for f: StringName in [&"mult_hip", &"mult_aim", &"mult_stand", &"mult_walk", &"mult_run", &"mult_air", &"mult_sprint", &"mult_slide", &"mult_crouch"]:
			r.set(f, rng.randf_range(0.3, 2.5))
		r.walk_speed = rng.randf_range(0.1, 2.0)
		r.run_speed = rng.randf_range(2.0, 6.0)
		r.recovery = 0.0 if rng.randf() < 0.1 else rng.randf_range(0.5, 12.0)
		r.max_spread = 0.0 if rng.randf() < 0.2 else rng.randf_range(2.0, 20.0)
		arsenal.spread_rules = r
	var h: Object = load(WEAPON_DIR + "behaviour/gs_weapon_hitscan.gd").new()
	h.setup(def, arsenal)
	var native: Object = ClassDB.instantiate(&"GSSimWeaponSpread")
	var ok: bool = native.set_tuning(_weapon_tuning(h, b))
	var rules_row := PackedFloat64Array()
	var on: Object = arsenal.spread_rules
	if on != null:
		rules_row = PackedFloat64Array([
			1.0 if on.enabled else 0.0, on.scale, on.mult_hip, on.mult_aim, on.mult_stand, on.mult_walk, on.mult_run,
			on.mult_air, on.mult_sprint, on.mult_slide, on.mult_crouch, on.walk_speed, on.run_speed,
			on.recovery_per_tick(h.running_tick_rate()), on.max_spread,
		])
	ok = native.set_frame(rules_row, arsenal.crosshair_cone, h.running_tick_rate()) and ok
	if not ok:
		_check(false, "the native weapon takes the tuning and frame rows")
	return [h, native, arsenal]


## The tuning row [method GSSimWeaponSpread.set_tuning] takes, from the behaviour's own resolution of its class.
func _weapon_tuning(h: Object, b: Object) -> PackedFloat64Array:
	h._class_of(b)
	return PackedFloat64Array([
		b.spread, b.spread_moving, b.spread_speed_ref, b.spread_airborne, b.spread_crouched, b.bloom, b.bloom_max,
		h.scaled_per_tick(b.bloom_recovery), h._bloom_delay_of(b), h._settle_ticks_of(b),
		b.spread_hip if b.spread_hip >= 0.0 else h._pre_hip,
		b.spread_slide if b.spread_slide >= 0.0 else h._pre_slide,
		b.spread_sprint if b.spread_sprint >= 0.0 else h._pre_sprint,
		b.spread_flinch if b.spread_flinch >= 0.0 else h._pre_flinch,
		b.bloom_crouch if b.bloom_crouch >= 0.0 else h._pre_crouch,
		b.spread_aim if b.spread_aim >= 0.0 else h._pre_aim,
	])


## A random posture on [param ctx]: often still, at the rules' thresholds, or flinching.
func _weapon_posture(rng: RandomNumberGenerator, ctx: Object, h: Object) -> void:
	var r: Object = h._rules_object()
	var speeds := [0.0, 0.0, rng.randf_range(0.0, 10.0), rng.randf_range(0.0, 1.0)]
	if r != null:
		speeds.append_array([r.walk_speed, r.run_speed])
	ctx.speed = speeds[rng.randi_range(0, speeds.size() - 1)]
	ctx.airborne = rng.randf() < 0.2
	ctx.crouched = rng.randf() < 0.25
	ctx.aiming = rng.randf() < 0.3
	ctx.sliding = rng.randf() < 0.1
	ctx.sprinting = rng.randf() < 0.2
	ctx.wall_running = rng.randf() < 0.05
	ctx.hurt_tick = ctx.tick - rng.randi_range(-2, 40) if rng.randf() < 0.3 else -1


## The posture row [method GSSimWeaponSpread.tick] takes.
func _weapon_row(ctx: Object) -> PackedFloat64Array:
	return PackedFloat64Array([
		ctx.speed, 1.0 if ctx.airborne else 0.0, 1.0 if ctx.crouched else 0.0, 1.0 if ctx.aiming else 0.0,
		1.0 if ctx.sliding else 0.0, 1.0 if ctx.sprinting else 0.0, 1.0 if ctx.wall_running else 0.0, ctx.tick, ctx.hurt_tick,
	])


## "" when the two states hold the same keys with the same types and values, else the first difference.
func _weapon_state_diff(want: Dictionary, got: Dictionary) -> String:
	if want.size() != got.size():
		return "keys idle %s batch %s" % [want.keys(), got.keys()]
	for k: Variant in want:
		if not got.has(k):
			return "batch has no %s" % k
		if typeof(want[k]) != typeof(got[k]) or want[k] != got[k]:
			return "%s idle %s (%s) batch %s (%s)" % [k, want[k], type_string(typeof(want[k])), got[k], type_string(typeof(got[k]))]
	return ""
