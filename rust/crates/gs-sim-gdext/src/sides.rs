//! `GSSimSides`: what a round game asks about its players every tick and frame: who is on a side, how many still
//! stand, who has a weapon to tick, the nearest enemy, everybody but me. One call for the whole roster, no state kept.
//! `players` is the game's id -> player dictionary and `sides` its id -> side one, both in script.

use crate::names::{held, names, read, write};
use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary};
use godot::prelude::*;
use std::collections::HashSet;

type Obj = Gd<Object>;

/// `GSVehicleInstance` seat a chopper is flown from.
const PILOT: &str = "pilot";
/// `GSFpsCommand` buttons.
const JUMP: i64 = 1;
const CROUCH: i64 = 1 << 1;
const WALK: i64 = 1 << 3;

names!(Keys {
    health,
    alive,
    watching,
    weapons,
    controller,
    state,
    position,
    team,
    mode,
    input_off,
    riding,
    player_id,
    occupants,
    node,
    current_command,
    buttons,
    turn = "move",
    yaw,
    pitch,
    throttle,
    steer,
    brake,
    aim_yaw,
    aim_pitch,
    meta,
    command,
    chassis,
    drive,
    new,
});

fn object(v: &Variant) -> Option<Obj> {
    v.try_to::<Option<Obj>>().ok().flatten()
}

fn side_of(sides: &VarDictionary, id: &Variant) -> i64 {
    sides
        .get(id)
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or(0)
}

/// Everybody still in the tree, with the id the game holds them under, in roster order.
fn roster(players: AnyDictionary) -> impl Iterator<Item = (Variant, Obj)> {
    crate::any_dict::read(players)
        .iter_shared()
        .filter_map(|(id, p)| Some((id, object(&p)?)))
        .collect::<Vec<_>>()
        .into_iter()
}

fn has_players(game: &Obj) -> bool {
    game.get("players").try_to::<AnyDictionary>().is_ok()
}

fn everybody_but(game: &Obj, me: Option<&Obj>) -> VarArray {
    let Ok(players) = game.get("players").try_to::<AnyDictionary>() else {
        return VarArray::new();
    };
    roster(players)
        .filter(|(_, p)| p.is_instance_valid() && Some(p) != me)
        .map(|(_, p)| p.to_variant())
        .collect()
}

