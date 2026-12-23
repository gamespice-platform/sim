extends RefCounted

## GSSimNavPoly against gs-bot's script: GSBotNav.polygon_at and _grid_closest with the native queries off, on random
## meshes of sloped quads, loose triangles, slivers and stacked floors, asked at points on, beside and far off them.


static func run(check: Callable) -> void:
	if not GSSim.has(&"navpoly"):
		return
	var rng := RandomNumberGenerator.new()
	rng.seed = 11
	var differ := 0
	var hits := 0
	var near := 0
	var detail := ""
	for case in 40:
		var nav := GSBotNav.new()
		# off by name: a gs-bot from before the switch has only the script
		nav.set(&"native_queries", false)
		nav.mesh = _mesh(rng)
		var vertices := nav.mesh.get_vertices()
		nav._build_poly_grid(vertices)
		var index: Object = _index(nav.mesh)
		var points := _points(rng, vertices)
		for at in points:
			var reach := rng.randf_range(0.1, 1.5)
			var polygon := nav.polygon_at(at, reach)
			var closest := nav._grid_closest(at, vertices)
			hits += 1 if polygon >= 0 else 0
			near += 1 if closest != Vector3.INF else 0
			var native_polygon: int = index.call(&"polygon_at", at, reach)
			var native_closest: Vector3 = index.call(&"closest", at)
			if native_polygon != polygon or native_closest != closest:
				differ += 1
				detail = "case %d at %s: %d %s, script %d %s" % [case, at, native_polygon, native_closest, polygon, closest]
	check.call(differ == 0 and hits > 1000 and near > 1000,
		"navpoly: polygon_at and closest are the script's to the bit on 40 random meshes",
		"%d differ, %d on a polygon, %d within a metre %s" % [differ, hits, near, detail])
	var idle: Object = ClassDB.instantiate(&"GSSimNavPoly")
	var refused: bool = not idle.call(&"begin", PackedVector3Array([Vector3.ZERO]), PackedInt32Array([0, 5, 0]), PackedInt32Array([0, 3])) \
			and not idle.call(&"file", 1) and idle.call(&"polygon_at", Vector3.ZERO, 1.0) == -1 \
			and idle.call(&"closest", Vector3.ZERO) == Vector3.INF
	check.call(refused, "navpoly: a corner past the vertices is refused, and an index with nothing in it answers a miss")


## The native index of [param mesh], filed three polygons at a time.
static func _index(mesh: NavigationMesh) -> Object:
	var polys := PackedInt32Array()
	var offsets := PackedInt32Array([0])
	for i in mesh.get_polygon_count():
		polys.append_array(mesh.get_polygon(i))
		offsets.append(polys.size())
	var index: Object = ClassDB.instantiate(&"GSSimNavPoly")
	var _begun: bool = index.call(&"begin", mesh.get_vertices(), polys, offsets)
	while not index.call(&"file", 3):
		if offsets.size() < 2:
			break
	return index


## Around every vertex (on it, just off it, up and down) and anywhere over the mesh.
static func _points(rng: RandomNumberGenerator, vertices: PackedVector3Array) -> PackedVector3Array:
	var out := PackedVector3Array()
	for v in vertices:
		out.append(v)
		out.append(v + Vector3(rng.randf_range(-0.01, 0.01), rng.randf_range(-0.6, 0.6), rng.randf_range(-0.01, 0.01)))
		out.append(v + Vector3(rng.randf_range(-3.0, 3.0), rng.randf_range(-1.2, 1.2), rng.randf_range(-3.0, 3.0)))
	for i in 60:
		out.append(Vector3(rng.randf_range(-30.0, 30.0), rng.randf_range(-4.0, 4.0), rng.randf_range(-30.0, 30.0)))
	return out


static func _mesh(rng: RandomNumberGenerator) -> NavigationMesh:
	var mesh := NavigationMesh.new()
	var vertices := PackedVector3Array()
	var polygons: Array[PackedInt32Array] = []
	for i in rng.randi_range(4, 40):
		var at := Vector3(rng.randf_range(-20.0, 20.0), rng.randi_range(-1, 1) * 1.5, rng.randf_range(-20.0, 20.0))
		var along := Vector3(rng.randf_range(0.3, 7.0), rng.randf_range(-1.0, 1.0), rng.randf_range(-0.5, 0.5))
		# one in five a sliver
		var side := Vector3(rng.randf_range(-0.5, 0.5), rng.randf_range(-1.0, 1.0), rng.randf_range(0.3, 7.0)) * (0.0005 if rng.randf() < 0.2 else 1.0)
		var n := vertices.size()
		vertices.append_array([at, at + along, at + along + side, at + side])
		polygons.append(PackedInt32Array([n, n + 1, n + 2, n + 3]) if rng.randf() < 0.7 else PackedInt32Array([n, n + 1, n + 2]))
	mesh.set_vertices(vertices)
	for polygon in polygons:
		mesh.add_polygon(polygon)
	return mesh
