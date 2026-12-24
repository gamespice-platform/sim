extends RefCounted

## GSSimReloadSequence with one small magazine reload: the hands, the charge, the carried part, and a table cut short.
## Its parity with the script it replaces is checked where the script lives (fc-weapons' selftest).

const HEAD := 27
const FRAME := 13


static func run(check: Callable, _host: Node) -> void:
	if not ClassDB.class_exists(&"GSSimReloadSequence"):
		return
	print("reload_seq")
	var seq: RefCounted = ClassDB.instantiate(&"GSSimReloadSequence")
	var head := PackedFloat64Array()
	head.resize(HEAD)
	# A magazine reload, its own magazine out from 0.2 to 0.6, Aim space as it is.
	head[1] = 1.0
	head[2] = 1.0
	head[3] = 0.2
	head[4] = 0.6
	for at: int in [14, 18, 22]:
		head[at] = 1.0
	var none := PackedFloat64Array()
	var phases := PackedFloat64Array([2.0, 0.0, 0.6, 1.0, 0.6, 0.8, 0.0, 0.8, 1.0])
	var left := PackedFloat64Array([0.0, 0.1, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.1, 0.0, 0.0, 0.0, 0.0, 0.0])
	# One part standing at (0, 0.25, 0) for the first half.
	var segment := PackedFloat64Array()
	segment.resize(19)
	segment[2] = 0.5
	segment[3] = 3.0
	segment[5] = 0.25
	var part := PackedFloat64Array([0.0, 1.0])
	check.call(not seq.set_rows(none, phases, left, left, none, part, segment), "a reload without its head is refused")
	check.call(seq.set_rows(head, phases, left, left, none, part, segment), "a whole reload is taken")
	var frame: PackedFloat64Array = seq.frame(0.3)
	check.call(frame.size() == FRAME and absf(frame[0] - 0.1) < 0.0001, "the hand stands on its key")
	check.call(frame[9] == 1.0 and frame[10] == 1.0, "the magazine is out and in the hand")
	check.call(absf(seq.frame(0.7)[7] - 0.5) < 0.0001, "the handle is half drawn")
	var placed: Array = seq.place(0.3, Transform3D.IDENTITY, 2.0, false, Transform3D.IDENTITY)
	check.call(placed.size() == 1 and placed[0] is Transform3D \
			and (placed[0] as Transform3D).is_equal_approx(Transform3D(Basis.from_scale(Vector3.ONE * 2.0), Vector3(0.0, 0.25, 0.0))),
			"the part stands where its segment says")
	check.call(seq.place(0.7, Transform3D.IDENTITY, 2.0, false, Transform3D.IDENTITY)[0] == null, "and is out of sight after it")
