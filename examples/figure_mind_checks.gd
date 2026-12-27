extends RefCounted

## GSSimFigureMind and GSSimFigureBatch.mind read a typed motion Dictionary (a game's
## `Dictionary[String, Variant]`) as they read an untyped one: `step` must not abort the process on
## it and the batch must not take it for an empty one.

## `flags`' bit for a downed body, the only one whose clips are read.
const DOWNED := 1
## `flags`' bits for an animation player, for the air clips chosen natively, and for a rig with the tucked one.
const ANIM := 1 << 11
const AIR := 1 << 17
const HAS_AIR_TUCK := 1 << 18
## Clip numbers.
const RUN := 4
const CROUCH := 6
const FALL := 9
const AIR_TUCK := 21
const DELTA := 1.0 / 60.0
const SPEED := 2.2
const FRAMES := 90
## The first ones crouch, the last ones fall.
const FALLS := 45


static func run(check: Callable) -> void:
	if not GSSim.has(&"figure_mind"):
		return
	print("figure_mind")
	var untyped := _play(false)
	var typed := _play(true)
	check.call(typed[0] == untyped[0], "step: a typed motion Dictionary decides what an untyped one does")
	check.call(typed[1] == untyped[1], "mind: a typed motion Dictionary decides what an untyped one does")
	check.call(typed[2] == untyped[2], "mind_carry: a typed motion Dictionary decides what an untyped one does")
	check.call(typed[4] == untyped[4], "flags: typed downed clips decide what untyped ones do")
	check.call(untyped[0] == untyped[1], "step and mind decide the same")
	check.call(untyped[0] != untyped[3], "the motion is read: an empty one decides something else")
	if ClassDB.class_get_integer_constant(&"GSSimFigureMind", &"API") >= 2:
		_air(check)


## The clips of a body off the floor, against GameSpice Player Char's `GSHumanoidFigure._tuck_in_air`.
static func _air(check: Callable) -> void:
	var all := AIR | HAS_AIR_TUCK
	var tuck := {"on_floor": false, "vertical": -4.0, "crouched": true}
	check.call(_clip(all, tuck) == [AIR_TUCK, 1.0], "air: a crouched body off the floor tucks")
	check.call(_clip(AIR, tuck) == [CROUCH, 1.0], "air: without the tucked clip it crouches")
	check.call(_clip(HAS_AIR_TUCK, tuck) == [FALL, 1.0], "air: a figure that does not ask keeps the falling clip")
	check.call(_clip(all, {"on_floor": false, "vertical": -4.0}) == [FALL, 1.0], "air: an upright one falls")
	var wall := {"on_floor": false, "vertical": -1.0, "wall_running": true}
	check.call(_clip(all, wall)[0] == RUN, "air: a wall run that names no wall runs")
	wall["wall"] = Plane(Vector3.LEFT, -0.4)
	check.call(_clip(all, wall)[0] == RUN, "air: beside a wall it runs")
	wall["wall"] = Plane()
	check.call(_clip(all, wall) == [FALL, 1.0], "air: a wall run that found no wall falls")
	check.call(_clip(0, wall)[0] == RUN, "air: a figure that does not ask still runs")
	wall["crouched"] = true
	check.call(_clip(all, wall) == [AIR_TUCK, 1.0], "air: and tucks when crouched")


## The clip and rate after half a second of [param motion] with [param air] among the switches.
static func _clip(air: int, motion: Dictionary) -> Array:
	var mind: Object = ClassDB.instantiate(&"GSSimFigureMind")
	mind.call(&"flags", 0, ANIM | air, {})
	var out := PackedFloat64Array()
	for i in 30:
		out = mind.call(&"step", motion, Transform3D.IDENTITY, DELTA, SPEED, 0)
	return [int(out[9]), out[10]]


## Every value [method GSSimFigureMind.step], `mind` and `mind_carry` return over the frames, then
## `step`'s for an empty motion and for a downed body.
static func _play(typed: bool) -> Array[PackedFloat64Array]:
	var out: Array[PackedFloat64Array] = [PackedFloat64Array(), PackedFloat64Array(), PackedFloat64Array(), PackedFloat64Array(), PackedFloat64Array()]
	var minds: Array[Object] = []
	var typed_clips: Dictionary[StringName, StringName] = {&"propped": &"", &"crawl": &"crawl"}
	var plain_clips: Dictionary = {&"propped": &"", &"crawl": &"crawl"}
	for i in out.size():
		var mind: Object = ClassDB.instantiate(&"GSSimFigureMind")
		mind.call(&"flags", 1, DOWNED if i == 4 else 0, typed_clips if typed else plain_clips)
		minds.append(mind)
	var batch: Object = ClassDB.instantiate(&"GSSimFigureBatch")
	for i in FRAMES:
		var falling := i >= FALLS
		var plain: Dictionary = {"on_floor": not falling, "vertical": -4.0 if falling else 0.0,
			"crouched": not falling, "velocity": Vector3(0.0, 0.0, -SPEED)}
		var strict: Dictionary[String, Variant] = {}
		strict.assign(plain)
		var motion: Dictionary = strict if typed else plain
		var values := PackedFloat64Array([DELTA, SPEED, 0.0])
		out[0].append_array(minds[0].call(&"step", motion, Transform3D.IDENTITY, DELTA, SPEED, 0))
		out[1].append_array(batch.call(&"mind", [minds[1], motion, Transform3D.IDENTITY], values))
		out[2].append_array(batch.call(&"mind_carry", [minds[2], motion, Transform3D.IDENTITY, null], values))
		out[3].append_array(minds[3].call(&"step", {}, Transform3D.IDENTITY, DELTA, SPEED, 0))
		out[4].append_array(minds[4].call(&"step", motion, Transform3D.IDENTITY, DELTA, SPEED, 0))
	return out
