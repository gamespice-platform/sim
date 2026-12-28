//! `GSSimPlaylotTick`: the loops of game-playlot's tick, one call a stage. Scripts are only called back for what
//! happens (a removal, a door arriving, lava), never for a row that has nothing to do.
//!
//! Every method takes `&self` and no borrow is held across a call into a script, so what a script does there may call back in.

use std::cell::RefCell;
use std::collections::HashMap;

use godot::builtin::{Aabb, AnyArray, AnyDictionary};
use godot::classes::{Node3D, RigidBody3D, Script};
use godot::prelude::*;
use gs_sim_playlot::is_equal_approx;

use super::{child, flag, number, object, rows, state_of, vector};

/// `GSFpsState.Mode.GROUND`.
const MODE_GROUND: i64 = 0;
/// `GSPropBuoyancy.RISE_SPEED`, m/s.
const RISE_SPEED: f64 = 2.0;

/// One liquid box and what it is made of.
struct Liquid {
    area: Aabb,
    /// `PlaylotMaterials.surface(material)`, nil for none.
    surface: Variant,
}

#[derive(Default)]
struct State {
    /// The list the cached liquids were read from.
    source: Variant,
    source_len: usize,
    liquids: Vec<Liquid>,
    /// Props found asleep and out of every liquid's reach, at the position they were found.
    dry: HashMap<i64, Vector3>,
    /// Instance id to seconds spent burning.
    melting: HashMap<i64, f64>,
    /// Senses candidates, reused tick to tick.
    pool: Vec<Gd<Object>>,
    /// The waves' own candidates: the spawner holds these, not the senses' rows.
    wave_pool: Vec<Gd<Object>>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotTick {
    state: RefCell<State>,
    _base: Base<RefCounted>,
}

/// `PlaylotProp.extent_of`.
fn extent_of(def: &Gd<Object>) -> Vector3 {
    let meta = def.get("meta").try_to::<AnyDictionary>().ok();
    let raw = meta
        .and_then(|m| m.get("extent"))
        .and_then(|v| v.try_to::<AnyArray>().ok());
    match raw {
        Some(values) if values.len() == 3 => {
            let side = |at: usize| number(&values.at(at)).unwrap_or(0.0).max(0.05) as f32;
            Vector3::new(side(0), side(1), side(2))
        }
        _ => Vector3::ONE,
    }
}

fn size_scale(prop: &Gd<Object>) -> f64 {
    child(prop, "node")
        .and_then(|node| number(&node.get("size_scale")))
        .unwrap_or(1.0)
}

/// `GSPropBuoyancy.volume_of` for the prop's catalogued shape.
fn volume(prop: &Gd<Object>) -> f64 {
    let Some(def) = child(prop, "def") else {
        return 1.0;
    };
    let extent = extent_of(&def);
    let boxed =
        f64::from(extent.x) * f64::from(extent.y) * f64::from(extent.z) * size_scale(prop).powi(3);
    let shape = def
        .get("meta")
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|m| m.get("shape"))
        .map(|v| v.stringify().to_string().to_lowercase());
    match shape.as_deref() {
        Some("sphere") => boxed * std::f64::consts::PI / 6.0,
        Some("cylinder") => boxed * std::f64::consts::PI / 4.0,
        _ => boxed,
    }
}

fn half_height(prop: &Gd<Object>) -> f64 {
    child(prop, "def").map_or(0.5, |def| {
        f64::from(extent_of(&def).y) * 0.5 * size_scale(prop)
    })
}

