extends RefCounted

## GSSimMotor2D over stand-ins for GameSpice 2D's classes: what a call reads, writes and refuses.
## Its bits against the script's own are gs-2d's self-test, which has both.

const STEP := 1.0 / 60.0
const NOCLIP := 1 << 0
const FREEZE := 1 << 1


class Spot:
	extends RefCounted
	var position := Vector2.ZERO
	var velocity := Vector2.ZERO
	var facing := 0.0
	var radius := 10.0
	var mass := 1.0
	var active := true
	var admin := 0
	var tick := 0


class Order:
	extends RefCounted
	var move := Vector2.RIGHT
	var aim := Vector2.ZERO
	var reach := 0.0
	var buttons := 0


class Tuning:
	extends RefCounted
	var mode := 0
	var max_speed := 300.0
	var acceleration := 3000.0
	var friction := 1800.0
	var turn_authority := 1.0
	var follow_aim := false
	var full_speed_reach := 120.0
	var dead_reach := 4.0
	var turn_rate := 4.0
	var face_velocity := true
	var face_min_speed := 5.0
	var boost_multiplier := 1.6
	var boost_mass_cost := 0.0
	var mass_rules: RefCounted = null
	var bounce_off_walls := true
	var restitution := 0.25


class Walls:
	extends RefCounted
	var bounds := Rect2(-100.0, -100.0, 200.0, 200.0)
	var obstacles: Array[Vector3] = [Vector3(60.0, 0.0, 10.0)]
	var bounce := false
	var restitution := 0.5


static func run(check: Callable) -> void:
	if not GSSim.has(&"motor2d"):
		return
	print("motor2d")
	var native: Object = ClassDB.instantiate(&"GSSimMotor2D")
	var tuning := Tuning.new()
	var walls := Walls.new()
	var order := Order.new()

	var walker := Spot.new()
	var ghost := Spot.new()
	ghost.admin = NOCLIP
	var frozen := Spot.new()
	frozen.admin = FREEZE
	var absent := Spot.new()
	absent.active = false
	var single := Spot.new()
	var states := [walker, ghost, frozen, absent]
	var orders := [order, order, order, order]
	var done := 0
	var same := true
	var furthest := 0.0
	for tick in range(1, 121):
		done += int(native.call(&"simulate_all", states, orders, tuning, walls, STEP, tick))
		native.call(&"simulate", single, order, tuning, walls, STEP, tick)
		same = same and single.position == walker.position and single.velocity == walker.velocity
		furthest = maxf(furthest, walker.position.x)
	check.call(done == 480, "every state of a list is answered for", str(done))
	check.call(same, "one at a time and as a list land on the same bits")
	check.call(furthest > 30.0 and furthest <= 40.001, "a pillar stops a walker at its edge", str(furthest))
	check.call(is_equal_approx(ghost.position.x, 90.0), "noclip passes the pillar, not the bounds", str(ghost.position))
	check.call(frozen.position == Vector2.ZERO and frozen.tick == 120, "a frozen one only gets the tick")
	check.call(absent.tick == 0 and absent.position == Vector2.ZERO, "an inactive one is left alone")
	check.call(walls.bounce and walls.restitution == 0.25, "a blocked move leaves the body its reflection")

	var before := Spot.new()
	var after := Spot.new()
	var count: int = native.call(&"simulate_all", [before, null, after], [order, order, order], tuning, null, STEP, 7)
	check.call(count == 1 and before.tick == 7 and after.tick == 0, "a list stops at what it cannot read", str(count))
	check.call(
		not native.call(&"simulate", after, order, RefCounted.new(), null, STEP, 7) and after.tick == 0,
		"unreadable tunables are refused with nothing written"
	)
