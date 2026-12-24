extends RefCounted

## GSSimGunSpring, GSSimWeaponCycle and GSSimViewReload on plain numbers. Parity with the scripts they replace is
## checked where those live (gs-player-char's people_selftest, fc-weapons' selftest).


static func run(check: Callable, host: Node) -> void:
	if ClassDB.class_exists(&"GSSimGunSpring"):
		_spring(check)
	if ClassDB.class_exists(&"GSSimWeaponCycle"):
		_cycle(check, host)
	if ClassDB.class_exists(&"GSSimViewReload"):
		_reload(check)


static func _spring(check: Callable) -> void:
	print("gun_spring")
	var state := PackedFloat64Array([0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 1, 1])
	var hit := PackedFloat64Array([0.2, 0, 0, 1, 0, 0, 0, 0])
	var numbers := PackedFloat64Array([1, 0, 0, 1, 0.34, 1, 260, 30, 8, 1.0 / 60.0])
	var eye := Transform3D.IDENTITY
	for i in 300:
		state = ClassDB.class_call_static(&"GSSimGunSpring", &"settle", state, hit, eye, Vector3(0, -0.1, -0.6), numbers)
	check.call(state.size() == 15 and absf(state[1] - 0.2) < 1e-6, "the spring rests at the depth")
	var give := PackedFloat64Array([1, 1, 1, 0.6, 0, 1, 1])
	var at: Transform3D = ClassDB.class_call_static(&"GSSimGunSpring", &"carry", state, give, eye, Vector3.ZERO)
	check.call(at.origin.z > 0.1 and at.basis.get_euler().x > 0.01, "the gun is pulled back and tipped up")
	var short: PackedFloat64Array = ClassDB.class_call_static(&"GSSimGunSpring", &"settle", give, hit, eye, Vector3.ZERO, numbers)
	check.call(short.is_empty(), "a short row is refused")


static func _cycle(check: Callable, host: Node) -> void:
	print("weapon_cycle")
	var open: PackedFloat64Array = ClassDB.class_call_static(&"GSSimWeaponCycle", &"stroke", 1, false, 0.5)
	check.call(open == PackedFloat64Array([1, -1, 1, 0.5]), "a pump is held back mid-cycle")
	var holder := Node3D.new()
	var part := Node3D.new()
	holder.add_child(part)
	host.add_child(holder)
	var points := PackedVector3Array([Vector3.BACK, Vector3.ZERO, Vector3.ZERO])
	var shift: Vector3 = ClassDB.class_call_static(&"GSSimWeaponCycle", &"draw_part", part, holder, Transform3D.IDENTITY, points, 0.1, 0.0, 0.5, -1.0)
	check.call(part.position.is_equal_approx(Vector3(0, 0, 0.05)) and shift.is_equal_approx(part.position), "the part slides and the hand goes with it")
	holder.free()


static func _reload(check: Callable) -> void:
	print("view_reload")
	var points := PackedVector3Array([Vector3.ZERO, Vector3.DOWN, Vector3(0, -0.3, 0.1), Vector3(0, 0, -0.4)])
	var marks := PackedFloat32Array([0.16, 0.24, 0.36, 0.5, 0.58, 0.78])
	var got: PackedVector3Array = ClassDB.class_call_static(&"GSSimViewReload", &"sample", 0.3, points, PackedFloat64Array([0.15, 1.8, 0.6]), marks)
	check.call(got.size() == 3 and got[1].y < -0.17 and got[2] == Vector3(0, 1, 0), "the old magazine is carried away in the hand")
	var rows := PackedFloat64Array([0, 1, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0])
	check.call(ClassDB.class_call_static(&"GSSimViewReload", &"feed_hand", rows, 0.5) == Vector3.RIGHT, "a still key holds the hand")
