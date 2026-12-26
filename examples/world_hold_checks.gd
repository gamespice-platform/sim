extends RefCounted

## sim_selftest's checks of GSSimWorldHold and GSSimWorldHoldBatch. Each check goes to the suite's [param check] (ok, what, detail);
## [param host] parents the batch's holder nodes while they are posed.




## GSSimWorldHold against fc-weapons `AwWorldModel.advance`'s arithmetic, restated here: `Basis.from_euler` to the bit, and the
## holder's transform over random inspect turns, reload dips, sprint carries, wall tilts and pushes (no action keys: those are held
## by fc-weapons' aw_selftest, which steps a real gun with the switch on and off).
static func run(check: Callable, host: Node) -> void:
	var hold: Object = ClassDB.instantiate(&"GSSimWorldHold")
	var rng := RandomNumberGenerator.new()
	rng.seed = 4242
	var miss := -1
	for i in range(4000):
		var e := Vector3(rng.randf_range(-7.0, 7.0), rng.randf_range(-7.0, 7.0), rng.randf_range(-7.0, 7.0))
		if var_to_bytes(hold.call(&"euler", e)) != var_to_bytes(Basis.from_euler(e)) and miss < 0:
			miss = i
	check.call(miss < 0, "4000 native Euler turns equal Basis.from_euler to the bit", str(miss))
	const RELOAD_DIP := Vector3(0.0, -0.05, 0.03)
	const RELOAD_TURN := Vector3(-18.0, 12.0, 38.0)
	miss = -1
	for i in range(2000):
		var looking := rng.randf() < 0.5
		var moved := Vector3(rng.randf_range(-0.1, 0.1), rng.randf_range(-0.1, 0.1), rng.randf_range(-0.1, 0.1)) if looking else Vector3.ZERO
		var degrees := Vector3(rng.randf_range(-60, 60), rng.randf_range(-60, 60), rng.randf_range(-60, 60)) if looking else Vector3.ZERO
		var reload := rng.randf_range(-0.2, 1.2)
		var rest := Transform3D(Basis.from_euler(Vector3(rng.randf(), rng.randf(), rng.randf())).scaled(Vector3.ONE * rng.randf_range(0.8, 1.2)),
			Vector3(rng.randf_range(-0.3, 0.3), rng.randf_range(-0.3, 0.3), rng.randf_range(-0.3, 0.3)))
		var sprint := rng.randf_range(-0.2, 1.0)
		var sprint_offset := Vector3(rng.randf_range(-0.2, 0.2), rng.randf_range(-0.2, 0.2), rng.randf_range(-0.2, 0.2))
		var sprint_degrees := Vector3(rng.randf_range(-50, 50), rng.randf_range(-50, 50), rng.randf_range(-50, 50))
		var wall_tilt := rng.randf_range(0.0, 0.05) * 150.0
		var push := rng.randf_range(0.0, 0.1)
		var turn := Basis.IDENTITY
		var at := moved
		if looking:
			turn = Basis.from_euler(Vector3(deg_to_rad(degrees.x), deg_to_rad(degrees.y), deg_to_rad(degrees.z)))
		if reload > 0.0:
			var share := smoothstep(0.0, 1.0, reload)
			at += RELOAD_DIP * share
			turn = turn * Basis.from_euler(RELOAD_TURN * share * (PI / 180.0))
		var s_offset := Vector3.ZERO
		var s_turn := Basis.IDENTITY
		if sprint > 0.0:
			var d := sprint_degrees * sprint
			s_offset = sprint_offset * sprint
			s_turn = Basis.from_euler(Vector3(deg_to_rad(d.x), deg_to_rad(d.y), deg_to_rad(d.z)))
		var low := Basis.from_euler(Vector3(-deg_to_rad(wall_tilt), 0.0, 0.0))
		var want := Transform3D(low * s_turn * turn * rest.basis, rest.origin + at + s_offset + Vector3(0.0, 0.0, push))
		var got: Transform3D = hold.call(&"hold", false, 1.0, looking, moved, degrees, reload, rest, sprint, sprint_offset, sprint_degrees, wall_tilt, push)
		if var_to_bytes(got) != var_to_bytes(want) and miss < 0:
			miss = i
	check.call(miss < 0, "2000 native holder transforms equal the script's compose to the bit", str(miss))
	_batch(check, host, hold, rng)
	_settled(check, host)
	_settled_open_air(check, host)


