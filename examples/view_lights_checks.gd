extends RefCounted

## sim_selftest's checks of GSSimViewLights. Each check goes to the suite's [param check] (ok, what, detail).

const LAYER := 11
const GROUP := &"view_lights_check"


static func run(host: Node, check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimViewLights"):
		return
	var bit := 1 << (LAYER - 1)
	var before := DirectionalLight3D.new()
	host.add_child(before)
	var watch: Object = ClassDB.instantiate(&"GSSimViewLights")
	watch.call(&"sweep", host.get_tree(), LAYER, GROUP)
	check.call(before.light_cull_mask & bit == 0, "view lights: a sun in the tree leaves the view layer", "")
	var sun := DirectionalLight3D.new()
	var own := DirectionalLight3D.new()
	var lamp := OmniLight3D.new()
	var blind := OmniLight3D.new()
	blind.light_cull_mask &= ~bit
	for light: Light3D in [sun, own, lamp, blind] as Array[Light3D]:
		host.add_child(light)
	own.add_to_group(GROUP)
	await host.get_tree().process_frame
	check.call(sun.light_cull_mask & bit == 0, "view lights: a sun added later leaves it too", "")
	check.call(own.light_cull_mask & bit != 0 and own.layers & bit != 0, "view lights: a view model's own sun stays", "")
	check.call(lamp.layers & bit != 0 and lamp.light_cull_mask & bit != 0, "view lights: a lamp goes on the layer", "")
	check.call(blind.layers & bit == 0, "view lights: a lamp that never lit the layer is left alone", "")
	watch = null
	var late := DirectionalLight3D.new()
	host.add_child(late)
	await host.get_tree().process_frame
	check.call(late.light_cull_mask & bit != 0, "view lights: the watch ends with its object", "")
	for light: Light3D in [before, sun, own, lamp, blind, late] as Array[Light3D]:
		light.free()
