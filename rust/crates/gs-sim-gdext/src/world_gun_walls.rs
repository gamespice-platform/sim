//! [`GSSimWorld`]'s own look at the wall under a gun's barrel: fc-weapons' `AwWeaponRig.wall_barrel`, without a call
//! into script for each player who may fire.

use std::collections::HashMap;

use godot::classes::{PhysicsDirectSpaceState3D, World3D};
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};
use gs_sim_world::{Stance, look_basis};

use crate::gun_wall::{Gun, Numbers, Stops, Tools};
use crate::world::GSSimWorld;
use crate::world_hold::{gt, gv, v3};

/// What a player holds the guns with.
struct Hands {
    stops: Stops,
    /// The muzzle at the hip, in the view's space, by weapon index.
    muzzles: Vec<(usize, Vec3)>,
}

/// Every player's hands, and the match's rules for them.
#[derive(Default)]
pub(crate) struct GunWalls {
    world: Option<Gd<World3D>>,
    bound: bool,
    hands: HashMap<i64, Hands>,
    tools: Option<Tools>,
}

/// [`GunWalls`] lent to one call of the turns, with the physics space open.
pub(crate) struct Measure {
    space: Gd<PhysicsDirectSpaceState3D>,
    bound: bool,
    hands: HashMap<i64, Hands>,
    tools: Tools,
}

impl GunWalls {
    pub(crate) fn forget(&mut self, id: i64) {
        self.hands.remove(&id);
    }

    /// `None` when nobody's walls are measured here, or outside a physics frame.
    pub(crate) fn open(&mut self) -> Option<Measure> {
        if self.hands.is_empty() {
            return None;
        }
        let space = self.world.as_ref()?.get_direct_space_state()?;
        Some(Measure {
            space,
            bound: self.bound,
            hands: std::mem::take(&mut self.hands),
            tools: self.tools.take().unwrap_or_else(Tools::new),
        })
    }

    pub(crate) fn close(&mut self, used: Measure) {
        self.hands = used.hands;
        self.tools = Some(used.tools);
    }
}

impl Measure {
    /// Where the barrel points in the view's space, `Some(None)` for no wall; `None`: not measured here, ask the script.
    pub(crate) fn barrel(&mut self, id: i64, stance: &Stance) -> Option<Option<Vec3>> {
        let w = stance.wall?;
        let hands = self.hands.get(&id)?;
        let &(_, muzzle) = hands.muzzles.iter().find(|(def, _)| *def == stance.def)?;
        let eye = Xform {
            origin: stance.origin,
            ..look_basis(stance.direction)
        };
        let gun = Gun {
            numbers: Numbers {
                margin: w.margin,
                cap: w.cap,
                floor_look: w.floor_look,
                cast: w.cast,
            },
            reach: w.reach,
            spread: w.spread,
            impulse: w.impulse,
            lean: w.lean,
            muzzle,
            scale: w.view_scale,
            retract: 1.0,
            tilt: 1.0,
            speed: stance.speed,
            aim: stance.sights,
            strafe: None,
        };
        let turn = self
            .tools
            .barrel(&mut self.space, &hands.stops, &eye, &gun, self.bound);
        // Turned by the engine, as the script's `turn * Vector3.FORWARD`, and no turn at all reads as no wall.
        Some(turn.map(|t| gt(t).basis).and_then(|basis| {
            (basis != Basis::IDENTITY).then(|| v3(basis * gv(Vec3::new(0.0, 0.0, -1.0))))
        }))
    }
}

#[godot_api(secondary)]
impl GSSimWorld {
    /// Where walls are looked for ([param world], null for nowhere: the script is asked) and whether a sphere query that
    /// finds open air ends the look (`AwWallSlam.bound_first`).
    #[func]
    pub(crate) fn set_wall_rules(&mut self, world: Option<Gd<World3D>>, bound: bool) {
        crate::calls::hit("GSSimWorld.set_wall_rules");
        self.gun_walls.world = world;
        self.gun_walls.bound = bound;
    }

    /// Player [param id]'s hands: the [param body] a probe passes through, the layers that stop it, and rows of `weapon
    /// index, x, y, z` with each held weapon's muzzle in the view's space. A weapon without a row or without a
    /// `wall_row`, and a player with no rows, asks [method set_wall_barrel]'s Callable.
    #[func]
    pub(crate) fn set_wall_hands(
        &mut self,
        id: i64,
        body: Rid,
        mask: i64,
        muzzles: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimWorld.set_wall_hands");
        let (rows, rest) = muzzles.as_slice().as_chunks::<4>();
        if !rest.is_empty() {
            godot_error!(
                "GSSimWorld: set_wall_hands: rows of 4, got {}",
                muzzles.len()
            );
        }
        if rows.is_empty() || !rest.is_empty() {
            self.gun_walls.forget(id);
            return;
        }
        let mut exclude = Array::new();
        if body.is_valid() {
            exclude.push(body);
        }
        let muzzles = rows
            .iter()
            .filter(|r| r[0] >= 0.0)
            .map(|r| {
                (
                    r[0] as usize,
                    Vec3::new(r[1] as f32, r[2] as f32, r[3] as f32),
                )
            })
            .collect();
        let stops = Stops {
            mask: mask as u32,
            ignore_characters: true,
            exclude,
        };
        self.gun_walls.hands.insert(id, Hands { stops, muzzles });
    }
}
