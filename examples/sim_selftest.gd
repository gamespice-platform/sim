extends Node

## gs-sim's suite (`godot --headless --path . res://examples/sim_selftest.tscn`): each native module on known inputs.
## With no library installed the native half is skipped and says so; CI's native-suites job installs it, so a missing library fails.

const CHANNEL := "gs.sim.selftest"

const NetExactChecks := preload("res://examples/net_exact_checks.gd")
const ServerTickChecks := preload("res://examples/server_tick_checks.gd")
const PlayerStateChecks := preload("res://examples/player_state_checks.gd")
const ShotsChecks := preload("res://examples/shots_checks.gd")
const WorldHoldChecks := preload("res://examples/world_hold_checks.gd")
const DeadlineChecks := preload("res://examples/deadline_checks.gd")
const ReachChecks := preload("res://examples/reach_checks.gd")
const ReachPassChecks := preload("res://examples/reach_pass_checks.gd")
const ViewArmsHandsChecks := preload("res://examples/view_arms_hands_checks.gd")
const ViewArmsSleeveChecks := preload("view_arms_sleeve_checks.gd")
const KillcamFiresChecks := preload("killcam_fires_checks.gd")
const FeetChecks := preload("res://examples/feet_checks.gd")
const BotTableChecks := preload("res://examples/bot_table_checks.gd")
const ContactTurnChecks := preload("res://examples/contact_turn_checks.gd")
const PoseChecks := preload("res://examples/pose_checks.gd")


## GSSimTimer: how many times each length is slept. The lateness check reads the fastest wake.
const TIMER_SAMPLES := 7


var _passed := 0
var _failed := 0


func _ready() -> void:
	GSLog.set_level(GSLog.Level.ERROR)
	_run.call_deferred()


