extends Node

## The net_bits module's suite: GameSpice Net's [GSNetWriter] with its native pack ([code]GSSimNetBits[/code]) and with
## the script loop, over seeded mixes of every write (bits 1..64, varints, floats, angles, directions, quaternions, bytes,
## aligned bytes, bit runs, shifted runs, align, reads mid-way), then a microbench of an input-batch-sized write.
## Every byte and every length must be equal. With no library it checks the fallback and says the native half was skipped;
## with [code]GS_SIM_REQUIRE_NATIVE=1[/code] (CI) a missing library fails instead.

const SEEDS := 400
const BENCH_ROUNDS := 4000
## About a client's five-copy input batch (gs-net write_batch of Fatal Contact's commands).
const BENCH_FIELDS := 116

var _passed := 0
var _failed := 0


func _ready() -> void:
	GSLog.set_level(GSLog.Level.ERROR)
	_run.call_deferred()


func _run() -> void:
	print("gs-sim net writer self-test")
	var native := GSSim.has(&"net_bits")
	print("  native net_bits module: %s" % ("loaded" if native else "absent (script loop only)"))
	if OS.get_environment("GS_SIM_REQUIRE_NATIVE") == "1":
		_check(native, "the library is loaded (GS_SIM_REQUIRE_NATIVE=1)")
	_test_fallback()
	if native:
		_test_parity()
		_bench()
	GSNetWriter.native_pack = true
	print("")
	print("%d passed, %d failed" % [_passed, _failed])
	get_tree().quit(1 if _failed > 0 else 0)


func _check(ok: bool, what: String, detail: String = "") -> void:
	if ok:
		_passed += 1
		print("  ok    %s" % what)
	else:
		_failed += 1
		print("  FAIL  %s%s" % [what, "" if detail == "" else " (%s)" % detail])


func _writer(native: bool) -> GSNetWriter:
	GSNetWriter.native_pack = native
	return GSNetWriter.new()


func _test_fallback() -> void:
	print("fallback")
	var w := _writer(false)
	_check(not w._deferred, "native_pack false keeps the script loop")
	w.write_bits(0x2A5, 10)
	w.write_bool(true)
	_check(w.to_bytes() == PackedByteArray([0xA5, 0x06]) and w.bit_length() == 11, "script loop bytes", str(w.to_bytes()))


## One seeded mix written to [param w]; the same [param seed_i] writes the same calls. Records the
## lengths read mid-way into [param lengths].
func _mix(w: GSNetWriter, seed_i: int, lengths: PackedInt64Array) -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 7700 + seed_i
	var other := GSNetWriter.new()
	other.write_bits(rng.randi(), 13)
	other.write_varint(rng.randi_range(0, 100000))
	var other_bytes := other.to_bytes()
	var other_bits := other.bit_length()
	for i in rng.randi_range(1, 120):
		match rng.randi_range(0, 13):
			0, 1, 2, 3:
				var bits := rng.randi_range(1, 64)
				w.write_bits((rng.randi() << 32) | rng.randi(), bits)
			4:
				w.write_varint(rng.randi_range(0, 1 << 30) >> rng.randi_range(0, 30))
			5:
				w.write_svarint(rng.randi_range(-(1 << 20), 1 << 20))
			6:
				w.write_float_range(rng.randf_range(-20.0, 20.0), -16.0, 16.0, rng.randi_range(1, 24))
			7:
				w.write_angle(rng.randf_range(-720.0, 720.0), rng.randi_range(4, 16))
			8:
				w.write_direction(Vector3(rng.randfn(), rng.randfn(), rng.randfn()), rng.randi_range(6, 14))
				w.write_quaternion(Quaternion(Vector3(rng.randfn(), rng.randfn(), rng.randfn()).normalized(), rng.randf_range(-PI, PI)))
			9:
				var data := PackedByteArray()
				for k in rng.randi_range(0, 9):
					data.append(rng.randi_range(0, 255))
				if rng.randi_range(0, 1) == 0:
					w.write_bytes(data)
				else:
					w.write_aligned_bytes(data)
			10:
				w.write_string("gs %d" % rng.randi(), rng.randi_range(1, 12))
			11:
				# A run from the source's bit 0 needs this writer at a byte boundary too.
				w.align()
				w.write_bit_run(other_bytes, 0, other_bits)
			12:
				w.write_shifted_run(other_bytes, other_bits)
			13:
				w.align()
				lengths.append(w.byte_length())
		if rng.randi_range(0, 15) == 0:
			lengths.append(w.bit_length())
			lengths.append(w.to_bytes().size())


func _test_parity() -> void:
	print("parity")
	var bad := 0
	var first := ""
	for seed_i in SEEDS:
		var a_len := PackedInt64Array()
		var b_len := PackedInt64Array()
		var a := _writer(false)
		_mix(a, seed_i, a_len)
		var b := _writer(true)
		if not b._deferred:
			_check(false, "native_pack true queues the writes")
			return
		_mix(b, seed_i, b_len)
		var same := a.to_bytes() == b.to_bytes() and a.bit_length() == b.bit_length() and a_len == b_len \
			and a.overflowed == b.overflowed
		if not same:
			bad += 1
			if first.is_empty():
				first = "seed %d: %d/%d bits" % [seed_i, a.bit_length(), b.bit_length()]
	_check(bad == 0, "%d seeded write mixes: the same bytes, lengths and reads" % SEEDS, first)
	# A reset writer starts clean either way, and a reader reads back the same values.
	var r := _writer(true)
	r.write_bits(0x7F, 7)
	r.reset()
	r.write_varint(300)
	r.write_bits(5, 3)
	var reader := r.to_reader()
	_check(reader.read_varint() == 300 and reader.read_bits(3) == 5, "reset, then read back through to_reader")
	var range_w := _writer(true)
	range_w.write_bits(1, 0)
	_check(range_w.bit_length() == 0 and range_w.to_bytes().is_empty(), "a width out of 1..64 writes nothing")


func _fields(w: GSNetWriter) -> void:
	for i in BENCH_FIELDS:
		w.write_bits(i * 37, 1 + (i % 12))


func _bench() -> void:
	print("bench (%d writes per writer, %d writers)" % [BENCH_FIELDS, BENCH_ROUNDS])
	var us := PackedFloat64Array()
	for native in [false, true, false, true]:
		var t0 := Time.get_ticks_usec()
		for r in BENCH_ROUNDS:
			var w := _writer(native)
			_fields(w)
			w.to_bytes()
		us.append(float(Time.get_ticks_usec() - t0) / float(BENCH_ROUNDS))
	var script_us := minf(us[0], us[2])
	var native_us := minf(us[1], us[3])
	print("  script %.2f us, native %.2f us per writer (%.2fx)" % [script_us, native_us, script_us / maxf(native_us, 0.001)])
	_check(true, "bench ran")
