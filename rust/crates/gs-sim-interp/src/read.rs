//! The reads that do not draw: `value_at` and `value_between` (and `_jumps_after`), the
//! script's lag-compensation and bump queries, transcribed operation for operation. They count
//! nothing and never extrapolate. A blend here is the script's global `lerp` on two floats or two
//! vectors of one kind; any other pair, quaternions included, switches at the midpoint.

use super::{Interp, Other, Shared, Value, Values, find, len2, len3, lerp_degrees, lerp32};

/// `lerp(a, b, alpha)` for a matching float or vector pair, else `a if alpha < 0.5 else b`.
fn pick<O: Other>(a: &Value<O>, b: &Value<O>, alpha: f64) -> Value<O> {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => Value::Float(x + (y - x) * alpha),
        (Value::Vec3(x), Value::Vec3(y)) => {
            let w = alpha as f32;
            Value::Vec3([
                lerp32(x[0], y[0], w),
                lerp32(x[1], y[1], w),
                lerp32(x[2], y[2], w),
            ])
        }
        (Value::Vec2(x), Value::Vec2(y)) => {
            let w = alpha as f32;
            Value::Vec2([lerp32(x[0], y[0], w), lerp32(x[1], y[1], w)])
        }
        _ if alpha < 0.5 => a.clone(),
        _ => b.clone(),
    }
}

fn get<O: Clone>(sample: &Shared<O>, key: u32) -> Option<Value<O>> {
    find(&sample.borrow().values, key).cloned()
}

/// The script's `if a == null or b == null: return b if b != null else a`, then the blend.
fn between<O: Other>(
    a: Option<Value<O>>,
    b: Option<Value<O>>,
    alpha: f64,
    angle: bool,
) -> Option<Value<O>> {
    match (a, b) {
        (Some(Value::Float(a)), Some(Value::Float(b))) if angle => {
            Some(Value::Float(lerp_degrees(a, b, alpha)))
        }
        (Some(a), Some(b)) => Some(pick(&a, &b, alpha)),
        (a, None) => a,
        (None, b) => b,
    }
}

/// `_jumps_after`: whether `key` moves further than `cut` between two neighbouring samples from
/// index `from` on, to index `to` inclusive when given.
fn jumps_after<O: Clone>(
    samples: &[&Shared<O>],
    from: usize,
    key: u32,
    cut: f64,
    to: Option<usize>,
) -> bool {
    let end = match to {
        None => samples.len(),
        Some(t) => (t + 1).min(samples.len()),
    };
    let mut before: Option<Value<O>> = None;
    for s in samples.iter().take(end).skip(from) {
        let Some(now) = get(s, key) else {
            continue;
        };
        let far = match (&now, &before) {
            (Value::Vec3(n), Some(Value::Vec3(b))) => {
                (len3([n[0] - b[0], n[1] - b[1], n[2] - b[2]]) as f64) > cut
            }
            (Value::Vec2(n), Some(Value::Vec2(b))) => {
                (len2([n[0] - b[0], n[1] - b[1]]) as f64) > cut
            }
            _ => false,
        };
        if far {
            return true;
        }
        before = Some(now);
    }
    false
}

/// The samples `may_stand_near` looks at, newest first: more than arrive between two drawn frames.
const NEAR_SAMPLES: usize = 8;

/// Whether `value` is a position within `reach_sq` of `at`; a value that is not one says yes.
fn within<O>(value: Option<&Value<O>>, at: [f32; 3], reach_sq: f32) -> bool {
    match value {
        Some(Value::Vec3(v)) => {
            let d = [v[0] - at[0], v[1] - at[1], v[2] - at[2]];
            d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= reach_sq
        }
        _ => true,
    }
}

impl<O: Other, P> Interp<O, P> {
    /// Whether an entity whose position is its last draw (`drawn`) or one of its newest samples can
    /// be within `reach_sq` of `at`. An unknown entity, or one with no kept draw, says yes.
    pub fn may_stand_near(
        &self,
        net_id: i64,
        key: u32,
        drawn: impl Fn(&P) -> Option<&Values<O>>,
        at: [f32; 3],
        reach_sq: f32,
    ) -> bool {
        let Some(track) = self.tracks.get(&net_id) else {
            return true;
        };
        let Some(last) = drawn(&track.plan) else {
            return true;
        };
        within(find(last, key), at, reach_sq)
            || track
                .samples
                .iter()
                .rev()
                .take(NEAR_SAMPLES)
                .any(|s| within(find(&s.borrow().values, key), at, reach_sq))
    }

    /// `value_at(net_id, property, render_tick, cut)`: `None` where the script returns null.
    pub fn value_at(&self, net_id: i64, key: u32, render: f64, cut: f64) -> Option<Value<O>> {
        let track = self.tracks.get(&net_id)?;
        let samples: Vec<&Shared<O>> = track.samples.iter().collect();
        let last = samples.len().checked_sub(1)?;
        let tick = |i: usize| samples[i].borrow().tick;
        if render >= tick(last) as f64 {
            return get(samples[last], key);
        }
        if render < tick(0) as f64 {
            return None;
        }
        for i in 0..last {
            let newer = tick(i + 1) as f64;
            if render > newer {
                continue;
            }
            if cut > 0.0 && jumps_after(&samples, i, key, cut, None) {
                return None;
            }
            let older = tick(i) as f64;
            let alpha = if newer <= older {
                0.0
            } else {
                (render - older) / (newer - older)
            };
            let angle = track.angles().contains(&key);
            return between(get(samples[i], key), get(samples[i + 1], key), alpha, angle);
        }
        get(samples[last], key)
    }

