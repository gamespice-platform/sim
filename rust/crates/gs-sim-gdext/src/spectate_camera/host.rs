//! Camera and viewer queries shared by the spectator host and client presentation.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::GSSimSpectateCamera;
use godot::classes::{DisplayServer, Node, Os};
use godot::prelude::*;

type Obj = Gd<Object>;
pub(crate) mod controls;
pub(crate) mod events;
pub(crate) mod games;
pub(crate) use controls::{allowed, free_pose, roaming};

pub(super) fn view(host: &Obj, key: &GString) -> Option<(Obj, Obj)> {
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
    if let Some(answer) = answer(&hook, key) {
        return Some(answer);
    }
    hook.is_valid().then(|| hook.call(vslice![*key]))
}

#[derive(Clone, Copy, PartialEq)]
enum Game {
    Buses,
    Smash,
    Wipeout,
    Zombie,
}

fn roster(hook: &Callable, method: &str) -> Option<(Game, Obj)> {
    use crate::stock::Stock;
    static BFH: Stock = Stock::new(
        "bfh_spectate.gd",
        &[
            "_participants",
            "_is_alive",
            "_team_of",
            "_players",
            "_pose_of",
            "pose_of",
            "eye_pose",
        ],
    );
    static SC: Stock = Stock::new(
        "sc_spectate.gd",
        &[
            "_participants",
            "_is_alive",
            "_team_of",
            "_display_name",
            "_pose_of",
            "eye_pose",
        ],
    );
    static WO: Stock = Stock::new(
        "wo_spectate.gd",
        &[
            "_participants",
            "_is_alive",
            "_team_of",
            "_name_of",
            "_pose_of",
            "eye_pose",
        ],
    );
    static ZZ: Stock = Stock::new(
        "zz_spectate.gd",
        &[
            "_participants",
            "_is_alive",
            "_team_of",
            "_display_name",
            "_pose_of",
            "eye_pose",
        ],
    );
    if !hook.is_valid() || hook.method_name().is_none_or(|name| name != method) {
        return None;
    }
    let host = hook.object()?;
    for (game, stock) in [
        (Game::Buses, &BFH),
        (Game::Smash, &SC),
        (Game::Wipeout, &WO),
        (Game::Zombie, &ZZ),
    ] {
        if stock.extends(&host) && stock.own(&host) == 0 {
            return Some((game, host));
        }
    }
    None
}

fn world(game: Game, host: &Obj) -> Option<Obj> {
    if game == Game::Buses {
        crate::game_frame::obj(host, "_world")
    } else {
        Some(host.clone())
    }
}

pub(crate) fn participants(hook: &Callable) -> Option<PackedStringArray> {
    if let Some((game, host)) = games::hook(hook, "_participants") {
        return Some(games::participants(game, &host));
    }
    let (game, host) = roster(hook, "_participants")?;
    let players = world(game, &host)?
        .get("players")
        .to::<godot::builtin::AnyDictionary>();
    let mut keys = PackedStringArray::new();
    for key in players.keys_shared() {
        keys.push(&key.stringify());
    }
    if game == Game::Buses {
        keys.sort();
    }
    Some(keys)
}

