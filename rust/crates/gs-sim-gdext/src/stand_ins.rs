//! game-prop-hunt's stand-ins: `GSSimStandInLegs` (one bot's walk) and `GSSimStandIns` (what they
//! look over together).

use crate::sight::{GSSimSightRay, SightQuery};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_seek::hiding::{self, Spot, Want};
use gs_sim_seek::legs::{Legs, Step};

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

fn points(packed: &PackedVector3Array) -> Vec<Vec3> {
    packed.as_slice().iter().map(|p| v3(*p)).collect()
}

/// One stand-in's walk: the path, the corner it is at, and whether it is stuck.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimStandInLegs {
    legs: Legs,
}

#[godot_api]
impl GSSimStandInLegs {
    /// A fresh walk by a body standing at `at`.
    #[func]
    fn reset(&mut self, at: Vector3, now: f64) {
        crate::calls::hit("GSSimStandInLegs.reset");
        self.legs.reset(v3(at), now);
    }

    /// 0 at the goal (the path is dropped), 1 the path in hand serves, 2 `set_path` is wanted.
    #[func]
    fn step(&mut self, at: Vector3, goal: Vector3, now: f64) -> i64 {
        crate::calls::hit("GSSimStandInLegs.step");
        match self.legs.step(v3(at), v3(goal), now) {
            Step::Arrived => 0,
            Step::Keep => 1,
            Step::Ask => 2,
        }
    }

    /// Takes the mesh's path to `goal`; fewer than two points is a straight line.
    #[func]
    fn set_path(&mut self, path: PackedVector3Array, at: Vector3, goal: Vector3, now: f64) {
        crate::calls::hit("GSSimStandInLegs.set_path");
        self.legs.set_path(&points(&path), v3(at), v3(goal), now);
    }

    /// Forgets the path, so the next step wants one.
    #[func]
    fn drop_path(&mut self) {
        crate::calls::hit("GSSimStandInLegs.drop_path");
        self.legs.drop_path();
    }

    /// The corner to walk at, past the ones reached.
    #[func]
    fn next_corner(&mut self, at: Vector3) -> Vector3 {
        crate::calls::hit("GSSimStandInLegs.next_corner");
        gv(self.legs.next_corner(v3(at)))
    }

    /// Where the eyes go while walking at `corner`, from the eye's height.
    #[func]
    fn look_point(&self, at: Vector3, corner: Vector3, eye_y: f64) -> Vector3 {
        crate::calls::hit("GSSimStandInLegs.look_point");
        gv(Legs::look_point(v3(at), v3(corner), eye_y))
    }

    /// The command's move at `corner`, facing `yaw` degrees.
    #[func]
    fn stride(&self, at: Vector3, corner: Vector3, yaw: f64, now: f64) -> Vector2 {
        crate::calls::hit("GSSimStandInLegs.stride");
        let (x, y) = self.legs.stride(v3(at), v3(corner), yaw, now);
        Vector2::new(x, y)
    }

    /// Asked every tick, looks once a second: how often running it was stuck before now (0 to 2)
    /// when it is stuck again, else -1.
    #[func]
    fn stuck(&mut self, at: Vector3, now: f64, grounded: bool) -> i64 {
        crate::calls::hit("GSSimStandInLegs.stuck");
        self.legs.stuck(v3(at), now, grounded)
    }

    /// Steps round what is in the way until `until`, to `side` (1 or -1).
    #[func]
    fn sidestep(&mut self, until: f64, side: f64) {
        crate::calls::hit("GSSimStandInLegs.sidestep");
        self.legs.sidestep(until, side);
    }
}

/// What the stand-ins look over together: the hunters' eyes, the props' company, the hiding places.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimStandIns {
    sight: Option<Gd<GSSimSightRay>>,
    query: SightQuery,
    spots: Vec<Spot>,
    pool: Vec<i32>,
    #[init(val = 2)]
    full: i64,
}

#[godot_api]
impl GSSimStandIns {
    /// The ray `first_seen` asks with; the caller binds it to a space.
    #[func]
    fn set_sight(&mut self, ray: Option<Gd<GSSimSightRay>>) {
        crate::calls::hit("GSSimStandIns.set_sight");
        self.sight = ray;
        self.query = SightQuery::default();
    }

