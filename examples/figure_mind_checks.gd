extends RefCounted

## GSSimFigureMind and GSSimFigureBatch.mind read a typed motion Dictionary (a game's
## `Dictionary[String, Variant]`) as they read an untyped one: `step` used to abort the process on
## it and the batch used to take it for an empty one.

## `flags`' bit for a downed body, the only one whose clips are read.
const DOWNED := 1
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