/// One liquid's push on `body` at `at`; false, with nothing done, when the body is not under its surface.
#[allow(clippy::too_many_arguments)] // the body's measures and the step
fn float_in(
    body: &mut Gd<RigidBody3D>,
    at: Vector3,
    area: Aabb,
    surface: &Gd<Object>,
    volume: f64,
    half: f64,
    density: f64,
    step: f64,
    gravity: f64,
) -> bool {
    let end = area.end();
    if at.x < area.position.x || at.x > end.x || at.z < area.position.z || at.z > end.z {
        return false;
    }
    let submerged =
        ((f64::from(end.y) - (f64::from(at.y) - half)) / (half * 2.0).max(0.01)).clamp(0.0, 1.0);
    if submerged <= 0.0 {
        return false;
    }
    let liquid = number(&surface.get("density")).unwrap_or(0.0);
    let dampening = number(&surface.get("dampening")).unwrap_or(0.0);
    let mass = f64::from(body.get_mass());
    // Up by the liquid's weight displaced; a dense body is heavier than its mass says, so that pulls down too.
    let lift = liquid * volume * submerged * gravity;
    let extra = (density * volume - mass).max(0.0) * gravity * submerged;
    let drag = (dampening * submerged * step).clamp(0.0, 1.0);
    // Critical damping of the buoyancy spring, so a floater settles instead of bobbing for ever.
    let ratio = (liquid / density.max(1.0)).clamp(0.0, 60.0);
    let critical = 2.0 * (gravity * ratio / (half * 2.0).max(0.1)).sqrt();
    let settle = (critical * step).clamp(0.0, 1.0);
    let vy = f64::from(body.get_linear_velocity().y);
    let rise = (lift - extra) * step / mass.max(0.001);
    let after = (vy * (1.0 - drag) * (1.0 - settle) + rise).min(vy.max(RISE_SPEED));
    body.apply_central_impulse(Vector3::UP * ((after - vy) * mass) as f32);
    let linear = body.get_linear_velocity();
    let flat = Vector3::new(linear.x, 0.0, linear.z);
    body.apply_central_impulse(-flat * (mass * drag) as f32);
    let spin = body.get_angular_velocity();
    body.set_angular_velocity(spin * (1.0 - drag) as f32);
    true
}

impl GSSimPlaylotTick {
    /// Reads the liquids again when the list was replaced or changed length.
    fn read_liquids(&self, list: &AnyArray, surface: &Callable) {
        let source = list.to_variant();
        {
            let state = self.state.borrow();
            if state.source == source && state.source_len == list.len() {
                return;
            }
        }
        let mut surfaces: HashMap<String, Variant> = HashMap::new();
        let mut liquids = Vec::new();
        for row in list.iter_shared() {
            let Ok(row) = row.try_to::<AnyDictionary>() else {
                continue;
            };
            let Some(area) = row.get("box").and_then(|v| v.try_to::<Aabb>().ok()) else {
                continue;
            };
            let material = row.get("material").unwrap_or_default();
            let found = surfaces
                .entry(material.stringify().to_string())
                .or_insert_with(|| surface.call(std::slice::from_ref(&material)));
            liquids.push(Liquid {
                area,
                surface: found.clone(),
            });
        }
        let mut state = self.state.borrow_mut();
        state.source_len = list.len();
        state.source = source;
        state.liquids = liquids;
        state.dry.clear();
    }

    /// Buoyancy and drag on every loose prop in a liquid.
    fn float_props(&self, live: &AnyArray, step: f64, gravity: f64) {
        let mut state = self.state.borrow_mut();
        let State { liquids, dry, .. } = &mut *state;
        if dry.len() > live.len() + 64 {
            dry.clear();
        }
        for row in live.iter_shared() {
            let Some(prop) = object(&row) else {
                continue;
            };
            let Some(Ok(mut body)) = child(&prop, "node").map(|n| n.try_cast::<RigidBody3D>())
            else {
                continue;
            };
            if body.is_freeze_enabled()
                || !body.is_inside_tree()
                || !prop.get("held_by").stringify().is_empty()
            {
                continue;
            }
            let at = body.get_global_position();
            let asleep = body.is_sleeping();
            let id = prop.get("instance_id").try_to::<i64>().unwrap_or(0);
            if asleep && dry.get(&id) == Some(&at) {
                continue;
            }
            if !liquids.iter().any(|l| l.area.grow(2.0).contains_point(at)) {
                if asleep {
                    dry.insert(id, at);
                }
                continue;
            }
            let size = volume(&prop);
            let mass = f64::from(body.get_mass());
            let density = child(&prop, "def")
                .and_then(|def| def.get("meta").try_to::<AnyDictionary>().ok())
                .and_then(|meta| meta.get("density"))
                .and_then(|v| number(&v))
                .unwrap_or_else(|| mass / size.max(0.001));
            let half = half_height(&prop);
            for liquid in liquids.iter() {
                if !liquid.area.grow(2.0).contains_point(at) {
                    continue;
                }
                let Some(surface) = object(&liquid.surface) else {
                    continue;
                };
                if float_in(
                    &mut body,
                    at,
                    liquid.area,
                    &surface,
                    size,
                    half,
                    density,
                    step,
                    gravity,
                ) {
                    break;
                }
            }
        }
    }

