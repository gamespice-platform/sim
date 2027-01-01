//! game-zombie-zone's survivor after a move (`ZzPlayer._on_simulated`): the ride, the map's push and gravity, the
//! downed root, water and ladders, and the wading slowdown, connected to `GSFpsController.simulated` itself, so a
//! stock tick runs no script of the survivor's. A hook a game overrode (`_ride`, `_volume_forces`, `_downed_tick`)
//! is called where the stock rule would run.

use godot::builtin::Aabb;
use godot::prelude::*;

use crate::mode_switch::{self, AIR, GROUND, NOCLIP, columns};
use crate::zz_own;

/// `zz_after_move_lane.gd`.
const FORCES: i64 = 1;
const LADDERS: i64 = 2;
const WATER: i64 = 4;
const ALL: i64 = 7;
/// Room past every box, more than float rounding.
const PAD: f64 = 0.1;
/// No survivor's eyes are higher, whatever its class stands.
const MIN_HEIGHT: f64 = 1.9;

/// `ZzPlayerState.WaterLevel.NONE` and `.EYES` come with the bind.
struct Bound {
    player: Gd<Object>,
    life_down: i64,
    crawl_speed_min: f64,
    crawl_hold: i64,
    water_none: i64,
    water_eyes: i64,
    wading: StringName,
    busy: StringName,
    swim_subclass: bool,
    ladder_subclass: bool,
    own_ride: bool,
    own_forces: bool,
    own_downed: bool,
    own_before: bool,
}

/// The map's mechanics as the survivor reaches them: `native` is its own GameSpice Sim twin, asked straight while the
/// script says none of the wrappers again.
struct Mechanics {
    script: Gd<Object>,
    native: Option<Gd<Object>>,
    /// Whether `ladder_boxes` is the stock one, which builds its list once.
    stock_ladders: bool,
}

