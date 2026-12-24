extends RefCounted

## sim_selftest's checks of GSSimRosterBots.press: a bot that holds its trigger lets a semi-automatic or burst gun go
## between shots, and an automatic one never. Each check goes to the suite's [param check] (ok, what, detail).

const _INTS := 6
const _BITS := 2
const _FIRE := 1
const _JUMP := 2


class Slot extends RefCounted:
	var mode := 0

	func fire_mode() -> int:
		return mode


class Arsenal extends RefCounted:
	var slot: Slot = null

	func current() -> Slot:
		return slot


class Bot extends RefCounted:
	var arsenal := Arsenal.new()


class Mind extends RefCounted:
	var trigger_down := false


static func run(check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimRosterBots"):
		return
	var native: Object = ClassDB.instantiate(&"GSSimRosterBots")
	# GSWeaponDef.Fire: 0 semi, 1 automatic, 2 burst; -1 is a bot with no gun.
	var modes := [0, 1, 2, -1]
	var minds := []
	var bots := []
	for mode: int in modes:
		var bot := Bot.new()
		if mode >= 0:
			bot.arsenal.slot = Slot.new()
			bot.arsenal.slot.mode = mode
		bots.append(bot)
		minds.append(Mind.new())
	# Pending in another order than the table: rows follow pending, minds and players the table.
	var pending := [3, 2, 1, 0]
	var got := []
	for wants: bool in [true, true, true, false, true]:
		var ints := PackedInt64Array()
		for i: int in pending:
			ints.append_array([i, 7, _JUMP | (_FIRE if wants else 0), 7, 7, 7])
		var out: PackedInt64Array = native.call(&"press", ints, minds, bots, pending)
		var fires := ""
		for row in pending.size():
			fires += str(out[row * _INTS + _BITS] & _FIRE)
			out[row * _INTS + _BITS] |= ints[row * _INTS + _BITS] & _FIRE
		got.append(fires if out == ints else "other ints changed")
	# Columns: no gun, burst, automatic, semi.
	check.call(got == ["1111", "1010", "1111", "0000", "1111"], "GSSimRosterBots.press lets semi and burst triggers go between shots", str(got))
