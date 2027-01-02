//! `GSSimKillViewTrack`: one entity's ring of kill-cam view samples, each row built natively.
//!
//! What `GSKillViewRing` holds per entity (gs-replay): time apart,
//! a row is `[0, origin xyz, rotation xyzw, fov, cursor xy, aux 0..AUX]` in `f32`, the rotation
//! `basis.orthonormalized().get_rotation_quaternion()` in the engine's order and rounding
//! (`gs_sim_math::rotation_quaternion`), aux zero-padded or cut to `AUX`, the oldest row
//! overwritten when full. `GSSimKillViewEyes` records a whole tick's eyes in one call.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_math::{Vec3, orthonormalized, rotation_quaternion};

/// Floats per row, as `GSKillViewRing.STRIDE`.
const STRIDE: usize = 23;
/// Game-defined floats per row, as `GSKillViewRing.AUX`.
pub(crate) const AUX: usize = 12;
/// Floats before the aux ones.
const HEAD: usize = STRIDE - AUX;

/// One entity's samples; [method setup] sizes it before the first [method record].
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillViewTrack {
    pub(crate) ring: Ring,
}

#[godot_api]
impl GSSimKillViewTrack {
    /// Holds the newest [param cap] samples (at least one); clears any held.
    #[func]
    fn setup(&mut self, cap: i32) {
        crate::calls::hit("GSSimKillViewTrack.setup");
        self.ring = Ring::new(usize::try_from(cap).unwrap_or(0).max(1));
    }

    /// Stores one sample as the newest, overwriting the oldest when full.
    #[func]
    fn record(
        &mut self,
        time: f64,
        xform: Transform3D,
        fov: f64,
        cursor: Vector2,
        aux: PackedFloat32Array,
    ) {
        crate::calls::hit("GSSimKillViewTrack.record");
        let b = xform.basis.rows;
        let v = |v: Vector3| Vec3::new(v.x, v.y, v.z);
        let o = xform.origin;
        let head = row_head(
            [v(b[0]), v(b[1]), v(b[2])],
            [o.x, o.y, o.z],
            fov,
            [cursor.x, cursor.y],
        );
        self.ring.push(time, &head, aux.as_slice());
    }

    /// How many samples are held.
    #[func]
    fn samples(&self) -> i32 {
        crate::calls::hit("GSSimKillViewTrack.samples");
        self.ring.count as i32
    }

    /// The newest sample's time; only meaningful with samples held.
    #[func]
    fn newest(&self) -> f64 {
        crate::calls::hit("GSSimKillViewTrack.newest");
        self.ring.time_at(self.ring.count.saturating_sub(1))
    }

    /// Sample [param i]'s time, oldest first.
    #[func]
    fn time_at(&self, i: i32) -> f64 {
        crate::calls::hit("GSSimKillViewTrack.time_at");
        self.ring.time_at(usize::try_from(i).unwrap_or(0))
    }

    /// Sample [param i]'s row of `STRIDE` floats, oldest first.
    #[func]
    fn row_at(&self, i: i32) -> PackedFloat32Array {
        crate::calls::hit("GSSimKillViewTrack.row_at");
        PackedFloat32Array::from(self.ring.row_at(usize::try_from(i).unwrap_or(0)))
    }

    /// The rows a clip of [param from] to [param to] needs, end to end: the last one before [param from]
    /// first, so its first instant can be drawn. Each row's time slot is its time after [param kill_time].
    #[func]
    pub(crate) fn clip(&self, from: f64, to: f64, kill_time: f64) -> PackedFloat32Array {
        crate::calls::hit("GSSimKillViewTrack.clip");
        PackedFloat32Array::from(self.ring.clip(from, to, kill_time))
    }
}

