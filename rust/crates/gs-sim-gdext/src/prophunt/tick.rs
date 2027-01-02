//! `GSSimPropTick`: what `PhGame`'s tick asks of everybody in the round, one call a question however many are in it.
//!
//! State is written here; whatever a rule must answer (a taunt played, somebody dead in the void) comes back as ids.

use crate::roster_tick::{field, put};
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_brain::num::lerpf;

/// The body of somebody whose controller has no tunables.
const RADIUS: f64 = 0.35;
const HEIGHT: f64 = 1.8;

/// `GSFpsCommand`'s user buttons, each with what it asks of a gun (`GSWeaponCommand`).
const GUN_BUTTONS: [(i64, i64); 3] = [(1 << 5, 1 << 0), (1 << 6, 1 << 1), (1 << 7, 1 << 2)];
/// `GSWeaponCommand.BUTTON_AIM`.
const AIM: i64 = 1 << 8;

type Obj = Gd<Object>;

macro_rules! names {
    ($($name:ident),* $(,)?) => {
        struct Names { $($name: StringName),* }
        impl Default for Names {
            fn default() -> Self {
                Self { $($name: StringName::from(stringify!($name))),* }
            }
        }
    };
}

names!(
    _state,
    aiming,
    alive,
    auto_after,
    auto_radius,
    buttons,
    controller,
    cooldown,
    current_command,
    crouch_fraction,
    crouch_height,
    disguise,
    health,
    marked,
    pitch,
    points,
    position,
    radius,
    reveal_paid,
    reveal_ready_at,
    reveal_wait,
    set_aside,
    slot,
    stand_height,
    state,
    taunt_meter,
    tunables,
    velocity,
    wanted_slot,
    watching,
    weapon_command,
    weapon_command_last,
    weapons,
    yaw,
);

impl Names {
    fn object(&self, on: &Obj, name: &StringName) -> Option<Obj> {
        field::<Option<Obj>>(on, name).flatten()
    }

    fn alive(&self, player: &Obj) -> bool {
        self.object(player, &self.health)
            .is_none_or(|health| field(&health, &self.alive).unwrap_or(true))
    }

    /// Alive and not watching the round.
    fn plays(&self, player: &Obj) -> bool {
        !field::<bool>(player, &self.watching).unwrap_or(false) && self.alive(player)
    }

    fn state(&self, player: &Obj) -> Option<Obj> {
        self.object(&self.object(player, &self.controller)?, &self.state)
    }

    fn disguised(&self, player: &Obj) -> bool {
        self.object(player, &self.disguise)
            .is_some_and(|disguise| super::world::requests::hidden(&disguise))
    }

    /// How wide and how tall somebody is to a toy.
    fn body(&self, player: &Obj, state: &Obj) -> (f64, f64) {
        let tunables = self
            .object(player, &self.controller)
            .and_then(|controller| self.object(&controller, &self.tunables));
        let Some(tunables) = tunables else {
            return (RADIUS, HEIGHT);
        };
        let read = |name, or| field::<f64>(&tunables, name).unwrap_or(or);
        let crouch = field(state, &self.crouch_fraction).unwrap_or(0.0);
        let height = lerpf(
            read(&self.stand_height, HEIGHT),
            read(&self.crouch_height, HEIGHT),
            crouch,
        );
        (read(&self.radius, RADIUS), height)
    }
}

fn everyone(players: &AnyDictionary) -> impl Iterator<Item = (Variant, Obj)> + '_ {
    players
        .iter_shared()
        .filter_map(|(id, player)| Some((id, player.try_to::<Obj>().ok()?)))
}

/// The players of `side`.
fn of_side(players: &AnyDictionary, sides: &AnyDictionary, side: i64) -> Vec<(Variant, Obj)> {
    everyone(players)
        .filter(|(id, _)| {
            sides
                .get(id)
                .and_then(|s| s.try_to_relaxed::<i64>().ok())
                .unwrap_or(0)
                == side
        })
        .collect()
}

fn number(row: &VarDictionary, key: &str) -> f64 {
    row.get(key)
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(0.0)
}

/// The round's questions about everybody in it.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropTick {
    n: Names,
}

