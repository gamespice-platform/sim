extends RefCounted

## GSSimBotContacts.setup_views' turned views (a bot's recoil correction): on the contact and in the table's own floats, never in
## the native columns a resident fill keeps.

const PLAYERS := 4
const YAW := 2
const PITCH := 3
## Record flags: controller, alive and health. Without a controller a row's view is NaN.
const PLAYING := 7.0


## gs-bot's GSBotContactTable as setup_views sees it.
class Table:
	extends RefCounted
	var floats := PackedFloat64Array()
	var _synced := PackedByteArray()


## gs-bot's GSBotContact fields.
class View:
	extends RefCounted
	var eye_height := 0.0
	var aim_height := 0.0
	var alive := false
	var team := 0
	var position := Vector3.ZERO
	var velocity := Vector3.ZERO
	var view_yaw := 0.0
	var view_pitch := 0.0
	var grounded := false
	var sliding := false
	var wall_running := false
	var air_jump_ready := false
	var health := 0.0


static func run(check: Callable) -> void:
	print("contact turned views")
	var sim: RefCounted = ClassDB.instantiate(&"GSSimBotContacts")
	var records := PackedFloat64Array()
	records.resize(PLAYERS * int(sim.call(&"stride")))
	for i in records.size():
		records[i] = 0.25 + i * 0.125
	for i in PLAYERS:
		records[i * int(sim.call(&"stride"))] = PLAYING
	check.call(sim.has_method(&"turns_rows") and sim.call(&"turns_rows") == true, "the library says it turns the table's rows")
	check.call(int(sim.call(&"fill_resident", records, 1.6, 1.2, false)) == PLAYERS, "the table is filled")
	var width := int(sim.call(&"row_floats"))
	var raw: PackedFloat64Array = sim.call(&"floats")
	var table := _table(raw)
	var views := _views()
	var rows := PackedInt32Array([2, 0])
	var last := PackedVector3Array([Vector3.INF, Vector3.INF])
	var turn := PackedFloat64Array([1.0, 7.5, -0.375, 0.0, 9.0, 9.0])
	var hops: PackedByteArray = sim.call(&"setup_views", table, views, rows, turn, last, 4.0)
	var want := raw.duplicate()
	want[2 * width + YAW] = 7.5
	want[2 * width + PITCH] = -0.375
	check.call(hops.size() == 2 and table.floats == want, "only the turned bot's yaw and pitch change in the table's floats")
	var turned: View = views[2]
	var kept: View = views[0]
	check.call(turned.view_yaw == 7.5 and turned.view_pitch == -0.375 and turned.health == raw[2 * width + 4],
		"the turned contact has its row's fields and the view it meant")
	check.call(kept.view_yaw == raw[YAW] and kept.view_pitch == raw[PITCH], "a bot with no correction keeps the body's view")
	check.call(table._synced == PackedByteArray([1, 0, 1, 0]), "the written rows are marked")
	check.call(sim.call(&"floats") == raw, "the native columns keep the body's view")
	check.call(int(sim.call(&"fill_resident", records, 1.6, 1.2, false)) == 0 and sim.call(&"floats") == raw,
		"the next fill keeps every row and hands out the body's view again")
	var bare := _table(raw)
	bare.floats = PackedFloat64Array([1.0])
	var untouched := _views()
	hops = sim.call(&"setup_views", bare, untouched, rows, turn, last, 4.0)
	check.call(hops.is_empty() and (untouched[2] as View).view_yaw == 0.0 and bare._synced == PackedByteArray([0, 0, 0, 0]),
		"a table without whole floats is declined with nothing written")


static func _table(raw: PackedFloat64Array) -> Table:
	var table := Table.new()
	table.floats = raw
	table._synced.resize(PLAYERS)
	return table


static func _views() -> Array:
	var out := []
	for i in PLAYERS:
		out.append(View.new())
	return out
