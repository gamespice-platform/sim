//! Counter-based game randomness. Keep the stream's public state on its script
//! so saves and native batched consumers share the same key, counter and spare.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{GAMMA, child, mix, unit_at};
use godot::builtin::AnyArray;
use godot::prelude::*;
type Obj = Gd<Object>;

fn key(stream: &Obj) -> u64 {
    stream.get("_key").to::<i64>() as u64
}
fn advance(stream: &mut Obj) -> i64 {
    let i = stream.get("_counter").to::<i64>();
    stream.set("_counter", &i.wrapping_add(1).to_variant());
    i
}
fn value(key: u64, i: i64) -> i64 {
    mix(key ^ mix((i as u64).wrapping_add(GAMMA))) as i64
}
fn range(key: u64, i: i64, lo: i64, hi: i64) -> i64 {
    if hi <= lo {
        return lo;
    }
    let span = (hi as i128) - (lo as i128) + 1;
    (lo as i128 + ((unit_at(key, i) * span as f64) as i128 % span)) as i64
}
fn unit(stream: &mut Obj) -> f64 {
    super::next_unit(stream)
}
fn direction(stream: &mut Obj) -> Vector2 {
    let angle = unit(stream) * std::f64::consts::TAU;
    Vector2::new(angle.cos() as f32, angle.sin() as f32)
}
fn circle(stream: &mut Obj, lo: f64) -> (f64, f64, f64) {
    let z = lo + unit(stream) * (1. - lo);
    let angle = unit(stream) * std::f64::consts::TAU;
    let ring = (1. - z * z).max(0.).sqrt();
    (ring * angle.cos(), ring * angle.sin(), z)
}

fn shuffle(stream: &mut Obj, items: AnyArray) -> AnyArray {
    let out = items.to_variant().call("duplicate", &[]);
    let items = out.to::<AnyArray>();
    let index = key(stream);
    for i in (1..items.len()).rev() {
        let j = range(index, advance(stream), 0, i as i64) as usize;
        if i != j {
            out.call("set", vslice![i as i64, items.at(j)]);
            out.call("set", vslice![j as i64, items.at(i)]);
        }
    }
    out.to()
}

