extends RefCounted

## sim_selftest's checks of GSSimFxSweep. Each goes to the suite's [param check] (ok, what, detail).


static func run(host: Node, check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimFxSweep"):
		return
	var sweep: Object = ClassDB.instantiate(&"GSSimFxSweep")
	var nodes: Array[Node] = []
	for i in range(3):
		nodes.append(Node.new())
		host.add_child(nodes[i])
	var live: Array[Dictionary] = []
	for i in range(3):
		live.append({"node": nodes[i], "expires": 10 * (i + 1)})
	nodes[2].free()
	var done: PackedInt32Array = sweep.call(&"expired", live, 10)
	check.call(done == PackedInt32Array([2, 0]), "fx sweep: an effect out of time and one whose node is gone, last first", str(done))
	for i: int in [0, 1]:
		nodes[i].free()
	var boxes: Array[AABB] = []
	for i in range(5):
		boxes.append(AABB(Vector3(i * 10.0, 0, 0), Vector3(4, 4, 4)))
	check.call(sweep.call(&"inside", boxes, Vector3(14, 4, 4)) and not sweep.call(&"inside", boxes, Vector3(15, 1, 1)), "fx sweep: a face is inside, the gap is not")
	var material := ShaderMaterial.new()
	var count: int = sweep.call(&"select", boxes, AABB(Vector3(4, 0, 0), Vector3(30, 4, 4)), Vector3(32, 1, 1), 2, material)
	var lo: PackedVector3Array = material.get_shader_parameter(&"vol_min")
	check.call(count == 2 and lo == PackedVector3Array([boxes[3].position, boxes[2].position]), "fx sweep: the nearest of the volumes reached, up to the cap", str(lo))