impl Mechanics {
    fn new(script: Gd<Object>) -> Self {
        let stock = !zz_own::says_again(&script, &["carry", "push_at", "gravity_at", "pose_at"]);
        let native = stock
            .then(|| script.get("native").try_to::<Gd<Object>>().ok())
            .flatten();
        let stock_ladders = !zz_own::says_again(&script, &["ladder_boxes"]);
        Self {
            script,
            native,
            stock_ladders,
        }
    }

    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "volumes"
    ))]
    fn core(&self) -> Option<Gd<crate::zz::mechanics::GSSimZzMechanics>> {
        self.native.as_ref()?.clone().try_cast().ok()
    }

    fn carry(&mut self, ground: i64, from: Vector3, tick: i64) -> Vector3 {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "volumes"
        ))]
        if let Some(native) = self.core() {
            return crate::zz::mechanics::GSSimZzMechanics::carry(
                native,
                self.script.clone(),
                ground,
                from,
                tick,
            );
        }
        self.ask("carry", "carry", vslice![ground, from, tick])
            .try_to()
            .unwrap_or_default()
    }

    fn push(&mut self, at: Vector3, height: f64) -> Vector3 {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "volumes"
        ))]
        if let Some(native) = self.core() {
            return crate::zz::mechanics::GSSimZzMechanics::push_at(
                native,
                self.script.clone(),
                at,
                height,
            );
        }
        self.ask("push_at", "push_at", vslice![at, height])
            .try_to()
            .unwrap_or_default()
    }

    fn gravity(&mut self, at: Vector3, height: f64) -> f64 {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "volumes"
        ))]
        if let Some(native) = self.core() {
            return crate::zz::mechanics::GSSimZzMechanics::gravity_at(
                native,
                self.script.clone(),
                at,
                height,
            );
        }
        self.ask("gravity_at", "gravity_at", vslice![at, height])
            .try_to_relaxed()
            .unwrap_or(1.)
    }

    /// The method `named` of the script, or `method` of its twin with the script as the owner.
    fn ask(&mut self, named: &str, method: &str, with: &[Variant]) -> Variant {
        match self.native.as_mut() {
            Some(native) => {
                let mut all = vec![self.script.to_variant()];
                all.extend_from_slice(with);
                native.call(method, &all)
            }
            None => self.script.call(named, with),
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzAfterMove {
    bound: Option<Bound>,
    /// The mechanics and motor last seen, and the modifier indices read from the motor.
    mechanics: Option<Mechanics>,
    /// The mechanics the ladder's boxes were read from.
    laddered: Option<InstanceId>,
    /// `mechanics_fn` as last seen, and the game it reads the map of when it is the stock `_mechanics_of_map`.
    source: Option<(Callable, Option<Gd<Object>>)>,
    motor: Option<InstanceId>,
    wading: i64,
    busy: i64,
}

fn int(of: &Gd<Object>, name: &str) -> i64 {
    of.get(name).try_to_relaxed::<i64>().unwrap_or(0)
}

fn number(of: &Gd<Object>, name: &str) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

fn object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    of.get(name).try_to::<Gd<Object>>().ok()
}

fn modified(state: &Gd<Object>, index: i64) -> bool {
    state
        .get("modifiers")
        .try_to::<Array<Vector2i>>()
        .is_ok_and(|held| held.iter_shared().any(|m| i64::from(m.x) == index))
}

/// `AfterMove.near`: which kinds of volume are near a body at [param at]. The lane reads its boxes in script once a
/// map; the question itself is one call of the native set.
fn near(
    lane: &mut Gd<Object>,
    mechanics: Option<&Gd<Object>>,
    at: Vector3,
    tunables: &Gd<Object>,
    swim: &Gd<Object>,
    ladder: &Gd<Object>,
) -> i64 {
    let id = mechanics.map_or(0, |m| m.instance_id().to_i64());
    let ladders = ladder
        .get("volumes")
        .try_to::<Array<Aabb>>()
        .unwrap_or_default();
    let toggles = lane
        .get("_toggles")
        .try_to::<VarArray>()
        .unwrap_or_default();
    if id != int(lane, "_mechanics_id")
        || ladders.len() as i64 != int(lane, "_ladder_count")
        || toggles.len() as i64 != int(lane, "_toggle_count")
    {
        let mechanics = mechanics.map_or(Variant::nil(), |m| m.to_variant());
        lane.call("_read", &[mechanics, id.to_variant(), ladders.to_variant()]);
    }
    if lane.get("_scripted").booleanize() {
        return ALL;
    }
    let Some(mut set) = object(lane, "_set") else {
        return ALL;
    };
    let side = (number(tunables, "radius") + number(ladder, "reach") + PAD) as f32;
    let up = (number(tunables, "stand_height")
        .max(number(swim, "waist"))
        .max(MIN_HEIGHT)
        + PAD) as f32;
    let (high, low) = (
        Vector3::new(side, up, side),
        Vector3::new(side, PAD as f32, side),
    );
    #[cfg(feature = "volumes")]
    if let Ok(native) = set.clone().try_cast::<crate::volumes::GSSimVolumes>() {
        return native.bind().bits(at, high, low);
    }
    set.call(
        "near_bits",
        &[at.to_variant(), high.to_variant(), low.to_variant()],
    )
    .try_to()
    .unwrap_or(ALL)
}

#[godot_api]
impl GSSimZzAfterMove {
    /// Binds [param player]. [param with]: life down, crawl speed, crawl hold ticks, water none, water eyes, the
    /// wading and busy modifiers, then whether swim and ladder are subclasses and whether the player overrides
    /// `_ride`, `_volume_forces`, `_downed_tick`, `_before_tick`.
    #[func]
    fn bind(&mut self, player: Gd<Object>, with: VarArray) {
        crate::calls::hit("GSSimZzAfterMove.bind");
        let at = |i: usize| with.get(i).unwrap_or_default();
        let whole = |i: usize| at(i).try_to_relaxed::<i64>().unwrap_or(0);
        self.bound = Some(Bound {
            player,
            life_down: whole(0),
            crawl_speed_min: at(1).try_to_relaxed::<f64>().unwrap_or(0.0),
            crawl_hold: whole(2),
            water_none: whole(3),
            water_eyes: whole(4),
            wading: at(5).try_to_relaxed::<StringName>().unwrap_or_default(),
            busy: at(6).try_to_relaxed::<StringName>().unwrap_or_default(),
            swim_subclass: at(7).booleanize(),
            ladder_subclass: at(8).booleanize(),
            own_ride: at(9).booleanize(),
            own_forces: at(10).booleanize(),
            own_downed: at(11).booleanize(),
            own_before: at(12).booleanize(),
        });
        self.motor = None;
        self.mechanics = None;
        self.laddered = None;
        self.source = None;
    }

    /// The controller's `before_fn`: the movers posed for [param tick] before the move.
    #[func]
    pub(crate) fn before(&mut self, tick: i64) {
        crate::calls::hit("GSSimZzAfterMove.before");
        let Some(b) = self.bound.as_ref() else { return };
        let mut player = b.player.clone();
        if b.own_before {
            player.call("_before_tick", &[tick.to_variant()]);
            return;
        }
        self.read_mechanics(&player);
        if let Some(mech) = self.mechanics.as_mut() {
            #[cfg(all(
                feature = "zombie",
                feature = "figure",
                feature = "present",
                feature = "volumes"
            ))]
            if let Some(native) = mech.core() {
                crate::zz::mechanics::GSSimZzMechanics::pose(native, mech.script.clone(), tick);
                return;
            }
            mech.ask("pose_at", "pose", &[tick.to_variant()]);
        }
    }

    /// `near` for a check: the kinds of volume near [param at].
    #[func]
    fn near(
        &self,
        mut lane: Gd<Object>,
        mechanics: Variant,
        at: Vector3,
        tunables: Gd<Object>,
        swim: Gd<Object>,
        ladder: Gd<Object>,
    ) -> i64 {
        crate::calls::hit("GSSimZzAfterMove.near");
        let mechanics = mechanics.try_to::<Gd<Object>>().ok();
        near(&mut lane, mechanics.as_ref(), at, &tunables, &swim, &ladder)
    }

    /// Once per simulated tick, after the move, a replay's included.
    #[func]
    fn step(&mut self, tick: i64, state: Gd<Object>) {
        crate::calls::hit("GSSimZzAfterMove.step");
        let Some(b) = self.bound.as_ref() else { return };
        let mut player = b.player.clone();
        let Some(controller) = object(&player, "controller") else {
            return;
        };
        let Some(mut motor) = object(&controller, "motor") else {
            return;
        };
        let Some(tunables) = object(&controller, "tunables") else {
            return;
        };
        let (Some(mut swim), Some(mut ladder)) =
            (object(&player, "swim"), object(&player, "ladder"))
        else {
            return;
        };
        if self.motor != Some(motor.instance_id()) {
            self.motor = Some(motor.instance_id());
            let mut index = |id: &StringName| {
                motor
                    .call("modifier_index", &[id.to_variant()])
                    .try_to_relaxed::<i64>()
                    .unwrap_or(-1)
            };
            self.wading = index(&b.wading);
            self.busy = index(&b.busy);
        }
        self.read_mechanics(&player);
        let Some(b) = self.bound.as_ref() else { return };
        let script = self.mechanics.as_ref().map(|m| m.script.clone());
        let mech_variant = script.as_ref().map_or(Variant::nil(), |m| m.to_variant());

        // The ride: somebody standing on a mover goes where it goes.
        if b.own_ride {
            player.call(
                "_ride",
                &[tick.to_variant(), state.to_variant(), mech_variant.clone()],
            );
        } else if let Some(mech) = self.mechanics.as_mut() {
            let ground = crate::fps_state::value::<i64>(&state, "ground_id");
            if let Some(at) = columns(&state).filter(|c| c.mode == GROUND && ground != 0) {
                let from = player
                    .get("position")
                    .try_to::<Vector3>()
                    .unwrap_or(at.position);
                let moved = mech.carry(ground, from, tick);
                if moved != Vector3::ZERO {
                    let to = at.position + moved;
                    state.clone().set("position", &to.to_variant());
                    player.set("global_position", &to.to_variant());
                }
            }
        }

        // The ladder boxes are one list a map, refilled in place: read again for another map, or while unbuilt.
        let seen = script.as_ref().map(|m| m.instance_id());
        if let Some(mech) = self.mechanics.as_mut() {
            let unread = ladder
                .get("volumes")
                .try_to::<Array<Aabb>>()
                .map_or(true, |v| v.is_empty())
                && !(mech.stock_ladders && mech.script.get("_ladders_built").booleanize());
            if seen != self.laddered || unread {
                #[cfg(feature = "zombie")]
                let boxes = crate::zz_asks::ladder_boxes(&mut mech.script);
                #[cfg(not(feature = "zombie"))]
                let boxes = mech.script.call("ladder_boxes", &[]);
                ladder.set("volumes", &boxes);
            }
        }
        self.laddered = seen;

        let Some(at) = columns(&state) else { return };
        let near = match object(&player, "after_move") {
            Some(mut lane) => near(
                &mut lane,
                script.as_ref(),
                at.position,
                &tunables,
                &swim,
                &ladder,
            ),
            None => ALL,
        };

        if near & FORCES != 0 {
            if b.own_forces {
                player.call(
                    "_volume_forces",
                    &[state.to_variant(), mech_variant.clone()],
                );
            } else if let Some(mech) = self.mechanics.as_mut() {
                volume_forces(&player, mech, &mut motor, &tunables, &state);
            }
        }

        if b.own_downed {
            player.call("_downed_tick", &[state.to_variant()]);
        } else {
            self.downed(&mut player, &mut motor, &state);
        }

        let Some(b) = self.bound.as_ref() else { return };
        if near & WATER != 0 {
            if b.swim_subclass {
                // A subclass may override `update` itself; the base one comes back to the native switch.
                swim.call("update", &[motor.to_variant(), state.to_variant()]);
            } else {
                mode_switch::enter_water(swim.clone(), motor.clone(), &state, NOCLIP);
            }
        }
        if near & LADDERS != 0
            && let Some(cmd) = object(&controller, "current_command")
        {
            let yaw = columns(&state).map_or(0.0, |c| c.yaw).to_radians() as f32;
            let walk = cmd.get("move").try_to::<Vector2>().unwrap_or(Vector2::ZERO);
            let forward = Vector3::new(-yaw.sin(), 0.0, -yaw.cos());
            let right = Vector3::new(yaw.cos(), 0.0, -yaw.sin());
            let wish = (right * walk.x + forward * walk.y).normalized_or_zero();
            ladder.set("wish", &wish.to_variant());
        }
        if b.ladder_subclass {
            // A subclass may override `update` itself; the base one comes back to the native switch.
            ladder.call("update", &[motor.to_variant(), state.to_variant()]);
        } else {
            mode_switch::enter_ladder(ladder.clone(), motor.clone(), &state, NOCLIP);
        }

        let Some(at) = columns(&state) else { return };
        let level = if near & WATER != 0 {
            let eye = zz_own::eye_position(&player, &state);
            zz_own::level_at(&mut player, at.position, eye, &swim, b.water_none)
        } else {
            b.water_none
        };
        if int(&player, "water_level") != level {
            player.set("water_level", &level.to_variant());
        }
        let under = level == b.water_eyes;
        if player.get("submerged").booleanize() != under {
            player.set("submerged", &under.to_variant());
        }
        // Waist-deep water too shallow to float in is waded too.
        let wading = level != b.water_none && at.mode != int(&swim, "mode_id");
        let has = modified(&state, self.wading);
        if wading && !has {
            motor.call("add_modifier", &[state.to_variant(), b.wading.to_variant()]);
        } else if !wading && has {
            motor.call(
                "remove_modifier",
                &[state.to_variant(), b.wading.to_variant()],
            );
        }
    }
}