func _run() -> void:
	print("gs-sim self-test")
	var native := GSSim.has(&"bots")
	print("  native bots module: %s" % ("loaded" if native else "absent (script fallback only)"))
	if OS.get_environment("GS_SIM_REQUIRE_NATIVE") == "1":
		_check(native, "the library is loaded (GS_SIM_REQUIRE_NATIVE=1)")
	if GSSim.has(&"threat"):
		_test_threat()
	if GSSim.has(&"arms"):
		_test_arms_clearance()
		if ClassDB.class_has_method(&"GSSimViewArms", &"reach_arm"):
			print("reach_arm")
			ReachChecks.run(_check, self)
			ReachPassChecks.run(_check, self)
		if ClassDB.class_has_method(&"GSSimViewArms", &"aim_hands"):
			print("view arms hands")
			ViewArmsHandsChecks.run(_check, self)
		if ClassDB.class_has_method(&"GSSimViewArms", &"sleeve_plane"):
			print("view arms sleeve")
			ViewArmsSleeveChecks.run(_check, self)
	if GSSim.has(&"killcam_fires"):
		KillcamFiresChecks.run(_check)
	if GSSim.has(&"sight"):
		await _test_sight_ray_parity()
		await _test_sight_clear_to_parity()
	if GSSim.has(&"timer"):
		_test_timer()
		DeadlineChecks.run(_check)
	preload("res://examples/nav_join_checks.gd").run(_check)
	preload("res://examples/nav_poly_checks.gd").run(_check)
	if GSSim.has(&"present"):
		FeetChecks.run(_check)
	if GSSim.has(&"shots"):
		ShotsChecks.run(_check)
	if ClassDB.class_exists(&"GSSimServerTick") and ClassDB.class_has_method(&"GSSimServerTick", &"pre"):
		ServerTickChecks.run(_check)
	if GSSim.has(&"player_state"):
		PlayerStateChecks.run(_check)
	if GSSim.has(&"bot_table"):
		BotTableChecks.run(_check)
		ContactTurnChecks.run(_check)
	if ClassDB.class_has_method(&"GSSimFcBotTick", &"think_one"):
		var thought: Array = []
		preload("res://examples/think_one_checks.gd").run(_check, thought)
		_check(not thought.is_empty(), "think_one: the checks ran to the end")
	if GSSim.has(&"rank"):
		RankChecks.run(_check)
	if GSSim.has(&"pose") and ClassDB.class_has_method(&"GSSimPoseBlend", &"record"):
		PoseChecks.run(_check)
	for checks: GDScript in [preload("res://examples/near_checks.gd"), preload("res://examples/crowd_step_checks.gd"), preload("res://examples/bot_spacing_checks.gd"), preload("res://examples/gather_checks.gd"), preload("res://examples/course_checks.gd"), preload("res://examples/zones_checks.gd"), preload("res://examples/runs_checks.gd"), preload("res://examples/course_tick_checks.gd"), preload("res://examples/traps_checks.gd"), preload("res://examples/deathrun_checks.gd"), preload("res://examples/hunger_checks.gd"), preload("res://examples/playlot_checks.gd"), preload("res://examples/buses_checks.gd"), preload("res://examples/movers_checks.gd"), preload("res://examples/figure_mind_checks.gd"), preload("res://examples/air_pose_checks.gd"), preload("res://examples/vehicle_checks.gd"), preload("res://examples/decks_checks.gd"), preload("res://examples/dict_checks.gd"), preload("res://examples/binding_checks.gd"), NetExactChecks]:
		await checks.call(&"run", _check)
	if ClassDB.class_exists(&"GSSimRandom"):
		_test_mix4()
	_run_npc_checks()
	preload("res://examples/roster_leaver_checks.gd").run(_check)
	preload("res://examples/roster_guard_checks.gd").run(_check)
	preload("res://examples/bot_trigger_checks.gd").run(_check)
	preload("res://examples/thrown_checks.gd").run(_check, self)
	for checks: GDScript in [preload("res://examples/prop_field_checks.gd"), preload("res://examples/gun_wall_checks.gd"), preload("res://examples/death_eyes_checks.gd")]:
		await checks.call(&"run", _check, self)
	_run_table_checks()
	preload("res://examples/body_turns_checks.gd").run(_check, self)
	await preload("res://examples/view_lights_checks.gd").run(self, _check)
	preload("res://examples/tree_watch_checks.gd").run(self, _check)
	preload("res://examples/fx_sweep_checks.gd").run(self, _check)
	await preload("res://examples/roof_mask_checks.gd").run(_check, self)
	preload("res://examples/barrel_smoke_checks.gd").run(self, _check)
	for checks: GDScript in [preload("res://examples/weapon_pose_checks.gd"), preload("res://examples/pack_pose_checks.gd"), preload("res://examples/reload_seq_checks.gd"),
			preload("res://examples/view_hands_checks.gd"), preload("res://examples/gun_view_checks.gd"), preload("res://examples/layer_watch_checks.gd")]:
		checks.call(&"run", _check, self)
	await preload("res://examples/room_rays_checks.gd").run(_check, self)
	preload("res://examples/world_objectives_checks.gd").run(_check)
	if GSSim.has(&"world_hold"):
		WorldHoldChecks.run(_check, self)
	print("")
	print("%d passed, %d failed" % [_passed, _failed])
	get_tree().quit(1 if _failed > 0 else 0)


func _run_npc_checks() -> void:
	preload("res://examples/npc_steer_checks.gd").run(_check, self)
	preload("res://examples/horde_bodies_checks.gd").run(_check, self)
	preload("res://examples/prey_checks.gd").run(_check, self)
	preload("res://examples/npc_ai_ring_checks.gd").run(_check)


## The checks that need neither the tree nor a frame.
func _run_table_checks() -> void:
	preload("res://examples/stat_graph_checks.gd").run(_check)
	preload("res://examples/crowd_look_checks.gd").run(_check)
	preload("res://examples/sever_checks.gd").run(_check)
	preload("res://examples/match_air_checks.gd").run(_check)


## GSSimRandom.mix4 against values of gs-core's GSRandomStream.mix4 script.
func _test_mix4() -> void:
	var native: Object = ClassDB.instantiate(&"GSSimRandom")
	var cases: Dictionary[Array, int] = {
		[0, 0, 0, 0]: 3535263047353250136,
		[1, 2, 3, 4]: -2045675820119855103,
		[-1, -2, -3, -4]: -2022855309331007447,
		[20261221, 7, 4096, 11]: 7810186933650345957,
	}
	for c: Array in cases:
		var got: int = native.callv(&"mix4", c)
		_check(got == cases[c], "mix4%s equals the script's value" % [c], str(got))


