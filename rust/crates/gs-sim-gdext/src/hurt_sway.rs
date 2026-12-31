//! `GSSimHurtSway`: the sway of the gun in your hands after a hit, stepped and written to the view model in one call a
//! frame while it moves (`gs_sim_present::sway`).

use godot::prelude::*;
use gs_sim_present::sway::{Sway, SwayRules};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHurtSway {
    spring: Sway,
}

#[godot_api]
impl GSSimHurtSway {
    /// Knocks the gun for [param amount] of damage; [param side] is 1 for a shove to the right, -1 to the left. The
    /// server's `fc_hurt_sway`, `_degrees`, `_sec` and `_aimed` hold until the next hit. False when nothing moves.
    #[func]
    pub(crate) fn push(
        &mut self,
        amount: f64,
        side: f64,
        sway: f64,
        degrees: f64,
        seconds: f64,
        aimed: f64,
    ) -> bool {
        crate::calls::hit("GSSimHurtSway.push");
        let rules = SwayRules {
            sway,
            degrees,
            seconds,
            aimed,
        };
        self.spring.push(amount, side, rules)
    }

    /// One frame of [param node] (`game/fc_hurt_sway.gd`), which runs while the gun moves or a stun lasts: the spring moves
    /// on, dropped at once for a dead player, and the gun in their hands turns by it and by the stun, the less the
    /// further its sights are up. The node stops once both are at rest.
    #[func(gd_self)]
    pub(crate) fn frame(this: Gd<Self>, node: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimHurtSway.frame");
        let asked = node.clone();
        let from = |name: &str| {
            if let Ok(client) = asked.get("_client").try_to::<Gd<Object>>()
                && client.is_instance_valid()
            {
                return client
                    .get(if name == "local_fn" {
                        "player"
                    } else {
                        "view_model"
                    })
                    .try_to::<Gd<Object>>()
                    .ok();
            }
            let given: Callable = asked.get(name).try_to().ok()?;
            let given = given.is_valid().then(|| given.call(&[]))?;
            given.try_to::<Gd<Object>>().ok()
        };
        let mut node = node;
        #[cfg(feature = "motor")]
        let alive = from("local_fn").is_some_and(|mut body| crate::fc_tick::who::living(&mut body));
        #[cfg(not(feature = "motor"))]
        let alive =
            from("local_fn").is_some_and(|mut body| body.call("is_alive", &[]).booleanize());
        let stun: Option<Gd<Object>> = node.get("stun").try_to().ok();
        if !alive && let Some(stun) = &stun {
            #[cfg(feature = "present")]
            crate::concussion::clear_stun(&mut stun.clone());
            #[cfg(not(feature = "present"))]
            stun.clone().call("clear", &[]);
        }
        let model = from("model_fn").and_then(|m| m.try_cast::<Node3D>().ok());
        let (scoped, aim) = model.clone().map_or((false, 0.0), |mut model| {
            #[cfg(all(feature = "world_hold", feature = "net_history"))]
            if let Ok(frame) = model
                .get("_frame")
                .try_to::<Gd<crate::view_frame::GSSimViewModelFrame>>()
            {
                static STOCK: crate::stock::Stock =
                    crate::stock::Stock::new("aw_view_model.gd", &["aim_fraction", "is_scoped"]);
                if STOCK.extends(&model) && STOCK.own(&model) == 0 {
                    let aim = model.get("_aim_fraction").to::<f64>().clamp(0., 1.);
                    return (
                        crate::view_frame::GSSimViewModelFrame::is_scoped(frame, model),
                        aim * aim * (3. - 2. * aim),
                    );
                }
            }
            let aim = model.call("aim_fraction", &[]);
            (
                model.call("is_scoped", &[]).booleanize(),
                aim.try_to_relaxed::<f64>().unwrap_or(0.0),
            )
        });
        let shaken: Vector3 = stun
            .as_ref()
            .and_then(|s| s.get("gun").try_to().ok())
            .unwrap_or_default();
        let (moving, t) = {
            let mut this = this;
            let mut this = this.bind_mut();
            let spring = &mut this.spring;
            let moving = alive && spring.step(delta);
            if !moving {
                spring.rest();
            }
            (moving, spring.turn(aim, scoped))
        };
        if let Some(mut model) = model {
            let turn = |a: f32, b: f32| f64::from(a + b).to_radians() as f32;
            model.set_rotation(Vector3::new(
                turn(t.x, shaken.x),
                turn(t.y, shaken.y),
                turn(t.z, shaken.z),
            ));
        }
        if !moving {
            let level = stun.and_then(|s| s.get("level").try_to_relaxed::<f64>().ok());
            node.set_process(level.unwrap_or(0.0) > 0.0);
        }
    }
}

pub(crate) fn local(node: &Gd<Object>) -> Option<Gd<Object>> {
    if let Ok(client) = node.get("_client").try_to::<Gd<Object>>()
        && client.is_instance_valid()
    {
        return client.get("player").try_to().ok();
    }
    let given = node.get("local_fn").try_to::<Callable>().ok()?;
    given
        .is_valid()
        .then(|| given.call(&[]).try_to().ok())
        .flatten()
}
