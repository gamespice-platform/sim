//! `GSSimShotEffects`: one shooter's effects on screen and its bullet marks. The class owns every age and writes the
//! nodes; the script pushes and drops rows as its own lists do, pools the nodes of the rows that end, and draws the
//! rows it pushed as its own (a flash or streak that follows a moving muzzle).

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
}

impl Row {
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
    /// An effect drawn by [param node], newest last. [param kind] is `Kind::from_code`'s number, -1 for a row the
    /// script draws. [param a] and [param b] are a tracer's ends or a mist's origin and drift, [param p] a tracer's
    /// length, a beam's hold or a light's energy, [param q] a tracer's width.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn push(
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
        });
    }

    /// Drops the oldest effect.
    #[func]
    fn pop_front(&mut self) {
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

    /// Ages every effect by [param delta] and draws it, seen from [param eye] when [param has_eye]. Returns how many
    /// ended, their indices (ascending, as before this call; by age or because their node is gone, dropped here), then
    /// an index (after the drop) and the share of its life gone for each row the script draws.
    #[func]
    fn advance(&mut self, delta: f64, has_eye: bool, eye: Vector3) -> PackedFloat64Array {
        crate::calls::hit("GSSimShotEffects.advance");
        let eye = has_eye.then(|| v(eye));
        let mut out = vec![0.0];
        let mut own: Vec<f64> = Vec::new();
        let (mut index, mut kept) = (0u32, 0u32);
        self.rows.retain_mut(|row| {
            let at = index;
            index += 1;
            let draw = if row.node.is_instance_valid() {
                let node = &row.node;
                row.fx.step(delta, eye, || v(node.get_global_position()))
            } else {
                Draw::Ended
            };
            match draw {
                Draw::Ended => {
                    out.push(f64::from(at));
                    return false;
                }
                Draw::Script(through) => own.extend([f64::from(kept), through]),
                Draw::Still => {}
                Draw::Along(cols, centre) => {
                    let basis = Basis::from_cols(g(cols[0]), g(cols[1]), g(cols[2]));
                    row.node
                        .set_global_transform(Transform3D::new(basis, g(centre)));
                }
                Draw::Energy(energy) => row.glow(energy),
                Draw::Fade(transparency) => row.fade(transparency),
                Draw::Look {
                    at,
                    scale,
                    transparency,
                    energy,
                } => {
                    if let Some(at) = at {
                        row.node.set_global_position(g(at));
                    }
                    row.node.set_scale(Vector3::new(scale, scale, scale));
                    row.fade(transparency);
                    if let Some(energy) = energy {
                        row.glow(energy);
                    }
                }
            }
            kept += 1;
            true
        });
        out[0] = (out.len() - 1) as f64;
        out.extend(own);
        PackedFloat64Array::from(out)
    }

    /// A bullet mark drawn by [param node], newest last.
    #[func]
    fn push_mark(&mut self, node: Gd<Node3D>) {
        crate::calls::hit("GSSimShotEffects.push_mark");
        self.marks.push((node, self.clock));
    }

    /// Drops the oldest mark.
    #[func]
    fn pop_mark(&mut self) {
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
