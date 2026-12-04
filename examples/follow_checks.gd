extends RefCounted

## GSSimPresentLod.follow_changes against the script test it replaces (FcPlayer.follow_team_body's first line:
## `Vector2i(team, version) != _team_judged`), on seeded random bodies.

const CASES := 400


class Body:
	extends Node3D
	var team: int = 0
	var _team_judged := Vector2i(-1, -1)


static func run(check: Callable) -> void:
	if not ClassDB.class_has_method(&"GSSimPresentLod", &"follow_changes"):
		return
	print("follow_changes")
	var rng := RandomNumberGenerator.new()
	rng.seed = 11
	var judge: Object = ClassDB.instantiate(&"GSSimPresentLod")
	var bad := 0
	var hits := 0
	for round_at in CASES:
		var version := rng.randi_range(0, 3)
		var bodies: Array = []
		var want := PackedInt32Array()
		for i in rng.randi_range(0, 40):
			var b := Body.new()
			b.team = rng.randi_range(0, 2)
			b._team_judged = Vector2i(rng.randi_range(-1, 2), rng.randi_range(-1, 3))
			if Vector2i(b.team, version) != b._team_judged:
				want.append(i)
			bodies.append(b)
		hits += want.size()
		var got: PackedInt32Array = judge.follow_changes(bodies, version)
		if got != want:
			bad += 1
		for b: Node in bodies:
			b.free()
	check.call(bad == 0, "follow_changes: native indices are the script's on %d seeded crowds" % CASES)
	check.call(hits > CASES, "the crowds reach both outcomes (%d changed bodies)" % hits)
