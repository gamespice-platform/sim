extends RefCounted
## GSSimMatchAir: the age, the wind on the bullets, the snow, the timed reroll and the disaster nodes' step.


class Stream extends RefCounted:
	var _key := 1234


class FakeSky extends RefCounted:
	var has_wind := true
	var wind_vector := Vector3(4.0, 0.0, 3.0)
	var gust_strength := 0.5
	var gust_period := 6.0
	var _stream: RefCounted = null

	func stream() -> RefCounted:
		_stream = Stream.new()
		return _stream


class Bullets extends RefCounted:
	var told := 0
	var wind := Vector3.ZERO:
		set(value):
			wind = value
			told += 1


class Disasters extends RefCounted:
	var air: Object = null
	var active := 0
	var seconds := 0.0
	var felt := Vector3.ZERO

	func active_count() -> int:
		return active

	func step(delta: float) -> void:
		seconds += delta
		felt = air.wind()


static func run(check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimMatchAir"):
		return
	print("match air")
	var air: Variant = ClassDB.instantiate(&"GSSimMatchAir")
	air.authority = true
	var bullets := Bullets.new()
	air.take(null, 1.0, 0.0, 0.0, 64.0)
	air.step(0.0, bullets)
	check.call(air.wind() == Vector3.ZERO and bullets.wind == Vector3.ZERO, "no document, no wind")
	air.step(64.0 * 90.0, bullets)
	check.call(is_equal_approx(air.age(), 90.0) and is_equal_approx(air.snow_depth(), 0.5), "90 s of full snow is half a cover")
	air.take(FakeSky.new(), -0.5, 0.0, 0.0, 64.0)
	var blown: Vector3 = air.wind()
	check.call(blown.length() >= 4.99 and blown.length() <= 7.51, "the wind is the sky's, times one plus its gust")
	var told := bullets.told
	var first := 64.0 * 90.0
	air.step(first + 1.0, bullets)
	check.call(bullets.wind == air.wind() and bullets.told == told + 1, "the bullets get the wind")
	air.step(first + 2.0, bullets)
	check.call(bullets.told == told + 1, "and are not told again while it holds")
	_reroll(check)
	_told(check)
	_disasters(check)


static func _reroll(check: Callable) -> void:
	var air: Variant = ClassDB.instantiate(&"GSSimMatchAir")
	air.authority = true
	air.take(null, 1.0, 0.0, 18.0, 64.0)
	var rolls: Array[float] = []
	air.reroll_due.connect(func() -> void:
		rolls.append(air.depth_at_start)
		air.take(null, 0.0, 0.0, 18.0, 64.0))
	for tick in 64 * 20:
		air.step(float(tick), null)
	check.call(rolls.size() == 1 and is_equal_approx(rolls[0], 0.1), "a due sky is rolled once, from the snow that lies")
	check.call(air.age() < 2.1, "and the new one starts its own clock")


static func _told(check: Callable) -> void:
	var air: Variant = ClassDB.instantiate(&"GSSimMatchAir")
	air.take(null, 0.0, 12.0, 5.0, 64.0)
	air.step(5000.0, null)
	check.call(is_equal_approx(air.age(), 12.0), "a client dates a told sky from its next tick")
	air.reroll_due.connect(func() -> void: check.call(false, "a client never rolls"))
	air.step(5064.0, null)
	check.call(is_equal_approx(air.age(), 13.0), "and runs on from there")


static func _disasters(check: Callable) -> void:
	var air: Variant = ClassDB.instantiate(&"GSSimMatchAir")
	var manager := Disasters.new()
	var director := Disasters.new()
	manager.air = air
	director.air = air
	air.take(FakeSky.new(), 0.0, 0.0, 0.0, 64.0)
	air.watch(manager, director)
	air.step(0.0, null)
	check.call(manager.seconds == 0.0 and director.seconds == 1.0 / 64.0, "the director steps, a manager with nothing running rests")
	manager.active = 1
	air.watch(manager, null)
	air.step(1.0, null)
	check.call(manager.seconds == 1.0 / 64.0 and director.seconds == 1.0 / 64.0, "and the other way round")
	check.call(manager.felt == air.wind() and manager.felt != Vector3.ZERO, "a step may read the air back")
