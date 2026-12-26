//! `GSSimKillcamRows`: the row of every drawn player a client's killcam records, in one call over the players' own
//! objects. Fatal Contact's `fc_killcam_bodies.gd` `_player_state` and `fc_kill_pov.gd` `fill_aux` are the
//! specification; a player they would read any other way (another script, no marks yet) is left for them.

use crate::killview::AUX;
use crate::killview_roster::names;
use crate::roster_tick::{field, vec3};
use godot::builtin::AnyArray;
use godot::classes::{Engine, Node3D};
use godot::prelude::*;
use gs_sim_motor::cols::{MODE, YAW};
use std::collections::{HashMap, HashSet};

/// The state columns read past the motor's own: `GSFpsStateColumns.CROUCH`.
const CROUCH: usize = 30;
const VELOCITY: usize = 3;
/// `GSFpsState.is_crouched`'s threshold.
const CROUCHED_FROM: f64 = 0.001;
/// Counters wrap here, as `fill_aux` wraps them.
const WRAP: i64 = 4096;
/// `GSFpsController.Drive.LOCAL` and `REMOTE`.
const LOCAL: i64 = 0;
const REMOTE: i64 = 2;
/// Checked objects kept before the set starts over.
const CHECKED_MAX: usize = 4096;

names! {
    // A player.
    script, player_id, controller, camera, view, view_now, body_mesh, interpolate_body, drawn_alpha,
    _position_two_back, health, alive, mirrored, mirror_weapon, mirror_fire_seq, mirror_fire_kind, arsenal, weapons,
    aim_held, spread_degrees,
    // Its controller.
    state, motor, tunables, _previous_state, drive, tick_rate, _accumulator, render_clock, render_position, _f, pitch, stand_height, crouch_height, radius,
    // Its weapons.
    _slots, _current, _ammo, _pools, def, id, magazine, ammo_type, fire_seq, fire_kind,
    // `KillPov.Marks`.
    kill_pov_marks, hits, kick,
}

/// The killcam's recorder; [method setup] names the scripts it knows first.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillcamRows {
    #[init(val = Names::new())]
    k: Names,
    /// The scripts whose methods are done here: player, motor, tunables, arsenal, and any of the controllers.
    scripts: Option<[InstanceId; 4]>,
    controllers: Vec<InstanceId>,
    ground: i64,
    /// Objects whose script was found to be a known one.
    checked: HashSet<InstanceId>,
    hashes: HashMap<StringName, f32>,
    /// What [method record] is reading of the player at hand: the reason counted when it leaves him.
    #[init(val = "")]
    at: &'static str,
    refused: Vec<(&'static str, i64)>,
}

#[godot_api]
impl GSSimKillcamRows {
    /// The row's layout level.
    #[constant]
    const API: i64 = 1;

    /// Players of exactly [param player] whose controller is one of [param controllers] and whose motor, tunables and
    /// arsenal are exactly these scripts are recorded here; any other (a subclass may override what is done here) is
    /// left. [param ground] is `GSFpsState.Mode.GROUND`.
    #[func]
    fn setup(
        &mut self,
        player: Gd<Object>,
        controllers: VarArray,
        motor: Gd<Object>,
        tunables: Gd<Object>,
        arsenal: Gd<Object>,
        ground: i64,
    ) {
        crate::calls::hit("GSSimKillcamRows.setup");
        self.scripts = Some([player, motor, tunables, arsenal].map(|s| s.instance_id()));
        self.controllers = controllers
            .iter_shared()
            .filter_map(|v| v.object_id())
            .collect();
        self.ground = ground;
        self.checked.clear();
    }

    /// Puts `[feet, yaw, pitch, alive, eye height, aux...]` of each of [param players] into [param shot] under its
    /// `player_id`, and that id into [param ids] at the player's place. Returns the places left for the script.
    #[func]
    fn record(
        &mut self,
        players: AnyArray,
        mut ids: VarArray,
        mut shot: VarDictionary,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimKillcamRows.record");
        if self.checked.len() > CHECKED_MAX {
            self.checked.clear();
        }
        let mut left = PackedInt32Array::new();
        for (i, player) in players.iter_shared().enumerate() {
            self.at = "no player";
            let player = player.try_to::<Gd<Object>>().ok();
            match player.and_then(|p| Some((p.get(&self.k.player_id), self.row(&p)?))) {
                Some((id, row)) if i < ids.len() => {
                    ids.set(i, &id);
                    shot.set(&id, &row.to_variant());
                }
                _ => {
                    left.push(i as i32);
                    match self.refused.iter_mut().find(|r| r.0 == self.at) {
                        Some(reason) => reason.1 += 1,
                        None => self.refused.push((self.at, 1)),
                    }
                }
            }
        }
        left
    }

    /// Players left to the script since this object was made, counted by what could not be read of them:
    /// `{reason: count}`. A count that grows with every [method record] is a player recorded by the script each time.
    #[func]
    fn refusals(&self) -> VarDictionary {
        crate::calls::hit("GSSimKillcamRows.refusals");
        let mut said = VarDictionary::new();
        for (reason, count) in &self.refused {
            said.set(*reason, *count);
        }
        said
    }
}

