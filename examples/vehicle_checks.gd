extends RefCounted

## GSSimVehicles and GSSimVehicleBreakage load, drive and answer. The parity with the script is gs-vehicle's suite.


class Tunables:
	extends RefCounted
	var engine_force := 100.0
	var top_speed := 20.0
	var reverse_fraction := 0.5
	var brake_force := 60.0
	var handbrake_force := 120.0
	var steering_limit_deg := 30.0
	var steering_rate_deg := 6000.0
	var steering_speed_falloff := 1.0
	var steering_return_deg := 6000.0


class Damage:
	extends RefCounted
	var wheels: Array = []


static func run(check: Callable) -> void:
	if not GSSim.has(&"vehicles"):
		return
	print("vehicle")
	var body := VehicleBody3D.new()
	var wheels: Array[VehicleWheel3D] = []
	for i in 4:
		var wheel := VehicleWheel3D.new()
		body.add_child(wheel)
		wheels.append(wheel)
	(Engine.get_main_loop() as SceneTree).root.add_child(body)

	var rig: Object = ClassDB.instantiate(&"GSSimVehicleRig")
	check.call(rig.call(&"set_wheeled", body, Tunables.new(), wheels, PackedByteArray([0, 0, 1, 1]), 2) == true, "a car makes a rig")
	var native: Object = ClassDB.instantiate(&"GSSimVehicles")
	var step := body.get_physics_process_delta_time()
	var inputs := PackedFloat64Array([1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0])
	var steered: PackedFloat64Array = native.call(&"drive", [rig], inputs, step, step)
	check.call(steered.size() == 1 and is_equal_approx(steered[0], deg_to_rad(30.0)), "and is steered to its limit")
	check.call(is_equal_approx(body.engine_force, -50.0) and is_equal_approx(body.steering, -deg_to_rad(30.0)), "in the engine's own signs")
	check.call(is_equal_approx(wheels[0].brake, 15.0 * step) and is_equal_approx(wheels[3].brake, 75.0 * step), "the handbrake on its wheels only")

	var felt: Object = ClassDB.instantiate(&"GSSimVehicleBreakage")
	check.call(felt.call(&"load", body, Damage.new(), wheels) == true, "a body is watched")
	var quiet: PackedFloat64Array = felt.call(&"feel", 1000.0, 1000.0)
	var sparks: PackedFloat64Array = felt.call(&"drag", step, true)
	check.call(quiet.is_empty() and sparks.is_empty(), "and one at rest feels nothing")
	body.free()

	var craft: Object = ClassDB.instantiate(&"GSSimVehicleCraft")
	var turret := PackedFloat64Array([0.0, 0.0, 1.0, 1.0, 0.5, PI, -0.2, 0.3, 0.0, 0.0, 0.0])
	var turned: PackedFloat64Array = craft.call(&"mounts", turret, 1.0)
	check.call(is_equal_approx(turned[0], 0.5) and is_equal_approx(turned[1], 0.3), "a turret traverses at its rate, inside its limits")
	var short: PackedFloat64Array = craft.call(&"jet", PackedFloat64Array())
	check.call(short.is_empty(), "and a chassis input of the wrong size is refused")
	var hull := RigidBody3D.new()
	(Engine.get_main_loop() as SceneTree).root.add_child(hull)
	var numbers := PackedFloat64Array()
	numbers.resize(25)
	var points := PackedVector3Array([Vector3.ZERO])
	var state: PackedFloat64Array = craft.call(&"step", 2, hull, numbers, points, PackedFloat64Array([1.0]), 1.0, 1, 9.8, 1.0 / 60.0, 1)
	check.call(state.size() == 4, "a stock tick answers its four state numbers, on water given as a whole number")
	state = craft.call(&"step", 9, hull, numbers, points, PackedFloat64Array([1.0]), 1.0, 1, 9.8, 1.0 / 60.0, null)
	check.call(state.is_empty(), "and a kind it does not know is left alone")
	hull.free()
