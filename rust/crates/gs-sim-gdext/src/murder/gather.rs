//! What one tick of Murder Mystery's stand-ins reads: everybody in the round.

use crate::roster_tick::field;
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_brain::num::lerpf;
use gs_sim_math::Vec3;

pub(super) type Obj = Gd<Object>;

/// `MmPlayer.EYE_HEIGHT`, `BODY_CROUCH`, `BODY_HEIGHT`, `BODY_RADIUS` and `BODY_STEP`.
const EYE: f64 = 1.6;
pub(super) const CROUCHED: f64 = 0.95;
pub(super) const HEIGHT: f64 = 1.8;
pub(super) const RADIUS: f64 = 0.35;
pub(super) const STEP: f64 = 0.4;
/// `GSFpsState.Mode.GROUND` and `AIR`.
pub(super) const GROUND: i64 = 0;
pub(super) const AIR: i64 = 1;
/// `MmGame`'s murderer side.
pub(super) const MURDERER: i64 = 2;

pub(super) fn v3(v: Vector3) -> Vec3 {
    Vec3 {
        x: v.x,
        y: v.y,
        z: v.z,
    }
}

pub(super) fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// `v` raised by `up` metres.
pub(super) fn over(v: Vec3, up: f64) -> Vec3 {
    Vec3 {
        y: v.y + up as f32,
        ..v
    }
}

/// The vector on the floor.
pub(super) fn flat(v: Vec3) -> Vec3 {
    Vec3 { y: 0.0, ..v }
}

/// The distance on the floor.
pub(super) fn apart(a: Vec3, b: Vec3) -> f64 {
    f64::from(flat(a - b).length())
}

/// One value of a script dictionary, or `None` where it is missing or of another type.
pub(super) fn val<T: FromGodot>(from: &AnyDictionary, key: &str) -> Option<T> {
    from.get(&key.to_variant())?.try_to_relaxed::<T>().ok()
}

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        #[allow(non_snake_case)]
        pub(super) struct Names { $(pub(super) $n: StringName),* }
        impl Default for Names {
            fn default() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names!(
    _f,
    _los,
    _on_due,
    _on_lines,
    _prepare,
    _reach,
    _tick,
    alive,
    apply_command,
    blood,
    bound_state,
    buttons,
    closest,
    controller,
    counts,
    doors,
    doors_shut,
    entity_id,
    game,
    gun_banned,
    gun_drops,
    has_gun,
    health,
    is_bot,
    is_ready,
    layer_mask,
    longest_stuck,
    longest_stuck_at,
    longest_stuck_who,
    map,
    modifiers,
    nav,
    path,
    phase,
    physics,
    pitch,
    player_id,
    players,
    ready_at,
    seconds_left,
    sides,
    stand_height,
    state,
    tick_rate,
    tunables,
    wants_attack,
    wants_holster,
    wants_use,
    watching,
    weapon_drawn,
    yaw,
);

/// One person as the tick has them.
pub(super) struct Who {
    pub(super) name: StringName,
    pub(super) id: String,
    pub(super) entity: i64,
    pub(super) object: Obj,
    pub(super) controller: Obj,
    pub(super) at: Vec3,
    pub(super) velocity: Vec3,
    pub(super) eye: Vec3,
    pub(super) yaw: f64,
    pub(super) pitch: f64,
    pub(super) mode: i64,
    pub(super) hull: f64,
    pub(super) alive: bool,
    pub(super) watching: bool,
    pub(super) bot: bool,
    pub(super) murderer: bool,
    pub(super) gun: bool,
    pub(super) drawn: bool,
    pub(super) blood: i64,
    pub(super) ready_at: f64,
    /// The ids of the movement modifiers on them.
    pub(super) modifiers: Vec<i64>,
}

impl Who {
    /// Somebody to reckon with: alive, and not only watching.
    pub(super) fn there(&self) -> bool {
        self.alive && !self.watching
    }
}

/// Everybody in the game, in the order they joined.
pub(super) fn everybody(k: &Names, game: &Obj) -> Vec<Who> {
    let Some(players) = field::<AnyDictionary>(game, &k.players) else {
        return Vec::new();
    };
    let sides = field::<AnyDictionary>(game, &k.sides).unwrap_or_else(crate::any_dict::no_dict);
    players
        .values_array()
        .iter_shared()
        .filter_map(|value| one(k, &sides, value.try_to::<Obj>().ok()?))
        .collect()
}

fn one(k: &Names, sides: &AnyDictionary, object: Obj) -> Option<Who> {
    let name: StringName = field(&object, &k.player_id)?;
    let controller: Obj = field(&object, &k.controller)?;
    let state: Obj = field(&controller, &k.state)?;
    let row: PackedFloat64Array = field(&state, &k._f)?;
    let f = row.as_slice();
    if f.len() < 32 {
        return None;
    }
    let p = |i: usize| Vec3 {
        x: f[i] as f32,
        y: f[i + 1] as f32,
        z: f[i + 2] as f32,
    };
    let at = p(0);
    let crouch = f[30];
    let height = if crouch > 0.0 {
        lerpf(EYE, CROUCHED - 0.15, crouch)
    } else {
        EYE
    };
    let hull = field::<Obj>(&controller, &k.tunables)
        .and_then(|t| field::<f64>(&t, &k.stand_height))
        .unwrap_or(HEIGHT);
    let side = sides
        .get(&name.to_variant())
        .and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or(0);
    Some(Who {
        id: name.to_string(),
        entity: field(&object, &k.entity_id).unwrap_or(0),
        at,
        velocity: p(3),
        eye: over(at, height),
        yaw: f[12],
        pitch: field(&state, &k.pitch).unwrap_or(0.0),
        mode: f[9] as i64,
        hull,
        alive: field::<Obj>(&object, &k.health)
            .and_then(|h| field::<bool>(&h, &k.alive))
            .unwrap_or(true),
        watching: field(&object, &k.watching).unwrap_or(false),
        bot: field(&object, &k.is_bot).unwrap_or(false),
        murderer: side == MURDERER,
        gun: field(&object, &k.has_gun).unwrap_or(false),
        drawn: field(&object, &k.weapon_drawn).unwrap_or(false),
        blood: field(&object, &k.blood).unwrap_or(0),
        ready_at: field(&object, &k.ready_at).unwrap_or(0.0),
        modifiers: field::<Array<Vector2i>>(&state, &k.modifiers)
            .map(|m| m.iter_shared().map(|v| i64::from(v.x)).collect())
            .unwrap_or_default(),
        name,
        controller,
        object,
    })
}