    /// The burn damage a second of the first liquid holding `at`, grown by `margin`.
    fn lava_at(liquids: &[Liquid], at: Vector3, margin: f32) -> Option<f64> {
        liquids.iter().find_map(|l| {
            if !l.area.grow(margin).contains_point(at) {
                return None;
            }
            let damage = number(&object(&l.surface)?.get("hazard_damage"))?;
            (damage > 0.0).then_some(damage)
        })
    }
}

#[godot_api]
impl GSSimPlaylotTick {
    /// Removes the debris in `expiry` (instance id to time) that is due at `now`.
    #[func]
    fn expire_debris(
        &self,
        mut expiry: AnyDictionary,
        mut props: Gd<Object>,
        now: f64,
        reason: Variant,
    ) {
        crate::calls::hit("GSSimPlaylotTick.expire_debris");
        let due: Vec<Variant> = expiry
            .iter_shared()
            .filter(|(_, at)| number(at).is_some_and(|at| now >= at))
            .map(|(id, _)| id)
            .collect();
        for id in due {
            if expiry.remove(&id).is_some() {
                props.call("remove", &[id, reason.clone()]);
            }
        }
    }

    /// Moves every door toward where it was told, about the hinge on its left edge. `travel` is how much of a whole
    /// swing this tick covers. Calls `io.fire(id, "opened" or "closed")` on arriving.
    #[func]
    fn swing_doors(
        &self,
        doors: AnyDictionary,
        mut props: Gd<Object>,
        mut io: Gd<Object>,
        travel: f64,
    ) {
        crate::calls::hit("GSSimPlaylotTick.swing_doors");
        let mut ids: Vec<Variant> = doors.iter_shared().map(|(id, _)| id).collect();
        let mut at = 0;
        let mut fired = false;
        while at < ids.len() {
            let id = ids[at].clone();
            at += 1;
            let Some(mut door) = doors
                .get(&id)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
            else {
                continue;
            };
            let open = door.get("open").is_some_and(|v| v.booleanize());
            let target = if open { 1.0 } else { 0.0 };
            let mut t = door.get("t").and_then(|v| number(&v)).unwrap_or(target);
            if is_equal_approx(t, target) {
                continue;
            }
            let Some(prop) = object(&props.call("get_prop", std::slice::from_ref(&id))) else {
                continue;
            };
            let mut prop = prop;
            if !prop.call("is_alive", &[]).booleanize() || !flag(&prop, "frozen") {
                continue;
            }
            let Some(Ok(mut node)) = child(&prop, "node").map(|n| n.try_cast::<Node3D>()) else {
                continue;
            };
            t += (target - t).clamp(-travel, travel);
            door.set("t", t);
            let width = child(&prop, "def").map_or(1.0, |def| extent_of(&def).x);
            let pivot = Vector3::new(-width * 0.5, 0.0, 0.0);
            let turn = Basis::from_axis_angle(Vector3::UP, (90.0 * t).to_radians() as f32);
            let local = Transform3D::new(Basis::IDENTITY, pivot)
                * Transform3D::new(turn, Vector3::ZERO)
                * Transform3D::new(Basis::IDENTITY, -pivot);
            if let Some(base) = door
                .get("base")
                .and_then(|v| v.try_to::<Transform3D>().ok())
            {
                node.set_global_transform(base * local);
            }
            if is_equal_approx(t, target) {
                if !fired {
                    // What this sets off may start a door further down the table, which still swings this tick.
                    fired = true;
                    ids = doors.iter_shared().map(|(id, _)| id).collect();
                    at = ids
                        .iter()
                        .position(|other| *other == id)
                        .map_or(ids.len(), |i| i + 1);
                }
                let said = StringName::from(if target > 0.5 { "opened" } else { "closed" });
                io.call("fire", &[id, said.to_variant()]);
            }
        }
    }

