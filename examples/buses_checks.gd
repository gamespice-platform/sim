extends RefCounted

## GSSimBuses against the plain loops mg-buses-from-hell runs without it: everything the loops pick is in the scan.

const ROUNDS := 60
const BUSES := 4
const RUNNERS := 24
const REACH := 4.2
const HALF := Vector3(1.5, 2.5, 3.2)
const MIN_SPEED := 4.0


class Prop:
	extends RefCounted
	var node: Node = null


static func run(check: Callable) -> void:
	if not GSSim.has(&"buses"):
		return
	print("buses")
	var native: Object = ClassDB.instantiate(&"GSSimBuses")
	var rng := RandomNumberGenerator.new()
	rng.seed = 18
	var root := Node3D.new()
	(Engine.get_main_loop() as SceneTree).root.add_child(root)
	var props: Array[Prop] = []
	var with_body := 0
	for i in 60:
		var prop := Prop.new()
		if i % 10 != 1:
			prop.node = Node3D.new() if i % 10 == 0 else RigidBody3D.new()
			root.add_child(prop.node)
			with_body += int(i % 10 != 0)
		props.append(prop)
	var buses: Array[Node3D] = []
	for i in BUSES:
		var bus := RigidBody3D.new()
		root.add_child(bus)
		buses.append(bus)
	check.call(int(native.call(&"set_props", props)) == with_body, "the props with a rigid body are held")

	var missed := 0
	var picked := 0
	var listed := 0
	var misshapen := 0
	for round_at in ROUNDS:
		var speeds := PackedFloat64Array()
		for bus in buses:
			bus.global_transform = Transform3D(Basis.from_euler(_spot(rng, 0.6)), _spot(rng, 12.0))
			speeds.append(rng.randf_range(2.0, 12.0))
		for prop in props:
			if prop.node != null:
				(prop.node as Node3D).global_position = _spot(rng, 12.0)
		var feet := PackedVector3Array()
		for i in RUNNERS:
			feet.append(_spot(rng, 12.0))
		var flat: PackedInt32Array = native.call(&"scan", buses, speeds, feet, REACH, HALF, MIN_SPEED)
		var at := 0
		for i in BUSES:
			var near := flat.slice(at + 1, at + 1 + flat[at])
			at += 1 + flat[at]
			var under := flat.slice(at + 1, at + 1 + flat[at])
			at += 1 + flat[at]
			listed += near.size() + under.size()
			for row in RUNNERS:
				if (feet[row] - buses[i].global_position).length() <= REACH:
					picked += 1
					missed += int(not near.has(row))
			misshapen += int(speeds[i] < MIN_SPEED and not under.is_empty())
			if speeds[i] < MIN_SPEED:
				continue
			var into_bus := buses[i].global_transform.affine_inverse()
			for row in props.size():
				var body := props[row].node as RigidBody3D
				if body == null:
					misshapen += int(under.has(row))
					continue
				var local := into_bus * body.global_position
				if absf(local.x) <= HALF.x and absf(local.y) <= HALF.y and absf(local.z) <= HALF.z:
					picked += 1
					missed += int(not under.has(row))
		misshapen += int(at != flat.size())
	check.call(missed == 0 and picked > 0, "every runner and prop the loops pick is in the scan (%d picked, %d listed, %d missed)" % [picked, listed, missed])
	check.call(misshapen == 0 and listed < picked * 2, "and little else is")

	props[2].node.free()
	var after: PackedInt32Array = native.call(&"scan", [buses[0]], PackedFloat64Array([9.0]), PackedVector3Array(), REACH, HALF, MIN_SPEED)
	check.call(after.slice(2).has(2), "a freed prop is handed back, not read")
	root.free()


static func _spot(rng: RandomNumberGenerator, wide: float) -> Vector3:
	return Vector3(rng.randf_range(-wide, wide), rng.randf_range(-1.5, 1.5), rng.randf_range(-wide, wide))
