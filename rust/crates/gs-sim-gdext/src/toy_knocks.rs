//! `GSSimToyKnocks`: the knocks of every toy in a gs-props `GSPropBodyBox` in one call a tick
//! (`gs_sim_present::knocks`). It keeps each toy's last position, velocity and quiet time.

use crate::game_frame::obj;
use crate::ribbons::v;
use godot::classes::INode;
use godot::prelude::*;
use gs_sim_present::knocks::Knock;

/// Numbers in one row of [`GSSimToyKnocks::tick`].
const ROW: usize = 5;

struct Toy {
    body: Gd<Node3D>,
    local: Vector3,
    hears: bool,
    knock: Knock,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimToyKnocks {
    toys: Vec<Option<Toy>>,
    rows: Vec<f64>,
}

#[godot_api]
impl GSSimToyKnocks {
    /// The box's toys, by index: the moving part (null for none), the point on it a knock is heard from and whether
    /// the toy has a knock sound. A part that was here before keeps its memory.
    #[func]
    fn load(&mut self, bodies: VarArray, locals: PackedVector3Array, hears: PackedByteArray) {
        crate::calls::hit("GSSimToyKnocks.load");
        let mut old = std::mem::take(&mut self.toys);
        for (i, body) in bodies.iter_shared().enumerate() {
            let body = body.try_to::<Gd<Node3D>>().ok();
            self.toys.push(body.map(|body| {
                let id = body.instance_id_unchecked();
                let known = old
                    .iter_mut()
                    .find(|t| {
                        t.as_ref()
                            .is_some_and(|t| t.body.instance_id_unchecked() == id)
                    })
                    .and_then(Option::take);
                Toy {
                    body,
                    local: locals.get(i).unwrap_or_default(),
                    hears: hears.get(i).unwrap_or_default() != 0,
                    knock: known.map(|t| t.knock).unwrap_or_default(),
                }
            }));
        }
    }

    /// Forgets how toy [param index] moved: it was put somewhere else.
    #[func]
    fn forget(&mut self, index: i64) {
        crate::calls::hit("GSSimToyKnocks.forget");
        let toy = usize::try_from(index)
            .ok()
            .and_then(|i| self.toys.get_mut(i));
        if let Some(Some(toy)) = toy {
            toy.knock = Knock::default();
        }
    }

    /// Moves every toy's memory on by [param delta] seconds and returns the knocks, five numbers each: the toy's
    /// index, where (x, y, z) and how loud.
    #[func]
    fn tick(&mut self, delta: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimToyKnocks.tick");
        self.listen(delta);
        PackedFloat64Array::from(self.rows.as_slice())
    }

    /// One step of a `GSPropBodySenses` over [param toys]: its list loaded again when it changed, its uses, the toys that
    /// listen for themselves, then every knock told to its toy.
    #[func(gd_self)]
    fn run(mut this: Gd<Self>, mut senses: Gd<Object>, toys: Variant, delta: f64) {
        crate::calls::hit("GSSimToyKnocks.run");
        if senses.get("_listed") != toys {
            senses.call("_load", &[toys]);
        }
        if !array(&senses, "_changed").is_empty() {
            senses.call("_take_changes", &[]);
        }
        for toy in array(&senses, "_own").iter_shared() {
            if let Ok(mut toy) = toy.try_to::<Gd<Object>>() {
                toy.call("sense", &[delta.to_variant()]);
            }
        }
        let rows = {
            let mut ears = this.bind_mut();
            ears.listen(delta);
            if ears.rows.is_empty() {
                return;
            }
            ears.rows.clone()
        };
        let listed = array(&senses, "_listed");
        for row in rows.as_chunks::<ROW>().0 {
            let toy = listed.get(row[0] as usize);
            if let Some(mut toy) = toy.and_then(|t| t.try_to::<Gd<Object>>().ok()) {
                let at = Vector3::new(row[1] as f32, row[2] as f32, row[3] as f32);
                toy.call("knocked", &[at.to_variant(), row[4].to_variant()]);
            }
        }
    }

    /// The node, a child of [param of] (a `GSPropBodyBox`), that runs [param senses] over the box's toys: on the physics
    /// tick where the toys are simulated, on the drawn frame of a client.
    #[func(gd_self)]
    fn ticker(this: Gd<Self>, of: Gd<Node>, senses: Gd<RefCounted>) -> Gd<Node> {
        crate::calls::hit("GSSimToyKnocks.ticker");
        let mut ticker = GSSimToyKnocksTicker::new_alloc();
        ticker.bind_mut().of = Some((this, of, senses));
        ticker.upcast()
    }
}

fn array(of: &Gd<Object>, name: &str) -> AnyArray {
    crate::names::read_array(of, &StringName::from(name))
}

impl GSSimToyKnocks {
    /// The knocks of one tick, into `rows`.
    fn listen(&mut self, delta: f64) {
        self.rows.clear();
        if delta <= 0.0 {
            return;
        }
        for (i, slot) in self.toys.iter_mut().enumerate() {
            let Some(toy) = slot else { continue };
            if !toy.body.is_instance_valid() {
                *slot = None;
                continue;
            }
            let at = toy.body.to_global(toy.local);
            if let Some(loud) = toy.knock.step(v(at), delta, toy.hears) {
                self.rows.reserve(ROW);
                self.rows.push(i as f64);
                self.rows.extend([at.x, at.y, at.z].map(f64::from));
                self.rows.push(loud);
            }
        }
    }
}

/// `GSSimToyKnocksTicker`: hears the toys of its `GSPropBodyBox`.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimToyKnocksTicker {
    of: Option<(Gd<GSSimToyKnocks>, Gd<Node>, Gd<RefCounted>)>,
}

impl GSSimToyKnocksTicker {
    fn step(&self, delta: f64, simulated: bool) {
        let Some((ears, toys, senses)) = self.of.as_ref().filter(|(_, b, _)| b.is_instance_valid())
        else {
            return;
        };
        if toys.get("authoritative").booleanize() == simulated
            && toys.get("draw").booleanize()
            && obj(&toys.clone().upcast(), "rules").is_some_and(|r| r.get("enabled").booleanize())
        {
            GSSimToyKnocks::run(
                ears.clone(),
                senses.clone().upcast(),
                toys.get("toys"),
                delta,
            );
        }
    }
}

#[godot_api]
impl INode for GSSimToyKnocksTicker {
    fn physics_process(&mut self, delta: f64) {
        self.step(delta, true);
    }

    fn process(&mut self, delta: f64) {
        self.step(delta, false);
    }
}
