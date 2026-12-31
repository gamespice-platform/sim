//! `GSSimShotEffects`: one shooter's effects on screen and its bullet marks. The class owns every age and writes the
//! nodes, those on a moving muzzle too ([`GSSimShotEffects::ride`], [`GSSimShotEffects::tether`]); the script pushes and
//! drops rows as its own lists do and pools the nodes of the rows that end.

use godot::classes::light_3d::Param;
use godot::classes::{GeometryInstance3D, Node3D, OmniLight3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::effects::{Draw, Effect, Kind, Mark, mark};

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

fn g(a: Vec3) -> Vector3 {
    Vector3::new(a.x, a.y, a.z)
}

struct Row {
    node: Gd<Node3D>,
    skin: Option<Gd<GeometryInstance3D>>,
    lamp: Option<Gd<OmniLight3D>>,
    fx: Effect,
    ride: Option<Ride>,
    tether: Option<Tether>,
}

/// A muzzle an effect stays on: where it is now, and how the effect's nodes sit on it.
struct Ride {
    follow: Callable,
    rel: Transform3D,
    /// The lamp's place on the muzzle, when it is not the node's own child.
    lamp: Option<Transform3D>,
    /// A second node standing on the muzzle itself, which keeps its own scale.
    pack: Option<Gd<Node3D>>,
}

/// A ribbon from a muzzle to where the shot went.
struct Tether {
    from: Callable,
    to: Vector3,
    width: f32,
}

pub(crate) fn muzzle(held: &Callable) -> Option<Transform3D> {
    if !held.is_valid() {
        return None;
    }
    crate::gs_weapon::follow(held)
}

/// A unit ribbon stretched along Y between the two ends, or None when they meet.
pub(crate) fn ribbon(from: Vector3, to: Vector3, width: f32) -> Option<Transform3D> {
    let along = from - to;
    let span = along.length();
    if !span.is_finite() || span < 0.001 {
        return None;
    }
    let y = along / span;
    let up = if y.y.abs() < 0.98 {
        Vector3::UP
    } else {
        Vector3::RIGHT
    };
    let x = up.cross(y).normalized();
    let z = x.cross(y).normalized();
    Some(Transform3D::new(
        Basis::from_cols(x * width, y * span, z * width),
        (from + to) * 0.5,
    ))
}

impl Row {
    fn moves(&self) -> bool {
        self.ride.is_some() || self.tether.is_some()
    }

    /// Puts the row on its muzzle as it is now.
    fn follow(&mut self) {
        if let Some(ride) = &mut self.ride
            && let Some(now) = muzzle(&ride.follow)
        {
            if matches!(self.fx.kind, Kind::Tracer | Kind::WideTracer) {
                self.fx.from = v(now.origin);
            } else {
                self.node.set_global_transform(now * ride.rel);
                if let Some(pack) = ride.pack.as_mut().filter(|p| p.is_instance_valid()) {
                    let scale = pack.get_scale();
                    pack.set_global_transform(now);
                    pack.set_scale(scale);
                }
                if let (Some(rel), Some(lamp)) = (
                    ride.lamp,
                    self.lamp.as_mut().filter(|l| l.is_instance_valid()),
                ) {
                    lamp.set_global_transform(now * rel);
                }
            }
        }
        if let Some(tether) = &self.tether
            && let Some(now) = muzzle(&tether.from)
            && let Some(at) = ribbon(now.origin, tether.to, tether.width)
        {
            self.node.set_global_transform(at);
        }
    }

    /// Ages the row by `delta` and draws it. False once it is over or its node is gone.
    fn step(&mut self, delta: f64, eye: Option<Vec3>) -> bool {
        if !self.node.is_instance_valid() {
            return false;
        }
        self.follow();
        let node = &self.node;
        match self.fx.step(delta, eye, || v(node.get_global_position())) {
            Draw::Ended => return false,
            Draw::Script(_) | Draw::Still => {}
            Draw::Along(cols, centre) => {
                let basis = Basis::from_cols(g(cols[0]), g(cols[1]), g(cols[2]));
                self.node
                    .set_global_transform(Transform3D::new(basis, g(centre)));
            }
            Draw::Energy(energy) => self.glow(energy),
            Draw::Fade(transparency) => self.fade(transparency),
            Draw::Look {
                at,
                scale,
                transparency,
                energy,
            } => {
                if let Some(at) = at {
                    self.node.set_global_position(g(at));
                }
                self.node.set_scale(Vector3::new(scale, scale, scale));
                self.fade(transparency);
                if let Some(energy) = energy {
                    self.glow(energy);
                }
            }
        }
        true
    }

    fn fade(&mut self, transparency: f64) {
        if let Some(skin) = &mut self.skin {
            skin.set_transparency(transparency as f32);
        }
    }

    fn glow(&mut self, energy: f64) {
        if let Some(lamp) = self.lamp.as_mut().filter(|l| l.is_instance_valid()) {
            lamp.set_param(Param::ENERGY, energy as f32);
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimShotEffects {
    rows: Vec<Row>,
    /// Oldest first: each mark's node and the clock it was made at.
    marks: Vec<(Gd<Node3D>, f64)>,
    clock: f64,
}

#[godot_api]
impl GSSimShotEffects {
    /// An effect drawn by [param node], newest last. [param kind] is `Kind::from_code`'s number. [param a] and [param b] are a tracer's ends or a mist's origin and drift, [param p] a tracer's
    /// length, a beam's hold or a light's energy, [param q] a tracer's width.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push(
        &mut self,
        node: Gd<Node3D>,
        kind: i64,
        life: f64,
        size: f64,
        a: Vector3,
        b: Vector3,
        p: f64,
        q: f64,
        light: Option<Gd<OmniLight3D>>,
    ) {
        crate::calls::hit("GSSimShotEffects.push");
        let kind = Kind::from_code(kind);
        let lamp = if kind == Kind::Flashlight {
            node.clone().try_cast::<OmniLight3D>().ok()
        } else {
            light
        };
        let fx = Effect {
            kind,
            life,
            age: 0.0,
            size,
            from: v(a),
            to: v(b),
            length: p,
            width: q,
            hold: p,
            energy: p,
        };
        self.rows.push(Row {
            skin: node.clone().try_cast::<GeometryInstance3D>().ok(),
            node,
            lamp,
            fx,
            ride: None,
            tether: None,
        });
    }

    /// Keeps the effect pushed last on a moving muzzle: [param follow] returns its Transform3D now. A tracer starts
    /// there; anything else stands at [param rel] on it, its light at [param light_rel] (a Transform3D, or null for a
    /// light that moves with the node), and [param pack] on the muzzle itself.
    #[func]
    fn ride(
        &mut self,
        follow: Callable,
        rel: Transform3D,
        light_rel: Variant,
        pack: Option<Gd<Node3D>>,
    ) {
        crate::calls::hit("GSSimShotEffects.ride");
        if let Some(row) = self.rows.last_mut() {
            row.ride = Some(Ride {
                follow,
                rel,
                lamp: light_rel.try_to::<Transform3D>().ok(),
                pack,
            });
        }
    }

    /// Stretches the effect pushed last from a moving muzzle to [param to], [param width] metres wide.
    #[func]
    fn tether(&mut self, from: Callable, to: Vector3, width: f64) {
        crate::calls::hit("GSSimShotEffects.tether");
        if let Some(row) = self.rows.last_mut() {
            row.tether = Some(Tether {
                from,
                to,
                width: width as f32,
            });
        }
    }

    /// Whether any effect is on a moving muzzle.
    #[func]
    fn rides(&self) -> bool {
        crate::calls::hit("GSSimShotEffects.rides");
        self.rows.iter().any(Row::moves)
    }

    /// Draws every effect on a moving muzzle again, no older, once the frame's guns stand where they will be drawn.
    #[func]
    fn reseat(&mut self, has_eye: bool, eye: Vector3) {
        crate::calls::hit("GSSimShotEffects.reseat");
        let eye = has_eye.then(|| v(eye));
        for row in self.rows.iter_mut().filter(|row| row.moves()) {
            row.step(0.0, eye);
        }
    }

    /// Drops the oldest effect.
    #[func]
    pub(crate) fn pop_front(&mut self) {
        crate::calls::hit("GSSimShotEffects.pop_front");
        if !self.rows.is_empty() {
            self.rows.remove(0);
        }
    }

    /// Drops every effect and mark.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimShotEffects.clear");
        self.rows.clear();
        self.marks.clear();
    }

    /// Ages every effect by [param delta] and draws it, seen from [param eye] when [param has_eye]. Returns the indices
    /// of those that ended (ascending, as before this call; by age or because their node is gone), dropped here.
    #[func]
    pub(crate) fn advance(&mut self, delta: f64, has_eye: bool, eye: Vector3) -> PackedInt32Array {
        crate::calls::hit("GSSimShotEffects.advance");
        let eye = has_eye.then(|| v(eye));
        let mut over: Vec<i32> = Vec::new();
        let mut index = 0i32;
        self.rows.retain_mut(|row| {
            let kept = row.step(delta, eye);
            if !kept {
                over.push(index);
            }
            index += 1;
            kept
        });
        PackedInt32Array::from(over)
    }

    /// A bullet mark drawn by [param node], newest last.
    #[func]
    pub(crate) fn push_mark(&mut self, node: Gd<Node3D>) {
        crate::calls::hit("GSSimShotEffects.push_mark");
        self.marks.push((node, self.clock));
    }

    /// Drops the oldest mark.
    #[func]
    pub(crate) fn pop_mark(&mut self) {
        crate::calls::hit("GSSimShotEffects.pop_mark");
        if !self.marks.is_empty() {
            self.marks.remove(0);
        }
    }

    /// Ages the marks by [param delta] and fades those in the last quarter of [param life] seconds. Returns how many,
    /// from the oldest, are done; they are dropped here.
    #[func]
    fn advance_marks(&mut self, delta: f64, life: f64) -> i64 {
        crate::calls::hit("GSSimShotEffects.advance_marks");
        self.age_marks(delta, life) as i64
    }

    /// [`Self::advance_marks`] that also retires the done ones: each leaves the front of the script's [param marks] and
    /// goes to [param pool]'s `retire_fx`.
    #[func]
    pub(crate) fn retire_marks(
        &mut self,
        delta: f64,
        life: f64,
        marks: Variant,
        mut pool: Gd<Object>,
        pooled: Variant,
        max_idle: Variant,
    ) {
        crate::calls::hit("GSSimShotEffects.retire_marks");
        for _ in 0..self.age_marks(delta, life) {
            let done = marks.call("pop_front", &[]);
            if let Ok(row) = done.try_to::<VarDictionary>() {
                crate::gs_weapon::zee::fx::retire(&mut pool, row, &pooled, &max_idle);
            } else {
                pool.call("retire_fx", &[done, pooled.clone(), max_idle.clone()]);
            }
        }
    }
}

impl GSSimShotEffects {
    pub(crate) fn has_marks(&self) -> bool {
        !self.marks.is_empty()
    }

    /// [`Self::advance_marks`] without its call count, for a crowd stepping many shooters.
    pub(crate) fn age_marks(&mut self, delta: f64, life: f64) -> usize {
        self.clock += delta;
        let mut done = 0;
        for (node, born) in &mut self.marks {
            match mark(self.clock - *born, life) {
                Mark::Holding => break,
                Mark::Done => done += 1,
                Mark::Fading(transparency) => {
                    if node.is_instance_valid()
                        && let Ok(mut skin) = node.clone().try_cast::<GeometryInstance3D>()
                    {
                        skin.set_transparency(transparency as f32);
                    }
                }
            }
        }
        self.marks.drain(..done);
        done
    }
}
