extends RefCounted

## GSSimBotSpacing against the loops it replaces (Fatal Contact's `fc_bot_spacing.gd` over gs-bot's GSBotSpacing), on
## seeded crowds of stand-in players.

const PATH := "res://addons/gs_bot/runtime/gs_bot_spacing.gd"
const CROWDS := 200


class Command:
	var move := Vector2.ZERO
	var yaw := 0.0
	var pitch := 0.0
	var buttons := 0

	func duplicate_command() -> Command:
		var c := Command.new()
		c.move = move
		c.yaw = yaw
		c.pitch = pitch
		c.buttons = buttons
		return c


class State:
	var position := Vector3.ZERO
	var grounded := true

	func is_grounded() -> bool:
		return grounded


## A state that keeps its place in columns, as gs-player-controller's does, and one that extends it with a getter of its own.
class ColumnState:
	extends RefCounted
	var _f := PackedFloat64Array([0.0, 0.0, 0.0])
	var asked := 0
	var position: Vector3:
		get:
			asked += 1
			return _place()

	func _place() -> Vector3:
		return Vector3(_f[0], _f[1], _f[2])

	func is_grounded() -> bool:
		return true


class MovedState:
	extends ColumnState

	func _place() -> Vector3:
		return super._place() + Vector3(50.0, 0.0, 0.0)


class Controller:
	var state: RefCounted = State.new()


class Health:
	var alive := true


class Player:
	var player_id := 0
	var controller: Controller = Controller.new()
	var health := Health.new()


class Net:
	var last_move: Command = null
	var last_fire: Command = null
	var last_view_lag := 5.0
	var last_view_back := 5
	var last_view_tick := 5
	var last_view_base := 5


class Game:
	var teams: Dictionary[int, int] = {}
	var asked := 0

	func team_of(id: int) -> int:
		asked += 1
		return teams[id]


static func run(check: Callable) -> void:
	if not GSSim.has(&"bot_spacing"):
		return
	print("bot_spacing")
	var native: Object = ClassDB.instantiate(&"GSSimBotSpacing")
	if not ResourceLoader.exists(PATH):
		print("  skipped: this gs-bot has no GSBotSpacing to compare with")
		return
	var spacing: RefCounted = (load(PATH) as GDScript).new()
	var rng := RandomNumberGenerator.new()
	rng.seed = 63
	var bad := 0
	var turned := 0
	var written := 0
	var bad_nets := 0
	var bad_made := 0
	for crowd in CROWDS:
		var game := Game.new()
		var players := _players(game, rng)
		var moves: Array = []
		var nets: Array = []
		var before: Array = []
		var made: Array = []
		var fresh: Array = []
		for player in players:
			var c := Command.new()
			c.move = Vector2(rng.randf_range(-1.0, 1.0), rng.randf_range(-1.0, 1.0)).limit_length(1.0)
			c.yaw = rng.randf_range(-400.0, 400.0)
			c.pitch = rng.randf_range(-89.0, 89.0)
			c.buttons = rng.randi_range(0, 255)
			moves.append(c)
			before.append(c.duplicate_command())
			var net := Net.new()
			net.last_move = c
			nets.append(net)
			made.append([c, Command.new()])
			fresh.append(Net.new())
		var want := _script(spacing, game, players, moves)
		var got := moves.duplicate()
		var n: int = native.turn(game, players, players, got, {}, spacing.radius, spacing.weight)
		var m: int = native.drive(game, players, players, nets, {}, spacing.radius, spacing.weight)
		var o: int = native.drive_made(game, players, players, fresh, made, {}, spacing.radius, spacing.weight)
		var changed := 0
		for i in players.size():
			var is_turned: bool = got[i] != moves[i]
			changed += int(is_turned)
			bad += int(is_turned != (want[i] != moves[i]) or not _same(got[i], want[i]))
			written += int(not _same(moves[i], before[i]))
			var net: Net = nets[i]
			bad_nets += int(not _same(net.last_move, want[i]) or net.last_view_lag != -1.0 or net.last_view_back != -1
					or net.last_view_tick != -1 or net.last_view_base != -1)
			var one: Net = fresh[i]
			bad_made += int(not _same(one.last_move, want[i]) or (one.last_move == moves[i]) != (want[i] == moves[i])
					or one.last_fire != made[i][1] or one.last_view_lag != -1.0 or one.last_view_back != -1
					or one.last_view_tick != -1 or one.last_view_base != -1)
		bad += int(n != changed or m != changed)
		bad_made += int(o != changed)
		turned += changed
	check.call(turned > 200 and bad == 0, "bots are turned off their team mates as the script turns them", "%d turned, %d differ" % [turned, bad])
	check.call(bad_nets == 0, "a net gets the same command, seen without lag", str(bad_nets))
	check.call(bad_made == 0, "the decided pairs give a net the same command in one pass", str(bad_made))
	check.call(written == 0, "the command a bot had is not written", str(written))
	_edges(check, native)
	if native.has_method(&"stock_state"):
		_stock(check, native)


