extends RefCounted

## sim_selftest's checks of GSSimFxSweep. Each goes to the suite's [param check] (ok, what, detail).


static func run(host: Node, check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimFxSweep"):
		return
	var sweep: Object = ClassDB.instantiate(&"GSSimFxSweep")
	var blood: Array[Dictionary] = []
	for i in range(4):
		var quad := MeshInstance3D.new()
		quad.material_override = StandardMaterial3D.new()
		host.add_child(quad)
		blood.append({"node": quad, "age": float(i)})
	var done: PackedInt32Array = sweep.call(&"age", blood, 0.5, 1.0, 2.0)
	check.call(done == PackedInt32Array([3]), "fx sweep: the splatter past its fade is told", str(done))
	var alphas: Array[float] = []
	for entry in blood:
		alphas.append(((entry["node"] as MeshInstance3D).material_override as StandardMaterial3D).albedo_color.a)
	check.call(alphas == ([1.0, 0.75, 0.25, 1.0] as Array[float]), "fx sweep: those past the hold fade, the finished one is left", str(alphas))
	check.call(blood[0]["age"] == 0.5 and blood[3]["age"] == 3.5, "fx sweep: every age is written back", str(blood))
	var live: Array[Dictionary] = []
	for i in range(3):
		live.append({"node": blood[i]["node"], "expires": 10 * (i + 1)})
	(blood[2]["node"] as Node).free()
	done = sweep.call(&"expired", live, 10)
	check.call(done == PackedInt32Array([2, 0]), "fx sweep: an effect out of time and one whose node is gone, last first", str(done))
	for i: int in [0, 1, 3]:
		(blood[i]["node"] as Node).free()
	var boxes: Array[AABB] = []
	for i in range(5):
		boxes.append(AABB(Vector3(i * 10.0, 0, 0), Vector3(4, 4, 4)))
	check.call(sweep.call(&"inside", boxes, Vector3(14, 4, 4)) and not sweep.call(&"inside", boxes, Vector3(15, 1, 1)), "fx sweep: a face is inside, the gap is not")
	var material := ShaderMaterial.new()
	var count: int = sweep.call(&"select", boxes, AABB(Vector3(4, 0, 0), Vector3(30, 4, 4)), Vector3(32, 1, 1), 2, material)
	var lo: PackedVector3Array = material.get_shader_parameter(&"vol_min")
	check.call(count == 2 and lo == PackedVector3Array([boxes[3].position, boxes[2].position]), "fx sweep: the nearest of the volumes reached, up to the cap", str(lo))
