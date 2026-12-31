//! `GSSimFpsVolumes`: the once-a-tick entry test of gs-player-controller's water and ladder modes (`GSFpsSwimMode.update`,
//! `GSFpsLadderMode.update`), and the box searches they share.
//!
//! The motor's `probe` and `set_mode` are called by name: a game's motor may override both, and they run only for a player
//! in the water or on a ladder. A mode's own `is_in`, `surface_at`, `has_room_to_float` or `touching` is asked there.
//! A game's own native after-move calls [`enter_water`] and [`enter_ladder`] directly.

use godot::builtin::{Aabb, AnyArray};
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

/// `GSFpsState.Mode`.
pub(crate) const GROUND: i64 = 0;
pub(crate) const AIR: i64 = 1;
pub(crate) const NOCLIP: i64 = 2;

/// The columns of `GSFpsState._f` read here (`GSFpsStateColumns`).
pub(crate) struct Columns {
    pub position: Vector3,
    pub velocity: Vector3,
    pub mode: i64,
    pub yaw: f64,
    pub since_jump: f64,
    pub crouch: f64,
}

pub(crate) fn columns(state: &Gd<Object>) -> Option<Columns> {
    let f = state.get("_f").try_to::<PackedFloat64Array>().ok()?;
    let f = f.as_slice();
    (f.len() > 30).then(|| Columns {
        position: Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32),
        velocity: Vector3::new(f[3] as f32, f[4] as f32, f[5] as f32),
        mode: f[9] as i64,
        yaw: f[12],
        since_jump: f[14],
        crouch: f[30],
    })
}

static SWIM: Stock = Stock::new(
    "gs_fps_swim_mode.gd",
    &["is_in", "surface_at", "has_room_to_float"],
);
const SWIM_IN: u32 = 1;
const SWIM_SURFACE: u32 = 1 << 1;
const SWIM_ROOM: u32 = 1 << 2;
static LADDER: Stock = Stock::new("gs_fps_ladder_mode.gd", &["touching"]);

