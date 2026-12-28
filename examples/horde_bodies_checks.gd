extends RefCounted

## GSSimHordeBodies over stand-ins for Zombie Zone's bodies: which rows `next` hands back, what a waiting, a held, a
## leaping and a climbing body are left with, and the pace each is given. The moves against the game's own script are
## game-zombie-zone's `headless_horde_bodies`.

const TICK := 1.0 / 64.0


class Body:
	extends CharacterBody3D
	var _waited := 0
	var stride := 1
	var flying := false
	var hovering := false
	var hover_velocity := Vector3.ZERO
	var push := Vector3.ZERO
	var anchored := false
	var climb_top := -INF
	var climb_speed := 3.0
	var wish := Vector3.ZERO
	var cheap_step := false
	var ticks_since_leap := 1 << 30
	var last_floor_at := Vector3.INF
	var landed_this_tick := false
	var speed_scale := 1.0
	var limb_mask := 0
	var radius := 0.32
	var height := 1.75
	var mirror := false
	var asked := 0
	var at_prop := false
	var anim := 0
	var bash_scale := 1.0

	func limb_speed_scale() -> float:
		asked += 1
		return 0.5 if limb_mask != 0 else 1.0


class Npc:
	extends RefCounted
	var alive := true
	var instance_id := 0
	var owner_id := &""
	var brain: RefCounted = null
	var def: RefCounted = null


static func run(check: Callable, world: Node) -> void:
	if not ClassDB.class_exists(&"GSSimHordeBodies"):
		print("  skip  no GSSimHordeBodies in this library")
		return
	var native: Object = ClassDB.instantiate(&"GSSimHordeBodies")
	var npcs: Array[RefCounted] = []
	var bodies: Array[CharacterBody3D] = []
	for i in 6:
		var npc := Npc.new()
		npc.instance_id = i + 1
		npcs.append(npc)
		var body := Body.new()
		world.add_child(body)
		body.global_position = Vector3(i * 10.0, 500.0, 0.0)
		bodies.append(body)
	# 0 waits its stride, 1 is anchored, 2 leaps, 3 climbs, 4 has a script of its own, 5 is no body of the horde's.
	(bodies[0] as Body).stride = 3
	(bodies[1] as Body).anchored = true
	(bodies[1] as Body).velocity = Vector3.ONE
	(bodies[2] as Body).flying = true
	(bodies[2] as Body).limb_mask = 4
	(bodies[3] as Body).climb_top = 501.0
	(bodies[3] as Body).wish = Vector3(2.0, 0.0, 0.0)
	var spare := bodies[5]
	bodies[5] = null
	check.call(not native.holds(npcs), "horde bodies: nobody is held before the roster is read")
	native.enrol(npcs, bodies, PackedByteArray([1, 1, 3, 1, 0, 1]), PackedFloat64Array([0.1, 0.9, NAN, NAN, 0.1, 0.1]), 0.45)
	check.call(native.holds(npcs) and not native.holds(npcs.slice(1)), "horde bodies: the enrolled roster is known again")

	# The watch repaths one that has not closed on a survivor for a second; the anchored one is never measured.
	var watch: Object = ClassDB.instantiate(&"GSSimStuckRescue")
	watch.repath_after = 1.0
	watch.low_count = 0
	var survivors := {&"s": {"alive": true, "position": Vector3(1000.0, 500.0, 0.0)}}
	check.call(_tick(native, 0.0, watch, survivors) == [17], "horde bodies: a first look only records, one ticks itself")
	check.call(_tick(native, 0.5, watch, survivors) == [17], "horde bodies: and nothing is asked within the second")
	var stuck: Array = _tick(native, 1.0, watch, survivors)
	check.call(stuck == [2, 10, 14, 19], "horde bodies: after it the stalled rows ask for the watch", str(stuck))
	var act: Array = native.rescue_act()
	check.call(act.size() == 3 and act[0] == 1 and act[2] == &"s", "horde bodies: the act is a repath at the survivor", str(act))

	var waits := bodies[0] as Body
	check.call(waits._waited == 0 and is_equal_approx(waits.velocity.y, -20.0 * TICK * 3.0), "horde bodies: a strided body falls three ticks at once", str(waits.velocity))
	check.call(waits.speed_scale == 3.0 and (bodies[1] as Body).speed_scale == 2.0 and (bodies[2] as Body).speed_scale == 4.0, "horde bodies: sprinter, walker and a maimed special go at their pace")
	check.call((bodies[1] as Body).velocity == Vector3.ZERO and bodies[1].global_position.y == 500.0, "horde bodies: an anchored body stays")
	check.call((bodies[2] as Body).ticks_since_leap == (1 << 30) + 3 and not (bodies[2] as Body).flying, "horde bodies: a leap that never landed ends")
	check.call(is_equal_approx((bodies[3] as Body).velocity.x, 2.0) and (bodies[3] as Body).velocity.y == 3.0, "horde bodies: a climber goes up and drifts at half its pace", str(bodies[3].velocity))
	check.call((bodies[4] as Body).ticks_since_leap == 1 << 30, "horde bodies: a body with a script of its own is left to it")
	check.call((bodies[2] as Body).asked == 1, "horde bodies: the limbs are asked after only when one goes")

	bodies[3].free()
	bodies[3] = null
	var after: Array = _tick(native, 1.5, watch, survivors)
	check.call(after == [17], "horde bodies: a freed body is passed over", str(after))
	spare.free()
	for body in bodies:
		if body != null:
			body.free()


static func _tick(native: Object, now: float, watch: Object, survivors: Dictionary) -> Array:
	var seen := []
	native.begin(TICK, 1, 2.0, now, 1.0)
	native.begin_boxes(1.5, 4.0, 0.5)
	native.begin_rescue(watch, survivors, 6, &"witch")
	var at: int = native.next()
	while at >= 0:
		seen.append(at)
		at = native.next()
	return seen
