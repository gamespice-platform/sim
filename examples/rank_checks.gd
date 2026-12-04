class_name RankChecks
extends RefCounted

## GSSimScoreRank against the script sort GSScoreboard.ranked() falls back to (written out here, as gs-sim links no
## gs-match): seeded random boards, many ties, keys with digits and non-ASCII, sizes up to 128.


static func run(check: Callable) -> void:
	print("score rank")
	var rank: RefCounted = ClassDB.instantiate(&"GSSimScoreRank")
	var rng := RandomNumberGenerator.new()
	rng.seed = 20261204
	var bad := 0
	var cases := 0
	for n: int in [0, 1, 2, 7, 32, 64, 128]:
		for round_i in 20:
			var scores := PackedInt64Array()
			var kills := PackedInt64Array()
			var deaths := PackedInt64Array()
			var keys := PackedStringArray()
			var used := {}
			for i in n:
				scores.append(rng.randi_range(-2, 3))
				kills.append(rng.randi_range(0, 2))
				deaths.append(rng.randi_range(0, 2))
				var key := "%d" % rng.randi_range(0, 400) if rng.randf() < 0.8 else "é%d" % rng.randi_range(0, 400)
				while used.has(key):
					key += "x"
				used[key] = true
				keys.append(key)
			cases += 1
			var native := PackedInt32Array(rank.call(&"order", scores, kills, deaths, keys))
			if _script_order(scores, kills, deaths, keys) != Array(native):
				bad += 1
	check.call(bad == 0, "rank order matches the script sort on %d seeded boards" % cases, "%d differ" % bad)


static func _script_order(scores: PackedInt64Array, kills: PackedInt64Array, deaths: PackedInt64Array, keys: PackedStringArray) -> Array:
	var idx: Array = range(scores.size())
	idx.sort_custom(func(a: int, b: int) -> bool:
		if scores[a] != scores[b]:
			return scores[a] > scores[b]
		if kills[a] != kills[b]:
			return kills[a] > kills[b]
		if deaths[a] != deaths[b]:
			return deaths[a] < deaths[b]
		return keys[a] < keys[b]
	)
	return idx
