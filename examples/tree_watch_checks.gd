extends RefCounted

## sim_selftest's checks of GSSimTreeWatch and GSSimVolumes.mark. Each check goes to the suite's [param check] (ok, what, detail).

const GROUP := &"tree_watch_check"


## What [method GSSimVolumes.mark] reads and writes of a player.
class Body extends RefCounted:
	var _volumes_asked_tick := -1
	var _volumes_clear_tick := -1
	var _tick_start := Vector3.ZERO
	var controller: Body = null
	var state: Body = null
	var position := Vector3.ZERO


static func run(host: Node, check: Callable) -> void:
	if ClassDB.class_exists(&"GSSimTreeWatch"):
		_watch(host, check)
	if ClassDB.class_exists(&"GSSimVolumes"):
		_mark(check)


static func _watch(host: Node, check: Callable) -> void:
	var got: Array[Node] = []
	var lost: Array[Node] = []
	var watch: Object = ClassDB.instantiate(&"GSSimTreeWatch")
	var on_added := func(node: Node) -> void: got.append(node)
	var on_removed := func(node: Node) -> void: lost.append(node)
	watch.call(&"watch", host.get_tree(), PackedStringArray(["Light3D"]), PackedStringArray([GROUP]), PackedStringArray(["GSSimTreeWatchNobody"]), on_added, on_removed)
	var plain := Node3D.new()
	var lamp := OmniLight3D.new()
	var grouped := Node.new()
	grouped.add_to_group(GROUP)
	plain.add_child(lamp)
	lamp.add_child(grouped)
	host.add_child(plain)
	check.call(got == ([lamp, grouped] as Array[Node]), "tree watch: a class and a group are told, in tree order", str(got))
	got.clear()
	watch.call(&"scan", plain, on_added)
	check.call(got == ([lamp, grouped] as Array[Node]), "tree watch: a scan tells the same nodes", str(got))
	host.remove_child(plain)
	check.call(lost.size() == 2 and lamp in lost and grouped in lost, "tree watch: and those that leave", str(lost))
	got.clear()
	watch.call(&"stop")
	host.add_child(plain)
	check.call(got.is_empty(), "tree watch: a stopped watch tells nobody", str(got))
	var stops := func(_node: Node) -> void:
		got.append(_node)
		watch.call(&"stop")
	watch.call(&"watch", host.get_tree(), PackedStringArray(["Node3D"]), PackedStringArray(), PackedStringArray(), stops, Callable())
	var late := Node3D.new()
	host.add_child(late)
	check.call(got == ([late] as Array[Node]), "tree watch: any engine class by name, and a call may stop it", str(got))
	watch = null
	plain.free()
	late.free()


static func _mark(check: Callable) -> void:
	var volumes: Object = ClassDB.instantiate(&"GSSimVolumes")
	if not volumes.has_method(&"mark"):
		return
	var reach := Vector3.ONE
	volumes.call(&"add_box", AABB(Vector3.ZERO, Vector3.ONE))
	var players: Dictionary[int, Body] = {}
	for at: Vector3 in [Vector3.ZERO, Vector3(9.0, 0.0, 0.0), Vector3(9.0, 0.0, 0.0), Vector3(NAN, 0.0, 0.0)] as Array[Vector3]:
		var body := Body.new()
		body._tick_start = at
		body.controller = Body.new()
		body.controller.state = Body.new()
		body.controller.state.position = at
		players[players.size() + 1] = body
	var ids: Array[int] = [1, 2, 3, 4]
	volumes.call(&"mark", 7, ids, players, PackedInt32Array([0, 1, -1, 2]), true, reach, reach)
	var asked: Array = players.values().map(func(b: Body) -> int: return b._volumes_asked_tick)
	var clear: Array = players.values().map(func(b: Body) -> int: return b._volumes_clear_tick)
	check.call(asked == [7, 7, -1, 7], "volumes: every player with a row is asked", str(asked))
	check.call(clear == [-1, 7, -1, -1], "volumes: only one clear of every box is marked", str(clear))
	volumes.call(&"mark", 8, PackedInt32Array(ids), players, PackedInt32Array([0, 1, 2, 3]), false, reach, reach)
	check.call(players[2]._volumes_asked_tick == 8 and players[2]._volumes_clear_tick == 7, "volumes: a set not ready marks nobody", "")
	for id: int in ids:
		volumes.call(&"mark_one", 9, players[id], reach, reach)
	check.call(players[2]._volumes_clear_tick == 9 and players[1]._volumes_clear_tick == -1 and players[4]._volumes_clear_tick == -1, "volumes: one player at a time marks the same", "")
	players[2].controller.state.position = Vector3.ZERO
	volumes.call(&"mark_one", 10, players[2], reach, reach)
	check.call(players[2]._volumes_clear_tick == 9, "volumes: a motor that ended near a box is not clear", "")
