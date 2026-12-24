extends RefCounted

## GSSimVolumes.near_bits against a script loop over the same boxes, and GSSimCrowdGrid.fill_nodes against
## [method fill] of the positions the script keeps.

const POINTS := 4000


static func run(check: Callable) -> void:
	if ClassDB.class_has_method(&"GSSimVolumes", &"near_bits"):
		_near_bits(check)
	if ClassDB.class_has_method(&"GSSimCrowdGrid", &"fill_nodes"):
		_fill_nodes(check)


static func _near_bits(check: Callable) -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 76
	var volumes: Object = ClassDB.instantiate(&"GSSimVolumes")
	var boxes: Array[AABB] = []
	for i in 12:
		var box := AABB(_spot(rng, 10.0), _spot(rng, 4.0).abs())
		boxes.append(box)
		volumes.add_masked(box, 1 << (i % 3))
	var below := Vector3(0.5, 1.9, 0.5)
	var above := Vector3(0.5, 0.1, 0.5)
	var bad := 0
	var seen := {}
	for n in POINTS:
		var p := _spot(rng, 12.0)
		var want := 0
		for i in boxes.size():
			var lo := boxes[i].position - below
			var hi := boxes[i].end + above
			if p.x >= lo.x and p.y >= lo.y and p.z >= lo.z and p.x <= hi.x and p.y <= hi.y and p.z <= hi.z:
				want |= 1 << (i % 3)
		seen[want] = true
		bad += int(volumes.near_bits(p, below, above) != want)
	check.call(bad == 0 and seen.size() > 3, "near_bits names the script's boxes on %d points" % POINTS, "%d differ" % bad)
	check.call(volumes.near_bits(Vector3(NAN, 0, 0), below, above) == -1, "a point that is no number is near everything", "")


static func _fill_nodes(check: Callable) -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 77
	var root: Window = (Engine.get_main_loop() as SceneTree).root
	var parent := Node3D.new()
	root.add_child(parent)
	parent.position = Vector3(1.5, 0.25, -2.0)
	var nodes: Array[Node3D] = []
	var ids := PackedInt64Array()
	var kept_ids := PackedInt64Array()
	var kept_at := PackedVector3Array()
	var left := PackedInt32Array()
	for i in 40:
		var body := Node3D.new()
		parent.add_child(body)
		body.position = _spot(rng, 9.0)
		nodes.append(body)
		ids.append(100 + i)
		var p := body.global_position
		if p.y < -6.0:
			left.append(i)
			continue
		kept_ids.append(100 + i)
		kept_at.append(p)
	var plain: Object = ClassDB.instantiate(&"GSSimCrowdGrid")
	var native: Object = ClassDB.instantiate(&"GSSimCrowdGrid")
	plain.fill(kept_ids, kept_at)
	var out: PackedInt32Array = native.fill_nodes(ids, nodes, -6.0)
	var same: bool = plain.size() == native.size()
	for i in kept_ids.size():
		same = same and native.id_of(i) == plain.id_of(i) and native.position_of(i) == plain.position_of(i)
	check.call(same and out == left and not left.is_empty(), "fill_nodes fills the grid the positions do", str(out))
	parent.free()


static func _spot(rng: RandomNumberGenerator, reach: float) -> Vector3:
	return Vector3(rng.randf_range(-reach, reach), rng.randf_range(-reach, reach), rng.randf_range(-reach, reach))
