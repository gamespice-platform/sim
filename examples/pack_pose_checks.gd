extends RefCounted

## GSSimPackPose at rest and with a playing key table, for both zz packs and the sling strap.
## Its parity with the scripts it replaces is checked where they live (the packs' selftests).


static func run(check: Callable, _host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimPackPose"):
		return
	print("pack_pose")
	var pose: RefCounted = ClassDB.instantiate(&"GSSimPackPose")
	var rest: Transform3D = pose.offset(0.0, 0.0, 1.0, 1.0, NAN, -1.0, -1.0, 0.0, 0.0, 0.0, 1.0)
	check.call(rest.origin.length() < 0.01, "a modern pose at rest hardly moves")
	var kicked: Transform3D = pose.offset(0.0, 0.0, 1.0, 1.0, NAN, -1.0, -1.0, 0.0, 0.1, 0.0, 1.0)
	check.call(kicked.origin.z > rest.origin.z, "a kick pushes the gun back")
	pose.set_keys(1, PackedFloat64Array([0, 0, 0, 0, 0, 0, 0, 1, 0, -1, 0, 0, 0, 0]))
	var reload: Transform3D = pose.offset(0.0, 0.0, 1.0, 1.0, NAN, 1.0, -1.0, 0.0, 0.0, 0.0, 1.0)
	check.call(reload.origin.y < rest.origin.y - 0.5, "a reload key lowers the gun")

	pose.set_swing(1, PackedFloat64Array([0, 0, 0, 0, 0, 0, 0, 1, 0.5, 0, 0, 0, 0, 0]), false)
	var held: PackedVector3Array = pose.pose(0, 0.0, 1.0, 0.0, -1.0, 0.0, -1.0, 0.0, false, 0.0, 0.0)
	var swung: PackedVector3Array = pose.pose(1, 1.0, 1.0, 0.0, -1.0, 0.0, -1.0, 0.0, true, 0.0, 0.0)
	check.call(held.size() == 2 and swung.size() == 2, "a medieval pose is a place and a turn")
	check.call(swung[0].x > held[0].x + 0.1, "a swing's key carries the weapon")

	var path := PackedVector3Array([Vector3(0, 1.2, 0), Vector3(0.2, 1.1, 0.1), Vector3(0, 0.9, 0.2)])
	pose.set_strap(path, path, 1.8, 0.03, 0.006)
	var links: Array = pose.strap_links(Transform3D.IDENTITY, 1.8, Vector3(0, 1.3, -0.3), Vector3(0, 1, 0.3), 1.0, 1.0)
	check.call(links.size() == path.size() + 1, "a strap has a link between each pair of points")
	check.call((links[0] as Transform3D).is_finite(), "its links are finite")