impl GSSimZzAfterMove {
    /// What `mechanics_fn` gives now: the stock one (`ZzGame._mechanics_of_map`) is the map's, read without a call.
    fn read_mechanics(&mut self, player: &Gd<Object>) {
        let fn_now = player
            .get("mechanics_fn")
            .try_to::<Callable>()
            .ok()
            .filter(Callable::is_valid);
        let script = fn_now.and_then(|f| {
            if self.source.as_ref().is_none_or(|(seen, _)| *seen != f) {
                let game = f.object().filter(|game| {
                    f.method_name().is_some_and(|n| n == "_mechanics_of_map")
                        && !zz_own::says_again(game, &["_mechanics_of_map"])
                });
                self.source = Some((f.clone(), game));
            }
            match self.source.as_ref().and_then(|(_, game)| game.as_ref()) {
                Some(game) => object(game, "map").and_then(|map| object(&map, "mechanics")),
                None => f.call(&[]).try_to::<Gd<Object>>().ok(),
            }
        });
        match script {
            None => self.mechanics = None,
            Some(script) => {
                if self
                    .mechanics
                    .as_ref()
                    .is_none_or(|m| m.script.instance_id() != script.instance_id())
                {
                    self.mechanics = Some(Mechanics::new(script));
                }
            }
        }
    }

