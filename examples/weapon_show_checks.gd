extends RefCounted

## sim_selftest's checks of GSSimWeaponShow. Each check goes to the suite's [param check] (ok, what, detail).

## GSWeaponArsenal.lane_row at rest: the columns are gs-sim-weapon's `lanes`.
const REST: Array[int] = [1, 0, 2, -1, 0, 0, -1, -1, 0, 1, 5, 1, 0, 0, 1, -1]
const LEASE := 16
const SWITCH_DONE := 3


static func run(check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimWeaponShow"):
		return
	var show: Object = ClassDB.instantiate(&"GSSimWeaponShow")
	var row := PackedInt64Array(REST)
	check.call(not show.call(&"quiet", row, 5, false, false), "weapon show: the first tick is told", "")
	var quiet := 0
	for i: int in LEASE:
		quiet += int(show.call(&"quiet", row, 5, false, false))
	check.call(quiet == LEASE, "weapon show: a resting weapon is quiet for the lease", "%d of %d" % [quiet, LEASE])
	check.call(not show.call(&"quiet", row, 5, false, false), "weapon show: then everything is told again", "")
	check.call(not show.call(&"quiet", row, 6, false, false), "weapon show: a new revision is told", "")
	check.call(not show.call(&"quiet", row, 6, true, false), "weapon show: the trigger is told", "")
	var moving := row.duplicate()
	moving[SWITCH_DONE] = 40
	var told := true
	for i: int in 3:
		told = told and not show.call(&"quiet", moving, 6, true, false)
	check.call(told, "weapon show: every tick of a switch is told", "")
	check.call(not show.call(&"quiet", row, 6, true, false), "weapon show: the rest after a switch is told", "")
	check.call(show.call(&"quiet", row, 6, true, false), "weapon show: and then quiet", "")
	show.call(&"forget")
	check.call(not show.call(&"quiet", row, 6, true, false), "weapon show: a forgotten row is told", "")
