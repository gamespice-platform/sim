extends RefCounted

## GSSimPresentLod.write_feet against the script loop it replaces (FcNetBridge.draw_frame's `_drawn_feet` write), on
## seeded random behaviour sets: predicted, identity-less and plain remote bodies, repeated keys.

const CASES := 300


class Ident:
	extends RefCounted
	var net_id := 0
	var predicted := false

	func is_predicted() -> bool:
		return predicted


class Behaviour:
	extends RefCounted
	var identity: Ident = null
	var net_position := Vector3.ZERO


static func run(check: Callable) -> void:
	if not ClassDB.class_has_method(&"GSSimPresentLod", &"write_feet"):
		return
	print("write_feet")
	var rng := RandomNumberGenerator.new()
	rng.seed = 23
	var lod: Object = ClassDB.instantiate(&"GSSimPresentLod")
	var bad := 0
	var written := 0
	for round_at in CASES:
		var behaviours := {}
		for i in rng.randi_range(0, 40):
			var b := Behaviour.new()
			b.net_position = Vector3(rng.randf_range(-50, 50), rng.randf_range(0, 5), rng.randf_range(-50, 50))
			if rng.randi_range(0, 5) != 0:
				b.identity = Ident.new()
				b.identity.net_id = rng.randi_range(0, 30)
				b.identity.predicted = rng.randi_range(0, 3) == 0
			behaviours[rng.randi_range(0, 60)] = b
		var want := {1000: Vector3.ONE}
		var got := {1000: Vector3.ONE}
		for id: int in behaviours:
			var other: Behaviour = behaviours[id]
			if other.identity != null and not other.identity.is_predicted():
				want[other.identity.net_id] = other.net_position
		var n: int = lod.write_feet(behaviours, got)
		written += n
		if got != want or got.keys() != want.keys():
			bad += 1
	check.call(bad == 0, "write_feet: native feet are the script's on %d seeded behaviour sets" % CASES)
	check.call(written > CASES, "the sets write feet (%d)" % written)
