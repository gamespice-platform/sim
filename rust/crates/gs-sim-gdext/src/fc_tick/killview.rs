//! The kill view's rows of the players the batch cannot read (mirrors, lent cameras, a state a script wrote): the walk
//! and the twelve aux floats (fc_kill_pov.gd's slot layout).

use godot::classes::Engine;
use godot::prelude::*;

use super::{alive, as_object, float, int, object};

const SIZE: usize = 12;
const WEAPON: usize = 0;
const ADS: usize = 1;
const FIRE_SEQ: usize = 2;
const FIRE_KIND: usize = 3;
const MAG: usize = 4;
const RESERVE: usize = 5;
const SPREAD: usize = 6;
const HITS: usize = 7;
const KICK_PITCH: usize = 8;
const KICK_YAW: usize = 9;
const FLAGS: usize = 10;
const SPEED: usize = 11;
const GROUNDED: f32 = 1.0;
const CROUCHED: f32 = 2.0;
const SIGNED: f32 = 4.0;
const DEFAULT_FOV: f64 = 83.6;

/// Fatal Contact's kill view rows. `kill_pov` is the fc_kill_pov.gd script.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcKillviewRows {}

#[godot_api]
impl GSSimFcKillviewRows {
    /// The aux floats of `p`; all zero when there is nobody.
    #[func]
    fn aux(&self, kill_pov: Gd<Object>, p: Variant) -> PackedFloat32Array {
        crate::calls::hit("GSSimFcKillviewRows.aux");
        let mut kill_pov = kill_pov;
        aux_of(&mut kill_pov, as_object(&p))
    }

    /// One row for every player of `players` whose turn this is and, when `due_only`, whose newest sample is old
    /// enough. `server.eye_transform` stays the game's to override.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record(
        &self,
        mut server: Gd<Object>,
        mut kill_pov: Gd<Object>,
        players: Variant,
        turns: i64,
        turn: i64,
        due_only: bool,
        mut ring: Gd<Object>,
        time: f64,
        cursor: Vector2,
    ) {
        crate::calls::hit("GSSimFcKillviewRows.record");
        for i in 0..int(&players.call("size", &[])) {
            let Some(p) = as_object(&players.call("get", &[i.to_variant()])) else {
                continue;
            };
            let id = int(&p.get("player_id"));
            if turns > 1 && id.rem_euclid(turns) != turn {
                continue;
            }
            if !alive(&p)
                || object(&p, "controller")
                    .and_then(|c| object(&c, "state"))
                    .is_none()
            {
                continue;
            }
            if due_only
                && !ring
                    .call("is_due", &[id.to_variant(), time.to_variant()])
                    .booleanize()
            {
                continue;
            }
            let eye = server.call("eye_transform", &[p.to_variant()]);
            let fov = fov_of(&mut kill_pov, &p);
            let aux = aux_of(&mut kill_pov, Some(p.clone()));
            if kill_pov.get("_tick_read").booleanize() {
                roll(&mut kill_pov);
                let key = p.instance_id().to_i64();
                let kept = kill_pov.get("_tick_aux");
                kept.call("set", &[key.to_variant(), aux.to_variant()]);
            }
            ring.call(
                "record",
                &[
                    id.to_variant(),
                    time.to_variant(),
                    eye,
                    fov.to_variant(),
                    cursor.to_variant(),
                    aux.to_variant(),
                ],
            );
        }
    }
}

/// Drops the readings kept for an earlier physics frame.
fn roll(kill_pov: &mut Gd<Object>) {
    let frame = Engine::singleton().get_physics_frames() as i64;
    if int(&kill_pov.get("_tick_frame")) != frame {
        kill_pov.set("_tick_frame", &frame.to_variant());
        kill_pov.get("_tick_aux").call("clear", &[]);
    }
}