    /// A downed survivor who may not crawl with what they hold is rooted (BUSY), on every end that simulates them.
    fn downed(&self, player: &mut Gd<Object>, motor: &mut Gd<Object>, state: &Gd<Object>) {
        let Some(b) = self.bound.as_ref() else { return };
        let Some(at) = columns(state) else { return };
        let down = int(player, "life") == b.life_down;
        let speed = f64::from(Vector2::new(at.velocity.x, at.velocity.z).length());
        let was = int(player, "_crawl_ticks");
        let ticks = if down && speed > b.crawl_speed_min {
            b.crawl_hold
        } else {
            (was - 1).max(0)
        };
        if ticks != was {
            player.set("_crawl_ticks", &ticks.to_variant());
        }
        // `can_crawl_now` is the downed rules' answer, asked only of somebody down.
        let root = down && !zz_own::can_crawl_now(player);
        if root && !modified(state, self.busy) {
            let added = motor
                .call("add_modifier", &[state.to_variant(), b.busy.to_variant()])
                .booleanize();
            player.set("_rooted", &added.to_variant());
        } else if !root && player.get("_rooted").booleanize() {
            player.set("_rooted", &false.to_variant());
            motor.call(
                "remove_modifier",
                &[state.to_variant(), b.busy.to_variant()],
            );
        }
    }
}

