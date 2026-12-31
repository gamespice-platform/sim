//! Fatal Contact's vehicles on a client, drawn: every vehicle's engine, crew, damage and guns told to its audio node,
//! and every seated player's body on its seat, a gunner's hands on the gun. One call a frame walks them all; a script
//! is called when something changed.

mod dress;
mod gunner;
pub(crate) mod on_foot;
mod riders;

use std::collections::{HashMap, HashSet};
use std::mem::take;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::PhysicsRayQueryParameters3D;
use godot::prelude::*;

use crate::vehicle_match::{by_id, dict, whole};
use dress::Car;
use gunner::Gunner;

/// The machine's own player on this frame.
struct Own {
    player: Gd<Object>,
    id: i64,
    third: bool,
}

/// What is kept between frames. Taken out of the class while it is walked, so a script may call back in.
#[derive(Default)]
struct Kept {
    cars: HashMap<i64, Car>,
    /// Players whose body this hid or showed.
    bodies: HashSet<i64>,
    gunners: HashMap<i64, Gunner>,
    /// A figure's seat height, with the skeleton and the height it was worked out for.
    drops: HashMap<InstanceId, (InstanceId, f64, f64)>,
}

/// The vehicles and their riders as this machine draws them.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcVehicleDraw {
    #[init(val = Callable::invalid())]
    adopt: Callable,
    #[init(val = Callable::invalid())]
    boom: Callable,
    #[init(val = Callable::invalid())]
    surface: Callable,
    #[init(val = PhysicsRayQueryParameters3D::new_gd())]
    ray: Gd<PhysicsRayQueryParameters3D>,
    kept: Kept,
}

fn fleet(vehicles: &mut Gd<Object>) -> AnyArray {
    crate::fc_tick::fleet::all(vehicles)
        .try_to::<AnyArray>()
        .unwrap_or_else(|_| VarArray::new().upcast_any_array())
}

/// Who sits where: `(player, vehicle, seat)` of each entry of `seated`.
fn seats(vehicles: &Gd<Object>) -> Vec<(i64, i64, String)> {
    dict(vehicles, "seated")
        .iter_shared()
        .filter_map(|(id, held)| {
            let held = held.try_to::<AnyDictionary>().ok()?;
            Some((
                id.try_to::<i64>().ok()?,
                held.get("vehicle")?.try_to::<i64>().ok()?,
                held.get("seat")?.to_string(),
            ))
        })
        .collect()
}

fn own(player: Option<Gd<Object>>, third: bool) -> Option<Own> {
    player.map(|player| Own {
        id: whole(&player, "player_id"),
        player,
        third,
    })
}

#[godot_api]
impl GSSimFcVehicleDraw {
    /// `adopt(vehicle)` makes a vehicle's audio node and answers its record (`audio`, `guns`, `driver_seat`, `boom`,
    /// `horn`); `boom(at, stream)` is a wreck going up; `surface(collider, shape)` names what a ray met.
    #[func]
    fn setup(&mut self, adopt: Callable, boom: Callable, surface: Callable) {
        crate::calls::hit("GSSimFcVehicleDraw.setup");
        self.adopt = adopt;
        self.boom = boom;
        self.surface = surface;
    }

    /// One frame of every vehicle and every rider. `known` is kept as id -> record for the scripts that look one up.
    /// `player` is this machine's own, null when it has none; `third` whether it sees its vehicle from outside.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn frame(
        mut this: Gd<Self>,
        mut vehicles: Gd<Object>,
        known: VarDictionary,
        game: Gd<Object>,
        player: Option<Gd<Object>>,
        third: bool,
        pedal: f64,
        delta: f64,
    ) {
        crate::calls::hit("GSSimFcVehicleDraw.frame");
        let me = own(player, third);
        let (mut kept, hooks) = {
            let mut held = this.bind_mut();
            let hooks = dress::Hooks {
                adopt: held.adopt.clone(),
                boom: held.boom.clone(),
                surface: held.surface.clone(),
                ray: held.ray.clone(),
            };
            (take(&mut held.kept), hooks)
        };
        let fleet = by_id(&fleet(&mut vehicles), "instance_id");
        let seats = seats(&vehicles);
        let shown = dress::Shown {
            vehicles: &vehicles,
            game: &game,
            me: me.as_ref(),
            pedal,
            delta,
        };
        dress::dress(&mut kept.cars, &fleet, known, &seats, &shown, hooks);
        riders::show(&mut kept, &fleet, &seats, &game, me.as_ref());
        this.bind_mut().kept = kept;
    }

    /// The riders' half of [method frame] alone.
    #[func(gd_self)]
    fn bodies(
        mut this: Gd<Self>,
        mut vehicles: Gd<Object>,
        game: Gd<Object>,
        player: Option<Gd<Object>>,
        third: bool,
    ) {
        crate::calls::hit("GSSimFcVehicleDraw.bodies");
        let me = own(player, third);
        let mut kept = take(&mut this.bind_mut().kept);
        let fleet = by_id(&fleet(&mut vehicles), "instance_id");
        riders::show(&mut kept, &fleet, &seats(&vehicles), &game, me.as_ref());
        this.bind_mut().kept = kept;
    }

    /// Puts one seen rider on the seat in its pose.
    #[func(gd_self)]
    fn pose_rider(
        mut this: Gd<Self>,
        id: i64,
        player: Gd<Object>,
        vehicle: Gd<Object>,
        seat: StringName,
    ) {
        crate::calls::hit("GSSimFcVehicleDraw.pose_rider");
        let mut kept = take(&mut this.bind_mut().kept);
        riders::pose(&mut kept, id, &player, &vehicle, &seat.to_string());
        this.bind_mut().kept = kept;
    }

    /// Whether a player's hands are kept as a gunner's.
    #[func]
    fn has_hands(&self, id: i64) -> bool {
        crate::calls::hit("GSSimFcVehicleDraw.has_hands");
        self.kept.gunners.contains_key(&id)
    }

    /// Where a gunner's right and left grip are in the world, empty without any.
    #[func]
    fn grips(&self, id: i64) -> PackedVector3Array {
        crate::calls::hit("GSSimFcVehicleDraw.grips");
        self.kept
            .gunners
            .get(&id)
            .map(Gunner::grips)
            .unwrap_or_default()
    }

    /// Upper, lower and hand bone of a gunner's right arm, then the left.
    #[func]
    fn arms(&self, id: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimFcVehicleDraw.arms");
        self.kept
            .gunners
            .get(&id)
            .map(Gunner::arms)
            .unwrap_or_default()
    }

    /// Lets go of one player's gunner hands.
    #[func]
    fn forget(&mut self, id: i64) {
        crate::calls::hit("GSSimFcVehicleDraw.forget");
        self.kept.gunners.remove(&id);
    }
}