crate::names::names!(Keys {
    rules,
    record_hz,
    include_cursor,
    max_entities,
    tracks = "_tracks",
    newest = "_newest",
    enabled,
    eyes_fn,
    now = "_now",
    recording = "_recording",
    ring,
    default_fov,
    history_seconds,
    pending = "_pending",
    held = "_held",
    hold_fn,
    lead_seconds,
    post_seconds,
    seconds,
    slowmo_margin,
    tick_rate,
});

static RING: crate::stock::Stock =
    crate::stock::Stock::new("gs_killview_ring.gd", &["collect", "clip_for"]);
static SERVER: crate::stock::Stock = crate::stock::Stock::new("gs_killview_server.gd", &["_hold"]);
/// `GSKillViewRing.VERSION`.
const VERSION: i64 = 3;
const CHANNEL: &str = "replay.killview";

/// Every eye of a tick into its ring's track, in one call: gs-replay's `GSKillViewServer.record`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillViewEyes {
    n: Keys,
}

#[godot_api]
impl GSSimKillViewEyes {
    /// One tick of [param server] (a `GSKillViewServer`): its `eyes_fn` asked for every eye at [param time], each
    /// recorded into its ring. The number recorded.
    #[func]
    pub(crate) fn tick(&self, mut server: Gd<RefCounted>, time: f64) -> i32 {
        crate::calls::hit("GSSimKillViewEyes.tick");
        let k = &self.n;
        let Some(rules) = crate::names::held::<Object>(&server, &k.rules) else {
            return 0;
        };
        if !crate::names::read::<bool>(&rules, &k.enabled) {
            return 0;
        }
        let Ok(eyes_fn) = server.get(&k.eyes_fn).try_to::<Callable>() else {
            return 0;
        };
        if !eyes_fn.is_valid() {
            return 0;
        }
        crate::names::write(&mut server, &k.now, time);
        crate::names::write(&mut server, &k.recording, true);
        let eyes = eyes_fn.call(&[]);
        crate::names::write(&mut server, &k.recording, false);
        let (Ok(eyes), Some(ring)) = (
            eyes.try_to::<AnyArray>(),
            crate::names::held::<RefCounted>(&server, &k.ring),
        ) else {
            return 0;
        };
        let default_fov: f64 = crate::names::read(&server, &k.default_fov);
        // No cap: the rules say how long a new track is.
        self.record(ring, time, eyes, default_fov, 0)
    }

