extends RefCounted

## GSSimFcBotTick.think_one hands the game's scripts values of the game's own types: Fatal Contact's
## FcBots.make_brain takes an FcPlayer, a Mind and a World, and a wrong type there stops every bot think.


class Player extends RefCounted:
	var player_id: int = 0


class Mind extends RefCounted:
	static var takes: int = 0
	## Filled as FcBots.Mind's pair is: gs-sim clears it in place.
	var out: Array = [Walk.new(), Fire.new()]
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
	var asked: Array[String] = []

	func world_for(_game: Game) -> World:
		return world

	## No brain is made, so the bot stands after the typed values were handed over.
	func make_brain(_game: Game, player: Player, _mind: Mind, tick: int, _world: World) -> bool:
		asked.append("%d:%d" % [tick, player.player_id])
		return false


class Setup extends RefCounted:
	var _native: RefCounted = ClassDB.instantiate(&"GSSimRosterSetup")
	var taken: int = 0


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
	var bots := Bots.new()
	var native: RefCounted = ClassDB.instantiate(&"GSSimFcBotTick")
	native.call(&"setup", {
		"bots": bots, "mind": Mind, "state": State, "roster_setup": setup, "world": State, "threads": off,
		"probe": off, "cost": off, "log": off, "stagger_above": 24, "attack": 1,
	})
	var made: Array = []
	for tick: int in [1, 2]:
		for i in 2:
			made.append(native.call(&"think_one", game, game._all[i], minds[i], tick, 66.0))
	check.call(",".join(bots.asked) == "1:7,1:9,2:7,2:9",
			"think_one: a brain is asked for each bot, with typed values", str(bots.asked))
	var stood := made.all(func(pair: Variant) -> bool:
		return pair is Array and pair.size() == 2 and pair[0].move == Vector2.ZERO and pair[1].buttons == 0)
	check.call(stood, "think_one: each bot gets its command pair", str(made))
	check.call(game._all.size() == 2, "think_one: the game's own players are left alone")
	done.append(true)
