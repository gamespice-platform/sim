//! The spectator's free camera uses the same yaw, pitch and movement in every client.
use crate::stock::Stock;
use godot::builtin::EulerOrder;
use godot::prelude::*;
type Obj = Gd<Object>;
static CAM: Stock = Stock::new(
    "gs_spectator_free_cam.gd",
    &["seed_from", "look", "step", "basis", "transform"],
);
fn look(host: &Obj) -> Option<Obj> {
    host.get("_look").try_to().ok()
}
fn angles(look: &Obj) -> Vector3 {
    Vector3::new(
        look.get("pitch").to::<f64>() as f32,
        look.get("yaw").to::<f64>() as f32,
        0.,
    )
}
fn set(look: &mut Obj, pitch: f64, yaw: f64) {
    look.set("pitch", &pitch.to_variant());
    look.set("yaw", &yaw.to_variant());
}
fn seed(host: &Obj, t: Transform3D) {
    let Some(mut look) = look(host) else { return };
    let a = t.basis.orthonormalized().get_euler();
    let limit = 89.0f64.to_radians();
    set(
        &mut look,
        f64::from(a.x).clamp(-limit, limit),
        f64::from(a.y),
    );
    look.set("position", &t.origin.to_variant());
}
fn turn(host: &Obj, by: Vector2) {
    let Some(mut look) = look(host) else { return };
    use std::f64::consts::{PI, TAU};
    let limit = 89.0f64.to_radians();
    let yaw = (crate::game_frame::num(&look, "yaw") + f64::from(by.x) + PI).rem_euclid(TAU) - PI;
    let pitch = crate::game_frame::num(&look, "pitch") + f64::from(by.y);
    set(&mut look, pitch.clamp(-limit, limit), yaw);
}
fn orientation(host: &Obj) -> Basis {
    look(host).map_or(Basis::IDENTITY, |look| {
        Basis::from_euler(EulerOrder::YXZ, angles(&look))
    })
}
fn transform(host: &Obj) -> Transform3D {
    let Some(look) = look(host) else {
        return Transform3D::IDENTITY;
    };
    Transform3D::new(
        Basis::from_euler(EulerOrder::YXZ, angles(&look)),
        look.get("position").to(),
    )
}
fn drive(host: &Obj, wish: Vector3, fast: bool, slow: bool, delta: f64) -> Transform3D {
    let Some(mut look) = look(host) else {
        return Transform3D::IDENTITY;
    };
    let basis = Basis::from_euler(EulerOrder::YXZ, angles(&look));
    let rules = host.get("rules").try_to::<Obj>().ok();
    let speed = |name: &str, fallback: f64| {
        rules
            .as_ref()
            .map_or(fallback, |r| crate::game_frame::num(r, name))
    };
    let scale = if fast {
        speed("roam_fast_scale", 3.)
    } else if slow {
        speed("roam_slow_scale", 0.25)
    } else {
        1.
    };
    let mut motion = basis.col_a() * wish.x + Vector3::UP * wish.y - basis.col_c() * wish.z;
    if motion.length_squared() > 1. {
        motion = motion.normalized();
    }
    let pos = look.get("position").to::<Vector3>()
        + motion * (speed("roam_speed", 12.) * scale) as f32 * delta as f32;
    look.set("position", &pos.to_variant());
    Transform3D::new(basis, pos)
}
pub(crate) fn start(host: &mut Obj, t: Transform3D) {
    if CAM.extends(host) && CAM.own(host) & 1 == 0 {
        seed(host, t);
    } else {
        host.call("seed_from", vslice![t]);
    }
}
pub(crate) fn rotate(host: &mut Obj, by: Vector2) {
    if CAM.extends(host) && CAM.own(host) & 2 == 0 {
        turn(host, by);
    } else {
        host.call("look", vslice![by]);
    }
}
pub(crate) fn step(
    host: &mut Obj,
    wish: Vector3,
    fast: bool,
    slow: bool,
    delta: f64,
) -> Transform3D {
    if CAM.extends(host) && CAM.own(host) & 4 == 0 {
        drive(host, wish, fast, slow, delta)
    } else {
        host.call("step", vslice![wish, fast, slow, delta])
            .try_to()
            .unwrap_or(Transform3D::IDENTITY)
    }
}
pub(crate) fn place(host: &mut Obj, position: Vector3, fallback: Transform3D) -> Transform3D {
    if CAM.extends(host)
        && CAM.own(host) & 16 == 0
        && let Some(mut look) = look(host)
    {
        look.set("position", &position.to_variant());
        return transform(host);
    }
    host.set("position", &position.to_variant());
    host.call("transform", &[]).try_to().unwrap_or(fallback)
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimSpectatorFreeCam {}
#[godot_api]
impl GSSimSpectatorFreeCam {
    #[func(gd_self)]
    fn seed_from(this: Gd<Self>, t: Transform3D) {
        seed(&this.upcast(), t);
    }
    #[func(gd_self)]
    fn look(this: Gd<Self>, delta_angles: Vector2) {
        turn(&this.upcast(), delta_angles);
    }
    #[func(gd_self)]
    fn basis(this: Gd<Self>) -> Basis {
        orientation(&this.upcast())
    }
    #[func(gd_self)]
    fn transform(this: Gd<Self>) -> Transform3D {
        transform(&this.upcast())
    }
    #[func(gd_self)]
    fn step(this: Gd<Self>, movement: Vector3, fast: bool, slow: bool, delta: f64) -> Transform3D {
        drive(&this.upcast(), movement, fast, slow, delta)
    }
}