names!(Keys {
    volumes, waist, float_depth, mode_id, reach, wish, jumped_off = "_jumped_off_tick", is_in, surface_at,
    has_room_to_float, touching, probe, hit, set_mode, tunables, radius, stand_height, crouch_height, velocity, tick,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The engine's `AABB.has_point`: both faces count.
fn has_point(b: &Aabb, p: Vector3) -> bool {
    let end = b.position + b.size;
    p.x >= b.position.x
        && p.y >= b.position.y
        && p.z >= b.position.z
        && p.x <= end.x
        && p.y <= end.y
        && p.z <= end.z
}

/// The engine's `AABB.intersects`: touching faces do not count.
fn intersects(a: &Aabb, b: &Aabb) -> bool {
    let (ae, be) = (a.position + a.size, b.position + b.size);
    a.position.x < be.x
        && ae.x > b.position.x
        && a.position.y < be.y
        && ae.y > b.position.y
        && a.position.z < be.z
        && ae.z > b.position.z
}

fn boxes(mode: &Gd<Object>, k: &Keys) -> AnyArray {
    mode.get(&k.volumes)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_array())
}

fn surface(volumes: &AnyArray, at: Vector3) -> f64 {
    volumes
        .iter_shared()
        .filter_map(|v| v.try_to::<Aabb>().ok())
        .find(|b| has_point(b, at))
        .map_or(f64::NAN, |b| (b.position.y + b.size.y) as f64)
}

fn touched(volumes: &AnyArray, reach: f64, feet: Vector3, radius: f64, height: f64) -> Aabb {
    let side = radius + reach;
    let hull = Aabb {
        position: feet - Vector3::new(side as f32, 0.0, side as f32),
        size: Vector3::new((side * 2.0) as f32, height as f32, (side * 2.0) as f32),
    };
    volumes
        .iter_shared()
        .filter_map(|v| v.try_to::<Aabb>().ok())
        .find(|b| intersects(b, &hull))
        .unwrap_or_default()
}

fn sign(v: f32) -> f32 {
    if v < 0.0 { -1.0 } else { 1.0 }
}

/// Horizontal unit vector from the ladder's face out toward the player: a ladder is thin, so along its short side.
fn away(b: &Aabb, feet: Vector3) -> Vector3 {
    let centre = b.position + b.size * 0.5;
    if b.size.x < b.size.z {
        Vector3::new(sign(feet.x - centre.x), 0.0, 0.0)
    } else {
        Vector3::new(0.0, 0.0, sign(feet.z - centre.z))
    }
}

/// `GSFpsTunables.height_at`.
fn height_at(tunables: &Gd<Object>, crouch: f64, k: &Keys) -> f64 {
    let stand: f64 = read(tunables, &k.stand_height);
    let low: f64 = read(tunables, &k.crouch_height);
    stand + (low - stand) * crouch.clamp(0.0, 1.0)
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimFpsVolumes {}

#[godot_api]
impl GSSimFpsVolumes {
    /// `GSFpsSwimMode.surface_at`: the surface over `at`, or NAN outside every box.
    #[func]
    fn surface_at(&self, mode: Gd<Object>, at: Vector3) -> f64 {
        crate::calls::hit("GSSimFpsVolumes.surface_at");
        KEYS.with(|k| surface(&boxes(&mode, k), at))
    }

    /// `GSFpsLadderMode.touching`: the first ladder a hull at `feet` touches, or an empty box.
    #[func]
    pub(crate) fn touching(
        &self,
        mode: Gd<Object>,
        feet: Vector3,
        radius: f64,
        height: f64,
    ) -> Aabb {
        crate::calls::hit("GSSimFpsVolumes.touching");
        KEYS.with(|k| {
            touched(
                &boxes(&mode, k),
                read(&mode, &k.reach),
                feet,
                radius,
                height,
            )
        })
    }

    /// `GSFpsSwimMode.has_room_to_float`.
    #[func]
    fn room(&self, mode: Gd<Object>, motor: Gd<Object>, state: Gd<Object>) -> bool {
        crate::calls::hit("GSSimFpsVolumes.room");
        let Some(at) = columns(&state) else {
            return false;
        };
        KEYS.with(|k| has_room(&mode, &motor, &state, at.position, SWIM.own(&mode), k))
    }

    /// `GSFpsSwimMode.update`; `noclip` is `GSFpsState.Mode.NOCLIP`.
    #[func]
    fn swim(&self, mode: Gd<Object>, motor: Gd<Object>, state: Gd<Object>, noclip: i64) {
        crate::calls::hit("GSSimFpsVolumes.swim");
        enter_water(mode, motor, &state, noclip);
    }

    /// `GSFpsLadderMode.update`; `noclip` is `GSFpsState.Mode.NOCLIP`.
    #[func]
    fn ladder(&self, mode: Gd<Object>, motor: Gd<Object>, state: Gd<Object>, noclip: i64) {
        crate::calls::hit("GSSimFpsVolumes.ladder");
        enter_ladder(mode, motor, &state, noclip);
    }
}

/// `GSFpsSwimMode.update`; `noclip` is `GSFpsState.Mode.NOCLIP`.
pub(crate) fn enter_water(mode: Gd<Object>, motor: Gd<Object>, state: &Gd<Object>, noclip: i64) {
    KEYS.with(|k| {
        let Some(at) = columns(state) else { return };
        let id: i64 = read(&mode, &k.mode_id);
        if id < 0 || at.mode == id || at.mode == noclip {
            return;
        }
        let own = SWIM.own(&mode);
        let mut mode = mode;
        let wet = if own & SWIM_IN != 0 {
            mode.call(&k.is_in, &[at.position.to_variant()])
                .booleanize()
        } else {
            !surface_over(&mode, at.position, own, k).is_nan()
        };
        if !wet {
            return;
        }
        let room = if own & SWIM_ROOM != 0 {
            mode.call(
                &k.has_room_to_float,
                &[motor.to_variant(), state.to_variant()],
            )
            .booleanize()
        } else {
            has_room(&mode, &motor, state, at.position, own, k)
        };
        if room {
            let mut motor = motor;
            motor.call(&k.set_mode, &[state.to_variant(), id.to_variant()]);
        }
    });
}

/// `GSFpsLadderMode.update`; `noclip` is `GSFpsState.Mode.NOCLIP`.
pub(crate) fn enter_ladder(mode: Gd<Object>, motor: Gd<Object>, state: &Gd<Object>, noclip: i64) {
    KEYS.with(|k| climb_on(mode, motor, state, noclip, k));
}

/// The surface over a player's waist.
fn surface_over(mode: &Gd<Object>, feet: Vector3, own: u32, k: &Keys) -> f64 {
    let waist: f64 = read(mode, &k.waist);
    let at = feet + Vector3::UP * waist as f32;
    if own & SWIM_SURFACE != 0 {
        return mode
            .clone()
            .call(&k.surface_at, &[at.to_variant()])
            .try_to_relaxed::<f64>()
            .unwrap_or(f64::NAN);
    }
    surface(&boxes(mode, k), at)
}

fn has_room(
    mode: &Gd<Object>,
    motor: &Gd<Object>,
    state: &Gd<Object>,
    feet: Vector3,
    own: u32,
    k: &Keys,
) -> bool {
    let surface = surface_over(mode, feet, own, k);
    if surface.is_nan() {
        return false;
    }
    let drop = feet.y as f64 - (surface - read::<f64>(mode, &k.float_depth));
    if drop <= 0.0 {
        return true;
    }
    let down = Vector3::DOWN * drop as f32;
    let hit = motor.clone().call(
        &k.probe,
        &[state.to_variant(), feet.to_variant(), down.to_variant()],
    );
    match hit.try_to::<Gd<Object>>() {
        Ok(hit) => !read::<bool>(&hit, &k.hit),
        Err(_) => true,
    }
}

fn climb_on(mode: Gd<Object>, motor: Gd<Object>, state: &Gd<Object>, noclip: i64, k: &Keys) {
    let mut mode = mode;
    let wish: Vector3 = read(&mode, &k.wish);
    // Spent: a tick with no command must not reuse the last one.
    write(&mut mode, &k.wish, Vector3::ZERO);
    let id: i64 = read(&mode, &k.mode_id);
    let Some(at) = columns(state) else { return };
    let now = at.mode;
    let volumes = boxes(&mode, k);
    if id < 0 || volumes.is_empty() || now == id || now == noclip {
        return;
    }
    let Some(tunables) = held::<Object>(&motor, &k.tunables) else {
        return;
    };
    let feet = at.position;
    let radius: f64 = read(&tunables, &k.radius);
    let height = height_at(&tunables, at.crouch, k);
    let rail = if LADDER.own(&mode) != 0 {
        mode.call(
            &k.touching,
            &[feet.to_variant(), radius.to_variant(), height.to_variant()],
        )
        .try_to::<Aabb>()
        .unwrap_or_default()
    } else {
        touched(&volumes, read(&mode, &k.reach), feet, radius, height)
    };
    if rail.size == Vector3::ZERO {
        return;
    }
    // A jump at the foot of a ladder, or off it, is a jump.
    if at.since_jump < 0.15 || read::<i64>(state, &k.tick) - read::<i64>(&mode, &k.jumped_off) < 32
    {
        return;
    }
    let velocity = at.velocity;
    let out = away(&rail, feet);
    let into = -(Vector3::new(velocity.x, 0.0, velocity.z).dot(out) as f64);
    // A wall behind a thin ladder zeroes the velocity before this reads it, so pushing into the face is also judged by
    // the commanded direction. Not within 0.3 m of the top: someone there walks off the lip into the face.
    let top = rail.position.y as f64 + rail.size.y as f64 - 0.3;
    let pushing = -(wish.dot(out) as f64) > 0.5 && (feet.y as f64) < top;
    if (now != GROUND && velocity.y < 0.0) || into > 0.25 || pushing {
        let (mut motor, mut state) = (motor, state.clone());
        motor.call(&k.set_mode, &[state.to_variant(), id.to_variant()]);
        write(&mut state, &k.velocity, Vector3::ZERO);
    }
}