## GSSimTimer: never short, on time where the OS allows (not the 15.6 ms Windows tick), and the resolution only on Windows.
func _test_timer() -> void:
	var t: Object = ClassDB.instantiate(&"GSSimTimer")
	var kind := str(t.call(&"sleep_kind"))
	_check(not kind.is_empty(), "the timer names its sleep", kind)
	# Each length is slept TIMER_SAMPLES times. Every sample must be long enough. Lateness is judged by the
	# fastest wake: on a loaded box (PH runs 40+ suites) the scheduler can preempt any single sample for
	# 150-230 ms. That delay comes from the run queue, not the timer, and a coarse timer is late on every sample.
	var worst := 0
	for usec: int in [300, 1000, 2500]:
		var best := 1 << 62
		var shortest := 1 << 62
		for i in TIMER_SAMPLES:
			var t0 := Time.get_ticks_usec()
			t.call(&"sleep_usec", usec)
			var took := Time.get_ticks_usec() - t0
			shortest = mini(shortest, took)
			best = mini(best, took - usec)
		_check(shortest >= usec, "a %d us timer sleep is never short (%d samples)" % [usec, TIMER_SAMPLES], str(shortest))
		worst = maxi(worst, best)
	# Loose: a loaded build box may be late, but never a whole Windows tick on a precise sleep.
	if bool(t.call(&"is_precise")):
		_check(worst < 12000, "a precise timer sleep wakes well inside the 15.6 ms Windows tick", "fastest wake %d us late" % worst)
	var raised := bool(t.call(&"request_resolution_ms", 1))
	_check(raised == (OS.get_name() == "Windows"), "the timer resolution is raised on Windows only", str(raised))
	_check(int(t.call(&"resolution_ms")) == (1 if raised else 0), "the held resolution reads back")
	t.call(&"release_resolution")
	_check(int(t.call(&"resolution_ms")) == 0, "release gives the resolution back")
	var off: Dictionary = t.call(&"apply_process_qos", 0)
	_check(str(off.get("line", "")).ends_with("off (old path)") and int(t.call(&"resolution_ms")) == 0,
		"process qos mode 0 touches nothing", str(off))
	var on: Dictionary = t.call(&"apply_process_qos", 2)
	var on_windows := OS.get_name() == "Windows"
	_check(bool(on.get("windows", false)) == on_windows, "process qos knows whether it is on Windows", str(on))
	if on_windows:
		_check(str(on.get("priority_after", "")) in ["above normal", "high", "realtime"], "process qos 2 runs at above normal or higher", str(on))
		_check(int(t.call(&"resolution_ms")) == int(on.get("resolution_ms", -1)), "process qos holds its timer resolution on the timer", str(on))
	else:
		_check(str(on.get("line", "")).ends_with("nothing to set (not Windows)") and int(t.call(&"resolution_ms")) == 0,
			"process qos is a no-op off Windows", str(on))
	t.call(&"release_resolution")


func _check(ok: bool, what: String, detail: String = "") -> void:
	if ok:
		_passed += 1
		print("  ok    %s" % what)
	else:
		_failed += 1
		print("  FAIL  %s%s" % [what, "" if detail == "" else " (%s)" % detail])


