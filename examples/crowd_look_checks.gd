extends RefCounted

## GSSimCrowdLook against the same looks in script: random health, deaths, joins, and players with no health or figure.


class _Health:
	extends RefCounted
	var health := 100.0


class _Player:
	extends RefCounted
	var player_id := 0
	var health: _Health = null
	var body_mesh: Node3D = null
	var alive := true

	func is_alive() -> bool:
		return alive


## A game may override what alive means; the script's answer counts.
class _Ghost:
	extends _Player

	func is_alive() -> bool:
		return false


static func run(check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimCrowdLook"):
		return
	print("crowd_look")
	var look: RefCounted = ClassDB.instantiate(&"GSSimCrowdLook")
	var rng := RandomNumberGenerator.new()
	rng.seed = 5
	var players: Array[_Player] = []
	for i in 24:
		var player: _Player = _Ghost.new() if i == 7 else _Player.new()
		player.player_id = 100 + i * 3
		player.health = null if i == 4 else _Health.new()
		player.body_mesh = null if i % 5 == 0 else Node3D.new()
		players.append(player)
	var last := {}
	var differ := 0
	var told := 0
	for turn in 300:
		for player in players:
			if player.health != null and rng.randf() < 0.2:
				player.health.health = rng.randf_range(0.0, 100.0)
				player.alive = rng.randf() < 0.9
		var mine: _Player = null if turn % 9 == 0 else players[turn % players.size()]
		var others := rng.randf() < 0.8
		var least := rng.randf_range(0.0, 20.0)
		if turn == 150:
			look.call(&"forget")
			last.clear()
		var want := _drops(players, last, mine, others, least)
		differ += int(look.call(&"drops", players, mine, others, least) != want)
		told += want.size()
	check.call(differ == 0 and told > 0, "crowd_look: every drop is the script's, %d values told, %d looks differ" % [told, differ])
	for but: _Player in [null, players[3], players[5]]:
		check.call(look.call(&"figures", players, but) == _figures(players, but), "crowd_look: the figures are the script's, in its order")
	for player in players:
		if player.body_mesh != null:
			player.body_mesh.free()


static func _drops(players: Array[_Player], last: Dictionary, mine: _Player, others: bool, least: float) -> PackedFloat64Array:
	var out := PackedFloat64Array()
	for i in players.size():
		var player := players[i]
		var own := player == mine
		if player.health == null or (not own and not others):
			continue
		var now := player.health.health if player.is_alive() else 0.0
		var before := float(last.get(player.player_id, now))
		last[player.player_id] = now
		if before - now >= maxf(least, 0.01):
			out.append_array(PackedFloat64Array([i, before - now, float(now <= 0.0), float(own)]))
	return out


static func _figures(players: Array[_Player], but: _Player) -> Array:
	var out := []
	for player in players:
		if player != but and player.body_mesh != null:
			out.append(player.body_mesh)
	return out