/// The players `sides` puts on `side`, in roster order.
pub(crate) fn members(
    players: AnyDictionary,
    sides: AnyDictionary,
    side: i64,
) -> impl Iterator<Item = Obj> {
    let sides = crate::any_dict::read(sides);
    roster(players)
        .filter(move |(id, _)| side_of(&sides, id) == side)
        .map(|(_, p)| p)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSides {
    k: Keys,
}

impl GSSimSides {
    /// No health is alive, as each game's `is_alive` has it.
    fn stands(&self, player: &Obj) -> bool {
        held::<Object>(player, &self.k.health).is_none_or(|h| read(&h, &self.k.alive))
    }

    /// Standing and not in the gallery.
    fn plays(&self, player: &Obj) -> bool {
        !read::<bool>(player, &self.k.watching) && self.stands(player)
    }

    fn feet(&self, player: &Obj) -> Option<Vector3> {
        let state = held::<Object>(&held::<Object>(player, &self.k.controller)?, &self.k.state)?;
        Some(read(&state, &self.k.position))
    }
}

#[godot_api]
impl GSSimSides {
    /// The players on [param side].
    #[func]
    pub(crate) fn on(&self, players: AnyDictionary, sides: AnyDictionary, side: i64) -> VarArray {
        crate::calls::hit("GSSimSides.on");
        members(players, sides, side)
            .map(|p| p.to_variant())
            .collect()
    }

    /// Whether both sides have somebody on them.
    #[func]
    pub(crate) fn both(&self, sides: AnyDictionary, a: i64, b: i64) -> bool {
        crate::calls::hit("GSSimSides.both");
        let (mut on_a, mut on_b) = (false, false);
        for (_, side) in sides.iter_shared() {
            let side = side.try_to_relaxed::<i64>().unwrap_or(0);
            on_a |= side == a;
            on_b |= side == b;
        }
        on_a && on_b
    }

    /// Takes `delta` off every time left in `until`. Returns the keys that ran out, which leave the table.
    #[func]
    pub(crate) fn run_out(&self, until: AnyDictionary, delta: f64) -> VarArray {
        crate::calls::hit("GSSimSides.run_out");
        let rows: Vec<(Variant, f64)> = until
            .iter_shared()
            .map(|(id, left)| (id, left.try_to_relaxed::<f64>().unwrap_or(0.0) - delta))
            .collect();
        let table = until.to_variant();
        let mut over = VarArray::new();
        for (id, left) in rows {
            if left > 0.0 {
                table.call("set", &[id, left.to_variant()]);
            } else {
                table.call("erase", std::slice::from_ref(&id));
                over.push(&id);
            }
        }
        over
    }

    /// How many on [param side] stand and are not watching.
    #[func]
    pub(crate) fn up_on(&self, players: AnyDictionary, sides: AnyDictionary, side: i64) -> i64 {
        crate::calls::hit("GSSimSides.up_on");
        let sides = crate::any_dict::read(sides);
        roster(players)
            .filter(|(id, p)| side_of(&sides, id) == side && self.plays(p))
            .count() as i64
    }

    /// How many stand, the gallery included.
    #[func]
    pub(crate) fn standing(&self, players: AnyDictionary) -> i64 {
        crate::calls::hit("GSSimSides.standing");
        roster(players).filter(|(_, p)| self.stands(p)).count() as i64
    }

    /// How many sides have somebody standing.
    #[func]
    pub(crate) fn teams_standing(&self, players: AnyDictionary, sides: AnyDictionary) -> i64 {
        crate::calls::hit("GSSimSides.teams_standing");
        let sides = crate::any_dict::read(sides);
        roster(players)
            .filter(|(_, p)| self.stands(p))
            .map(|(id, _)| side_of(&sides, &id))
            .collect::<HashSet<_>>()
            .len() as i64
    }

    /// The players whose weapon ticks: one in hand, standing, not watching, and [param also] true when it names a
    /// property. Somebody a shot of this same tick kills is still in it, so the caller asks `is_alive` before each.
    #[func]
    pub(crate) fn armed(&self, players: AnyDictionary, also: StringName) -> VarArray {
        crate::calls::hit("GSSimSides.armed");
        roster(players)
            .filter(|(_, p)| {
                held::<Object>(p, &self.k.weapons).is_some()
                    && self.plays(p)
                    && (also.is_empty() || p.get(&also).booleanize())
            })
            .map(|(_, p)| p.to_variant())
            .collect()
    }

    /// Whether any player's [param flag] is set.
    #[func]
    fn any(&self, players: AnyDictionary, flag: StringName) -> bool {
        crate::calls::hit("GSSimSides.any");
        roster(players).any(|(_, p)| p.get(&flag).booleanize())
    }

    /// The players whose [param flag] is not set.
    #[func]
    pub(crate) fn lacking(&self, players: AnyDictionary, flag: StringName) -> VarArray {
        crate::calls::hit("GSSimSides.lacking");
        roster(players)
            .filter(|(_, p)| !p.get(&flag).booleanize())
            .map(|(_, p)| p.to_variant())
            .collect()
    }

    /// The closest player to [param me] who plays, is on another side than its `team` and has [param also] set.
    #[func]
    fn nearest(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        me: Obj,
        also: StringName,
    ) -> Option<Obj> {
        crate::calls::hit("GSSimSides.nearest");
        let sides = crate::any_dict::read(sides);
        let from = self.feet(&me)?;
        let team: i64 = read(&me, &self.k.team);
        let mut best = None;
        let mut closest = f32::INFINITY;
        for (id, other) in roster(players) {
            if other == me
                || side_of(&sides, &id) == team
                || !self.plays(&other)
                || !(also.is_empty() || other.get(&also).booleanize())
            {
                continue;
            }
            let Some(distance) = self.feet(&other).map(|at| at.distance_to(from)) else {
                continue;
            };
            if distance < closest {
                closest = distance;
                best = Some(other);
            }
        }
        best
    }

    /// Everybody in [param client]'s game but its own player, for the camera that fades the bodies it stands in
    /// (`GSCameraFade.bodies_fn`, bound to the client). A client that declares `_other_players` answers itself.
    #[func]
    fn fade_bodies(mut client: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimSides.fade_bodies");
        if client.has_method("_other_players") {
            return client
                .call("_other_players", &[])
                .try_to::<AnyArray>()
                .map(|bodies| bodies.iter_shared().collect())
                .unwrap_or_default();
        }
        ["game", "playlot"]
            .iter()
            .find_map(|name| crate::game_frame::obj(&client, name).filter(|g| has_players(g)))
            .map(|game| everybody_but(&game, crate::game_frame::obj(&client, "player").as_ref()))
            .unwrap_or_default()
    }

    /// Everybody in [param game] but [param me], as [method fade_bodies], for a camera whose game wires it itself.
    #[func]
    fn game_others(game: Gd<Object>, me: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimSides.game_others");
        everybody_but(&game, Some(&me))
    }

    /// Everybody but [param me], for the camera that fades the bodies it stands in.
    #[func]
    fn others(&self, players: AnyDictionary, me: Variant) -> VarArray {
        crate::calls::hit("GSSimSides.others");
        let me = object(&me);
        roster(players)
            .filter(|(_, p)| Some(p) != me.as_ref())
            .map(|(_, p)| p.to_variant())
            .collect()
    }

    /// Takes the keys from every player whose spectator view is a free camera ([param roaming] is its mode), and gives
    /// them back to the rest. [param views] is the spectator manager's `_views`.
    #[func]
    pub(crate) fn roam(&self, players: AnyDictionary, views: AnyDictionary, roaming: i64) {
        crate::calls::hit("GSSimSides.roam");
        let views = crate::any_dict::read(views);
        for (id, mut p) in roster(players) {
            let off = views
                .get(&id.to_string().to_variant())
                .and_then(|v| object(&v))
                .is_some_and(|v| read::<i64>(&v, &self.k.mode) == roaming);
            if read::<bool>(&p, &self.k.input_off) != off {
                write(&mut p, &self.k.input_off, off);
            }
        }
    }

    /// The first player seated in vehicle [param instance_id]; [param seats] is `GSVehicleRide._rider_vehicle`.
    #[func]
    fn rider_of(
        &self,
        players: AnyDictionary,
        seats: AnyDictionary,
        instance_id: i64,
    ) -> StringName {
        crate::calls::hit("GSSimSides.rider_of");
        let seats = crate::any_dict::read(seats);
        crate::any_dict::read(players)
            .keys_shared()
            .find(|id| side_of(&seats, id) == instance_id)
            .map(|id| StringName::from(&id.to_string()))
            .unwrap_or_default()
    }

    /// Flies every chopper with a player in its pilot's seat for one tick: the keys onto a new [param made] command, the
    /// lean into its `meta` under [param lean], and the chassis driven. [param drops] is how long since each chopper last
    /// dropped a crate; returned are `[chopper, player]` for those whose pilot asks for one after [param every] seconds,
    /// none when that is negative.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fly(
        &self,
        players: AnyDictionary,
        seats: AnyDictionary,
        vehicles: AnyDictionary,
        mut made: Obj,
        lean: StringName,
        mut drops: VarDictionary,
        drop_button: i64,
        every: f64,
        delta: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimSides.fly");
        let k = &self.k;
        let seats = crate::any_dict::read(seats);
        let vehicles = crate::any_dict::read(vehicles);
        let mut out = VarArray::new();
        for (_, player) in roster(players) {
            if !read::<bool>(&player, &k.riding) {
                continue;
            }
            let rider = player.get(&k.player_id);
            let instance = side_of(&seats, &rider);
            let Some(mut copter) = (instance != 0)
                .then(|| vehicles.get(instance))
                .flatten()
                .and_then(|v| object(&v))
            else {
                continue;
            };
            if !read::<bool>(&copter, &k.alive) || held::<Object>(&copter, &k.node).is_none() {
                continue;
            }
            // Only the pilot flies it. A passenger in the other seat is holding a rifle.
            if !self.pilots(&copter, &rider) {
                continue;
            }
            let Some(mut command) = object(&made.call(&k.new, &[])) else {
                continue;
            };
            let pending = held::<Object>(&player, &k.controller)
                .and_then(|c| held::<Object>(&c, &k.current_command));
            let mut buttons = 0;
            if let Some(pending) = &pending {
                buttons = read::<i64>(pending, &k.buttons);
                let on = |bit: i64| f64::from(u8::from(buttons & bit != 0));
                let turn: Vector2 = read(pending, &k.turn);
                // Jump climbs and crouch descends: the collective is the one control that is not where a player
                // expects it, so the two keys that already mean up and down keep meaning that.
                write(&mut command, &k.throttle, on(JUMP) - on(CROUCH));
                write(&mut command, &k.steer, f64::from(turn.x).clamp(-1.0, 1.0));
                write(&mut command, &k.brake, on(WALK));
                write(&mut command, &k.aim_yaw, read::<f64>(pending, &k.yaw));
                write(&mut command, &k.aim_pitch, read::<f64>(pending, &k.pitch));
                let leaning = Vector2::new(0.0, turn.y.clamp(-1.0, 1.0));
                if let Ok(mut meta) = copter.get(&k.meta).try_to::<VarDictionary>() {
                    meta.set(&lean, leaning);
                }
            }
            write(&mut copter, &k.command, command.to_variant());
            // The chassis is the vehicle's own script, and a game may replace its `drive`.
            if let Some(mut chassis) = held::<Object>(&copter, &k.chassis) {
                chassis.call(&k.drive, &[command.to_variant(), delta.to_variant()]);
            }
            if every < 0.0 || pending.is_none() {
                continue;
            }
            let since = drops
                .get(instance)
                .and_then(|v| v.try_to_relaxed::<f64>().ok())
                .unwrap_or(0.0)
                + delta;
            drops.set(instance, since);
            if since >= every && buttons & drop_button != 0 {
                out.push(&varray![&copter, &player].to_variant());
            }
        }
        out
    }
}

impl GSSimSides {
    fn pilots(&self, copter: &Obj, rider: &Variant) -> bool {
        let Ok(seated) = copter.get(&self.k.occupants).try_to::<AnyDictionary>() else {
            return false;
        };
        let rider = rider.to_string();
        crate::any_dict::read(seated)
            .iter_shared()
            .find(|(_, who)| who.to_string() == rider)
            .is_some_and(|(seat, _)| seat.to_string() == PILOT)
    }
}
