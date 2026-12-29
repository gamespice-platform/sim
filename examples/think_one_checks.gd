extends RefCounted

## GSSimFcBotTick.think_one hands the game's scripts arrays of the game's own types: Fatal Contact's FcRosterSetup.maker
## takes Array[FcPlayer] and Array[FcBots.Mind], and an untyped array there stopped every bot think.


class Player extends RefCounted:
	var player_id: int = 0


class Mind extends RefCounted:
	static var takes: int = 0
	var out: Array = []
	var held: Object = null
	var held_id: int = -1
	var last_think_tick: int = -1


class Walk extends RefCounted:
	var move := Vector2.ONE
	var yaw := 1.0
	var pitch := 1.0
	var buttons: int = 1


class Fire extends RefCounted:
	var slot: int = 1
	var buttons: int = 1
	var yaw := 1.0
	var pitch := 1.0


class State extends RefCounted:
	static var native_ticks: int = 0
	var _table: Object = ClassDB.instantiate(&"GSSimBotTable")
	var _tick: int = -2
	var _takes: int = -1
	var _players: Array[Player] = []
	var _minds: Array[Mind] = []


class World extends RefCounted:
	var bot_state: State = null
	var woken: Array[int] = []
	var persona_epoch: int = 0

	func refresh(_tick: int, _rate: float) -> void:
		pass

	func personas_for(_mode: Variant) -> void:
		pass


class Game extends RefCounted:
	var _all: Array[Player] = []

	func players() -> Array[Player]:
		return _all

	func player_ids() -> Array[int]:
		return [7, 9]


class Bots extends RefCounted:
	var world := World.new()

	func world_for(_game: Game) -> World:
		return world

	func pair_of(mind: Mind) -> Array:
		if mind.out.is_empty():
			mind.out = [Walk.new(), Fire.new()]
		return mind.out


## The roster takes no tick, so the bot stands after the arrays were handed over.
class Roster extends RefCounted:
	func begin(_got: PackedFloat64Array, _minds: Array[Mind], _players: Array[Player], _epoch: int, _make: Callable) -> bool:
		return false


class Setup extends RefCounted:
	var _native := Roster.new()
	var taken: int = 0
	var asked: Array[String] = []

	func maker(_game: Game, _world: World, players: Array[Player], minds: Array[Mind], tick: int) -> Callable:
		asked.append("%d:%d:%d:%d" % [tick, players.size(), players[0].player_id, minds.size()])
		return Callable()


## Every switch read from it is off.
class Off extends RefCounted:
	func error(_channel: String, text: String) -> void:
		printerr(text)


## A failed call from Rust ends this function early, so `done` gets an entry only at the end: the caller checks it.
static func run(check: Callable, done: Array) -> void:
	print("think one")
	var game := Game.new()
	var minds: Array[Mind] = []
	for id: int in [7, 9]:
		var player := Player.new()
		player.player_id = id
		game._all.append(player)
		minds.append(Mind.new())
	var setup := Setup.new()
	var off := Off.new()
	var native: RefCounted = ClassDB.instantiate(&"GSSimFcBotTick")
	native.call(&"setup", {
		"bots": Bots.new(), "mind": Mind, "state": State, "roster_setup": setup, "world": State, "threads": off,
		"probe": off, "cost": off, "log": off, "stagger_above": 24, "attack": 1,
	})
	var made: Array = []
	for tick: int in [1, 2]:
		for i in 2:
			made.append(native.call(&"think_one", game, game._all[i], minds[i], tick, 66.0))
	check.call(",".join(setup.asked) == "1:1:7:1,1:1:9:1,2:1:7:1,2:1:9:1",
			"think_one: the typed maker is asked for each bot", str(setup.asked))
	var stood := made.all(func(pair: Variant) -> bool:
		return pair is Array and pair.size() == 2 and pair[0].move == Vector2.ZERO and pair[1].buttons == 0)
	check.call(stood, "think_one: each bot gets its command pair", str(made))
	check.call(game._all.size() == 2, "think_one: the game's own players are left alone")
	done.append(true)
