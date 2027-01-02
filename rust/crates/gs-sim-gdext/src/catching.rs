//! `GSSimCatching`: game-hide-n-seek's `_toucher` and `_watcher` for every hider in one call.
//!
//! The game binds two rays (`set_sights`: the walls a touch is stopped by, and everything solid a
//! look is), sets the rules (`set_rules`), writes the tick's hunting seekers (`set_hunters`) and
//! asks `judge` for the hiders. The same answers and the same rays in the same order as the script
//! (`gs_sim_seek::catch`; the game's `HS_CATCH_VERIFY` holds the two together).

use crate::sight::{GSSimSightRay, SightQuery};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_seek::catch::{Hunter, Rules, toucher, watcher};

/// The tick's hunting seekers, and who they catch.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCatching {
    walls: Option<Gd<GSSimSightRay>>,
    walls_query: SightQuery,
    solid: Option<Gd<GSSimSightRay>>,
    solid_query: SightQuery,
    rules: Rules,
    touch: bool,
    look: bool,
    hunters: Vec<Hunter>,
}

#[godot_api]
impl GSSimCatching {
    /// The rays a touch and a look are asked with (none: every line is clear).
    #[func]
    pub(crate) fn set_sights(
        &mut self,
        walls: Option<Gd<GSSimSightRay>>,
        solid: Option<Gd<GSSimSightRay>>,
    ) {
        crate::calls::hit("GSSimCatching.set_sights");
        self.walls = walls;
        self.solid = solid;
        self.walls_query = SightQuery::default();
        self.solid_query = SightQuery::default();
    }

    /// Whether a touch and a look catch at all, how far a touch reaches flat and in height, how
    /// far a seeker sees, and half its view cone in radians.
    #[func]
    pub(crate) fn set_rules(
        &mut self,
        touch: bool,
        look: bool,
        tag_range: f64,
        tag_height: f64,
        sight_range: f64,
        half: f64,
    ) {
        crate::calls::hit("GSSimCatching.set_rules");
        self.touch = touch;
        self.look = look;
        self.rules = Rules {
            tag_range,
            tag_height,
            sight_range,
            half,
        };
    }

    /// The hunting seekers in the game's order: feet, eyes and aim. Returns whether the arrays
    /// agreed (nobody hunts when they do not).
    #[func]
    pub(crate) fn set_hunters(
        &mut self,
        feet: PackedVector3Array,
        eyes: PackedVector3Array,
        aims: PackedVector3Array,
    ) -> bool {
        crate::calls::hit("GSSimCatching.set_hunters");
        self.hunters.clear();
        let (feet, eyes, aims) = (feet.as_slice(), eyes.as_slice(), aims.as_slice());
        if feet.len() != eyes.len() || feet.len() != aims.len() {
            godot_error!(
                "GSSimCatching.set_hunters: {} feet, {} eyes, {} aims",
                feet.len(),
                eyes.len(),
                aims.len()
            );
            return false;
        }
        self.hunters
            .extend(feet.iter().zip(eyes).zip(aims).map(|((f, e), a)| Hunter {
                feet: v3(*f),
                eye: v3(*e),
                aim: v3(*a),
            }));
        true
    }

    /// Two numbers per hider (feet, and whether crouched): the hunter touching them and the hunter
    /// watching them, by index into `set_hunters`, or -1. A touched hider is not looked for. Empty
    /// when the arrays do not agree.
    #[func]
    pub(crate) fn judge(
        &mut self,
        hiders: PackedVector3Array,
        crouched: PackedByteArray,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimCatching.judge");
        if hiders.len() != crouched.len() {
            godot_error!(
                "GSSimCatching.judge: {} hiders, {} crouched",
                hiders.len(),
                crouched.len()
            );
            return PackedInt32Array::new();
        }
        let walls = self.walls.as_ref().map(|s| s.bind().conf());
        let solid = self.solid.as_ref().map(|s| s.bind().conf());
        let (walls_query, solid_query) = (&mut self.walls_query, &mut self.solid_query);
        let mut wall_clear = |a: Vec3, b: Vec3| match &walls {
            Some(c) => c.clear_to(walls_query, gv(a), gv(b)),
            None => true,
        };
        let mut solid_clear = |a: Vec3, b: Vec3| match &solid {
            Some(c) => c.clear_to(solid_query, gv(a), gv(b)),
            None => true,
        };
        let mut out = Vec::with_capacity(hiders.len() * 2);
        for (at, low) in hiders.as_slice().iter().zip(crouched.as_slice()) {
            let at = v3(*at);
            let touched = if self.touch {
                toucher(&self.hunters, &self.rules, at, &mut wall_clear)
            } else {
                None
            };
            let watched = if self.look && touched.is_none() {
                watcher(&self.hunters, &self.rules, at, *low != 0, &mut solid_clear)
            } else {
                None
            };
            out.push(touched.map_or(-1, |i| i as i32));
            out.push(watched.map_or(-1, |i| i as i32));
        }
        PackedInt32Array::from(out.as_slice())
    }
}

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}