## Random sight rays through GSSimSightRay against the script's PhysicsRayQueryParameters3D ray (same mask, exclusions
## and end point), on the main thread and on a worker holding the lock, after a rebind changes the mask, and with a jail
## cell bound (gs_map's GSMapGlassSight.blocks in front, written out here: glass on its own layer).
func _test_sight_ray_parity() -> void:
	var root := Node3D.new()
	add_child(root)
	var rng := RandomNumberGenerator.new()
	rng.seed = 4242
	var rids := _sight_boxes(root, rng)
	await get_tree().physics_frame
	await get_tree().physics_frame
	var space := root.get_world_3d().direct_space_state
	var exclude: Array[RID] = [rids[1], rids[2], rids[3]]
	var ray: Object = ClassDB.instantiate(&"GSSimSightRay")
	var lock := Mutex.new()
	var cases := _sight_cases(rng)
	var blocked := 0
	var centre := Vector3(0.5, 0.0, -0.5)
	var radius := 8.0
	var margin := 2.0
	var by_glass := 0
	for config: Array in [[1, false], [3, false], [1, true]]:
		var mask: int = config[0]
		var jail: bool = config[1]
		var what := "mask %d%s" % [mask, " with a jail cell" if jail else ""]
		if jail:
			ray.call(&"bind", space, mask, exclude, lock, space, 4, centre, radius, radius + margin)
		else:
			ray.call(&"bind", space, mask, exclude, lock, null, 0, Vector3.ZERO, 0.0, 0.0)
		var q := PhysicsRayQueryParameters3D.new()
		q.collision_mask = mask
		q.exclude = exclude
		q.collide_with_areas = false
		q.collide_with_bodies = true
		q.hit_from_inside = false
		var want: Array[bool] = []
		for c: Array in cases:
			if jail and (c[0] as Vector3).distance_to(centre) < radius:
				var g := PhysicsRayQueryParameters3D.create(c[0], c[1], 4)
				var hit := space.intersect_ray(g)
				if not hit.is_empty() and (hit["position"] as Vector3).distance_to(centre) < radius + margin:
					by_glass += 1
					want.append(false)
					continue
			var offset: Vector3 = c[1] - c[0]
			var distance := offset.length()
			if distance <= 0.0001:
				want.append(true)
				continue
			q.from = c[0]
			q.to = c[0] + offset / distance * distance
			want.append(space.intersect_ray(q).is_empty())
		var main_miss := -1
		for i in cases.size():
			var got: bool = ray.call(&"clear", cases[i][0], cases[i][1])
			if not got:
				blocked += 1
			if got != want[i] and main_miss < 0:
				main_miss = i
		_check(main_miss < 0, "%s: %d native sight rays match the script ray" % [what, cases.size()], "" if main_miss < 0 else "case %d %s" % [main_miss, cases[main_miss]])
		var thread := Thread.new()
		thread.start(func() -> int:
			var miss := -1
			for i in cases.size():
				if bool(ray.call(&"clear", cases[i][0], cases[i][1])) != want[i] and miss < 0:
					miss = i
			return miss)
		var worker_miss: int = thread.wait_to_finish()
		_check(worker_miss < 0, "%s: the same rays on a worker under the lock match" % what, str(worker_miss))
	_check(blocked > 600 and blocked < 11400, "the rays mix blocked and clear", str(blocked))
	_check(by_glass > 20, "the jail glass blocks some rays from inside the cell", str(by_glass))
	ray.call(&"bind", null, 1, exclude, null, null, 0, Vector3.ZERO, 0.0, 0.0)
	_check(bool(ray.call(&"clear", Vector3.ZERO, Vector3(100, 0, 0))), "with no space bound every ray is clear")
	root.queue_free()


## GSSimSightRay.clear_to against a game's `_clear_between` ray (PhysicsRayQueryParameters3D.create(from, to) with the
## mask set, no exclusions): the end point as given and no short-ray answer, so every ray agrees to the bit.
func _test_sight_clear_to_parity() -> void:
	var root := Node3D.new()
	add_child(root)
	var rng := RandomNumberGenerator.new()
	rng.seed = 5151
	var _rids := _sight_boxes(root, rng)
	await get_tree().physics_frame
	await get_tree().physics_frame
	var space := root.get_world_3d().direct_space_state
	var ray: Object = ClassDB.instantiate(&"GSSimSightRay")
	var cases := _sight_cases(rng)
	var blocked := 0
	for mask: int in [1, 3, 7]:
		ray.call(&"bind", space, mask, [] as Array[RID], null, null, 0, Vector3.ZERO, 0.0, 0.0)
		var miss := -1
		for i in cases.size():
			var q := PhysicsRayQueryParameters3D.create(cases[i][0], cases[i][1])
			q.collision_mask = mask
			var want := space.intersect_ray(q).is_empty()
			var got: bool = ray.call(&"clear_to", cases[i][0], cases[i][1])
			blocked += 0 if got else 1
			if got != want and miss < 0:
				miss = i
		_check(miss < 0, "clear_to, mask %d: %d rays match the script's created ray" % [mask, cases.size()], "" if miss < 0 else "case %d %s" % [miss, cases[miss]])
	_check(blocked > 600, "the clear_to rays mix blocked and clear", str(blocked))
	root.queue_free()