    /// One sample of one entity into [param ring] (`GSKillViewRing.record`): false when off, too soon after the last
    /// one, or the entity table is full.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sample(
        &self,
        ring: Gd<RefCounted>,
        id: Variant,
        time: f64,
        xform: Transform3D,
        fov: f64,
        cursor: Vector2,
        aux: PackedFloat32Array,
    ) -> bool {
        crate::calls::hit("GSSimKillViewEyes.sample");
        let Some(mut held) = self.open(ring) else {
            return false;
        };
        if !held.enabled || !held.due(&id, time) {
            return false;
        }
        let cursor = if held.with_cursor {
            cursor
        } else {
            Vector2::ZERO
        };
        held.keep(&self.n, &id, time, xform, fov, cursor, aux)
    }

    /// Records each of [param eyes] (`{id, transform, fov?, cursor?, aux?}`) whose turn it is at [param time] into
    /// [param ring] (a `GSKillViewRing`). The number recorded.
    #[func]
    pub(crate) fn record(
        &self,
        ring: Gd<RefCounted>,
        time: f64,
        eyes: AnyArray,
        default_fov: f64,
        cap: i32,
    ) -> i32 {
        crate::calls::hit("GSSimKillViewEyes.record");
        let Some(mut held) = self.open(ring) else {
            return 0;
        };
        held.cap = i64::from(cap);
        let mut taken = 0;
        for e in eyes.iter_shared() {
            let eye = crate::any_dict::element(&e);
            let Some(id) = eye.get("id") else {
                continue;
            };
            if !held.due(&id, time) {
                continue;
            }
            let Some(xform) = eye
                .get("transform")
                .and_then(|v| v.try_to::<Transform3D>().ok())
            else {
                continue;
            };
            // Whole numbers are allowed: a script's `"fov": 75`.
            let fov = eye.get("fov").map_or(default_fov, |v| {
                v.try_to::<f64>()
                    .or_else(|_| v.try_to::<i64>().map(|n| n as f64))
                    .unwrap_or(default_fov)
            });
            let cursor = if held.with_cursor {
                eye.get("cursor")
                    .and_then(|v| v.try_to::<Vector2>().ok())
                    .unwrap_or(Vector2::new(0.5, 0.5))
            } else {
                Vector2::ZERO
            };
            let aux = eye
                .get("aux")
                .and_then(|v| v.try_to::<PackedFloat32Array>().ok())
                .unwrap_or_default();
            if held.keep(&self.n, &id, time, xform, fov, cursor, aux) {
                taken += 1;
            }
        }
        taken
    }

    /// `GSKillViewRing.collect`: the clips of [param ring] ready at [param now], `[{victim, killer, clip}]`; one that
    /// cannot be cut is dropped.
    #[func]
    pub(crate) fn collect(&self, mut ring: Gd<RefCounted>, now: f64) -> Array<VarDictionary> {
        crate::calls::hit("GSSimKillViewEyes.collect");
        let k = &self.n;
        let mut out = Array::new();
        let pending: Array<VarDictionary> = crate::names::read(&ring, &k.pending);
        let Some(rules) = crate::names::held::<Object>(&ring, &k.rules) else {
            return out;
        };
        if pending.is_empty() {
            return out;
        }
        let post: f64 = crate::names::read(&rules, &k.post_seconds);
        let own_cut = RING.own(&ring) & 2 != 0;
        let mut keep: Array<VarDictionary> = Array::new();
        for p in pending.iter_shared() {
            let time: f64 = p.at("time").try_to_relaxed().unwrap_or_default();
            if now < time + post {
                keep.push(&p);
                continue;
            }
            let (killer, info) = (p.at("killer"), p.at("info"));
            let cut = if own_cut {
                let res = ring.call("clip_for", &[killer.clone(), time.to_variant(), info]);
                let of = |name: &str| res.call("get", &[name.to_variant()]);
                if of("ok").booleanize() {
                    Ok(of("value"))
                } else {
                    let why = of("error").call("get", &["message".to_variant()]);
                    Err(why.stringify().to_string())
                }
            } else {
                self.cut(&ring, &rules, &killer, time, &info)
                    .map(|clip| clip.to_variant())
                    .map_err(str::to_owned)
            };
            match cut {
                Ok(clip) => {
                    let mut row = VarDictionary::new();
                    row.set("victim", &p.at("victim"));
                    row.set("killer", &killer);
                    row.set("clip", &clip);
                    out.push(&row);
                }
                Err(why) => {
                    let mut fields = VarDictionary::new();
                    fields.set("killer", &killer.stringify());
                    fields.set("why", why.as_str());
                    crate::replay::file::debug(CHANNEL, "kill clip dropped", &fields);
                }
            }
        }
        if keep.len() != pending.len() {
            crate::names::write(&mut ring, &k.pending, keep);
        }
        out
    }

    /// `GSKillViewRing.clip_for`: the clip, or the reason there is none as a `String`.
    #[func]
    fn clip_for(&self, ring: Gd<RefCounted>, killer: Variant, time: f64, info: Variant) -> Variant {
        crate::calls::hit("GSSimKillViewEyes.clip_for");
        let Some(rules) = crate::names::held::<Object>(&ring, &self.n.rules) else {
            return NO_VIEW.to_variant();
        };
        match self.cut(&ring, &rules, &killer, time, &info) {
            Ok(clip) => clip.to_variant(),
            Err(why) => why.to_variant(),
        }
    }

    /// `GSKillViewServer.collect`: the clips ready at [param time], `[{victim, clip, info}]`, each victim's respawn held
    /// to its clip's end.
    #[func]
    pub(crate) fn deliver(
        &self,
        mut server: Gd<RefCounted>,
        time: f64,
        tick: i64,
    ) -> Array<VarDictionary> {
        crate::calls::hit("GSSimKillViewEyes.deliver");
        let k = &self.n;
        let mut out = Array::new();
        let Some(mut ring) = crate::names::held::<RefCounted>(&server, &k.ring) else {
            return out;
        };
        let ready = if RING.own(&ring) & 1 != 0 {
            ring.call("collect", &[time.to_variant()])
                .try_to::<Array<VarDictionary>>()
                .unwrap_or_default()
        } else {
            self.collect(ring, time)
        };
        if ready.is_empty() {
            return out;
        }
        let Some(rules) = crate::names::held::<Object>(&server, &k.rules) else {
            return out;
        };
        let most: f64 = crate::names::read(&rules, &k.seconds);
        let margin: f64 = crate::names::read(&server, &k.slowmo_margin);
        let rate = crate::names::read::<i64>(&server, &k.tick_rate) as f64;
        let own_hold = SERVER.own(&server) & 1 != 0;
        for c in ready.iter_shared() {
            let clip = crate::any_dict::element(&c.at("clip"));
            let flat: PackedFloat32Array = clip
                .get("f")
                .and_then(|v| v.try_to().ok())
                .unwrap_or_default();
            let rows = flat.as_slice();
            if rows.len() < STRIDE {
                continue;
            }
            let span = f64::from(rows[rows.len() - STRIDE]) - f64::from(rows[0]);
            let hold = most.min(span + margin);
            let until = tick + (hold * rate).ceil() as i64;
            let victim = c.at("victim");
            if own_hold {
                server.call("_hold", &[victim.clone(), until.to_variant()]);
            } else {
                let hold_fn: Option<Callable> = server.get(&k.hold_fn).try_to().ok();
                if let Some(hold_fn) = hold_fn.filter(Callable::is_valid) {
                    let target = hold_fn
                        .call(&[victim.clone(), until.to_variant()])
                        .try_to_relaxed::<i64>()
                        .unwrap_or_default();
                    if target >= 0 {
                        let mut held: VarDictionary = crate::names::read(&server, &k.held);
                        held.set(&victim, target);
                    }
                }
            }
            let mut fields = VarDictionary::new();
            fields.set("victim", &victim);
            fields.set("hold", hold);
            crate::replay::file::debug(CHANNEL, "a kill view clip is ready", &fields);
            let info = clip
                .get("info")
                .unwrap_or_else(|| VarDictionary::new().to_variant());
            let mut row = VarDictionary::new();
            row.set("victim", &victim);
            row.set("clip", &clip);
            row.set("info", &info);
            out.push(&row);
        }
        out
    }
}

