extends RefCounted

## sim_selftest's checks of GSSimRoofMask. Each goes to the suite's [param check] (ok, what, detail).


static func run(check: Callable, host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimRoofMask"):
		return
	var at := Vector3(3000, 2, 3000)
	var floor_body := _slab(host, StaticBody3D.new(), at + Vector3(0, -2.5, 0), Vector3(140, 1, 140))
	var roof := _slab(host, StaticBody3D.new(), at + Vector3(0, 1.5, 0), Vector3(8, 1, 8))
	var walker := _slab(host, CharacterBody3D.new(), at + Vector3(12, 4, 0), Vector3(2, 1, 2))
	for i in range(3):
		await host.get_tree().physics_frame
	var space: PhysicsDirectSpaceState3D = (host.get_viewport().find_world_3d()).direct_space_state
	var mask: Object = ClassDB.instantiate(&"GSSimRoofMask")
	mask.call(&"setup", 0.5, 1)
	check.call(mask.call(&"stale", at) and mask.call(&"image") == null, "roof mask: due, and nothing before a bake")
	mask.call(&"start", at)
	check.call(not mask.call(&"step", space, 1, null) and mask.call(&"baking"), "roof mask: a budget stops a step short")
	var material := ShaderMaterial.new()
	var guard := 0
	while not mask.call(&"step", space, 1000, material) and guard < 100000:
		guard += 1
	var cost: Dictionary = mask.call(&"cost")
	check.call(cost["rays"] == 65536 and cost["ticks"] > 2, "roof mask: every cell cast once, over several steps", str(cost))
	print("  roof mask cost at a 1000 us budget: ", cost)
	var under: float = mask.call(&"height_at", at.x, at.z)
	var beside: float = mask.call(&"height_at", at.x + 20.0, at.z)
	check.call(absf(under - 4.0) < 0.01 and absf(beside - 0.0) < 0.01, "roof mask: the roof over one cell, the floor beside it", "%s %s" % [under, beside])
	check.call(absf(mask.call(&"height_at", at.x + 12.0, at.z)) < 0.01, "roof mask: a character is not a roof")
	check.call(material.get_shader_parameter(&"roof_size") == 128.0 and material.get_shader_parameter(&"roof_origin") == mask.call(&"origin")
			and material.get_shader_parameter(&"roof_map") is ImageTexture, "roof mask: the finished map reaches the material")
	var image: Image = mask.call(&"image")
	var origin: Vector2 = mask.call(&"origin")
	var px := int((at.x - origin.x) / 0.5)
	var py := int((at.z - origin.y) / 0.5)
	check.call(absf(image.get_pixel(px, py).r - 4.0) < 0.01, "roof mask: the image holds the height at its cell")
	check.call(not mask.call(&"stale", at + Vector3(10, 0, 0)) and mask.call(&"stale", at + Vector3(40, 0, 0)), "roof mask: baked again only after a long move")
	mask.call(&"start", at + Vector3(40, 0, 0))
	check.call(mask.call(&"step", space, 0, null) and mask.call(&"cost")["rays"] == 80 * 256, "roof mask: a move casts only the new cells, 0 is unlimited", str(mask.call(&"cost")))
	print("  roof mask cost unbudgeted, 80 rows: ", mask.call(&"cost"))
	for body: Node in [floor_body, roof, walker]:
		body.queue_free()


static func _slab(host: Node, body: PhysicsBody3D, at: Vector3, size: Vector3) -> PhysicsBody3D:
	var shape := CollisionShape3D.new()
	var box := BoxShape3D.new()
	box.size = size
	shape.shape = box
	body.add_child(shape)
	host.add_child(body)
	body.global_position = at
	return body
