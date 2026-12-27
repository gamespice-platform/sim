extends RefCounted
## GSSimLayerWatch: a look is true once for each thing that became another one, and never for an unchanged host.


class Layer extends RefCounted:
	var layer: Object = null
	var count := 0


class Host extends Node:
	var game: Layer = null


static func run(check: Callable, parent: Node) -> void:
	if not GSSim.has(&"layer_watch"):
		return
	var watch: Object = ClassDB.instantiate(&"GSSimLayerWatch")
	var none := PackedStringArray()
	check.call(not watch.call(&"watch", PackedStringArray(["game.layer"]), none, none), "layer watch: a path before its owner is refused", "")
	var paths := PackedStringArray(["game", "game.layer", "game.count"])
	check.call(watch.call(&"watch", paths, PackedStringArray(["lw_counted"]), PackedStringArray(["lw_first"])), "layer watch: owners first are taken", "")
	var host := Host.new()
	parent.add_child(host)
	var once := func(what: String) -> void:
		var first: bool = watch.call(&"changed", host)
		var second: bool = watch.call(&"changed", host)
		check.call(first and not second, "layer watch: told once of " + what, "%s %s" % [first, second])
	once.call("the first look")
	host.game = Layer.new()
	once.call("a new game")
	host.game.count = 3
	once.call("a changed number")
	var layer := Node.new()
	host.game.layer = layer
	once.call("a new layer")
	layer.free()
	var _freed: bool = watch.call(&"changed", host)
	host.game.layer = Node.new()
	once.call("a layer in a freed one's place")
	host.game.layer.free()
	var pane := Node.new()
	pane.add_to_group(&"lw_counted")
	host.add_child(pane)
	var _pane: bool = watch.call(&"changed", host)
	var prop := Node.new()
	prop.add_to_group(&"lw_first")
	host.add_child(prop)
	once.call("a group's first node")
	var other := Node.new()
	other.add_to_group(&"lw_counted")
	host.add_child(other)
	once.call("a group's size")
	host.game = null
	once.call("a game that went")
	host.free()
