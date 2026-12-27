extends RefCounted

## GSSimSever across the binding: the hit's own part or none, the shot's rows before the body's place now, and a
## shotgun judged by the pellets on one part.

const HEAD := Vector3(10.0, 1.62, 5.0)
const ARM := Vector3(10.27, 1.1, 5.0)


class Hit:
	extends RefCounted
	var victim: int = 9
	var hit_group: StringName = &"chest"
	var point: Vector3 = Vector3.ZERO
	var direction: Vector3 = Vector3.FORWARD
	var amount: float = 100.0
	var distance: float = 3.0


class Volley:
	extends RefCounted
	var pellets: Array[Vector3] = []
	var damages: Array[Hit] = []


static func _hit(group: StringName, point: Vector3, victim: int = 9) -> Hit:
	var out := Hit.new()
	out.hit_group = group
	out.point = point
	out.victim = victim
	return out


static func _volley(heads: int, arms: int) -> Volley:
	var out := Volley.new()
	var _r := out.pellets.resize(9)
	for i in heads:
		out.damages.append(_hit(&"head", HEAD))
	for i in arms:
		out.damages.append(_hit(&"chest", ARM))
	out.damages.append(_hit(&"head", HEAD, 4))
	return out


static func run(check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimSever"):
		if OS.get_environment("GS_SIM_REQUIRE_NATIVE") == "1":
			check.call(false, "the library has GSSimSever")
		else:
			print("  skip  no GSSimSever in this library")
		return
	var sever: Object = ClassDB.instantiate(&"GSSimSever")
	var none := PackedFloat64Array()
	var body := PackedFloat64Array([10.0, 0.0, 5.0, 0.0, 0.0, 1.0, 0.7])
	var strong := PackedFloat64Array([1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0])
	var weak := PackedFloat64Array([0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0])
	var shotgun := PackedFloat64Array([0.6, 12.0, 0.7, 26.0, 0.0, 0.0, 9.0])
	var rules := PackedFloat64Array([1.0, 1.0, 0.0, 0.6, 100.0, 0.5])
	var head := _hit(&"head", HEAD)
	var arm := _hit(&"chest", ARM)
	check.call(sever.parts(head, null, none, body, strong, rules) == 1, "sever: a headshot takes the head only")
	check.call(sever.parts(arm, null, none, body, strong, rules) == 4, "sever: a hit on the right arm takes the right arm")
	check.call(sever.parts(head, null, none, body, weak, rules) == 0, "sever: a weak gun takes nothing, a critical headshot or not")
	var shown := PackedFloat64Array([9.0, 10.5, 0.0, 5.0, -1.0])
	check.call(sever.parts(arm, null, shown, body, strong, rules) == 2, "sever: the side is the one the shooter saw")
	check.call(sever.parts(head, _volley(7, 2), none, body, shotgun, rules) == 1, "sever: a close shotgun headshot takes the head only")
	check.call(sever.parts(arm, _volley(8, 1), none, body, shotgun, rules) == 1, "sever: nor the arm its stray pellet killed on")
	check.call(sever.parts(head, _volley(4, 4), none, body, shotgun, rules) == 0, "sever: pellets split over two parts are not added up")
	var far := _hit(&"head", HEAD)
	far.distance = 20.0
	check.call(sever.parts(far, _volley(9, 0), none, body, shotgun, rules) == 0, "sever: a shotgun at range takes nothing")
	check.call(sever.parts(head, null, none, body, shotgun, rules) == 0, "sever: one pellet with no shot to count takes nothing")