## A state of the stock script is read off its columns; one that extends it is asked for its position.
static func _stock(check: Callable, native: Object) -> void:
	var game := Game.new()
	var pair: Array[Player] = []
	for i in 2:
		var player := Player.new()
		player.player_id = i + 1
		var state := ColumnState.new()
		state._f[0] = 0.2 * i
		player.controller.state = state
		game.teams[i + 1] = 1
		pair.append(player)
	var moves: Array[Command] = [Command.new(), Command.new()]
	native.stock_state(ColumnState)
	var n: int = native.turn(game, pair, pair, moves.duplicate(), {}, 0.9, 0.6)
	var asked: int = pair[0].controller.state.asked + pair[1].controller.state.asked
	check.call(n == 2 and asked == 0, "a stock state's place is read without its getter", "%d turned, %d asked" % [n, asked])
	var moved := MovedState.new()
	pair[1].controller.state = moved
	n = native.turn(game, pair, pair, moves.duplicate(), {}, 0.9, 0.6)
	check.call(n == 0 and moved.asked == 1, "a state with a place of its own is asked for it", "%d turned, %d asked" % [n, moved.asked])
	native.stock_state(null)
	native.turn(game, pair, pair, moves.duplicate(), {}, 0.9, 0.6)
	check.call(pair[0].controller.state.asked == 1, "without a stock script every state is asked")


static func _edges(check: Callable, native: Object) -> void:
	var game := Game.new()
	var pair: Array[Player] = []
	for i in 2:
		var player := Player.new()
		player.player_id = i + 1
		player.controller.state.position = Vector3(20.0 * i, 0.0, 0.0)
		game.teams[i + 1] = 1
		pair.append(player)
	var moves: Array[Command] = [Command.new(), null]
	var turned: Dictionary[int, Command] = {}
	check.call(native.turn(game, pair, pair, moves, turned, 0.9, 0.6) == 0 and game.asked == 0, "nobody close: no side is asked")
	pair[1].controller.state.position.x = 0.2
	var first: Command = moves[0]
	check.call(native.turn(game, pair, pair, moves, turned, 0.9, 0.6) == 1 and moves[1] == null, "a bot without a command is left")
	var own: Command = moves[0]
	moves[0] = first
	native.turn(game, pair, pair, moves, turned, 0.9, 0.6)
	check.call(moves[0] == own and own != first and turned[1] == own, "a bot's own copy is used again, in a typed array and dictionary")
	check.call(native.turn(game, [RefCounted.new()], pair, moves, turned, 0.9, 0.6) == -1, "what is no player is refused")
	var net := Net.new()
	check.call(native.drive_made(game, [RefCounted.new()], [pair[0]], [net], [[first, first]], turned, 0.9, 0.6) == -1
			and native.drive_made(game, pair, [pair[0]], [net], [[first]], turned, 0.9, 0.6) == -1
			and net.last_move == null and net.last_view_tick == 5, "a pass that is refused writes no net")


static func _players(game: Game, rng: RandomNumberGenerator) -> Array[Player]:
	var out: Array[Player] = []
	for i in rng.randi_range(1, 24):
		var player := Player.new()
		player.player_id = 1 + i * 37
		player.health.alive = rng.randf() < 0.9
		if rng.randf() < 0.05:
			player.controller = null
		else:
			player.controller.state.position = Vector3(rng.randf_range(-3.0, 3.0), rng.randf_range(0.0, 1.0), rng.randf_range(-3.0, 3.0))
			player.controller.state.grounded = rng.randf() < 0.8
			if i > 0 and rng.randf() < 0.1 and out[i - 1].controller != null:
				player.controller.state.position = out[i - 1].controller.state.position
		game.teams[player.player_id] = rng.randi_range(0, 2)
		out.append(player)
	return out


## The turned commands as the script makes them.
static func _script(spacing: RefCounted, game: Game, players: Array[Player], moves: Array) -> Array:
	var ids := PackedInt64Array()
	var at := PackedVector3Array()
	var groups := PackedInt32Array()
	var row_of: Dictionary = {}
	for player in players:
		if player.controller == null or not player.health.alive:
			continue
		var team := game.team_of(player.player_id)
		row_of[player] = ids.size()
		ids.append(player.player_id)
		at.append(player.controller.state.position)
		groups.append(team if team > 0 else -1)
	var pushes: PackedVector3Array = spacing.pushes(ids, at, groups)
	var out := moves.duplicate()
	for i in players.size():
		var row: int = row_of.get(players[i], -1)
		if row < 0 or pushes[row] == Vector3.ZERO or not players[i].controller.state.grounded:
			continue
		out[i] = moves[i].duplicate_command()
		out[i].move = spacing.nudge(moves[i].move, moves[i].yaw, pushes[row])
	return out


static func _same(a: Command, b: Command) -> bool:
	return a.move == b.move and a.yaw == b.yaw and a.pitch == b.pitch and a.buttons == b.buttons
