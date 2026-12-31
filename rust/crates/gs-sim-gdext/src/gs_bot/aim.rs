//! `GSBotAim`'s own methods for a caller without a brain's native think: each is one call here, which reads the aim's
//! fields and the settings' profile, turns or fires through the mind, and writes the fields back.

use crate::brain::GSSimBotMind;
use crate::game_frame::{num, obj};
use godot::prelude::*;

type Obj = Gd<Object>;
type Mind = Gd<GSSimBotMind>;

/// `GSBotAim.CONTINUE_WINDOW` and `RESUME_WINDOW`.
const CONTINUE_WINDOW: f64 = 0.25;
const RESUME_WINDOW: f64 = 1.5;

fn profile(aim: &Obj) -> Option<Obj> {
    obj(&obj(aim, "settings")?, "profile")
}

/// The profile in the mind's order, this weapon's reach and burst in it.
fn pack(io: &mut Vec<f64>, aim: &Obj, p: &Obj) {
    let burst = num(aim, "burst_k");
    for name in [
        "prediction",
        "track_lag",
        "overshoot",
        "aim_floor",
        "aim_settle",
        "fire_cone",
        "turn_smooth",
        "turn_rate",
    ] {
        io.push(num(p, name));
    }
    io.push(num(p, "max_range") * num(aim, "reach_k"));
    io.push(num(p, "burst_range"));
    io.push(num(p, "burst") * burst);
    io.push(num(p, "burst_pause") / burst);
}

fn view(aim: &Obj) -> Vector2 {
    Vector2::new(num(aim, "yaw") as f32, num(aim, "pitch") as f32)
}

fn turned(aim: &mut Obj, to: &PackedFloat64Array) -> Vector2 {
    if let &[yaw, pitch] = to.as_slice() {
        aim.set("yaw", &yaw.to_variant());
        aim.set("pitch", &pitch.to_variant());
    }
    view(aim)
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// `GSBotAim.engage` on `aim`: true when it starts a new engagement.
    #[func(gd_self)]
    fn aim_engage(
        mut this: Mind,
        mut aim: Gd<Object>,
        id: i64,
        eye: Vector3,
        point: Vector3,
        now: f64,
    ) -> bool {
        crate::calls::hit("GSSimBotMind.aim_engage");
        let same = aim.get("target_id").try_to::<i64>().ok() == Some(id);
        let gap = now - num(&aim, "last_seen_at");
        if same && gap <= CONTINUE_WINDOW {
            aim.set("last_seen_at", &now.to_variant());
            return false;
        }
        let Some(p) = profile(&aim) else {
            return false;
        };
        let resumed = same && gap <= num(&p, "memory").min(RESUME_WINDOW);
        let off = if eye.distance_to(point) > 0.01 {
            this.bind()
                .shot_error(num(&aim, "yaw"), num(&aim, "pitch"), eye, point)
        } else {
            0.0
        };
        let react_at = this.bind_mut().engage(
            resumed,
            now,
            off,
            num(&p, "reaction"),
            num(&p, "react_jitter"),
            num(&p, "notice"),
            num(&p, "aim_error"),
        );
        aim.set("target_id", &id.to_variant());
        aim.set("last_seen_at", &now.to_variant());
        aim.set("react_at", &react_at.to_variant());
        if resumed {
            return false;
        }
        aim.set("engaged_at", &now.to_variant());
        aim.set("seen_at", &now.to_variant());
        aim.set("first_shot_at", &f64::NAN.to_variant());
        aim.set("first_shot_error", &f64::NAN.to_variant());
        true
    }

    /// `GSBotAim.track` on `aim`: the new yaw and pitch.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn aim_track(
        mut this: Mind,
        mut aim: Gd<Object>,
        eye: Vector3,
        point: Vector3,
        velocity: Vector3,
        now: f64,
        dt: f64,
        projectile_speed: f64,
    ) -> Vector2 {
        crate::calls::hit("GSSimBotMind.aim_track");
        let solver = aim.get("aim_solver");
        if solver != aim.get("_solver_had") {
            this.bind_mut().set_aim_solver(solver.to());
            aim.set("_solver_had", &solver);
        }
        let Some(p) = profile(&aim) else {
            return view(&aim);
        };
        let mut io = Vec::with_capacity(18);
        io.extend([
            num(&aim, "yaw"),
            num(&aim, "pitch"),
            num(&aim, "engaged_at"),
            now,
            dt,
            projectile_speed,
        ]);
        pack(&mut io, &aim, &p);
        let to = this
            .bind_mut()
            .track(eye, point, velocity, PackedFloat64Array::from(io));
        turned(&mut aim, &to)
    }

    /// `GSBotAim.look_at_point` on `aim`: the new yaw and pitch.
    #[func(gd_self)]
    fn aim_look(
        mut this: Mind,
        mut aim: Gd<Object>,
        eye: Vector3,
        point: Vector3,
        dt: f64,
    ) -> Vector2 {
        crate::calls::hit("GSSimBotMind.aim_look");
        let Some(p) = profile(&aim) else {
            return view(&aim);
        };
        let to = this.bind_mut().look(
            num(&aim, "yaw"),
            num(&aim, "pitch"),
            eye,
            point,
            dt,
            num(&p, "prediction"),
            num(&p, "turn_smooth"),
            num(&p, "turn_rate"),
        );
        turned(&mut aim, &to)
    }

    /// `GSBotAim.trigger` on `aim`.
    #[func(gd_self)]
    fn aim_trigger(mut this: Mind, aim: Gd<Object>, now: f64, distance: f64) -> bool {
        crate::calls::hit("GSSimBotMind.aim_trigger");
        let Some(p) = profile(&aim) else {
            return false;
        };
        let mut io = Vec::with_capacity(15);
        io.extend([
            num(&aim, "yaw"),
            num(&aim, "pitch"),
            num(&aim, "react_at"),
        ]);
        pack(&mut io, &aim, &p);
        this.bind_mut()
            .trigger(now, distance, PackedFloat64Array::from(io))
    }
}