## A stand-in person for GSSimWorldHoldBatch: keeps the last support point it was told.
class _Grip:
	var got := Vector3.INF

	func set_support_grip(point: Vector3) -> void:
		got = point


## GSSimWorldSettled: a gun at rest sends its support point, runs its probe clock and wakes when hidden.
static func _settled(check: Callable, host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimWorldSettled"):
		check.call(false, "GSSimWorldSettled is in the library", "missing")
		return
	var rest: Object = ClassDB.instantiate(&"GSSimWorldSettled")
	var model := Node3D.new()
	var holder := Node3D.new()
	var weapon := Node3D.new()
	host.add_child(model)
	model.add_child(holder)
	holder.add_child(weapon)
	model.position = Vector3(1, 2, 3)
	var grip := _Grip.new()
	var local := Vector3(0.0, 0.05, -0.4)
	var slot := int(rest.call(&"open", model, holder, weapon, grip, local, true, 0.01))
	var first: PackedFloat64Array = rest.call(&"step", 0.02)
	check.call(first.is_empty() and grip.got == holder.global_transform * local,
		"a settled gun sends its support point and asks for nothing", str(first))
	var due: PackedFloat64Array = rest.call(&"step", 0.02)
	check.call(due.size() == 2 and int(due[0]) == slot and is_equal_approx(due[1], 0.05), "its wall probe is due at 0.05 s", str(due))
	rest.call(&"set_on", slot, false)
	var off: PackedFloat64Array = rest.call(&"step", 1.0)
	rest.call(&"set_on", slot, true)
	weapon.visible = false
	var hidden: PackedFloat64Array = rest.call(&"step", 0.02)
	check.call(off.is_empty() and hidden.size() == 2 and hidden[1] < 0.0, "a stopped gun stands still and a hidden one wakes", str(hidden))
	check.call(float(rest.call(&"close", slot)) == 0.0 and int(rest.call(&"open_count")) == 0, "closing gives the clock back")
	model.queue_free()


## A settled gun given its own wall probe asks for no script in open air, and again once the probe's facing node is gone.
static func _settled_open_air(check: Callable, host: Node) -> void:
	var rest: Object = ClassDB.instantiate(&"GSSimWorldSettled")
	if rest == null or not rest.has_method(&"set_wall_probe"):
		check.call(false, "GSSimWorldSettled.set_wall_probe is in the library", "missing")
		return
	var model := Node3D.new()
	var weapon := Node3D.new()
	var facing := Node3D.new()
	host.add_child(model)
	host.add_child(facing)
	model.add_child(weapon)
	model.position = Vector3(0, 900, 0)
	var slot := int(rest.call(&"open", model, model, weapon, null, Vector3.ZERO, true, 0.0))
	rest.call(&"set_wall_probe", slot, facing, RID(), 1, 0.3, Vector3(0, 0, -0.6))
	var open: PackedFloat64Array = rest.call(&"step", 0.06)
	facing.free()
	var gone: PackedFloat64Array = rest.call(&"step", 0.06)
	check.call(open.is_empty() and gone.size() == 2 and is_equal_approx(gone[1], 0.06),
		"a settled gun's own wall probe is quiet in open air and handed back without its facing", "%s %s" % [open, gone])
	model.queue_free()


## GSSimWorldHoldBatch: one step over many rows gives each holder GSSimWorldHold.hold's transform and each person
## `AwWorldModel._support_world`'s point (restated here), read off the holder before it is posed.
static func _batch(check: Callable, host: Node, hold: Object, rng: RandomNumberGenerator) -> void:
	var batch: Object = ClassDB.instantiate(&"GSSimWorldHoldBatch")
	# AwWorldModel.RELOAD_SUPPORT_KEYS, position field only (rotations zero).
	var support_keys := [[0.0, Vector3.ZERO], [0.25, Vector3(1, 0, 0)], [0.5, Vector3(1, 1, 0)], [0.75, Vector3(1, 0, 0)],
		[0.9, Vector3(1, 0, 0)], [1.0, Vector3.ZERO]]
	var packed := PackedFloat64Array()
	for key: Array in support_keys:
		var p: Vector3 = key[1]
		packed.append_array([float(key[0]), p.x, p.y, p.z, 0.0, 0.0, 0.0])
	batch.call(&"set_support_keys", packed)
	hold.call(&"set_keys", PackedFloat64Array())
	var parent := Node3D.new()
	host.add_child(parent)
	var miss := ""
	var holders: Array[Node3D] = []
	var grips: Array[_Grip] = []
	for i in range(24):
		var h := Node3D.new()
		parent.add_child(h)
		holders.append(h)
		grips.append(_Grip.new())
		var slot := int(batch.call(&"open", h))
		if slot != i:
			miss = "slot %d opened as %d" % [i, slot]
		batch.call(&"set_person", i, grips[i])
	for frame in range(40):
		parent.transform = Transform3D(Basis.from_euler(Vector3(rng.randf(), rng.randf(), rng.randf())), Vector3(rng.randf_range(-9, 9), 1, 2))
		var rows := PackedFloat64Array()
		var wants: Array = []
		for i in holders.size():
			var rest := Transform3D(Basis.from_euler(Vector3(rng.randf(), rng.randf(), rng.randf())), Vector3(rng.randf_range(-0.3, 0.3), 0.1, -0.2))
			var s_off := Vector3(rng.randf_range(-0.2, 0.2), 0.05, 0.0)
			var s_deg := Vector3(rng.randf_range(-50, 50), 15.0, 0.0)
			var local := Vector3(rng.randf_range(-0.1, 0.1), 0.05, rng.randf_range(-0.6, -0.2))
			batch.call(&"set_art", i, rest, s_off, s_deg, local)
			var blend := rng.randf_range(-0.2, 1.2)
			var time := rng.randf_range(0.0, 5.0)
			var period := rng.randf_range(0.5, 3.0)
			var flags := (8 if rng.randf() < 0.8 else 0) | (4 if rng.randf() < 0.8 else 0)
			var looked := Vector3(rng.randf_range(-0.1, 0.1), 0.0, 0.02)
			var degrees := Vector3(rng.randf_range(-40, 40), 5.0, 0.0)
			var sprint := rng.randf_range(-0.2, 1.0)
			var reload := blend if rng.randf() < 0.5 else 0.0
			var tilt := rng.randf_range(0.0, 7.0)
			var push := rng.randf_range(0.0, 0.1)
			if rng.randf() < 0.5:
				flags |= 2
			rows.append_array([i, flags, 1.0, looked.x, looked.y, looked.z, degrees.x, degrees.y, degrees.z, reload, sprint, tilt, push, blend, time, period])
			var g := holders[i].global_transform
			var point := Vector3.INF
			if flags & 8:
				point = g * local
				if blend > 0.0:
					var well := g * (local * 0.45)
					var belt := well + Vector3.DOWN * 0.28
					var at: Vector3 = _sample_position(support_keys, fposmod(time / period, 1.0))
					var path := point.lerp(well, clampf(at.x, 0.0, 1.0)).lerp(belt, clampf(at.y, 0.0, 1.0))
					point = point.lerp(path, smoothstep(0.0, 1.0, blend))
			var pose: Variant = holders[i].transform
			if flags & 4:
				pose = hold.call(&"hold", false, 1.0, bool(flags & 2), looked, degrees, reload, rest, sprint, s_off, s_deg, tilt, push)
			grips[i].got = Vector3.INF
			wants.append([point, pose])
		batch.call(&"step", rows)
		for i in holders.size():
			if miss == "" and (var_to_bytes(grips[i].got) != var_to_bytes(wants[i][0]) or var_to_bytes(holders[i].transform) != var_to_bytes(wants[i][1])):
				miss = "frame %d gun %d" % [frame, i]
	check.call(miss == "", "40 batched frames of 24 guns equal the single hold and the script's support point to the bit", miss)
	batch.call(&"close", 0)
	holders[1].free()
	batch.call(&"step", PackedFloat64Array([0, 12, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 12, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]))
	var spare := Node3D.new()
	check.call(int(batch.call(&"open_count")) == 23 and int(batch.call(&"open", spare)) == 0,
		"a closed slot and a freed holder are skipped, and the closed slot is reused")
	spare.free()
	parent.queue_free()


## `AwWeaponPose.sample_field(keys, t, 1)` as GSSimWorldHold samples it (one Catmull-Rom span), via the single kernel.
static func _sample_position(keys: Array, t: float) -> Vector3:
	var packed := PackedFloat64Array()
	for key: Array in keys:
		var p: Vector3 = key[1]
		packed.append_array([float(key[0]), p.x, p.y, p.z, 0.0, 0.0, 0.0])
	var one: Object = ClassDB.instantiate(&"GSSimWorldHold")
	one.call(&"set_keys", packed)
	return one.call(&"sample", t, 1)
