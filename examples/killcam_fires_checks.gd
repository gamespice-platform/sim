extends RefCounted

## sim_selftest's checks of GSSimKillcamFires.fired against the script spelling here (Fatal Contact's
## fc_killcam_shots.gd). Each check goes to the suite's [param check] (ok, what, detail).
const RANGE := 4096
const BODIES := 40
const FRAMES := 300


class Rig extends RefCounted:
	var fire_seq := 0


class Body extends Node:
	var player_id := 0
	var mirrored := false
	var mirror_fire_seq := 0
	var weapons: Rig = null


static func run(check: Callable) -> void:
	var fires: Object = ClassDB.instantiate(&"GSSimKillcamFires")
	var rng := RandomNumberGenerator.new()
	rng.seed = 20261225
	var bodies: Array = []
	for i: int in BODIES:
		var body := Body.new()
		body.player_id = i * 3 - 5
		body.mirrored = i % 3 != 0
		body.mirror_fire_seq = rng.randi_range(4000, 4095)
		if i % 6 != 0:
			body.weapons = Rig.new()
			body.weapons.fire_seq = rng.randi_range(4000, 4095)
		bodies.append(body)
	var seen := {}
	var differ := 0
	var shots := 0
	for frame: int in FRAMES:
		if frame == 150:
			fires.clear()
			seen.clear()
		var want := PackedInt32Array()
		for i: int in BODIES:
			var body: Body = bodies[i]
			var step := rng.randi_range(-1, 2) if rng.randf() < 0.3 else 0
			body.mirror_fire_seq = maxi(body.mirror_fire_seq + step, 0)
			if body.weapons != null:
				body.weapons.fire_seq = maxi(body.weapons.fire_seq + step, 0)
			var seq := 0
			if body.mirrored:
				seq = body.mirror_fire_seq % RANGE
			elif body.weapons != null:
				seq = body.weapons.fire_seq % RANGE
			var fresh := posmod(seq - int(seen.get(body.player_id, seq)), RANGE)
			seen[body.player_id] = seq
			if fresh > 0 and fresh < RANGE / 2:
				want.append(i)
		shots += want.size()
		if fires.fired(bodies) != want:
			differ += 1
	check.call(differ == 0 and shots > 0, "GSSimKillcamFires.fired names the players the script does", "%d of %d frames differ, %d shots" % [differ, FRAMES, shots])
	(bodies[1] as Body).free()
	check.call(fires.fired([null, bodies[1], 5]).is_empty(), "GSSimKillcamFires.fired passes over what is no player", "")
	bodies.remove_at(1)
	for body: Body in bodies:
		body.free()