pub(crate) fn answer(hook: &Callable, key: &GString) -> Option<Variant> {
    let method = hook.method_name()?.to_string();
    if !matches!(
        method.as_str(),
        "_team_of" | "_is_alive" | "_display_name" | "_name_of"
    ) {
        return None;
    }
    if let Some((game, host)) = games::hook(hook, &method) {
        return games::answer(game, &host, &method, key);
    }
    let (game, host) = roster(hook, &method)?;
    let owner = world(game, &host)?;
    let id = StringName::from(key);
    if method == "_team_of" {
        return Some(
            owner
                .get("sides")
                .to::<godot::builtin::AnyDictionary>()
                .get(&id)
                .unwrap_or_else(|| 0i64.to_variant()),
        );
    }
    let player = owner
        .get("players")
        .to::<godot::builtin::AnyDictionary>()
        .get(&id)
        .and_then(|v| v.try_to::<Obj>().ok())
        .filter(Gd::is_instance_valid);
    if method != "_is_alive" {
        return Some(player.map_or_else(|| key.to_variant(), |p| p.get("display_name")));
    }
    let Some(player) = player else {
        return Some(false.to_variant());
    };
    if game != Game::Buses {
        use crate::stock::Stock;
        static SC: Stock = Stock::new("sc_player.gd", &["is_alive"]);
        static WO: Stock = Stock::new("wo_player.gd", &["is_alive"]);
        static ZZ: Stock = Stock::new("zz_player.gd", &["is_alive"]);
        let stock = match game {
            Game::Smash => &SC,
            Game::Wipeout => &WO,
            _ => &ZZ,
        };
        if !stock.extends(&player) || stock.own(&player) != 0 {
            return None;
        }
    }
    let alive =
        crate::game_frame::obj(&player, "health").is_none_or(|h| h.get("alive").booleanize());
    let playing = match game {
        Game::Wipeout => !player.get("watching").booleanize(),
        Game::Zombie => !player.get("watching").booleanize() && player.get("life").to::<i64>() != 2,
        _ => true,
    };
    Some((playing && alive).to_variant())
}

pub(crate) fn pose(hook: &Callable, key: &GString) -> Option<Transform3D> {
    if let Some((game, host)) = games::hook(hook, "_pose_of") {
        return Some(games::pose(game, &host, key));
    }
    let (game, host) = roster(hook, "_pose_of")?;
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
    if game == Game::Zombie {
        return Some(zz_pose(&host, key));
    }
    #[cfg(all(
        feature = "buses",
        feature = "vehicle",
        feature = "playlot",
        feature = "motor",
        feature = "volumes",
        feature = "events",
        feature = "players",
        feature = "weapon",
        feature = "present",
        feature = "killview",
        feature = "hull_view",
        feature = "rank"
    ))]
    if game == Game::Buses {
        return Some(crate::buses_port::world::pose(&host, key));
    }
    if !matches!(game, Game::Smash | Game::Wipeout) {
        return None;
    }
    let Some(player) = host
        .get("players")
        .to::<godot::builtin::AnyDictionary>()
        .get(&StringName::from(key))
        .and_then(|v| v.try_to::<Obj>().ok())
        .filter(Gd::is_instance_valid)
    else {
        return Some(Transform3D::IDENTITY);
    };
    let Some(controller) = crate::game_frame::obj(&player, "controller") else {
        return Some(Transform3D::IDENTITY);
    };
    let state = crate::game_frame::obj(&controller, "state")?;
    let mut at = player.get("global_position").to::<Vector3>();
    if host.get("authoritative").booleanize()
        && (game == Game::Wipeout || !player.get("riding").booleanize())
    {
        #[cfg(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        ))]
        {
            at = crate::player_controller::controller_draw::render_position(controller);
        }
        #[cfg(not(all(
            feature = "killview",
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        )))]
        {
            return None;
        }
    }
    let angle = |name: &str| crate::game_frame::num(&state, name).to_radians() as f32;
    let basis = Basis::from_euler(
        godot::builtin::EulerOrder::YXZ,
        Vector3::new(angle("pitch"), angle("yaw"), 0.),
    );
    Some(Transform3D::new(
        basis,
        at + Vector3::UP * crate::game_frame::num(&host, "eye_height") as f32,
    ))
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

