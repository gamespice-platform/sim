//! Camera and viewer queries shared by the spectator host and client presentation.
use super::GSSimSpectateCamera;
use godot::classes::{DisplayServer, Os};
use godot::prelude::*;

type Obj = Gd<Object>;

fn view(host: &Obj, key: &GString) -> Option<(Obj, Obj)> {
    let manager = host.get("manager").try_to::<Obj>().ok()?;
    let view = manager
        .get("_views")
        .try_to::<AnyDictionary>()
        .ok()?
        .get(key)?
        .try_to::<Obj>()
        .ok()?;
    Some((manager, view))
}

fn call(owner: &Obj, name: &str, key: &GString) -> Option<Variant> {
    let hook = owner.get(name).try_to::<Callable>().ok()?;
    hook.is_valid().then(|| hook.call(&vslice![key]))
}

pub(crate) fn watching(host: &Obj, key: &GString) -> (i64, GString) {
    let Some((_, v)) = view(host, key) else {
        return (0, GString::new());
    };
    let mode = v.get("mode").to::<i64>();
    (
        mode,
        if mode == 0 {
            GString::new()
        } else {
            v.get("target").stringify()
        },
    )
}

pub(crate) fn camera(host: &Obj, key: GString) -> Transform3D {
    let Some((manager, mut view)) = view(host, &key) else {
        return Transform3D::IDENTITY;
    };
    let mode = view.get("mode").to::<i64>();
    if mode == 0 {
        return Transform3D::IDENTITY;
    }
    if mode == 3
        && let Some(fixed) = call(host, "fixed_index_fn", &key)
    {
        view.set("fixed_index", &fixed);
    }
    let Ok(native) = manager.get("_camera").try_to::<Gd<GSSimSpectateCamera>>() else {
        return Transform3D::IDENTITY;
    };
    GSSimSpectateCamera::camera(native, manager, key)
}

fn may_roam(manager: &Obj, key: &GString) -> bool {
    let Ok(rules) = manager.get("rules").try_to::<Obj>() else {
        return false;
    };
    if !rules.get("allow_roaming").booleanize() || rules.get("force_camera").to::<i64>() != 0 {
        return false;
    }
    let alive = call(manager, "alive_fn", key).is_some_and(|v| v.booleanize());
    let allowed = if alive {
        "allow_while_alive"
    } else {
        "allow_while_dead"
    };
    rules.get(allowed).booleanize()
        && (rules.get("allow_unassigned").booleanize()
            || call(manager, "team_fn", key).is_some_and(|v| v.to::<i64>() > 0))
}

pub(crate) fn line(host: &Obj, key: &GString) -> GString {
    let Some((manager, v)) = view(host, key) else {
        return GString::new();
    };
    let mode = v.get("mode").to::<i64>();
    if mode == 0 {
        return GString::new();
    }
    let target = v.get("target").stringify();
    #[cfg(feature = "zombie")]
    if crate::stock::Stock::new("zz_spectate.gd", &[]).extends(host) {
        let who = crate::zz_asks::dict(host, "players")
            .get(&StringName::from(&target))
            .and_then(|v| v.try_to::<Obj>().ok())
            .map_or(target, |p| p.get("display_name").stringify());
        return GString::from(&match mode {
            1 => "you are out".into(),
            2 => format!("shot by {who}"),
            3 => "nobody left to watch".into(),
            5 => format!("watching {who}  (behind)   click: next   F5: their eyes"),
            _ => format!("watching {who}   click: next   F5: behind them"),
        });
    }
    let who = call(host, "name_fn", &target).map_or(target, |v| v.stringify());
    let touch = DisplayServer::singleton().is_touchscreen_available()
        || Os::singleton().has_feature("android")
        || Os::singleton().has_feature("ios");
    let roam_key = host.get("roam_key").stringify();
    let roam = if !touch && may_roam(&manager, key) {
        format!("   {roam_key}: free camera")
    } else {
        String::new()
    };
    GString::from(&match mode {
        1 => "you are out".into(),
        2 => format!("shot by {who}"),
        3 => format!("nobody left to watch{roam}"),
        6 if touch => "free camera".into(),
        6 => format!("free camera   {roam_key} back to players"),
        5 if touch => format!("watching {who}  (behind)   tap: next"),
        5 => format!("watching {who}  (behind)   click: next   F5: their eyes{roam}"),
        _ if touch => format!("watching {who}   tap: next"),
        _ => format!("watching {who}   click: next   F5: behind them{roam}"),
    })
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimSpectatorHost {}

#[godot_api]
impl GSSimSpectatorHost {
    #[func(gd_self)]
    fn is_spectating(this: Gd<Self>, key: GString) -> bool {
        watching(&this.upcast(), &key).0 != 0
    }
    #[func(gd_self)]
    fn mode_of(this: Gd<Self>, key: GString) -> i64 {
        watching(&this.upcast(), &key).0
    }
    #[func(gd_self)]
    fn watching(this: Gd<Self>, key: GString) -> GString {
        watching(&this.upcast(), &key).1
    }
    #[func(gd_self)]
    fn camera_for(this: Gd<Self>, key: GString) -> Transform3D {
        camera(&this.upcast(), key)
    }
    #[func(gd_self)]
    fn line_for(this: Gd<Self>, key: GString) -> GString {
        line(&this.upcast(), &key)
    }
}

#[cfg(all(
    feature = "zombie",
    feature = "survivors",
    feature = "motor",
    feature = "players",
    feature = "killview",
    feature = "events",
    feature = "weapon",
    feature = "present"
))]
pub(super) fn zz_pose(host: &Obj, key: &GString) -> Transform3D {
    let Some(body) = crate::zz_asks::dict(host, "players")
        .get(&StringName::from(key))
        .and_then(|v| v.try_to::<Obj>().ok())
        .filter(|b| b.is_instance_valid())
    else {
        return Transform3D::IDENTITY;
    };
    let Some(controller) = body.get("controller").try_to::<Obj>().ok() else {
        return Transform3D::IDENTITY;
    };
    let Some((feet, eye)) = crate::zz_survivor::stand(&body) else {
        return Transform3D::IDENTITY;
    };
    let at = if host.get("authoritative").booleanize() {
        crate::player_controller::controller_draw::render_position(controller.clone())
    } else {
        body.get("global_position").to()
    };
    let state = controller.get("state").to::<Obj>();
    let angle = |key: &str| state.get(key).to::<f64>().to_radians() as f32;
    let basis = Basis::from_euler(
        godot::builtin::EulerOrder::YXZ,
        Vector3::new(angle("pitch"), angle("yaw"), 0.0),
    );
    Transform3D::new(basis, at + eye - feet)
}
