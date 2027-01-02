//! `GSSimPlaylotEffects`: what leaves the multi-tool's palm emitter each frame, one look per mode, and the ring round a
//! held prop. The script fires a burst and names its parts; this places, sizes and fades them.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;

use godot::builtin::AnyArray;
use godot::classes::{MeshInstance3D, Node3D, StandardMaterial3D};
use godot::prelude::*;

use crate::names::{alive, held, names, read, read_array, write};

names!(Keys {
    muzzle,
    rings = "_rings",
    tracer = "_tracer",
    orb = "_orb",
    hold_ring = "_hold_ring",
    mode = "_mode",
    age = "_age",
    from = "_from",
    aim = "_aim",
    hold = "_hold",
    hold_at = "_hold_at",
    spin = "_spin",
    last_fired = "_last_fired",
});

/// The tool's modes in menu order (`PlaylotMultitool.MODES`) and their colours.
pub(super) const MODES: [(&str, [f32; 3]); 6] = [
    ("phys", [0.25, 0.65, 1.0]),
    ("grav", [1.0, 0.55, 0.15]),
    ("impulse", [0.95, 0.9, 0.3]),
    ("spawn", [0.4, 1.0, 0.5]),
    ("remover", [1.0, 0.25, 0.25]),
    ("toolgun", [0.7, 0.45, 1.0]),
];