impl GSSimKillcamRows {
    fn known(&mut self, obj: &Gd<Object>, which: Option<usize>) -> bool {
        let id = obj.instance_id();
        if self.checked.contains(&id) {
            return true;
        }
        let Some(script) = obj.get(&self.k.script).object_id() else {
            return false;
        };
        let known = match which {
            Some(at) => self.scripts.is_some_and(|s| s[at] == script),
            None => self.controllers.contains(&script),
        };
        if known {
            self.checked.insert(id);
        }
        known
    }

    /// `_player_state`.
    fn row(&mut self, p: &Gd<Object>) -> Option<VarArray> {
        self.at = "player script";
        if !self.known(p, Some(0)) {
            return None;
        }
        self.at = "controller, motor or tunables script";
        let controller = object(p, &self.k.controller)?;
        let motor = object(&controller, &self.k.motor)?;
        let tunables = object(&motor, &self.k.tunables)?;
        if !self.known(&controller, None)
            || !self.known(&motor, Some(1))
            || !self.known(&tunables, Some(2))
        {
            return None;
        }
        self.at = "state";
        let state = object(&controller, &self.k.state)?;
        let cols = field::<PackedFloat64Array>(&state, &self.k._f)?;
        let cols = cols.as_slice();
        if cols.len() <= CROUCH {
            return None;
        }
        let aux = self.aux(p, cols)?;
        self.at = "tunables or view";
        let k = &self.k;
        let size = |name| field::<f64>(&tunables, name);
        let position = vec3(cols, 0);
        let eye_h = eye_height(
            position.y,
            size(&k.stand_height)?,
            size(&k.crouch_height)?,
            size(&k.radius)?,
            cols[CROUCH],
        );
        let (mut yaw, mut pitch) = (cols[YAW], field::<f64>(&state, &k.pitch)?);
        let view = p.get(&k.view);
        let feet = if !p.get(&k.camera).is_nil() && !view.is_nil() {
            if let Ok(look) = p.get(&k.view_now).try_to::<Vector2>() {
                (yaw, pitch) = (f64::from(look.x), f64::from(look.y));
            }
            view.try_to::<Gd<Node3D>>().ok()?.get_global_position()
                - Vector3::new(0.0, eye_h as f32, 0.0)
        } else if !p.get(&k.body_mesh).is_nil() && field::<bool>(p, &k.interpolate_body)? {
            self.at = "drawn position";
            self.drawn(p, &controller, position)?
        } else {
            p.clone().try_cast::<Node3D>().ok()?.get_global_position()
        };
        self.at = "health, or no place in ids";
        let alive = field::<bool>(&object(p, &k.health)?, &k.alive)?;
        let mut row = varray![feet, yaw, pitch, alive, eye_h];
        for v in aux {
            row.push(&f64::from(v).to_variant());
        }
        Some(row)
    }

    /// `_render_position(drawn_alpha)`. A NaN alpha (every body but the local player's) is the controller's own
    /// `render_position()`, whose script [method setup] was told; one with a [member render_clock] is asked.
    fn drawn(&self, p: &Gd<Object>, controller: &Gd<Object>, now: Vector3) -> Option<Vector3> {
        let k = &self.k;
        let mut alpha = field::<f64>(p, &k.drawn_alpha)?;
        let drive = field::<i64>(controller, &k.drive)?;
        let tick_rate = field::<i64>(controller, &k.tick_rate)?;
        if drive == REMOTE || tick_rate <= 0 {
            return Some(now);
        }
        if alpha.is_nan() {
            alpha = if drive == LOCAL {
                field::<f64>(controller, &k._accumulator)? / (1.0 / tick_rate as f64)
            } else if controller.get(&k.render_clock).is_nil() {
                Engine::singleton().get_physics_interpolation_fraction()
            } else {
                let at = controller.clone().call(&k.render_position, &[]);
                return at.try_to::<Vector3>().ok();
            }
            .clamp(0.0, 1.0);
        }
        let before = object(controller, &k._previous_state)?;
        let before = field::<PackedFloat64Array>(&before, &k._f)?;
        let before = before.as_slice();
        if before.len() < VELOCITY {
            return None;
        }
        let two_back = if alpha < 0.0 {
            field::<Vector3>(p, &k._position_two_back)?
        } else {
            now
        };
        Some(drawn_at(alpha, two_back, vec3(before, 0), now))
    }

