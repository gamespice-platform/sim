extends RefCounted
## GSSimDeadlines against the script walk it replaces: the same keys expire, in the same order.


static func run(check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimDeadlines"):
		return
	var native: Object = ClassDB.instantiate(&"GSSimDeadlines")
	var held: Dictionary = {}
	var rng := RandomNumberGenerator.new()
	rng.seed = 7
	var same := 0
	for tick: int in 300:
		if rng.randf() < 0.3:
			var key := rng.randi_range(1, 40)
			held[key] = tick + rng.randi_range(1, 60)
			native.call(&"set_due", key, held[key])
		var want := PackedInt64Array()
		for key: int in held:
			if tick >= int(held[key]):
				want.append(key)
		var got: PackedInt64Array = native.call(&"due", tick)
		if got == want:
			same += 1
		for key: int in want:
			held.erase(key)
			native.call(&"clear", key)
	check.call(same == 300, "deadlines: 300 ticks expire the keys the dictionary walk does, in order", "%d of 300" % same)
	check.call(int(native.call(&"size")) == held.size(), "deadlines: cleared keys are gone", "%d held" % int(native.call(&"size")))
