//! The independent parts of a Fatal Contact frame. The engine calls these nodes in scene
//! order, including while the main client has stopped drawing during a level change.

use godot::builtin::AnyArray;
use godot::classes::{GeometryInstance3D, Node3D};
use godot::prelude::*;

use crate::fc_tick::{float, object, path, who};
use crate::flag_view::GSSimFlagView;
use crate::hurt_sway::GSSimHurtSway;
use crate::parachute::GSSimParachute;
use crate::ribbons::GSSimKnifeTrail;
use crate::stock::Stock;
use crate::thrown::GSSimRounds;

use super::jail::GSSimFcJailView;
mod voice;

/// One flag frame, with the current handedness even if it changed since the map loaded.
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimFcFlagNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimFcFlagNode {
    fn process(&mut self, delta: f64) {
        static FLAGS: Stock = Stock::new("fc_flag_view.gd", &["refresh"]);
        let mut view = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        if FLAGS.own(&view) != 0 {
            view.call("refresh", &[]);
            return;
        }
        let Some(markers) =
            object(&view, "_markers").and_then(|m| m.try_cast::<GSSimFlagView>().ok())
        else {
            return;
        };
        let left =
            object(&view, "FcFlagCarry").is_some_and(|carry| carry.get("left_handed").booleanize());
        GSSimFlagView::refresh(markers, view, delta, left);
    }
}

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimFcJailNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimFcJailNode {
    fn process(&mut self, _delta: f64) {
        let view = self.to_gd().upcast::<Node3D>();
        if view.get("jail").is_nil() {
            return;
        }
        let Ok(mut native) = view.get("_native").try_to::<Gd<GSSimFcJailView>>() else {
            return;
        };
        let _free = self.base_mut();
        native.bind_mut().draw(view);
    }
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcHurtSwayNode {
    base: Base<Node>,
}

#[godot_api]
impl GSSimFcHurtSwayNode {
    #[func(gd_self)]
    fn push(this: Gd<Self>, amount: f64, side: f64) {
        let mut node = this.upcast::<Node>();
        let Some(rules) = object(&node.clone().upcast(), "rules") else {
            return;
        };
        let Ok(mut spring) = node.get("_spring").try_to::<Gd<GSSimHurtSway>>() else {
            return;
        };
        let read = |key: &str| float(&rules.get(key));
        if spring.bind_mut().push(
            amount,
            side,
            read("sway"),
            read("sway_degrees"),
            read("sway_sec"),
            read("sway_aimed"),
        ) {
            node.set_process(true);
        }
    }

    #[func(gd_self)]
    fn hurt(this: Gd<Self>, damage: Gd<Object>) {
        let mut node = this.clone().upcast::<Object>();
        let Ok(local) = node.get("local_fn").try_to::<Callable>() else {
            return;
        };
        if !local.is_valid() {
            return;
        }
        let Ok(body) = local.call(&[]).try_to::<Gd<Object>>() else {
            return;
        };
        let Some(camera) = object(&body, "camera").and_then(|c| c.try_cast::<Node3D>().ok()) else {
            return;
        };
        let direction = damage.get("direction").to::<Vector3>();
        let across = direction.dot(camera.get_global_basis().col_a());
        let side = if across.abs() > 0.1 {
            f64::from(across.signum())
        } else {
            -float(&node.get("_side"))
        };
        node.set("_side", &side.to_variant());
        static SWAY: Stock = Stock::new("fc_hurt_sway.gd", &["push"]);
        let amount = float(&damage.get("amount"));
        if SWAY.own(&node) != 0 {
            node.call("push", &vslice![amount, side]);
        } else {
            Self::push(this, amount, side);
        }
    }
}

#[godot_api]
impl INode for GSSimFcHurtSwayNode {
    fn process(&mut self, delta: f64) {
        let view = self.to_gd().upcast::<Node>();
        let Ok(spring) = view.get("_spring").try_to::<Gd<GSSimHurtSway>>() else {
            return;
        };
        let _free = self.base_mut();
        GSSimHurtSway::frame(spring, view, delta);
    }
}

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimFcKnifeTrailNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimFcKnifeTrailNode {
    fn process(&mut self, delta: f64) {
        let mut trail = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        // The knife's bounds have been measured by now. Building earlier would include the trail.
        if trail.get("_drawn").is_nil() {
            trail.call("_build", &[]);
        }
        let Ok(mut streak) = trail.get("_native").try_to::<Gd<GSSimKnifeTrail>>() else {
            return;
        };
        let glint = trail.get("_glint").try_to::<Gd<GeometryInstance3D>>().ok();
        let scale = float(&trail.get("flight_scale"));
        streak.bind_mut().fly(trail, glint, delta, scale);
    }
}

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimFcProjectileNode {
    base: Base<Node3D>,
}

#[godot_api]
impl GSSimFcProjectileNode {
    /// The round signals may add a new projectile in this very frame.
    #[func]
    fn present(&mut self, delta: f64) {
        let mut view = self.to_gd().upcast::<Object>();
        let Ok(rounds) = view.get("_rounds").try_to::<Gd<GSSimRounds>>() else {
            return;
        };
        let flights = path(&view, &["projectiles", "flights"]).and_then(|f| f.try_cast().ok());
        view.set("_delta", &delta.to_variant());
        let _free = self.base_mut();
        GSSimRounds::step(rounds, flights, delta);
    }
}

#[godot_api]
impl INode3D for GSSimFcProjectileNode {
    fn process(&mut self, delta: f64) {
        self.present(delta);
    }
}

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimFcParachuteNode {
    #[init(val = GSSimParachute::new_gd())]
    canopy: Gd<GSSimParachute>,
    base: Base<Node3D>,
}

#[godot_api]
impl GSSimFcParachuteNode {
    #[func]
    fn place_canopy(&mut self) {
        let view = self.to_gd().upcast::<Object>();
        let (Some(player), Some(own)) = (object(&view, "_own_player"), object(&view, "_own"))
        else {
            self.base_mut().set_process(false);
            return;
        };
        let canopy = self.canopy.clone();
        let _free = self.base_mut();
        canopy.bind().place(player, own, who::eye_height());
    }
}

#[godot_api]
impl INode3D for GSSimFcParachuteNode {
    fn process(&mut self, _delta: f64) {
        self.place_canopy();
    }
}

#[cfg(feature = "vehicle")]
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimFcArmsNode {
    base: Base<Node3D>,
}

#[cfg(feature = "vehicle")]
#[godot_api]
impl INode3D for GSSimFcArmsNode {
    fn process(&mut self, delta: f64) {
        let host = self.to_gd().upcast::<Node3D>();
        let (Ok(arms), Ok(follow)) = (
            host.get("_frame_native")
                .try_to::<Gd<super::arms::GSSimFcArms>>(),
            host.get("_follow")
                .try_to::<Gd<crate::view_follow::GSSimViewFollow>>(),
        ) else {
            return;
        };
        let mut node = self.base_mut();
        if !super::arms::GSSimFcArms::frame(arms, host, follow, delta) {
            node.set_process(false);
        }
    }
}

#[derive(Clone)]
struct Seat {
    follow: Gd<Object>,
    readout: Gd<Object>,
    input: Gd<Object>,
    third: Variant,
    first: Variant,
    zoom: i64,
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcSeatNode {
    seat: Option<Seat>,
    base: Base<Node>,
}

#[godot_api]
impl GSSimFcSeatNode {
    #[func]
    fn configure_seat(
        &mut self,
        follow: Gd<Object>,
        readout: Gd<Object>,
        input: Gd<Object>,
        third: Variant,
        first: Variant,
        zoom: i64,
    ) {
        self.seat = Some(Seat {
            follow,
            readout,
            input,
            third,
            first,
            zoom,
        });
    }
}

#[godot_api]
impl INode for GSSimFcSeatNode {
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let Some(seat) = self.seat.clone() else {
            return;
        };
        let view = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        crate::fc_tick::vehicle_view::input(&view, &event, &seat.first, &seat.third);
    }

    fn process(&mut self, delta: f64) {
        let Some(seat) = self.seat.clone() else {
            return;
        };
        let view = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        crate::fc_tick::vehicle_view::GSSimFcVehicleView {}.frame(
            view,
            delta,
            seat.follow,
            seat.readout,
            seat.input,
            seat.third,
            seat.first,
            seat.zoom,
        );
    }
}

/// Health sampling is independent of whether a voice is enabled. A connected client's
/// copy of the damaged body still needs the flinch, even with all sound turned off.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimFcHurtVoicesNode {
    elapsed: f64,
    base: Base<Node>,
}

