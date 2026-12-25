extends RefCounted

## GSSimStatGraph against the same graphs in script, to the bit: random traffic, frames and pings, some past the scale.

const RECT := Rect2(61.3, 40.7, 320.0, 96.0)
const BAR := 3.0
const STEP := 4.0
const SECS := 0.05
const FULL := 200000.0
const FULL_RTT := 100.0
const CAPACITY := 60


static func run(check: Callable) -> void:
	if not ClassDB.class_exists(&"GSSimStatGraph"):
		return
	print("stat_graph")
	var graph: RefCounted = ClassDB.instantiate(&"GSSimStatGraph")
	var rng := RandomNumberGenerator.new()
	rng.seed = 11
	var kept: Array[Dictionary] = []
	for i in 90:
		var b := _bucket(rng)
		graph.call(&"push", b["in"], b["out"], b["packets"], b["parts"], b["rtt"], b["fresh"], CAPACITY)
		kept.append(b)
		if kept.size() > CAPACITY:
			kept.pop_front()
	check.call(int(graph.call(&"size")) == CAPACITY, "stat_graph: the oldest buckets go past the capacity")

	var bands := PackedColorArray([Color("#6ea8fe"), Color("#5fd38d", 0.7), Color("#c58af9")])
	var cap := Color("#f4f1ea")
	for departed: bool in [false, true]:
		for lit: bool in [false, true]:
			graph.call(&"channels", RID(), departed, RECT, BAR, STEP, FULL, SECS, bands, 0.9, cap, lit)
			var want := _channels(kept, "out" if departed else "in", bands, 0.9, cap, lit)
			check.call(not want.is_empty() and graph.call(&"drawn") == want,
				"stat_graph: the %s, lit tops %s, are the script's rectangles" % ["departures" if departed else "arrivals", lit])

	var grades := PackedColorArray([Color("#5fd38d"), Color("#ffd166"), Color("#ff6b6b")])
	graph.call(&"frames", RID(), RECT, BAR, STEP, bands, grades)
	check.call(graph.call(&"drawn") == _frames(kept, bands, grades), "stat_graph: the frames are the script's rectangles")

	var points: PackedVector2Array = graph.call(&"ping", RID(), RECT, BAR, STEP, FULL_RTT, cap, true)
	var line := PackedVector2Array()
	var measured := PackedVector2Array()
	var area := PackedFloat32Array()
	for i in kept.size():
		var rtt: float = kept[i]["rtt"]
		if rtt < 0.0:
			continue
		var at := Vector2(_x(kept, i) + BAR * 0.5, RECT.end.y - clampf(rtt / FULL_RTT, 0.0, 1.0) * RECT.size.y)
		line.append(at)
		_add(area, Rect2(at.x - BAR * 0.5, at.y, BAR, RECT.end.y - at.y), Color(cap, 0.28))
		if kept[i]["fresh"]:
			measured.append(at)
	check.call(points == line and graph.call(&"drawn") == area, "stat_graph: the ping line and the area under it are the script's")
	check.call(not measured.is_empty() and graph.call(&"dots", RID(), 2.5, cap) == measured, "stat_graph: the dots are the measured pings")

	check.call(graph.call(&"figures", 20, SECS) == _figures(kept, 20), "stat_graph: the sums and percentiles are the script's")
	graph.call(&"clear")
	check.call(int(graph.call(&"size")) == 0, "stat_graph: a cleared history is empty")


static func _bucket(rng: RandomNumberGenerator) -> Dictionary:
	var ways: Array[PackedInt64Array] = [PackedInt64Array(), PackedInt64Array()]
	if rng.randf() > 0.1:
		for way in ways.size():
			for ch in 4:
				ways[way].append(0 if rng.randf() < 0.3 else rng.randi_range(0, 5000))
	var parts := PackedInt32Array([0, 0, 0, 0])
	if rng.randf() > 0.1:
		for k in 3:
			parts[k + 1] = rng.randi_range(0, 18000)
		parts[0] = parts[1] + parts[2] + parts[3] + rng.randi_range(-200, 12000)
	return {"in": ways[0], "out": ways[1], "packets": Vector2i(rng.randi_range(0, 9), rng.randi_range(0, 9)), "parts": parts,
		"rtt": -1.0 if rng.randf() < 0.2 else rng.randf_range(0.0, 130.0), "fresh": rng.randf() < 0.4}