pub(crate) fn camera_for(host: &mut Obj, id: &Variant) -> Transform3D {
    static HOST: crate::stock::Stock =
        crate::stock::Stock::new("gs_spectator_host.gd", &["camera_for"]);
    if HOST.extends(host) && HOST.own(host) == 0 {
        camera(host, id.stringify())
    } else {
        host.call("camera_for", std::slice::from_ref(id))
            .try_to()
            .unwrap_or(Transform3D::IDENTITY)
    }
}
pub(crate) fn line_for(host: &mut Obj, id: &Variant) -> Variant {
    static HOST: crate::stock::Stock =
        crate::stock::Stock::new("gs_spectator_host.gd", &["line_for"]);
    if HOST.extends(host) && HOST.own(host) == 0 {
        line(host, &id.stringify()).to_variant()
    } else {
        host.call("line_for", std::slice::from_ref(id))
    }
}
/// The overview a game's stock spectator chooses from its round's phase, for a host with no `fixed_index_fn`. Smash
/// Copter reads its world; Deathrun and Wipeout read the game the host is a child of. 1 is the showdown's camera.
pub(crate) fn overview(host: &Obj) -> Option<Variant> {
    static SC: crate::stock::Stock = crate::stock::Stock::new("sc_spectate.gd", &[]);
    static DR: crate::stock::Stock = crate::stock::Stock::new("dr_spectate.gd", &[]);
    static WO: crate::stock::Stock = crate::stock::Stock::new("wo_spectate.gd", &[]);
    // The phases that are the showdown, in each game's `Phase` enum.
    let (game, showdown): (Option<Obj>, &[i64]) = if SC.extends(host) {
        (crate::game_frame::obj(host, "world"), &[2, 3])
    } else {
        let showdown: &[i64] = if DR.extends(host) {
            &[3]
        } else if WO.extends(host) {
            &[3, 4]
        } else {
            return None;
        };
        let parent = host.clone().try_cast::<Node>().ok()?.get_parent();
        (parent.map(|game| game.upcast()), showdown)
    };
    let phase = game.map_or(0, |game| game.get("phase").to::<i64>());
    Some(i64::from(showdown.contains(&phase)).to_variant())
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
        && let Some(fixed) = call(host, "fixed_index_fn", &key).or_else(|| overview(host))
    {
        view.set("fixed_index", &fixed);
    }
    let Ok(native) = manager.get("_camera").try_to::<Gd<GSSimSpectateCamera>>() else {
        return Transform3D::IDENTITY;
    };
    GSSimSpectateCamera::camera(native, manager, key)
}

pub(super) fn may_roam(manager: &Obj, key: &GString) -> bool {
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
    static PH: crate::stock::Stock = crate::stock::Stock::new("ph_spectate.gd", &["line_for"]);
    static MM: crate::stock::Stock = crate::stock::Stock::new("mm_spectate.gd", &["line_for"]);
    let ph = PH.extends(host) && PH.own(host) == 0;
    let mm = MM.extends(host) && MM.own(host) == 0;
    if ph || mm {
        let key_name = host.get("roam_key").stringify();
        let roam = if (mm || !key_name.is_empty()) && may_roam(&manager, key) {
            format!("   {key_name}: free camera")
        } else {
            String::new()
        };
        return GString::from(&match mode {
            1 => "you are out".into(),
            2 => format!("shot by {who}"),
            3 if ph => "nobody left to watch".into(),
            3 => format!("nobody left to watch{roam}"),
            6 if ph => {
                let back = if key_name.is_empty() {
                    GString::from("click")
                } else {
                    key_name
                };
                format!(
                    "free camera   WASD move   Space / Ctrl up and down   Shift fast   Alt slow   {back}: back to the players"
                )
            }
            6 => format!("free camera   {key_name} back to players"),
            5 => format!("watching {who}  (behind)   click: next   F5: their eyes{roam}"),
            _ => format!("watching {who}   click: next   F5: behind them{roam}"),
        });
    }
    // GSPlatform.touch_override: -1 asks the build, 0 forces no touch, 1 forces touch.
    let forced = host
        .get("_platform_class")
        .try_to::<Obj>()
        .ok()
        .and_then(|platform| platform.get("touch_override").try_to::<i64>().ok())
        .unwrap_or(-1);
    let touch = if forced >= 0 {
        forced == 1
    } else {
        DisplayServer::singleton().is_touchscreen_available()
            || Os::singleton().has_feature("android")
            || Os::singleton().has_feature("ios")
    };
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
pub struct GSSimSpectatorHost {
    base: Base<Node>,
}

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