const NO_VIEW: &str = "No recorded view for the killer.";

impl GSSimKillViewEyes {
    /// The wire form of a killer's view around a kill, or why there is none.
    fn cut(
        &self,
        ring: &Gd<RefCounted>,
        rules: &Gd<Object>,
        killer: &Variant,
        time: f64,
        info: &Variant,
    ) -> Result<VarDictionary, &'static str> {
        let k = &self.n;
        let tracks: VarDictionary = crate::names::read(ring, &k.tracks);
        let track = tracks
            .get(killer)
            .and_then(|v| v.try_to::<Gd<GSSimKillViewTrack>>().ok())
            .filter(|track| track.bind().ring.count > 0)
            .ok_or(NO_VIEW)?;
        let from = time - crate::names::read::<f64>(rules, &k.lead_seconds);
        let to = time + crate::names::read::<f64>(rules, &k.post_seconds);
        let flat = track.bind().clip(from, to, time);
        if flat.is_empty() {
            return Err("The killer's view does not cover the kill.");
        }
        let mut clip = VarDictionary::new();
        clip.set("v", VERSION);
        clip.set("killer", killer);
        clip.set(
            "cursor",
            crate::names::read::<bool>(rules, &k.include_cursor),
        );
        clip.set("f", &flat);
        clip.set("info", info);
        Ok(clip)
    }

    fn open(&self, ring: Gd<RefCounted>) -> Option<Held> {
        let k = &self.n;
        let rules = crate::names::held::<Object>(&ring, &k.rules)?;
        Some(Held {
            enabled: crate::names::read(&rules, &k.enabled),
            hz: crate::names::read(&rules, &k.record_hz),
            with_cursor: crate::names::read(&rules, &k.include_cursor),
            most: crate::names::read(&ring, &k.max_entities),
            tracks: crate::names::read(&ring, &k.tracks),
            newest: crate::names::read(&ring, &k.newest),
            cap: 0,
            rules,
        })
    }
}