    /// `value_between(net_id, property, older_tick, newer_tick, render_tick, cut)`.
    pub fn value_between(
        &self,
        net_id: i64,
        key: u32,
        older_tick: i64,
        newer_tick: i64,
        render: f64,
        cut: f64,
    ) -> Option<Value<O>> {
        let track = self.tracks.get(&net_id)?;
        let samples: Vec<&Shared<O>> = track.samples.iter().collect();
        let mut i = None;
        let mut j = None;
        for (k, s) in samples.iter().enumerate() {
            let t = s.borrow().tick;
            if t == older_tick {
                i = Some(k);
            }
            if t == newer_tick {
                j = Some(k);
            }
        }
        let (i, j) = (i?, j?);
        if cut > 0.0 && jumps_after(&samples, i, key, cut, Some(j)) {
            return None;
        }
        let alpha = if newer_tick <= older_tick {
            0.0
        } else {
            ((render - older_tick as f64) / (newer_tick - older_tick) as f64).clamp(0.0, 1.0)
        };
        let angle = track.angles().contains(&key);
        between(get(samples[i], key), get(samples[j], key), alpha, angle)
    }
}

/// One firing command's question to [`Interp::view_target`], the same for every target.
#[derive(Clone, Copy, Debug)]
pub struct Shot {
    pub eye: [f32; 3],
    pub aim: [f32; 3],
    /// Cosine of the cone a target must stand in; -1.5 or less names every one.
    pub cone: f64,
    /// The tick the shot's view is drawn at.
    pub render: f64,
    /// Samples past this tick were not on screen yet.
    pub newest: i64,
    /// Whether the drawn frame is recent enough to measure an ease from.
    pub fresh: bool,
    /// The snapshot pair the command already names for everyone, (-1, -1) for none.
    pub room: (i64, i64),
    /// Ticks past a pair's newer sample that still clamp to it.
    pub slack: f64,
    /// Ticks the line runs on past the newer sample before it holds there.
    pub max_ticks: f64,
    /// Ease units in a metre.
    pub per_m: f64,
}

impl Shot {
    /// `aim.dot((body + Vector3.UP - eye).normalized()) >= cone`; a body at the eye is in.
    fn sees(&self, body: [f32; 3]) -> bool {
        if self.cone <= -1.5 {
            return true;
        }
        let to = [
            body[0] - self.eye[0],
            body[1] + 1.0 - self.eye[1],
            body[2] - self.eye[2],
        ];
        let sq = to[0] * to[0] + to[1] * to[1] + to[2] * to[2];
        if sq as f64 <= 0.01 {
            return true;
        }
        let l = sq.sqrt();
        let n = [to[0] / l, to[1] / l, to[2] / l];
        let dot = self.aim[0] * n[0] + self.aim[1] * n[1] + self.aim[2] * n[2];
        dot as f64 >= self.cone
    }

    /// The indices of the two samples drawn between at `render`: the newest two past the newest.
    fn pair(&self, ticks: &[i64]) -> Option<(usize, usize)> {
        let n = ticks.iter().rposition(|t| *t <= self.newest)? + 1;
        if n < 2 || self.render <= ticks[0] as f64 {
            return None;
        }
        if self.render >= ticks[n - 1] as f64 {
            return Some((n - 2, n - 1));
        }
        (0..n - 1)
            .rev()
            .find(|i| self.render > ticks[*i] as f64)
            .map(|i| (i, i + 1))
    }

    /// How far `drawn` sits off the line from `a` to `b` at `render`, in `per_m` units, rounded.
    fn ease(&self, drawn: [f32; 3], a: [f32; 3], b: [f32; 3], older: f64, newer: f64) -> [i32; 3] {
        let at = if self.render <= newer + self.slack {
            self.render.clamp(older, newer)
        } else if self.render - newer > self.max_ticks {
            newer
        } else {
            self.render
        };
        let t = ((at - older) / (newer - older)) as f32;
        let m = self.per_m as f32;
        std::array::from_fn(|i| ((drawn[i] - lerp32(a[i], b[i], t)) * m).round() as i32)
    }
}

/// A target a firing command names: its own sample pair, and the ease it was drawn off it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub older: i64,
    pub newer: i64,
    pub ease: [i32; 3],
}

impl<O: Other, P> Interp<O, P> {
    /// What a firing command says of `net_id`, whose body stands at `body`: `None` out of the cone,
    /// without a pair, or when the room's pair already says it. `drawn` is where the last frame
    /// put it; one that frame did not draw stands at `feet`, asked only then.
    pub fn view_target(
        &self,
        net_id: i64,
        key: Option<u32>,
        drawn: impl Fn(&P) -> Option<&Values<O>>,
        body: [f32; 3],
        feet: impl FnOnce() -> [f32; 3],
        shot: &Shot,
    ) -> Option<Target> {
        if !shot.sees(body) {
            return None;
        }
        let track = self.tracks.get(&net_id)?;
        let samples: Vec<&Shared<O>> = track.samples.iter().collect();
        let ticks: Vec<i64> = samples.iter().map(|s| s.borrow().tick).collect();
        let (i, j) = shot.pair(&ticks)?;
        let (older, newer) = (ticks[i], ticks[j]);
        let mut ease = [0; 3];
        if let (true, Some(key)) = (shot.fresh, key)
            && let (Some(Value::Vec3(a)), Some(Value::Vec3(b))) =
                (get(samples[i], key), get(samples[j], key))
        {
            let at = match drawn(&track.plan).and_then(|last| find(last, key)) {
                Some(Value::Vec3(v)) => *v,
                _ => feet(),
            };
            ease = shot.ease(at, a, b, older as f64, newer as f64);
        }
        let own = (older, newer) != shot.room || shot.render >= newer as f64 || ease != [0; 3];
        own.then_some(Target { older, newer, ease })
    }
}