#[godot_api]
impl GSSimFcHurtVoicesNode {
    #[func]
    fn body_of(&self, player: Gd<Object>) -> StringName {
        let view = self.to_gd().upcast::<Object>();
        let Some(mut game) = object(&view, "game") else {
            return StringName::default();
        };
        voice::body(&view, &mut game, &player)
    }

    #[func]
    fn _grunt(&self, player: Gd<Object>, amount: f64, lethal: bool, own: bool) {
        let mut view = self.to_gd().upcast::<Object>();
        if !lethal && let Some(mut game) = object(&view, "game") {
            voice::grunt_stock(&mut view, &mut game, &player, amount, own);
        }
    }

    #[func]
    fn look(&mut self) {
        let mut view = self.to_gd().upcast::<Object>();
        let (Some(mut game), Ok(mut watch)) = (
            object(&view, "game"),
            view.get("_native")
                .try_to::<Gd<crate::crowd_look::GSSimCrowdLook>>(),
        ) else {
            return;
        };
        let _free = self.base_mut();
        let Ok(players) = who::players(&mut game).try_to::<AnyArray>() else {
            return;
        };
        let local = view
            .get("local_fn")
            .try_to::<Callable>()
            .ok()
            .filter(|f| f.is_valid())
            .map_or(Variant::nil(), |f| f.call(&[]));
        let drops = watch.bind_mut().drops(players.clone(), local, true, 0.0);
        for row in drops.as_slice().chunks_exact(4) {
            let Some(player) = players.get(row[0] as usize) else {
                continue;
            };
            let lethal = row[2] > 0.0;
            let own = row[3] > 0.0;
            if !lethal
                && let Ok(mut body) = player.try_to::<Gd<Object>>()
                && body.has_method("flinch_seen")
            {
                #[cfg(feature = "figure")]
                crate::figure_strike::flinch_seen(&mut body);
                #[cfg(not(feature = "figure"))]
                body.call("flinch_seen", &[]);
            }
            if !lethal
                && (own
                    || object(&game, "hurt_rules").is_some_and(|r| r.get("others").booleanize()))
            {
                if let Ok(body) = player.try_to::<Gd<Object>>() {
                    voice::grunt(&mut view, &mut game, &body, row[1], own);
                }
            }
        }
    }
}

#[godot_api]
impl INode for GSSimFcHurtVoicesNode {
    fn process(&mut self, delta: f64) {
        self.elapsed += delta;
        if self.elapsed >= 0.05 {
            self.elapsed = 0.0;
            self.look();
        }
    }
}
