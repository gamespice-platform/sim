//! gs-player-controller's once-a-tick movement mode switching: into the water, onto a ladder. `GSFpsSwimMode.update`
//! and `GSFpsLadderMode.update` are these; a game's own native after-move calls them directly. A switch itself goes
//! through `GSFpsMotor.set_mode`, so the modes' enter and exit hooks run.

use godot::builtin::Aabb;
use godot::prelude::*;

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

fn number(of: &Gd<Object>, name: &str) -> f64 {
    of.get(name).try_to::<f64>().unwrap_or(0.0)
}

fn boxes(mode: &Gd<Object>) -> Array<Aabb> {
    mode.get("volumes").try_to::<Array<Aabb>>().unwrap_or_default()
}

/// `AABB.has_point`: the faces are inside.
fn holds(b: &Aabb, p: Vector3) -> bool {
    let end = b.position + b.size;
    p.x >= b.position.x && p.y >= b.position.y && p.z >= b.position.z && p.x <= end.x && p.y <= end.y && p.z <= end.z
}

/// `AABB.intersects`: touching faces do not count.
fn crosses(a: &Aabb, b: &Aabb) -> bool {
    let (ae, be) = (a.position + a.size, b.position + b.size);
    a.position.x < be.x && ae.x > b.position.x && a.position.y < be.y && ae.y > b.position.y
        && a.position.z < be.z && ae.z > b.position.z
}

fn set_mode(motor: &mut Gd<Object>, state: &Gd<Object>, mode: i64) {
    motor.call("set_mode", &[state.to_variant(), mode.to_variant()]);
}

/// `GSFpsSwimMode.update`. [param subclass]: a game's own swim mode, asked `is_in` and `has_room_to_float` itself.
pub(crate) fn swim(swim: &mut Gd<Object>, motor: &mut Gd<Object>, state: &Gd<Object>, subclass: bool) {
    let mode_id = swim.get("mode_id").try_to::<i64>().unwrap_or(-1);
    let Some(at) = columns(state) else { return };
    if mode_id < 0 || at.mode == mode_id || at.mode == NOCLIP {
        return;
    }
    let floats = if subclass {
        swim.call("is_in", &[at.position.to_variant()]).booleanize()
            && swim.call("has_room_to_float", &[motor.to_variant(), state.to_variant()]).booleanize()
    } else {
        let waist = at.position + Vector3::UP * number(swim, "waist") as f32;
        let surface = boxes(swim).iter_shared().find(|b| holds(b, waist)).map(|b| b.position.y + b.size.y);
        surface.is_some_and(|surface| {
            // Shallower than a floating swimmer's feet hang: waded, unless there is room below after all.
            let drop = at.position.y - (surface - number(swim, "float_depth") as f32);
            drop <= 0.0 || {
                let down = Vector3::DOWN * drop;
                let hit = motor.call("probe", &[state.to_variant(), at.position.to_variant(), down.to_variant()]);
                hit.try_to::<Gd<Object>>().is_ok_and(|hit| !hit.get("hit").booleanize())
            }
        })
    };
    if floats {
        set_mode(motor, state, mode_id);
    }
}

/// `GSFpsLadderMode.update`. [param subclass]: a game's own ladder mode, asked `touching` itself.
pub(crate) fn ladder(ladder: &mut Gd<Object>, motor: &mut Gd<Object>, state: &Gd<Object>, subclass: bool) {
    let intent = ladder.get("wish").try_to::<Vector3>().unwrap_or(Vector3::ZERO);
    // Spent: a tick with no command must not reuse the last one.
    if intent != Vector3::ZERO {
        ladder.set("wish", &Vector3::ZERO.to_variant());
    }
    let mode_id = ladder.get("mode_id").try_to::<i64>().unwrap_or(-1);
    let volumes = boxes(ladder);
    let Some(at) = columns(state) else { return };
    if mode_id < 0 || volumes.is_empty() || at.mode == mode_id || at.mode == NOCLIP {
        return;
    }
    let Ok(t) = motor.get("tunables").try_to::<Gd<Object>>() else { return };
    let radius = number(&t, "radius");
    let (stand, crouched) = (number(&t, "stand_height"), number(&t, "crouch_height"));
    let height = stand + (crouched - stand) * at.crouch.clamp(0.0, 1.0);
    let found = if subclass {
        let with = [at.position.to_variant(), radius.to_variant(), height.to_variant()];
        ladder.call("touching", &with).try_to::<Aabb>().ok().filter(|b| b.size != Vector3::ZERO)
    } else {
        let side = (radius + number(ladder, "reach")) as f32;
        let hull = Aabb::new(
            at.position - Vector3::new(side, 0.0, side),
            Vector3::new(side * 2.0, height as f32, side * 2.0),
        );
        volumes.iter_shared().find(|b| crosses(b, &hull))
    };
    let Some(found) = found else { return };
    let tick = state.get("tick").try_to::<i64>().unwrap_or(0);
    let jumped_off = ladder.get("_jumped_off_tick").try_to::<i64>().unwrap_or(-1000);
    // A jump at the foot of a ladder, or off it, is a jump.
    if at.since_jump < 0.15 || tick - jumped_off < 32 {
        return;
    }
    let flat = Vector3::new(at.velocity.x, 0.0, at.velocity.z);
    let away = away(&found, at.position);
    let into = -flat.dot(away);
    // A wall behind a thin ladder zeroes the velocity before this reads it, so pushing into the face is also judged
    // by the commanded direction; not within 0.3 m of the top, where somebody walks off the lip into the face.
    let pushing = -intent.dot(away) > 0.5 && at.position.y < found.position.y + found.size.y - 0.3;
    if (at.mode != GROUND && at.velocity.y < 0.0) || into > 0.25 || pushing {
        set_mode(motor, state, mode_id);
        state.clone().set("velocity", &Vector3::ZERO.to_variant());
    }
}

/// `GSFpsLadderMode._away`: a ladder is thin, so its normal is the short horizontal axis.
fn away(b: &Aabb, feet: Vector3) -> Vector3 {
    let c = b.position + b.size * 0.5;
    let sign = |d: f32| if d != 0.0 { d.signum() } else { 1.0 };
    if b.size.x < b.size.z {
        Vector3::new(sign(feet.x - c.x), 0.0, 0.0)
    } else {
        Vector3::new(0.0, 0.0, sign(feet.z - c.z))
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimModeSwitch {}

#[godot_api]
impl GSSimModeSwitch {
    #[func]
    fn swim(&self, mut mode: Gd<Object>, mut motor: Gd<Object>, state: Gd<Object>, subclass: bool) {
        crate::calls::hit("GSSimModeSwitch.swim");
        swim(&mut mode, &mut motor, &state, subclass);
    }

    #[func]
    fn ladder(&self, mut mode: Gd<Object>, mut motor: Gd<Object>, state: Gd<Object>, subclass: bool) {
        crate::calls::hit("GSSimModeSwitch.ladder");
        ladder(&mut mode, &mut motor, &state, subclass);
    }
}