thread_local! {
    static KEYS: Keys = Keys::default();
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotEffects {
    k: Keys,
}

/// Seconds a mode's burst lasts and metres it reaches.
fn shape_of(mode: &str) -> (f64, f64) {
    match mode {
        "phys" => (0.16, 0.9),
        "grav" => (0.26, 1.6),
        "impulse" => (0.36, 2.4),
        "spawn" => (0.32, 2.0),
        "remover" => (0.24, 5.0),
        "toolgun" => (0.14, 8.0),
        _ => (0.2, 1.0),
    }
}

/// A transform at `at` whose -Z is `direction`.
pub(super) fn facing(at: Vector3, direction: Vector3) -> Transform3D {
    let forward = direction.try_normalized().unwrap_or(Vector3::FORWARD);
    let up = if forward.dot(Vector3::UP).abs() > 0.99 {
        Vector3::RIGHT
    } else {
        Vector3::UP
    };
    Transform3D::new(Basis::looking_at_ex(forward).up(up).done(), at)
}

fn upright(scale: Vector3) -> Basis {
    Basis::from_axis_angle(Vector3::RIGHT, FRAC_PI_2) * Basis::from_scale(scale)
}

/// The torus, whose hole is along Y, turned to face -Z at `radius`, its tube half as thick.
fn flat(radius: f64) -> Basis {
    let r = radius as f32;
    upright(Vector3::new(r, r * 0.5, r))
}

fn show(part: &mut Gd<MeshInstance3D>, at: Transform3D, alpha: f64) {
    part.set_global_transform(at);
    part.set_visible(true);
    if let Some(mut material) = part
        .get_material_override()
        .and_then(|m| m.try_cast::<StandardMaterial3D>().ok())
    {
        let colour = material.get_albedo();
        material.set_albedo(colour.with_alpha((alpha.clamp(0.0, 1.0) * 0.85) as f32));
    }
}

/// One burst's parts and where it leaves from.
struct Burst {
    from: Vector3,
    aim: Vector3,
    rings: Vec<Gd<MeshInstance3D>>,
    tracer: Gd<MeshInstance3D>,
    orb: Gd<MeshInstance3D>,
}

impl Burst {
    fn line(&mut self, length: f64, radius: f64, alpha: f64) {
        if length <= 0.001 {
            return;
        }
        let (length, r) = (length as f32, radius as f32);
        let mut at = facing(self.from + self.aim * (0.5 * length), self.aim);
        // The cylinder runs along Y: turned onto -Z, stretched to length.
        at.basis = at.basis * upright(Vector3::new(r, length, r));
        show(&mut self.tracer, at, alpha);
    }

    fn ball(&mut self, along: f64, radius: f64, alpha: f64) {
        let at = Transform3D::new(
            Basis::from_scale(Vector3::splat(radius as f32)),
            self.from + self.aim * along as f32,
        );
        show(&mut self.orb, at, alpha);
    }

    fn ring(&mut self, which: usize, along: f64, radius: f64, alpha: f64) {
        let mut at = facing(self.from + self.aim * along as f32, self.aim);
        at.basis = at.basis * flat(radius);
        if let Some(part) = self.rings.get_mut(which) {
            show(part, at, alpha);
        }
    }

    fn draw(&mut self, mode: &str, reach: f64, age: f64, t: f64) {
        let ease = |t: f64| 1.0 - (1.0 - t) * (1.0 - t);
        let (out, fade) = (ease(t), 1.0 - t);
        match mode {
            "phys" => {
                self.line(0.9 * reach * out, 0.004, fade);
                self.ball(0.0, 0.018 + 0.012 * out, fade);
            }
            "grav" => {
                self.ring(0, reach * out, 0.04 + 0.3 * out, fade);
                self.ball(0.0, 0.03 * (1.0 - t) + 0.01, fade);
            }
            "impulse" => {
                self.ring(0, reach * out, 0.06 + 0.7 * out, fade);
                let late = ((t - 0.2) / 0.8).clamp(0.0, 1.0);
                if late > 0.0 {
                    let out = ease(late);
                    self.ring(1, reach * 0.7 * out, 0.05 + 0.5 * out, 1.0 - late);
                }
            }
            "spawn" => {
                self.ball(reach * out, 0.02 + 0.08 * out * out, fade);
                self.ring(0, 0.03, 0.03 + 0.05 * out, fade);
            }
            "remover" => {
                let wobble = 0.004 * (age * 90.0).sin();
                self.line(reach * (t * 4.0).min(1.0), 0.007 + wobble, fade);
                self.ball(0.0, 0.02, fade);
            }
            _ => {
                self.line(reach * (t * 6.0).min(1.0), 0.0025, fade);
                self.ball(0.0, 0.012, fade);
            }
        }
    }
}

fn parts(list: &AnyArray) -> Vec<Gd<MeshInstance3D>> {
    list.iter_shared()
        .filter_map(|part| part.try_to::<Gd<MeshInstance3D>>().ok())
        .collect()
}

#[godot_api]
impl GSSimPlaylotEffects {
    /// One frame of `effects`, a `playlot_multi_effects.gd`.
    #[func]
    fn frame(&self, effects: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimPlaylotEffects.frame");
        frame(&self.k, effects, delta)
    }
}

fn frame(k: &Keys, mut effects: Gd<Node3D>, delta: f64) {
    let (Some(mut hold_ring), Some(tracer), Some(orb)) = (
        held::<MeshInstance3D>(&effects, &k.hold_ring),
        held::<MeshInstance3D>(&effects, &k.tracer),
        held::<MeshInstance3D>(&effects, &k.orb),
    ) else {
        return;
    };
    let mut from: Vector3 = read(&effects, &k.from);
    let mut hold_at: Transform3D = read(&effects, &k.hold_at);
    if let Some(muzzle) =
        alive::<Node3D>(&effects, &k.muzzle).filter(|muzzle| muzzle.is_inside_tree())
    {
        from = muzzle.get_global_position();
        hold_at.origin = from;
        write(&mut effects, &k.from, from);
        write(&mut effects, &k.hold_at, hold_at);
    }
    let age = read::<f64>(&effects, &k.age) + delta;
    let spin = read::<f64>(&effects, &k.spin) + delta * 9.0;
    let hold = (read::<f64>(&effects, &k.hold) - delta).max(0.0);
    write(&mut effects, &k.age, age);
    write(&mut effects, &k.spin, spin);
    write(&mut effects, &k.hold, hold);
    if hold > 0.0 {
        let turned = Basis::from_axis_angle(Vector3::BACK, spin as f32);
        let pulse = flat(0.022 + 0.004 * (spin * 2.0).sin());
        let at = Transform3D::new(hold_at.basis * turned * pulse, hold_at.origin);
        show(&mut hold_ring, at, 0.75);
    } else {
        hold_ring.set_visible(false);
    }
    let mut burst = Burst {
        from,
        aim: read(&effects, &k.aim),
        rings: parts(&read_array(&effects, &k.rings)),
        tracer,
        orb,
    };
    for ring in &mut burst.rings {
        ring.set_visible(false);
    }
    burst.tracer.set_visible(false);
    burst.orb.set_visible(false);
    let mode = read::<StringName>(&effects, &k.mode).to_string();
    let (life, reach) = shape_of(&mode);
    let t = age / life;
    if t < 1.0 {
        burst.draw(&mode, reach, age, t);
    }
}

/// Starts `mode`'s burst from `from` along `aim` (world space), its parts in the mode's colour. A mode the tool does not
/// have is white.
pub(super) fn burst(effects: &mut Gd<Node3D>, mode: &StringName, from: Vector3, aim: Vector3) {
    let id = mode.to_string();
    let colour = MODES
        .iter()
        .find(|(name, _)| *name == id)
        .map_or(Color::WHITE, |(_, [r, g, b])| Color::from_rgb(*r, *g, *b));
    let aim = if aim.length_squared() > 0.0001 {
        aim.normalized()
    } else {
        Vector3::FORWARD
    };
    KEYS.with(|k| light(k, effects, mode, from, aim, colour));
}

fn light(
    k: &Keys,
    effects: &mut Gd<Node3D>,
    mode: &StringName,
    from: Vector3,
    aim: Vector3,
    colour: Color,
) {
    effects.set(&k.mode, &mode.to_variant());
    effects.set(&k.last_fired, &mode.to_variant());
    effects.set(&k.from, &from.to_variant());
    effects.set(&k.aim, &aim.to_variant());
    effects.set(&k.age, &0.0.to_variant());
    let mut lit = parts(&read_array(effects, &k.rings));
    lit.extend(held::<MeshInstance3D>(effects, &k.tracer));
    lit.extend(held::<MeshInstance3D>(effects, &k.orb));
    for part in lit {
        if let Some(mut material) = part
            .get_material_override()
            .and_then(|m| m.try_cast::<StandardMaterial3D>().ok())
        {
            material.set_albedo(colour);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimPlaylotEffectsNode {
    base: Base<Node3D>,
    keys: Rc<Keys>,
}

#[godot_api]
impl INode3D for GSSimPlaylotEffectsNode {
    fn process(&mut self, delta: f64) {
        let node = self.to_gd().upcast::<Node3D>();
        let keys = Rc::clone(&self.keys);
        let _free = self.base_mut();
        frame(&keys, node, delta);
    }
}
