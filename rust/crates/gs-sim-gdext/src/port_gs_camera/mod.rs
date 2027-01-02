//! `GSCameraFreeLook`: the yaw, pitch and movement of a roaming camera a game drives itself.
//! `GSSpectatorFreeCam` does the same steps on this object from `spectate_camera::free`.
use crate::game_frame::num;
use godot::builtin::EulerOrder;
use godot::prelude::*;
use std::f64::consts::{PI, TAU};

type Obj = Gd<Object>;

const MAX_PITCH_DEG: f64 = 89.;

fn basis(look: &Obj) -> Basis {
    let angles = Vector3::new(num(look, "pitch") as f32, num(look, "yaw") as f32, 0.);
    Basis::from_euler(EulerOrder::YXZ, angles)
}

fn aim(look: &mut Obj, pitch: f64, yaw: f64) {
    let limit = MAX_PITCH_DEG.to_radians();
    look.set("pitch", &pitch.clamp(-limit, limit).to_variant());
    look.set("yaw", &yaw.to_variant());
}

#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimCameraFreeLook {}

#[godot_api]
impl GSSimCameraFreeLook {
    /// Starts from an existing camera so a roam begins where the view already was.
    #[func(gd_self)]
    fn seed_from(this: Gd<Self>, t: Transform3D) {
        let mut look: Obj = this.upcast();
        let angles = t.basis.orthonormalized().get_euler();
        aim(&mut look, angles.x as f64, angles.y as f64);
        look.set("position", &t.origin.to_variant());
    }

    /// Turns by `delta_angles` radians: x is yaw, y is pitch (up positive).
    #[func(gd_self)]
    fn look(this: Gd<Self>, delta_angles: Vector2) {
        let mut look: Obj = this.upcast();
        let yaw = (num(&look, "yaw") + delta_angles.x as f64 + PI).rem_euclid(TAU) - PI;
        let pitch = num(&look, "pitch") + delta_angles.y as f64;
        aim(&mut look, pitch, yaw);
    }

    #[func(gd_self)]
    fn get_basis(this: Gd<Self>) -> Basis {
        basis(&this.upcast())
    }

    #[func(gd_self)]
    fn get_transform(this: Gd<Self>) -> Transform3D {
        let look: Obj = this.upcast();
        Transform3D::new(basis(&look), look.get("position").to())
    }

    /// Flies for `delta` seconds. `movement` is x right, y world up, z forward along the view, each in -1..1.
    #[func(gd_self)]
    fn step(
        this: Gd<Self>,
        cfg: Obj,
        movement: Vector3,
        fast: bool,
        slow: bool,
        delta: f64,
    ) -> Transform3D {
        let mut look: Obj = this.upcast();
        let mut speed = num(&cfg, "free_speed");
        if fast {
            speed *= num(&cfg, "free_fast_scale");
        } else if slow {
            speed *= num(&cfg, "free_slow_scale");
        }
        let turned = basis(&look);
        let mut wish =
            turned.col_a() * movement.x + Vector3::UP * movement.y - turned.col_c() * movement.z;
        if wish.length_squared() > 1. {
            wish = wish.normalized();
        }
        let position = look.get("position").to::<Vector3>() + wish * (speed * delta) as f32;
        look.set("position", &position.to_variant());
        Transform3D::new(turned, position)
    }
}
