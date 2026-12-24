extends RefCounted

## GSSimWeaponPose at rest, through a kick, and with rows of the wrong length.
## Its parity with the script it replaces is checked where the script lives (fc-weapons' selftest).

const STATE := 30
const ROW := 65
const TUNABLES := 51


static func run(check: Callable, _host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimWeaponPose"):
		return
	print("weapon_pose")
	var pose: RefCounted = ClassDB.instantiate(&"GSSimWeaponPose")
	var tuning := PackedFloat64Array()
	tuning.resize(TUNABLES)
	tuning[19] = 12.0
	check.call(pose.set_tunables(tuning), "a tunables row of its own length is taken")
	check.call(not pose.set_tunables(PackedFloat64Array([1.0])), "a short tunables row is refused")
	var row := PackedFloat64Array()
	row.resize(ROW)
	# At rest: no inspect or action, drawn, whole weight, feel and lens, the kick rule on.
	for at: int in [21, 26, 30, 39, 41, 43, 44, 64]:
		row[at] = 1.0
	row[38] = -1.0
	check.call(pose.offset(row, true).is_equal_approx(Transform3D.IDENTITY), "at rest the pose adds nothing")
	row[9] = 0.1
	check.call(absf(pose.offset(row, true).origin.z - 0.1) < 0.0001, "a kick pushes the gun back")
	check.call(absf(pose.kick_carry(row).origin.z - 0.1) < 0.0001, "the hands ride the kick")
	var state: PackedFloat64Array = pose.advance(row, 0.016, Vector2.ZERO, 0.0, true, false, 0.0)
	check.call(state.size() == STATE and state[9] < 0.1 and state[9] > 0.0, "the kick eases back")
	check.call(pose.advance(state, 0.016, Vector2.ZERO, 0.0, true, false, 0.0).is_empty(), "a short row moves nothing")
	check.call(pose.scope_offset(row) == Vector2.ZERO, "a still scope sits in the middle")