pub(crate) fn weighted(stream: &mut Obj, weights: &[f32]) -> i64 {
    let total = weights
        .iter()
        .filter(|w| **w > 0.)
        .map(|&w| f64::from(w))
        .sum::<f64>();
    if total <= 0. {
        return -1;
    }
    let mut roll = unit(stream) * total;
    let mut last = -1;
    for (i, &weight) in weights.iter().enumerate() {
        if weight <= 0. {
            continue;
        }
        last = i as i64;
        roll -= f64::from(weight);
        if roll <= 0. {
            break;
        }
    }
    last
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimRandomStream {
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimRandomStream {
    #[func]
    fn _mix(x: i64) -> i64 {
        mix(x as u64) as i64
    }
    #[func]
    fn _hash_name(name: StringName) -> i64 {
        super::hash_name(&name.to_string()) as i64
    }
    #[func]
    fn unit_from(value: i64) -> f64 {
        ((value as u64) >> 40) as f64 / 16_777_216.
    }
    #[func]
    fn mix4(a: i64, b: i64, c: i64, d: i64) -> i64 {
        super::mix4(a, b, c, d)
    }
    #[func(gd_self)]
    fn stream(this: Gd<Self>, name: StringName) -> Option<Obj> {
        let parent = this.upcast::<Object>();
        let mut script = parent.get_script()?;
        let mut result = script.call("new", &[]).try_to::<Obj>().ok()?;
        let label = parent.get("_name").stringify();
        let title = if label.is_empty() {
            name.clone()
        } else {
            StringName::from(format!("{label}/{name}").as_str())
        };
        result.set("_name", &title.to_variant());
        result.set(
            "_key",
            &(child(key(&parent), &name.to_string()) as i64).to_variant(),
        );
        Some(result)
    }
    #[func(gd_self)]
    fn stream_for(this: Gd<Self>, name: StringName, subject: i64) -> Option<Obj> {
        let mut derived = Self::stream(this, name)?;
        let mixed = mix(key(&derived) ^ mix(subject as u64));
        derived.set("_key", &(mixed as i64).to_variant());
        Some(derived)
    }
    #[func(gd_self)]
    fn at(this: Gd<Self>, index: i64) -> i64 {
        value(key(&this.clone().upcast()), index)
    }
    #[func(gd_self)]
    fn unit_at(this: Gd<Self>, index: i64) -> f64 {
        unit_at(key(&this.clone().upcast()), index)
    }
    #[func(gd_self)]
    fn range_i_at(this: Gd<Self>, index: i64, lo: i64, hi: i64) -> i64 {
        range(key(&this.clone().upcast()), index, lo, hi)
    }
    #[func(gd_self)]
    fn range_f_at(this: Gd<Self>, index: i64, lo: f64, hi: f64) -> f64 {
        lo + unit_at(key(&this.clone().upcast()), index) * (hi - lo)
    }
    #[func(gd_self)]
    fn chance_at(this: Gd<Self>, index: i64, p: f64) -> bool {
        unit_at(key(&this.clone().upcast()), index) < p
    }
    #[func(gd_self)]
    fn next(this: Gd<Self>) -> i64 {
        let mut stream = this.upcast::<Object>();
        value(key(&stream), advance(&mut stream))
    }
    #[func(gd_self)]
    fn next_unit(this: Gd<Self>) -> f64 {
        unit(&mut this.upcast())
    }
    #[func(gd_self)]
    fn next_range_i(this: Gd<Self>, lo: i64, hi: i64) -> i64 {
        let mut stream = this.upcast::<Object>();
        range(key(&stream), advance(&mut stream), lo, hi)
    }
    #[func(gd_self)]
    fn next_range_f(this: Gd<Self>, lo: f64, hi: f64) -> f64 {
        lo + unit(&mut this.upcast()) * (hi - lo)
    }
    #[func(gd_self)]
    fn next_chance(this: Gd<Self>, p: f64) -> bool {
        unit(&mut this.upcast()) < p
    }
    #[func(gd_self)]
    fn next_sign(this: Gd<Self>) -> i64 {
        if unit(&mut this.upcast()) < 0.5 {
            -1
        } else {
            1
        }
    }
    #[func(gd_self)]
    fn next_gaussian(
        this: Gd<Self>,
        #[opt(default = 0.0)] mean: f64,
        #[opt(default = 1.0)] deviation: f64,
    ) -> f64 {
        let mut stream = this.upcast::<Object>();
        if stream.get("_gauss_has_spare").booleanize() {
            stream.set("_gauss_has_spare", &false.to_variant());
            return mean + stream.get("_gauss_spare").to::<f64>() * deviation;
        }
        for _ in 0..64 {
            let a = unit(&mut stream) * 2. - 1.;
            let b = unit(&mut stream) * 2. - 1.;
            let length = a * a + b * b;
            if length > 0. && length < 1. {
                let factor = (-2. * length.ln() / length).sqrt();
                stream.set("_gauss_spare", &(b * factor).to_variant());
                stream.set("_gauss_has_spare", &true.to_variant());
                return mean + a * factor * deviation;
            }
        }
        mean
    }
    #[func(gd_self)]
    fn next_pick(this: Gd<Self>, items: AnyArray) -> Variant {
        if items.is_empty() {
            return Variant::nil();
        }
        let mut stream = this.upcast::<Object>();
        let i = range(
            key(&stream),
            advance(&mut stream),
            0,
            items.len() as i64 - 1,
        );
        items.at(i as usize)
    }
    #[func(gd_self)]
    fn next_shuffled(this: Gd<Self>, items: AnyArray) -> AnyArray {
        shuffle(&mut this.upcast(), items)
    }
    #[func(gd_self)]
    fn next_sample(this: Gd<Self>, items: AnyArray, count: i64) -> AnyArray {
        let copy = shuffle(&mut this.upcast(), items);
        if count >= copy.len() as i64 {
            return copy;
        }
        copy.to_variant()
            .call("slice", vslice![0i64, count.max(0)])
            .to()
    }
    #[func(gd_self)]
    fn next_weighted(this: Gd<Self>, weights: PackedFloat32Array) -> i64 {
        weighted(&mut this.upcast(), weights.as_slice())
    }
    #[func(gd_self)]
    fn next_direction_2d(this: Gd<Self>) -> Vector2 {
        direction(&mut this.upcast())
    }
    #[func(gd_self)]
    fn next_point_in_circle(this: Gd<Self>, #[opt(default = 1.0)] radius: f64) -> Vector2 {
        let mut stream = this.upcast::<Object>();
        let r = radius * unit(&mut stream).sqrt();
        direction(&mut stream) * r as f32
    }
    #[func(gd_self)]
    fn next_direction_3d(this: Gd<Self>) -> Vector3 {
        let (x, y, z) = circle(&mut this.upcast(), -1.);
        Vector3::new(x as f32, y as f32, z as f32)
    }
    #[func(gd_self)]
    fn next_cone(this: Gd<Self>, axis: Vector3, degrees: f64) -> Vector3 {
        let dir = if axis == Vector3::ZERO {
            Vector3::FORWARD
        } else {
            axis.normalized()
        };
        let (x, y, z) = circle(
            &mut this.upcast(),
            degrees.clamp(0., 180.).to_radians().cos(),
        );
        let up = if dir.dot(Vector3::UP).abs() < 0.99 {
            Vector3::UP
        } else {
            Vector3::RIGHT
        };
        let right = dir.cross(up).normalized();
        let forward = right.cross(dir).normalized();
        (right * x as f32 + forward * y as f32 + dir * z as f32).normalized()
    }
}
