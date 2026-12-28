//! `GSSimAnimBlend`: `GSAnimationBlend`'s blend spaces and layers over clip weights.

use godot::builtin::{AnyArray, AnyDictionary, vdict};
use godot::prelude::*;

fn number(v: &Variant) -> f64 {
    v.try_to_relaxed().unwrap_or_default()
}

/// The `[x, clip]` at [param i].
fn point(points: &AnyArray, i: usize) -> Option<(f64, StringName)> {
    let row = points.get(i)?.try_to::<AnyArray>().ok()?;
    Some((
        number(&row.get(0)?),
        StringName::from(&row.get(1)?.stringify()),
    ))
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAnimBlend {}

#[godot_api]
impl GSSimAnimBlend {
    /// Clip to weight at [param value] on `[[x, clip], ...]` sorted by x, clamped at the ends.
    #[func]
    fn line(points: AnyArray, value: f64) -> VarDictionary {
        crate::calls::hit("GSSimAnimBlend.line");
        let Some(mut a) = point(&points, 0) else {
            return VarDictionary::new();
        };
        if value <= a.0 {
            return vdict! { &a.1 => 1.0 };
        }
        for i in 1..points.len() {
            let Some(b) = point(&points, i) else {
                break;
            };
            // On a point in the middle the weight is that point's; on the last one it is clamped.
            if value < b.0 || (value == b.0 && i + 1 < points.len()) {
                let t = (value - a.0) / (b.0 - a.0);
                if a.1 == b.1 {
                    return vdict! { &a.1 => 1.0 };
                }
                return vdict! { &a.1 => 1.0 - t, &b.1 => t };
            }
            a = b;
        }
        vdict! { &a.1 => 1.0 }
    }

    /// [param upper] laid over [param base] by [param weight]; clips left without weight are dropped.
    #[func]
    fn layer(base: AnyDictionary, upper: AnyDictionary, weight: f64) -> VarDictionary {
        crate::calls::hit("GSSimAnimBlend.layer");
        let w = weight.clamp(0.0, 1.0);
        let mut sum: Vec<(Variant, f64)> = Vec::with_capacity(base.len() + upper.len());
        for (clip, v) in base.iter_shared() {
            sum.push((clip, number(&v) * (1.0 - w)));
        }
        for (clip, v) in upper.iter_shared() {
            let add = number(&v) * w;
            match sum.iter_mut().find(|(c, _)| *c == clip) {
                Some((_, have)) => *have += add,
                None => sum.push((clip, add)),
            }
        }
        let mut out = VarDictionary::new();
        for (clip, v) in sum.iter().filter(|(_, v)| *v > 0.0) {
            out.set(clip, *v);
        }
        out
    }

    /// [param current] moved toward [param target] at [param speed] a second, never past it.
    #[func]
    fn approach(current: f64, target: f64, speed: f64, delta: f64) -> f64 {
        crate::calls::hit("GSSimAnimBlend.approach");
        let step = speed * delta;
        let gap = target - current;
        if gap.abs() <= step {
            target
        } else {
            current + gap.signum() * step
        }
    }
}