/// A `GSKillViewRing` opened for one call; its dictionaries are shared with the script.
struct Held {
    rules: Gd<Object>,
    enabled: bool,
    hz: f64,
    with_cursor: bool,
    most: i64,
    /// A new track's length; 0 asks the rules.
    cap: i64,
    tracks: VarDictionary,
    newest: VarDictionary,
}

impl Held {
    fn due(&self, id: &Variant, time: f64) -> bool {
        let last = self
            .newest
            .get(id)
            .and_then(|v| v.try_to_relaxed::<f64>().ok());
        !last.is_some_and(|t| time - t < 1.0 / self.hz - 0.0001)
    }

    /// Stores a sample; an entity's first makes its track, the rules' whole history long.
    #[allow(clippy::too_many_arguments)]
    fn keep(
        &mut self,
        k: &Keys,
        id: &Variant,
        time: f64,
        xform: Transform3D,
        fov: f64,
        cursor: Vector2,
        aux: PackedFloat32Array,
    ) -> bool {
        let held = self
            .tracks
            .get(id)
            .and_then(|v| v.try_to::<Gd<GSSimKillViewTrack>>().ok());
        let mut track = match held {
            Some(track) => track,
            None => {
                if self.tracks.len() as i64 >= self.most {
                    return false;
                }
                let cap = if self.cap > 0 {
                    self.cap
                } else {
                    // The rules' whole history at their rate.
                    static RULES: crate::stock::Stock =
                        crate::stock::Stock::new("gs_killview_rules.gd", &["history_seconds"]);
                    let seconds: f64 = if RULES.extends(&self.rules) && RULES.own(&self.rules) == 0
                    {
                        self.rules.get("lead_seconds").to::<f64>()
                            + self.rules.get("post_seconds").to::<f64>()
                            + 1.0
                    } else {
                        self.rules
                            .call(&k.history_seconds, &[])
                            .try_to()
                            .unwrap_or_default()
                    };
                    (seconds * self.hz).ceil() as i64 + 2
                };
                let mut made = GSSimKillViewTrack::new_gd();
                made.bind_mut()
                    .setup(i32::try_from(cap.max(4)).unwrap_or(i32::MAX));
                self.tracks.set(id, &made.to_variant());
                made
            }
        };
        track.bind_mut().record(time, xform, fov, cursor, aux);
        self.newest.set(id, &time.to_variant());
        true
    }
}

/// A row's first `HEAD` floats: the time slot (0), origin, rotation, fov rounded to `f32`, cursor.
pub(crate) fn row_head(
    basis: [Vec3; 3],
    origin: [f32; 3],
    fov: f64,
    cursor: [f32; 2],
) -> [f32; HEAD] {
    let q = rotation_quaternion(&orthonormalized(&basis));
    [
        0.0, origin[0], origin[1], origin[2], q[0], q[1], q[2], q[3], fov as f32, cursor[0],
        cursor[1],
    ]
}

/// Fixed-size ring of rows, oldest overwritten.
#[derive(Default)]
pub(crate) struct Ring {
    cap: usize,
    count: usize,
    start: usize,
    times: Vec<f64>,
    data: Vec<f32>,
}