## Sixty static boxes on three layers (1 walls, 2 more walls, 4 glass), scattered over the scene; their RIDs.
func _sight_boxes(root: Node3D, rng: RandomNumberGenerator) -> Array[RID]:
	var rids: Array[RID] = []
	for i in 60:
		var body := StaticBody3D.new()
		body.collision_layer = 4 if i % 7 == 3 else (2 if i % 4 == 0 else 1)
		var shape := CollisionShape3D.new()
		var box := BoxShape3D.new()
		box.size = Vector3(rng.randf_range(0.3, 4.0), rng.randf_range(0.3, 4.0), rng.randf_range(0.3, 4.0))
		shape.shape = box
		body.add_child(shape)
		var spread := 10.0 if body.collision_layer == 4 else 25.0
		body.position = Vector3(rng.randf_range(-spread, spread), rng.randf_range(-3.0, 3.0), rng.randf_range(-spread, spread))
		root.add_child(body)
		rids.append(body.get_rid())
	return rids


## 4000 random [from, to] pairs, half starting near the middle, a few too short to cast.
func _sight_cases(rng: RandomNumberGenerator) -> Array:
	var cases: Array = []
	for i in 4000:
		var reach := 30.0 if i % 2 == 0 else 9.0
		var from := Vector3(rng.randf_range(-reach, reach), rng.randf_range(-4.0, 4.0), rng.randf_range(-reach, reach))
		var to := Vector3(rng.randf_range(-30.0, 30.0), rng.randf_range(-4.0, 4.0), rng.randf_range(-30.0, 30.0))
		if i % 50 == 0:
			to = from + Vector3(0.00003, 0.0, 0.00004)
		cases.append([from, to])
	return cases


## GSSimBotThreat: a special counts twelve metres closer, a sitter is never ranked but still breaks the calm, commons are counted.
## The seeded script-against-native parity lives in Zombie Zone's `headless_native_threat`.
func _test_threat() -> void:
	print("bot threat ranking")
	var t: Object = ClassDB.instantiate(&"GSSimBotThreat")
	var grid: Object = ClassDB.instantiate(&"GSSimCrowdGrid")
	grid.call(&"setup", 4.0)
	var ids := PackedInt64Array([10, 11, 12, 13])
	var at := PackedVector3Array([Vector3(0, 0, 5), Vector3(0, 0, 9), Vector3(0, 0, 1), Vector3(0, 0, 30)])
	grid.call(&"fill", ids, at)
	var common := ClassDB.class_get_integer_constant(&"GSSimBotThreat", &"COMMON")
	t.call(&"register", 10, 1.7, common)
	t.call(&"register", 11, 1.7, ClassDB.class_get_integer_constant(&"GSSimBotThreat", &"SPECIAL"))
	t.call(&"register", 12, 1.7, common | ClassDB.class_get_integer_constant(&"GSSimBotThreat", &"SITTING"))
	t.call(&"register", 13, 1.7, common)
	var top: PackedInt32Array = t.call(&"rank", grid, Vector3.ZERO, Vector3(0, 1.6, 0), 20.0, 2.0)
	_check(Array(top) == [1, 0], "the special at nine metres outranks the common at five; the sitter and the far one are left", str(top))
	_check(not bool(t.call(&"calm")), "a sitter a metre away still breaks the calm")
	_check(int(t.call(&"commons", grid, Vector3.ZERO, 10.0)) == 2, "two commons within ten metres (the sitter is one)")
	t.call(&"forget", 10)
	top = t.call(&"rank", grid, Vector3.ZERO, Vector3(0, 1.6, 0), 20.0, 0.5)
	_check(Array(top) == [1] and bool(t.call(&"calm")), "a forgotten zombie is not ranked, and nobody is within half a metre")