    /// Everybody on foot against the toys: all the pushes, then all the weights of those standing.
    #[func]
    fn walk_into(&self, mut toys: Gd<Object>, players: AnyDictionary, mass: f64) {
        crate::calls::hit("GSSimPlaylotTick.walk_into");
        let mut feet = PackedVector3Array::new();
        let mut velocities = PackedVector3Array::new();
        let mut radii = PackedFloat64Array::new();
        let mut heights = PackedFloat64Array::new();
        let mut grounded = Vec::new();
        for (_, row) in players.iter_shared() {
            let Some(player) = object(&row) else {
                continue;
            };
            if flag(&player, "riding") {
                continue;
            }
            let Some(controller) = child(&player, "controller") else {
                continue;
            };
            let Some(state) = child(&controller, "state") else {
                continue;
            };
            let at = vector(&state, "position");
            feet.push(at);
            velocities.push(vector(&state, "velocity"));
            match child(&controller, "tunables") {
                Some(tunables) => {
                    let read = |name: &str| number(&tunables.get(name)).unwrap_or(0.0);
                    let crouch = number(&state.get("crouch_fraction")).unwrap_or(0.0);
                    let stand = read("stand_height");
                    radii.push(read("radius"));
                    heights.push(stand + (read("crouch_height") - stand) * crouch);
                }
                None => {
                    radii.push(0.35);
                    heights.push(1.8);
                }
            }
            if state.get("mode").try_to::<i64>().ok() == Some(MODE_GROUND) {
                grounded.push(at);
            }
        }
        if feet.is_empty() {
            return;
        }
        if toys.has_method("push_all") {
            toys.call(
                "push_all",
                &[
                    feet.to_variant(),
                    velocities.to_variant(),
                    radii.to_variant(),
                    heights.to_variant(),
                ],
            );
        } else {
            for at in 0..feet.len() {
                toys.call(
                    "push_from",
                    &[
                        feet[at].to_variant(),
                        velocities[at].to_variant(),
                        radii[at].to_variant(),
                        heights[at].to_variant(),
                    ],
                );
            }
        }
        for at in grounded {
            toys.call("stand_on", &[at.to_variant(), mass.to_variant()]);
        }
    }

    /// Places the fast walkers `hits` noted where they are now, for its sweep. `all` places every player: a mod's
    /// own `hits` is shown everybody.
    #[func]
    fn place_walkers(&self, mut hits: Gd<Object>, players: AnyDictionary, all: bool) {
        crate::calls::hit("GSSimPlaylotTick.place_walkers");
        let listed = if all {
            None
        } else {
            hits.get("_walker_ids").try_to::<AnyArray>().ok()
        };
        let Some(noted) = listed else {
            // Not a list to read: place everybody and let it pick.
            for (id, row) in rows(&players) {
                if let Some(state) = object(&row).and_then(|p| state_of(&p)) {
                    hits.call(
                        "place_walker",
                        &[id, vector(&state, "position").to_variant()],
                    );
                }
            }
            return;
        };
        for id in noted.iter_shared() {
            if let Some(state) = players
                .get(&id)
                .and_then(|v| object(&v))
                .and_then(|p| state_of(&p))
            {
                hits.call(
                    "place_walker",
                    &[id, vector(&state, "position").to_variant()],
                );
            }
        }
    }

    /// Gives every player who has none yet their light. `starts` says whether it is on, asked only when somebody is new.
    #[func]
    fn light_newcomers(&self, players: AnyDictionary, starts: Callable) {
        crate::calls::hit("GSSimPlaylotTick.light_newcomers");
        let mut on: Option<bool> = None;
        for (_, row) in players.iter_shared() {
            let Some(mut player) = object(&row) else {
                continue;
            };
            if flag(&player, "flashlight_ready") {
                continue;
            }
            player.set("flashlight_ready", &true.to_variant());
            let lit = *on.get_or_insert_with(|| starts.call(&[]).booleanize());
            player.set("flashlight", &lit.to_variant());
        }
    }