impl Ring {
    fn new(cap: usize) -> Self {
        Self {
            cap,
            count: 0,
            start: 0,
            times: vec![0.0; cap],
            data: vec![0.0; cap * STRIDE],
        }
    }

    pub(crate) fn push(&mut self, time: f64, head: &[f32; HEAD], aux: &[f32]) {
        if self.cap == 0 {
            *self = Self::new(1);
        }
        let slot = if self.count == self.cap {
            let s = self.start;
            self.start = (self.start + 1) % self.cap;
            s
        } else {
            self.count += 1;
            (self.start + self.count - 1) % self.cap
        };
        self.times[slot] = time;
        let row = &mut self.data[slot * STRIDE..(slot + 1) * STRIDE];
        row[..HEAD].copy_from_slice(head);
        for (k, out) in row[HEAD..].iter_mut().enumerate() {
            *out = aux.get(k).copied().unwrap_or(0.0);
        }
    }

    fn slot(&self, i: usize) -> usize {
        (self.start + i) % self.cap.max(1)
    }

    fn time_at(&self, i: usize) -> f64 {
        self.times.get(self.slot(i)).copied().unwrap_or(0.0)
    }

    fn row_at(&self, i: usize) -> &[f32] {
        let s = self.slot(i) * STRIDE;
        self.data.get(s..s + STRIDE).unwrap_or(&[])
    }

    fn clip(&self, from: f64, to: f64, kill_time: f64) -> Vec<f32> {
        let first = (0..self.count)
            .find(|&i| self.time_at(i) >= from)
            .unwrap_or(self.count);
        let mut out = Vec::new();
        for i in first.saturating_sub(1)..self.count {
            let t = self.time_at(i);
            if i >= first && t > to {
                break;
            }
            let at = out.len();
            out.extend_from_slice(self.row_at(i));
            if let Some(slot) = out.get_mut(at) {
                *slot = (t - kill_time) as f32;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_starts_with_the_row_before_it_and_counts_from_the_kill() {
        let mut r = Ring::new(8);
        for t in 0..6 {
            r.push(f64::from(t), &[0.0; HEAD], &[]);
        }
        let times = |c: Vec<f32>| c.chunks(STRIDE).map(|w| w[0]).collect::<Vec<_>>();
        assert_eq!(times(r.clip(1.5, 3.0, 3.0)), [-2.0, -1.0, 0.0]);
        assert_eq!(times(r.clip(9.0, 10.0, 9.0)), [-4.0]);
        assert_eq!(times(r.clip(-2.0, -1.0, 0.0)), []);
    }

    #[test]
    fn the_ring_keeps_the_newest_rows_in_order_and_pads_aux() {
        let mut r = Ring::new(3);
        let head = |t: f32| {
            let mut h = [0.0; HEAD];
            h[1] = t;
            h
        };
        for t in 0..5 {
            r.push(f64::from(t), &head(t as f32), &[t as f32; 14]);
        }
        assert_eq!(r.count, 3);
        assert_eq!((r.time_at(0), r.time_at(2)), (2.0, 4.0));
        assert_eq!(r.row_at(0)[1], 2.0);
        assert_eq!(r.row_at(2)[STRIDE - 1], 4.0);
        let mut p = Ring::new(2);
        p.push(1.0, &head(1.0), &[7.0]);
        assert_eq!(&p.row_at(0)[HEAD..HEAD + 2], &[7.0, 0.0]);
        assert_eq!(p.row_at(0).len(), STRIDE);
    }

    #[test]
    fn the_head_rounds_fov_once() {
        let id = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        let h = row_head(id, [1.0, 2.0, 3.0], 0.1, [0.5, 0.25]);
        assert_eq!(
            h,
            [0.0, 1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0, 0.1f32, 0.5, 0.25]
        );
    }
}
