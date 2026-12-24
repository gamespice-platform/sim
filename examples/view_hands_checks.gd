extends RefCounted

## GSSimViewHands on a plain rig: hands at rest, the arms' own space, the near limit, the stow, and a short row.
## Its parity with the script it replaces is checked where the script lives (fc-weapons' selftest).

const NUMBERS := 19
const POINTS := 13


static func run(check: Callable, _host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimViewHands"):
		return
	print("view_hands")
	var native: RefCounted = ClassDB.instantiate(&"GSSimViewHands")
	var at := Transform3D.IDENTITY
	var numbers := PackedFloat64Array()
	numbers.resize(NUMBERS)
	numbers[2] = -1.0
	numbers[4] = 1.0
	numbers[12] = 1.0
	numbers[15] = 1.0
	var points := PackedVector3Array()
	points.resize(POINTS)
	points[0] = Vector3(0.1, -0.2, -0.4)
	points[1] = Vector3(0.1, -0.2, -0.7)
	check.call((native.place(0, PackedFloat64Array(), points, at, at, at, at, at, at, at) as Array).is_empty(), "a short row is refused")
	var moved := Transform3D(Basis.IDENTITY, Vector3(0.0, 0.0, 0.1))
	var placed: Array = native.place(32 | 128, numbers, points, at, moved, at, at, at, at, at)
	check.call(placed.size() == 15 and placed[0] == points[0] and placed[1] == points[1], "the hands rest on the gun")
	check.call((placed[4] as Vector3).is_equal_approx(points[0] + moved.origin), "the arms are held still under it")
	check.call(placed[8] == null and placed[10] == Vector3.INF, "no hands frame, no bolt")
	numbers[13] = 1.0
	placed = native.place(32, numbers, points, at, at, at, at, at, at, at)
	check.call(placed[8] is Transform3D and placed[14] < 1.0, "a near hand is held off")
	var stowed: Transform3D = native.stowed(at, at, 1.0)
	check.call(stowed.origin.is_equal_approx(Vector3(0.14, -0.42, -0.34)), "a whole stow is the one pose")