/// `ZzPlayer._volume_forces`: the map's push and gravity volumes, on every end that simulates the survivor.
fn volume_forces(
    player: &Gd<Object>,
    mech: &mut Mechanics,
    motor: &mut Gd<Object>,
    tunables: &Gd<Object>,
    state: &Gd<Object>,
) {
    let Some(at) = columns(state) else { return };
    if at.mode == NOCLIP {
        return;
    }
    let height = number(tunables, "stand_height");
    let push = mech.push(at.position, height);
    let mut velocity = at.velocity;
    let mut mode = at.mode;
    let mut changed = false;
    if push != Vector3::ZERO {
        let dir = push.normalized_or_zero();
        let along = velocity.dot(dir);
        if along < push.length() {
            velocity += dir * (push.length() - along);
            changed = true;
            if velocity.y > 0.0 && mode == GROUND {
                state.clone().set("velocity", &velocity.to_variant());
                motor.call("set_mode", &[state.to_variant(), AIR.to_variant()]);
                mode = AIR;
                velocity = columns(state).map_or(velocity, |c| c.velocity);
            }
        }
    }
    let scale = mech.gravity(at.position, height);
    if scale != 1.0 && mode == AIR {
        let rate = int(player, "tick_rate").max(1) as f64;
        velocity.y += (number(tunables, "gravity") * (1.0 - scale) / rate) as f32;
        changed = true;
    }
    if changed {
        state.clone().set("velocity", &velocity.to_variant());
    }
}