#[godot_api]
impl GSSimPropTick {
    /// Everybody pushes the loose toys of [param toys] they walk into.
    #[func]
    pub(crate) fn toys(&self, players: AnyDictionary, mut toys: Gd<Object>) {
        crate::calls::hit("GSSimPropTick.toys");
        let mut feet = PackedVector3Array::new();
        let mut velocities = PackedVector3Array::new();
        let mut radii = PackedFloat64Array::new();
        let mut heights = PackedFloat64Array::new();
        for (_, player) in everyone(&players) {
            if !self.n.plays(&player) {
                continue;
            }
            let Some(state) = self.n.state(&player) else {
                continue;
            };
            let (radius, height) = self.n.body(&player, &state);
            feet.push(crate::fps_state::field::<Vector3>(&state, "position").unwrap_or_default());
            velocities
                .push(crate::fps_state::field::<Vector3>(&state, "velocity").unwrap_or_default());
            radii.push(radius);
            heights.push(height);
        }
        if feet.is_empty() {
            return;
        }
        crate::toy_box::push_all(&mut toys, &feet, &velocities, &radii, &heights);
    }

    /// Who of [param side] stood still until a taunt is due at [param now]. Keeps [param taunts]' own clocks (gs-props'
    /// [code]GSPropTaunts[/code]) and everybody's meter, which reads 0 without [param shown].
    #[func]
    pub(crate) fn taunts(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        side: i64,
        taunts: Gd<Object>,
        now: f64,
        shown: bool,
    ) -> VarArray {
        crate::calls::hit("GSSimPropTick.taunts");
        let mut out = VarArray::new();
        let Some(mut clocks) = field::<VarDictionary>(&taunts, &self.n._state) else {
            return out;
        };
        let after: f64 = field(&taunts, &self.n.auto_after).unwrap_or(0.0);
        let reach: f64 = field(&taunts, &self.n.auto_radius).unwrap_or(0.0);
        let cooldown: f64 = field(&taunts, &self.n.cooldown).unwrap_or(0.0);
        for (id, mut player) in of_side(&players, &sides, side) {
            if !self.n.plays(&player) {
                continue;
            }
            let at: Vector3 = self
                .n
                .state(&player)
                .and_then(|state| crate::fps_state::field(&state, "position"))
                .unwrap_or_default();
            let clock = clocks
                .get(&id)
                .and_then(|row| row.try_to::<VarDictionary>().ok());
            let mut clock = match clock {
                Some(row) if !row.is_empty() => row,
                _ => {
                    let mut row = VarDictionary::new();
                    row.set("anchor", at);
                    row.set("since", now);
                    row.set("last", f64::NEG_INFINITY);
                    row.set("length", 0.0);
                    clocks.set(&id, &row);
                    row
                }
            };
            let anchor: Vector3 = clock
                .get("anchor")
                .and_then(|v| v.try_to().ok())
                .unwrap_or(at);
            if f64::from(anchor.distance_to(at)) > reach {
                clock.set("anchor", at);
                clock.set("since", now);
            }
            let still = (now - number(&clock, "since")).max(0.0);
            let meter = if after > 0.0 {
                (still / after).clamp(0.0, 1.0)
            } else {
                0.0
            };
            put(
                &mut player,
                &self.n.taunt_meter,
                if shown { meter } else { 0.0 },
            );
            let quiet = number(&clock, "last") + number(&clock, "length") + cooldown <= now;
            if after > 0.0 && meter >= 1.0 && quiet {
                out.push(&id);
            }
        }
        out
    }

    /// How long everybody of [param side] waits to show themselves, and the points of whoever stays shown: [param rate]
    /// a whole second for at most [param cap] seconds (0 for no end).
    #[func]
    pub(crate) fn reveals(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        side: i64,
        now: f64,
        delta: f64,
        pay: Vector2,
    ) {
        crate::calls::hit("GSSimPropTick.reveals");
        let (cap, rate) = (f64::from(pay.x), f64::from(pay.y));
        for (_, mut player) in of_side(&players, &sides, side) {
            let disguised = self.n.disguised(&player);
            let ready: f64 = field(&player, &self.n.reveal_ready_at).unwrap_or(0.0);
            let wait = if disguised {
                (ready - now).max(0.0)
            } else {
                0.0
            };
            if field(&player, &self.n.reveal_wait) != Some(wait) {
                put(&mut player, &self.n.reveal_wait, wait);
            }
            if disguised || player.get(&self.n.set_aside).is_nil() || !self.n.alive(&player) {
                continue;
            }
            let before: f64 = field(&player, &self.n.reveal_paid).unwrap_or(0.0);
            let mut paid = before + delta;
            if cap > 0.0 {
                paid = paid.min(cap);
            }
            put(&mut player, &self.n.reveal_paid, paid);
            let whole = paid.floor() - before.floor();
            if whole > 0.0 {
                let earned = (whole * rate).round() as i64;
                crate::roster_tick::add(&mut player, &self.n.points, earned);
            }
        }
    }

