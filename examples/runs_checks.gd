extends RefCounted

## GSSimRunBook, GSSimRunFeed and GSSimRunTape through the engine. The counting itself is unit
## tested in `gs-sim-runs`, and gs-timer's suites hold it against the script timer.

const TICKS := 40


static func run(check: Callable) -> void:
	if not GSSim.has(&"run_book") or not GSSim.has(&"run_feed"):
		return
	print("runs")
	var book: RefCounted = ClassDB.instantiate(&"GSSimRunBook")
	var feed: RefCounted = ClassDB.instantiate(&"GSSimRunFeed")
	book.add_box(1, 1, 0, 0, Vector3(-1, -1, -1), Vector3(1, 1, 1))
	book.add_box(2, 2, 0, 0, Vector3(99, -1, -1), Vector3(101, 1, 1))
	feed.limits(4.0, 10, 1000)
	var slot: int = book.open()
	book.set_feed(slot, feed)
	check.call(not book.attach(slot, PackedInt64Array([1]), PackedFloat64Array(), PackedInt64Array(), PackedInt64Array(), PackedInt64Array(), Vector3.ZERO), "a short row is refused")
	var tape: RefCounted = feed.begin()
	var ints := PackedInt64Array([1, 0, 5, 0, 0, 0, 3, 0, 0, 7, 0])
	var floats := PackedFloat64Array([2.0, 6.0, 0.0, 0.0, 0.01, 0.01, 1.0, 0.0, INF])
	check.call(book.attach(slot, ints, floats, PackedInt64Array(), PackedInt64Array(), PackedInt64Array(), Vector3(10, 0, 0)), "a run is attached")
	var loud := 0
	for tick in TICKS:
		loud += _tick(book, slot, Vector3(10.0 + tick, 0, 0)).size()
	var counts: PackedInt64Array = book.counts(slot)
	check.call(loud == 0 and counts[0] == 5 + TICKS and counts[6] == 7 + TICKS, "quiet ticks are counted")
	check.call(book.speeds(slot) == PackedFloat64Array([3.0, 6.0 + 3.0 * TICKS]), "and their speeds")
	check.call(tape.size() == TICKS and tape.angles(0)[1] == 0.1 and tape.positions(TICKS - 1)[0] == Vector3(9.0 + TICKS, 0, 0), "and recorded")
	check.call(_tick(book, slot, Vector3(100, 0, 0)) == PackedInt64Array([0]) and tape.size() == TICKS, "the finish is left to the caller, frame and all")
	check.call(book.counts(slot) == counts, "and nothing of it is counted")
	book.detach(slot)
	check.call(_tick(book, slot, Vector3(50, 0, 0)).size() == 1, "a detached row is the caller's")
	_rows(check)


class State:
	var _f := PackedFloat64Array()
	var pitch := 0.25


class Controller:
	var state := State.new()
	var tick_rate := 100


class Player:
	var controller := Controller.new()
	var timer: Object = null
	var _teleported := true


static func _rows(check: Callable) -> void:
	var rows: RefCounted = ClassDB.instantiate(&"GSSimRunRows")
	var timed := Player.new()
	timed.timer = RefCounted.new()
	timed.controller.state._f.resize(32)
	for at: int in [0, 1, 2, 3, 4, 5]:
		timed.controller.state._f[at] = at + 1.0
	timed.controller.state._f[12] = 0.5
	timed.controller.state._f[13] = 6.0
	timed.controller.state._f[30] = 1.0
	var untimed := Player.new()
	check.call(rows.gather({&"a": timed, &"b": untimed}, {&"a": &"key"}) and rows.ids() == [&"key"], "only a timed player is read, under their key")
	check.call(rows.positions()[0] == Vector3(1, 2, 3) and rows.velocities()[0] == Vector3(4, 5, 6), "with their movement")
	check.call(rows.angles() == PackedFloat64Array([0.5, 0.25]) and rows.states() == PackedByteArray([3]) and rows.buttons() == PackedInt64Array([6]), "and angles, state and buttons")
	check.call(rows.replay_flags() == PackedInt64Array([4 | 8 | 16]) and not timed._teleported and untimed._teleported, "and the replay flags, the teleport read once")
	timed._teleported = true
	timed.controller.state._f.clear()
	check.call(not rows.gather({&"a": timed}, {}) and timed._teleported, "an unknown layout is refused with nothing consumed")


static func _tick(book: RefCounted, slot: int, at: Vector3) -> PackedInt64Array:
	return book.tick(PackedInt64Array([slot]), PackedVector3Array([at]), PackedVector3Array([Vector3(3, 0, 0)]), PackedFloat64Array([0.2, 0.1]), PackedByteArray([3]), PackedInt64Array([0]), PackedInt64Array([0]), true)