    /// The first of `heads` nearer than `sight` to `eye` with nothing between, or -1.
    #[func]
    fn first_seen(&mut self, eye: Vector3, heads: PackedVector3Array, sight: f64) -> i64 {
        crate::calls::hit("GSSimStandIns.first_seen");
        let conf = self.sight.as_ref().map(|s| s.bind().conf());
        let query = &mut self.query;
        hiding::first_seen(v3(eye), &points(&heads), sight, |from, to| match &conf {
            Some(conf) => conf.clear_to(query, gv(from), gv(to)),
            None => true,
        })
    }

    /// For each prop, how many (itself too) of its kind stand within `radius`.
    #[func]
    fn kin(
        &self,
        at: PackedVector3Array,
        kinds: PackedInt32Array,
        radius: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimStandIns.kin");
        PackedInt32Array::from(hiding::kin(&points(&at), kinds.as_slice(), radius))
    }

    /// The hiding places, column by column; a negative enclosure is a place without one. `full` is
    /// how many of a kind make a perfect fit. False (nothing kept) on columns of unequal length.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn set_spots(
        &mut self,
        at: PackedVector3Array,
        props: PackedInt32Array,
        kinds: PackedInt32Array,
        kin: PackedInt32Array,
        exposure: PackedFloat64Array,
        enclosure: PackedFloat64Array,
        full: i64,
    ) -> bool {
        crate::calls::hit("GSSimStandIns.set_spots");
        self.spots.clear();
        self.full = full;
        let n = at.len();
        if [
            props.len(),
            kinds.len(),
            kin.len(),
            exposure.len(),
            enclosure.len(),
        ]
        .iter()
        .any(|len| *len != n)
        {
            return false;
        }
        let (props, kinds, kin) = (props.as_slice(), kinds.as_slice(), kin.as_slice());
        let (exposure, enclosure) = (exposure.as_slice(), enclosure.as_slice());
        self.spots
            .extend(at.as_slice().iter().enumerate().map(|(i, at)| Spot {
                at: v3(*at),
                prop: props[i],
                kind: kinds[i],
                kin: kin[i],
                exposure: exposure[i],
                enclosure: (enclosure[i] >= 0.0).then_some(enclosure[i]),
            }));
        true
    }

    /// The places a stand-in at `at` may take, in order: within `near` (infinite for any), of `kind`
    /// (negative for any), not in `bad`; `snug` asks for six tucked in among their kind first.
    #[func]
    fn pool(
        &mut self,
        at: Vector3,
        near: f64,
        kind: i32,
        bad: PackedInt32Array,
        snug: bool,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimStandIns.pool");
        let want = Want {
            at: v3(at),
            near,
            kind,
            bad: bad.as_slice(),
            snug,
        };
        hiding::pool(&self.spots, &want, &mut self.pool);
        PackedInt32Array::from(self.pool.as_slice())
    }

    /// [`Self::pool`] as copies of the rows of `spots` (the places `set_spots` was given, in its order), each with the
    /// `exposure` gs-bot weighs it by.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn picks(
        &mut self,
        spots: AnyArray,
        at: Vector3,
        near: f64,
        kind: i32,
        bad: PackedInt32Array,
        snug: bool,
    ) -> VarArray {
        crate::calls::hit("GSSimStandIns.picks");
        let picked = self.pool(at, near, kind, bad, snug);
        let mut out = VarArray::new();
        for index in picked.as_slice() {
            let Some(row) = usize::try_from(*index).ok().and_then(|i| spots.get(i)) else {
                continue;
            };
            let mut row = crate::any_dict::element(&row).duplicate_shallow();
            row.set("exposure", self.scored(i64::from(*index)));
            out.push(&row.to_variant());
        }
        out
    }

    /// What gs-bot weighs as the exposure of place `index`; 1 for no such place.
    #[func]
    fn scored(&self, index: i64) -> f64 {
        crate::calls::hit("GSSimStandIns.scored");
        usize::try_from(index)
            .ok()
            .and_then(|i| self.spots.get(i))
            .map_or(1.0, |spot| spot.scored(self.full))
    }
}