    /// `KillPov.fill_aux`.
    fn aux(&mut self, p: &Gd<Object>, cols: &[f64]) -> Option<[f32; AUX]> {
        self.at = "mirrored weapon";
        let mut aux = [0.0; AUX];
        let mirrored = field::<bool>(p, &self.k.mirrored)?;
        let mut held = if mirrored {
            field::<StringName>(p, &self.k.mirror_weapon)?
        } else {
            StringName::default()
        };
        self.at = "arsenal script";
        let arsenal = object(p, &self.k.arsenal)?;
        if !self.known(&arsenal, Some(3)) {
            return None;
        }
        let k = &self.k;
        self.at = "player's marks";
        aux[7] = (field::<i64>(&marks(p, k)?, &k.hits)? % WRAP) as f32;
        self.at = "held weapon";
        let slots = field::<VarDictionary>(&arsenal, &k._slots)?;
        if let Some(slot) = slots.get(&arsenal.get(&k._current)).filter(|v| !v.is_nil()) {
            let slot = slot.try_to::<Gd<Object>>().ok()?;
            let def = object(&slot, &k.def)?;
            held = field(&def, &k.id)?;
            if field::<i64>(&def, &k.magazine)? > 0 {
                aux[4] = field::<i64>(&slot, &k.magazine)? as f64 as f32;
            }
            let pool = field::<StringName>(&def, &k.ammo_type)?;
            if !pool.is_empty() {
                let pools = field::<VarDictionary>(&object(&arsenal, &k._ammo)?, &k._pools)?;
                if let Some(count) = pools.get(&pool) {
                    aux[5] = count.try_to::<i64>().ok()? as f64 as f32;
                }
            }
            // Asked of the script, whose rules a game may set.
            let spread = p.clone().call(&k.spread_degrees, &[]);
            aux[6] = spread.try_to::<f64>().ok()? as f32;
        }
        self.at = "fire counters";
        aux[1] = f32::from(field::<bool>(p, &k.aim_held)?);
        let mut flags = 0.0;
        if mirrored {
            aux[2] = (field::<i64>(p, &k.mirror_fire_seq)? % WRAP) as f32;
            aux[3] = field::<i64>(p, &k.mirror_fire_kind)? as f64 as f32;
        } else {
            let weapons = p.get(&k.weapons);
            if !weapons.is_nil() {
                let rig = weapons.try_to::<Gd<Object>>().ok()?;
                aux[2] = (field::<i64>(&rig, &k.fire_seq)? % WRAP) as f32;
                aux[3] = field::<i64>(&rig, &k.fire_kind)? as f64 as f32;
                self.at = "weapon rig's marks";
                let kick = field::<Vector3>(&marks(&rig, k)?, &k.kick)?;
                (aux[8], aux[9]) = (kick.x, kick.y);
                flags = if kick.z > 0.0 { 4.0 } else { 0.0 };
            }
        }
        flags += f32::from(cols[MODE] as i64 == self.ground);
        flags += if cols[CROUCH] > CROUCHED_FROM {
            2.0
        } else {
            0.0
        };
        aux[10] = flags;
        let velocity = vec3(cols, VELOCITY);
        aux[11] = (velocity.x * velocity.x + velocity.z * velocity.z).sqrt();
        if !held.is_empty() {
            aux[0] = *self.hashes.entry(held).or_insert_with_key(weapon_hash);
        }
        Some(aux)
    }
}

/// The marks the script keeps on `obj`; it makes them, and listens for the recoil, on its own first ask.
fn marks(obj: &Gd<Object>, k: &Names) -> Option<Gd<Object>> {
    if !obj.has_meta(&k.kill_pov_marks) {
        return None;
    }
    obj.get_meta(&k.kill_pov_marks).try_to().ok()
}

fn object(of: &Gd<Object>, name: &StringName) -> Option<Gd<Object>> {
    field(of, name)
}

/// `motor.eye_position(state).y - state.position.y`: the sum is rounded as a `Vector3` holds it, the difference is not.
fn eye_height(y: f32, stand: f64, crouch: f64, radius: f64, fraction: f64) -> f64 {
    let height = stand + (crouch - stand) * fraction.clamp(0.0, 1.0);
    f64::from(y + (height - radius * 0.5) as f32) - f64::from(y)
}

/// `FcPlayer._render_position` of a blending controller, for a finite or infinite `alpha`.
fn drawn_at(alpha: f64, two_back: Vector3, before: Vector3, now: Vector3) -> Vector3 {
    if (0.0..=1.0).contains(&alpha) {
        return lerp(before, now, alpha);
    }
    if alpha > 1.0 {
        let at = lerp(before, now, 1.0);
        return at + (at - before) * (alpha - 1.0).min(1.0) as f32;
    }
    let at = lerp(before, now, 0.0);
    if two_back.is_finite() {
        lerp(two_back, at, (alpha + 1.0).max(0.0))
    } else {
        at
    }
}

/// `Vector3.lerp`, in the engine's order.
fn lerp(a: Vector3, b: Vector3, weight: f64) -> Vector3 {
    a + (b - a) * weight as f32
}

/// `float(String(id).hash() & 0xFFFFFF)`, the engine's own hash.
fn weapon_hash(id: &StringName) -> f32 {
    let hash = id.to_string().to_variant().call("hash", &[]);
    (hash.try_to::<i64>().unwrap_or(0) & 0xFF_FFFF) as f32
}