    /// The senses candidates: the players into `seen`, and into `all` those and the armed NPCs. `candidate` is
    /// `GSNpcSenses.Candidate`; its rows are kept and overwritten.
    #[func]
    fn rebuild_candidates(
        &self,
        seen: Variant,
        all: Variant,
        players: AnyDictionary,
        armed: AnyArray,
        mut candidate: Gd<Script>,
    ) {
        crate::calls::hit("GSSimPlaylotTick.rebuild_candidates");
        let mut pool = std::mem::take(&mut self.state.borrow_mut().pool);
        let mut used = 0;
        let mut next = |pool: &mut Vec<Gd<Object>>,
                        id: Variant,
                        at: Vector3,
                        faction: Variant,
                        loudness: f64| {
            if used >= pool.len() {
                let Some(made) = object(&candidate.call("new", &[])) else {
                    return None;
                };
                pool.push(made);
            }
            let row = &mut pool[used];
            used += 1;
            row.set("id", &id);
            row.set("position", &at.to_variant());
            row.set("faction", &faction);
            row.set("loudness", &loudness.to_variant());
            Some(row.to_variant())
        };
        seen.call("clear", &[]);
        all.call("clear", &[]);
        let player_faction = StringName::from("player").to_variant();
        for (id, row) in players.iter_shared() {
            let Some(player) = object(&row) else {
                continue;
            };
            let velocity = state_of(&player).map_or(Vector3::ZERO, |s| vector(&s, "velocity"));
            // Loudness is the player's own speed: a sprinter is heard further than somebody edging along a wall.
            let loudness = f64::from(velocity.x.hypot(velocity.z)) * 0.9;
            let at = vector(&player, "global_position");
            if let Some(made) = next(&mut pool, id, at, player_faction.clone(), loudness) {
                seen.call("append", std::slice::from_ref(&made));
                all.call("append", &[made]);
            }
        }
        for row in armed.iter_shared() {
            let Some(mut entity) = object(&row) else {
                continue;
            };
            // Only an entity has a side to be on.
            if !entity.has_method("senses_faction") {
                continue;
            }
            let id = if entity.has_meta("pg_npc_id") {
                entity.get_meta("pg_npc_id")
            } else {
                let id =
                    StringName::from(&format!("n{}", entity.instance_id().to_i64())).to_variant();
                entity.set_meta("pg_npc_id", &id);
                id
            };
            let at = vector(&entity, "global_position");
            // The entity's own answer: a subclass says which side it is on.
            let faction = entity.call("senses_faction", &[]);
            if let Some(made) = next(&mut pool, id, at, faction, 0.0) {
                all.call("append", &[made]);
            }
        }
        self.state.borrow_mut().pool = pool;
    }

    /// Every player with a body into `out` as a wave NPC candidate, its id behind `prefix`, loud by its speed
    /// along the ground.
    #[func]
    fn wave_candidates(
        &self,
        out: Variant,
        players: AnyDictionary,
        mut candidate: Gd<Script>,
        prefix: GString,
    ) {
        crate::calls::hit("GSSimPlaylotTick.wave_candidates");
        let mut pool = std::mem::take(&mut self.state.borrow_mut().wave_pool);
        let mut used = 0;
        let out = out;
        out.call("clear", &[]);
        let faction = StringName::from("player").to_variant();
        for (id, row) in players.iter_shared() {
            let Some(player) = object(&row) else {
                continue;
            };
            let Some(state) = state_of(&player) else {
                continue;
            };
            if used >= pool.len() {
                let Some(made) = object(&candidate.call("new", &[])) else {
                    continue;
                };
                pool.push(made);
            }
            let made = &mut pool[used];
            used += 1;
            let velocity = vector(&state, "velocity");
            let loudness = (f64::from(velocity.x.hypot(velocity.z)) / 12.0).clamp(0.0, 1.0);
            made.set(
                "id",
                &StringName::from(&format!("{prefix}{id}")).to_variant(),
            );
            made.set("position", &vector(&state, "position").to_variant());
            made.set("faction", &faction);
            made.set("loudness", &loudness.to_variant());
            out.call("append", &[made.to_variant()]);
        }
        self.state.borrow_mut().wave_pool = pool;
    }

