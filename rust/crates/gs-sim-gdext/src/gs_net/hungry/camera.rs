//! Frame a living monster by the mass-weighted centre of its drawn pieces. A
//! spectating player's selected camera takes precedence over the local body.
use super::{Obj, flag, num, obj};
use crate::hunger::body::GSSimHungerBody;
use crate::stock::Stock;
use godot::classes::{Camera2D, Engine, Node2D};
use godot::prelude::*;
static CAMERA: Stock = Stock::new(
    "hungry_camera.gd",
    &["_monster", "_watched", "_target_radius"],
);
static SPECTATE: Stock = Stock::new("hungry_spectate.gd", &["camera_position"]);
pub(super) fn alpha(node: &Obj) -> f64 {
    if let Some(clock) = obj(node, "render_clock") {
        return crate::net_clock_frame::render_alpha(&clock, -1., -1.);
    }
    Engine::singleton()
        .get_physics_interpolation_fraction()
        .clamp(0., 1.)
}
fn focus(camera: &Obj) -> Option<Vector2> {
    if CAMERA.own(camera) & 2 != 0 {
        return camera.clone().call("_watched", &[]).try_to().ok();
    }
    let source = camera.get("position_source").try_to::<Callable>().ok()?;
    if let Some(client) = obj(camera, "_client")
        .filter(|client| source.object().is_some_and(|owner| &owner == client))
    {
        let mut host = obj(&obj(&client, "world")?, "spectate")?;
        let id = super::client::local(&client);
        if !SPECTATE.extends(&host) || SPECTATE.own(&host) != 0 {
            return host.call("camera_position", vslice![id]).try_to().ok();
        }
        let key = GString::from(id.to_string().as_str());
        if crate::spectate_camera::host::watching(&host, &key).0 == 0 {
            return None;
        }
        let at = crate::spectate_camera::host::camera(&host, key).origin;
        return Some(Vector2::new(at.x, at.z));
    }
    if source.is_valid() {
        source.call(&[]).try_to().ok()
    } else {
        None
    }
}
pub(crate) fn step(rig: &Gd<Camera2D>) -> f64 {
    let camera = rig.clone().upcast::<Object>();
    let monster = if CAMERA.own(&camera) & 1 != 0 {
        camera.clone().call("_monster", &[]).try_to().ok()
    } else {
        super::client::source(&camera)
    };
    let alive = monster.filter(|m| flag(m, "alive"));
    let watched = focus(&camera);
    let measure = GSSimHungerBody::new_gd();
    if let Ok(mut anchor) = camera.get("_anchor").try_to::<Gd<Node2D>>()
        && anchor.is_instance_valid()
    {
        if let Some(at) = watched {
            anchor.set_global_position(at);
        } else if let Some(monster) = &alive {
            anchor.set_global_position(
                measure
                    .bind()
                    .drawn_centre(monster.get("pieces").to(), alpha(&camera)),
            );
        }
    }
    if CAMERA.own(&camera) & 4 != 0 {
        return camera.clone().call("_target_radius", &[]).to();
    }
    if let Some(monster) = alive {
        return measure.bind().spread(monster.get("pieces").to());
    }
    if watched.is_some() {
        num(&camera, "reference_radius") * 0.6
    } else {
        0.
    }
}