static func _x(kept: Array[Dictionary], i: int) -> float:
	return RECT.end.x - float(kept.size() - i) * STEP


static func _add(out: PackedFloat32Array, rect: Rect2, c: Color) -> void:
	out.append_array(PackedFloat32Array([rect.position.x, rect.position.y, rect.size.x, rect.size.y, c.r, c.g, c.b, c.a]))


## GSStackedColumn.draw, writing down what it would draw.
static func _stack(out: PackedFloat32Array, x: float, heights: PackedFloat32Array, bands: PackedColorArray, alpha: float) -> Vector2:
	var room := RECT.size.y
	var left := room
	var clipped := false
	for b in heights.size():
		var h := heights[b]
		if h <= 0.0:
			continue
		if h > left:
			h = left
			clipped = true
		if h <= 0.0:
			break
		var c := bands[b % bands.size()]
		_add(out, Rect2(x, RECT.end.y - (room - left) - h, BAR, h), Color(c, c.a * alpha))
		left -= h
	return Vector2(room - left, 1.0 if clipped else 0.0)


static func _channels(kept: Array[Dictionary], key: String, bands: PackedColorArray, alpha: float, cap: Color, lit: bool) -> PackedFloat32Array:
	var out := PackedFloat32Array()
	for i in kept.size():
		var heights := PackedFloat32Array()
		for n: int in kept[i][key]:
			heights.append(float(n) / SECS / FULL * RECT.size.y)
		var x := _x(kept, i)
		var drawn := _stack(out, x, heights, bands, alpha)
		if drawn.y > 0.0:
			_add(out, Rect2(x - 0.5, RECT.position.y, BAR + 1.0, 2.0), cap)
		elif lit and drawn.x > 1.0:
			_add(out, Rect2(x, RECT.end.y - drawn.x, BAR, 1.0), Color(cap, 0.4 * alpha))
	return out


static func _frames(kept: Array[Dictionary], bands: PackedColorArray, grades: PackedColorArray) -> PackedFloat32Array:
	var out := PackedFloat32Array()
	var px := RECT.size.y / 50.0
	for i in kept.size():
		var parts: PackedInt32Array = kept[i]["parts"]
		var ms := float(parts[0]) / 1000.0
		if ms <= 0.0:
			continue
		var x := _x(kept, i)
		var heights := PackedFloat32Array()
		for k in 3:
			heights.append(float(parts[k + 1]) / 1000.0 * px)
		var base := RECT.end.y - _stack(out, x, heights, bands, 0.85).x
		var wait_h := minf(ms * px, RECT.size.y) - (RECT.end.y - base)
		if wait_h > 0.0:
			_add(out, Rect2(x, base - wait_h, BAR, wait_h), Color(grades[0 if ms <= 17.5 else (1 if ms <= 34.0 else 2)], 0.45))
		if ms > 50.0:
			_add(out, Rect2(x - 0.5, RECT.position.y, BAR + 1.0, 2.0), grades[2])
	return out


static func _figures(kept: Array[Dictionary], window: int) -> PackedFloat64Array:
	var out := PackedFloat64Array([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0])
	var rates: Array[PackedFloat32Array] = [PackedFloat32Array(), PackedFloat32Array()]
	for i in kept.size():
		var packets: Vector2i = kept[i]["packets"]
		for way in 2:
			var bytes := 0
			for n: int in kept[i]["in" if way == 0 else "out"]:
				bytes += n
			rates[way].append(float(bytes) / SECS)
			if i >= kept.size() - window:
				out[way] += float(bytes)
				out[2 + way] += float(packets[way])
		out[6] = maxf(out[6], float(kept[i]["rtt"]))
	for way in 2:
		rates[way].sort()
		out[4 + way] = rates[way][int(float(rates[way].size() - 1) * 0.9)]
	return out