    /// Floats the loose props, burns the players standing in lava (`game.hazard_hurt`, else back to the spawn) and
    /// melts the props that touched it.
    #[func]
    #[allow(clippy::too_many_arguments)] // the game and what its step is
    fn liquid_tick(
        &self,
        game: Gd<Object>,
        liquids: AnyArray,
        surface: Callable,
        step: f64,
        gravity: f64,
        melt_seconds: f64,
        reason: Variant,
    ) {
        crate::calls::hit("GSSimPlaylotTick.liquid_tick");
        let mut game = game;
        let Some(mut props) = child(&game, "props") else {
            return;
        };
        self.read_liquids(&liquids, &surface);
        let Ok(live) = props.call("live_props", &[]).try_to::<AnyArray>() else {
            return;
        };
        self.float_props(&live, step, gravity);
        let burns = self.state.borrow().liquids.iter().any(|l| {
            object(&l.surface)
                .and_then(|s| number(&s.get("hazard_damage")))
                .is_some_and(|d| d > 0.0)
        });
        if !burns {
            return;
        }
        let Ok(players) = game.get("players").try_to::<AnyDictionary>() else {
            return;
        };
        let mut burnt = Vec::new();
        {
            let state = self.state.borrow();
            for (id, row) in players.iter_shared() {
                let Some(player) = object(&row) else {
                    continue;
                };
                if flag(&player, "riding") {
                    continue;
                }
                let Some(moving) = state_of(&player) else {
                    continue;
                };
                let feet = vector(&moving, "position") + Vector3::UP * 0.1;
                if let Some(damage) = Self::lava_at(&state.liquids, feet, 0.0) {
                    burnt.push((id, damage * step));
                }
            }
        }
        let hurt = game.get("hazard_hurt").try_to::<Callable>().ok();
        for (id, damage) in burnt {
            let taken = hurt.as_ref().is_some_and(|c| {
                c.is_valid() && c.call(&[id.clone(), damage.to_variant()]).booleanize()
            });
            if !taken {
                game.call("spawn_player", &[id]);
            }
        }
        // Once a prop has touched lava it is burning, and goes `melt_seconds` later whether or not it bounced clear.
        let mut gone = Vec::new();
        {
            let mut state = self.state.borrow_mut();
            let State {
                liquids, melting, ..
            } = &mut *state;
            let mut still = HashMap::new();
            for row in live.iter_shared() {
                let Some(mut prop) = object(&row) else {
                    continue;
                };
                let Some(Ok(node)) = child(&prop, "node").map(|n| n.try_cast::<Node3D>()) else {
                    continue;
                };
                if !prop.call("is_alive", &[]).booleanize() {
                    continue;
                }
                let id = prop.get("instance_id").try_to::<i64>().unwrap_or(0);
                if let Some(seconds) = melting.get(&id) {
                    let seconds = seconds + step;
                    if seconds >= melt_seconds {
                        gone.push(id);
                    } else {
                        still.insert(id, seconds);
                    }
                    continue;
                }
                // Its underside, not its centre: a crate floats on lava and a centre test let one ride it for ever.
                let under = node.get_global_position() - Vector3::UP * half_height(&prop) as f32;
                if Self::lava_at(liquids, under, 0.1).is_some() {
                    still.insert(id, step);
                }
            }
            *melting = still;
        }
        for id in gone {
            props.call("remove", &[id.to_variant(), reason.clone()]);
        }
    }

    /// Forgets what was burning, for a map change.
    #[func]
    fn clear_melting(&self) {
        crate::calls::hit("GSSimPlaylotTick.clear_melting");
        self.state.borrow_mut().melting.clear();
    }

    /// The water step's volume of one live prop, m3.
    #[func]
    fn volume_of(&self, prop: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimPlaylotTick.volume_of");
        volume(&prop)
    }
}