## Random arm poses checked one by one.
const ARM_CASES := 4000
## The turns the clearance scan tries, degrees, and the share of the way it eases each call (`gs-sim-arms`' `ANGLES`, `EASE`).
const ARM_TURNS: Array[float] = [0.0, 15.0, -15.0, 30.0, -30.0, 45.0, -45.0, 60.0, -60.0, 80.0, -80.0]
const ARM_EASE := 0.35


## The elbow clearance scan, `GSSimViewArms.clear_pole`: it eases from the last turn toward one of its turns, the pole it
## returns is the given one turned that far, and the depth it reports fits in the box.
func _test_arms_clearance() -> void:
	print("arms")
	var native: Object = ClassDB.instantiate(&"GSSimViewArms")
	var rng := RandomNumberGenerator.new()
	rng.seed = 20261113
	var right := 0
	var buried := 0
	var first_miss := ""
	for i: int in ARM_CASES:
		var c := _arm_case(rng)
		var got: PackedFloat64Array = native.clear_pole(c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], c[8])
		var best: float = c[8] + (got[3] - c[8]) / ARM_EASE
		var turned: Vector3 = c[3].rotated(c[4], deg_to_rad(got[3]))
		var size: Vector3 = c[6].size
		var tried := ARM_TURNS.any(func(turn: float) -> bool: return absf(turn - best) < 0.001)
		if (
			tried and turned.distance_to(Vector3(got[0], got[1], got[2])) < 0.0001
			and got[4] >= 0.0 and got[4] <= size[size.min_axis_index()] * 0.5 + 0.0001
		):
			right += 1
		elif first_miss == "":
			first_miss = "case %d: %s from turn %s" % [i, got, c[8]]
		if got[4] > 0.0 or absf(best) > 0.001:
			buried += 1
	_check(right == ARM_CASES, "%d random arm poses: the scan eases to a turn it tries and turns the pole that far" % ARM_CASES, first_miss)
	_check(buried > ARM_CASES / 4, "the poses reach the box (%d of %d turn or stay buried)" % [buried, ARM_CASES])


## One random arm: shoulder, hand target, bone lengths, pole, unit shoulder-to-hand axis, a rigid
## anchor transform, and a box in anchor space set around the arm so most poses touch it.
func _arm_case(rng: RandomNumberGenerator) -> Array:
	var shoulder := Vector3(rng.randf_range(-0.3, 0.3), rng.randf_range(1.2, 1.6), rng.randf_range(-0.2, 0.2))
	var lengths := Vector2(rng.randf_range(0.2, 0.35), rng.randf_range(0.2, 0.35))
	var reach := rng.randf_range(0.05, 1.05) * (lengths.x + lengths.y)
	var aim := Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, 1))
	if aim.length_squared() < 0.01:
		aim = Vector3.FORWARD
	var target := shoulder + aim.normalized() * reach
	var dir := (target - shoulder).normalized()
	var pole := Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, 1))
	var axis := Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, 1))
	axis = axis.normalized() if axis.length_squared() > 0.01 else Vector3.UP
	var to_anchor := Transform3D(Basis(axis, rng.randf_range(-PI, PI)), Vector3(rng.randf_range(-2, 2), rng.randf_range(-2, 2), rng.randf_range(-2, 2)))
	var mid := to_anchor * shoulder.lerp(target, rng.randf_range(0.0, 1.0))
	var size := Vector3(rng.randf_range(0.02, 0.4), rng.randf_range(0.02, 0.4), rng.randf_range(0.02, 0.4))
	var box := AABB(mid - size * rng.randf_range(0.0, 1.0), size)
	var up := Vector3(rng.randf_range(-0.2, 0.2), 1.0, rng.randf_range(-0.2, 0.2)).normalized()
	return [shoulder, target, lengths, pole, dir, to_anchor, box, up, rng.randf_range(-80.0, 80.0)]