/// The [code]Marks[/code] meta of a player or a rig, made by `maker` (the script's own) the first time.
fn marks(kill_pov: &mut Gd<Object>, of: &Gd<Object>, maker: &str) -> Option<Gd<Object>> {
    if of.has_meta("kill_pov_marks") {
        return as_object(&of.get_meta("kill_pov_marks"));
    }
    as_object(&kill_pov.call(maker, &[of.to_variant()]))
}

fn fov_of(kill_pov: &mut Gd<Object>, p: &Gd<Object>) -> f64 {
    let own = marks(kill_pov, p, "marks_of").map_or(0.0, |m| float(&m.get("fov")));
    if own > 0.0 {
        return own;
    }
    if !p.get("camera").is_nil() {
        let base = float(&p.get("_base_fov"));
        if base > 0.0 {
            return base;
        }
    }
    DEFAULT_FOV
}

fn aux_of(kill_pov: &mut Gd<Object>, p: Option<Gd<Object>>) -> PackedFloat32Array {
    let mut aux = [0.0_f32; SIZE];
    let Some(mut p) = p else {
        return PackedFloat32Array::from(&aux[..]);
    };
    aux[HITS] = marks(kill_pov, &p, "marks_of").map_or(0, |m| int(&m.get("hits")) % 4096) as f32;
    // Only an FC player has the rest.
    let Ok(mirrored) = p.get("mirrored").try_to::<bool>() else {
        return PackedFloat32Array::from(&aux[..]);
    };
    let mut id = if mirrored {
        p.get("mirror_weapon").to_string()
    } else {
        String::new()
    };
    if let Some(mut arsenal) = object(&p, "arsenal")
        && let Some(slot) = as_object(&arsenal.call("current", &[]))
        && let Some(def) = object(&slot, "def")
    {
        id = def.get("id").to_string();
        aux[MAG] = if int(&def.get("magazine")) > 0 {
            float(&slot.get("magazine")) as f32
        } else {
            0.0
        };
        let ammo = def.get("ammo_type");
        aux[RESERVE] = if ammo.to_string().is_empty() {
            0.0
        } else {
            as_object(&arsenal.call("ammo", &[]))
                .map_or(0.0, |mut pool| float(&pool.call("count", &[ammo])) as f32)
        };
        aux[SPREAD] = float(&p.call("spread_degrees", &[])) as f32;
    }
    if !id.is_empty() {
        aux[WEAPON] = (GString::from(id.as_str()).hash_u32() & 0x00FF_FFFF) as f32;
    }
    aux[ADS] = if p.get("aim_held").booleanize() {
        1.0
    } else {
        0.0
    };
    let weapons = object(&p, "weapons");
    if mirrored {
        aux[FIRE_SEQ] = (int(&p.get("mirror_fire_seq")) % 4096) as f32;
        aux[FIRE_KIND] = float(&p.get("mirror_fire_kind")) as f32;
    } else if let Some(rig) = &weapons {
        aux[FIRE_SEQ] = (int(&rig.get("fire_seq")) % 4096) as f32;
        aux[FIRE_KIND] = float(&rig.get("fire_kind")) as f32;
        let kick = marks(kill_pov, rig, "watch_recoil")
            .and_then(|m| m.get("kick").try_to::<Vector3>().ok())
            .unwrap_or(Vector3::ZERO);
        aux[KICK_PITCH] = kick.x;
        aux[KICK_YAW] = kick.y;
        aux[FLAGS] = if kick.z > 0.0 { SIGNED } else { 0.0 };
    }
    if let Some(mut state) = object(&p, "controller").and_then(|c| object(&c, "state")) {
        if state.call("is_grounded", &[]).booleanize() {
            aux[FLAGS] += GROUNDED;
        }
        if state.call("is_crouched", &[]).booleanize() {
            aux[FLAGS] += CROUCHED;
        }
        aux[SPEED] = float(&state.call("horizontal_speed", &[])) as f32;
    }
    PackedFloat32Array::from(&aux[..])
}