    /// [`Self::beacons`] from the round's own numbers: `left` seconds of it remain, `late` (0 = never) is when marks start and
    /// `few` how few hidden start them. `remote` is a client's count of the hidden, which it cannot see all of; negative here.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn give_away(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        side: i64,
        live: bool,
        left: f64,
        late: f64,
        few: i64,
        remote: i64,
    ) {
        crate::calls::hit("GSSimPropTick.give_away");
        let due = late > 0.0 && left <= late;
        if remote >= 0 {
            let always = due || (few > 0 && remote <= few);
            self.beacons(players, sides, side, live && remote > 0, always, 0);
        } else {
            self.beacons(players, sides, side, live, due, few);
        }
    }

    /// Marks everybody of [param side] still in it, while [param always], or while at most [param few] of them are left.
    /// [param live] is whether marks are given at all.
    #[func]
    fn beacons(
        &self,
        players: AnyDictionary,
        sides: AnyDictionary,
        side: i64,
        live: bool,
        always: bool,
        few: i64,
    ) {
        crate::calls::hit("GSSimPropTick.beacons");
        let of_it = of_side(&players, &sides, side);
        let plays: Vec<bool> = of_it
            .iter()
            .map(|(_, player)| self.n.plays(player))
            .collect();
        let left = plays.iter().filter(|&&p| p).count() as i64;
        let on = live && left > 0 && (always || left <= few);
        for ((_, mut player), plays) in of_it.into_iter().zip(plays) {
            let mark = on && plays;
            if field(&player, &self.n.marked) != Some(mark) {
                put(&mut player, &self.n.marked, mark);
            }
        }
    }

    /// Writes the weapon command of every armed player in play and answers them, in the order of [param players].
    #[func]
    pub(crate) fn triggers(&self, players: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimPropTick.triggers");
        let mut out = VarArray::new();
        for (_, player) in everyone(&players) {
            if self.n.object(&player, &self.n.weapons).is_none() || !self.n.plays(&player) {
                continue;
            }
            out.push(&player);
            self.command(player);
        }
        out
    }

    /// Writes [param player]'s `weapon_command` from the buttons pending for them. The two command objects take turns:
    /// a gun compares the one it is given with the one before.
    #[func]
    fn command(&self, mut player: Gd<Object>) {
        crate::calls::hit("GSSimPropTick.command");
        let n = &self.n;
        let (Some(last), Some(mut command)) = (
            n.object(&player, &n.weapon_command),
            n.object(&player, &n.weapon_command_last),
        ) else {
            return;
        };
        put(&mut player, &n.weapon_command_last, last);
        put(&mut player, &n.weapon_command, command.clone());
        let (mut buttons, mut yaw, mut pitch, mut slot) = (0_i64, 0.0_f64, 0.0_f64, 0_i64);
        let pending = n
            .object(&player, &n.controller)
            .and_then(|controller| n.object(&controller, &n.current_command));
        if let Some(pending) = pending {
            let pressed: i64 = field(&pending, &n.buttons).unwrap_or(0);
            for (key, does) in GUN_BUTTONS {
                if pressed & key != 0 {
                    buttons |= does;
                }
            }
            if field(&player, &n.aiming).unwrap_or(false) {
                buttons |= AIM;
            }
            yaw = field(&pending, &n.yaw).unwrap_or(0.0);
            pitch = field(&pending, &n.pitch).unwrap_or(0.0);
            slot = field(&player, &n.wanted_slot).unwrap_or(0);
        }
        put(&mut command, &n.buttons, buttons);
        put(&mut command, &n.yaw, yaw);
        put(&mut command, &n.pitch, pitch);
        put(&mut command, &n.slot, slot);
    }

    /// How many of [param side] still play.
    #[func]
    pub(crate) fn left(&self, players: AnyDictionary, sides: AnyDictionary, side: i64) -> i64 {
        crate::calls::hit("GSSimPropTick.left");
        let of_it = of_side(&players, &sides, side);
        of_it
            .iter()
            .filter(|(_, player)| self.n.plays(player))
            .count() as i64
    }

    /// Who stands below [param floor].
    #[func]
    pub(crate) fn fallen(&self, players: AnyDictionary, floor: f64) -> VarArray {
        crate::calls::hit("GSSimPropTick.fallen");
        let mut out = VarArray::new();
        for (id, player) in everyone(&players) {
            let feet: Option<Vector3> = self
                .n
                .state(&player)
                .and_then(|state| crate::fps_state::field(&state, "position"));
            if feet.is_some_and(|feet| f64::from(feet.y) < floor) && self.n.plays(&player) {
                out.push(&id);
            }
        }
        out
    }
}
