//! What the local player's fire, alternate and reload buttons do, the hits the server confirms, and the hands on the gun.
use godot::classes::{Node3D, PhysicsDirectSpaceState3D, Script};
use godot::prelude::*;

use super::client::GSSimPlaylotClientNode;
use super::{child, flag, hands, object, vector};
use crate::stock::Stock;

type Obj = Gd<Object>;

/// `GSFpsCommand.BUTTON_USER_0`, `_1` and `_2`.
const FIRE: i64 = 1 << 5;
const ALT: i64 = 1 << 6;
const RELOAD: i64 = 1 << 7;
/// Where the firing hand sits in the camera's space at the hip (`playlot_client_base.gd` `HAND_SEAT`).
const HAND_SEAT: Vector3 = Vector3::new(0.16, -0.2, -0.36);

static RIG: Stock = Stock::new("gs_weapon_rig.gd", &[]);
/// A zee older than API 18 has a rig of its own.
static OLD_RIG: Stock = Stock::new("zee_weapon_rig.gd", &[]);
static VIEW: Stock = Stock::new("zee_view_model.gd", &["equipped", "aim_fraction"]);

/// The live weapon rig `player` carries.
fn rig_of(player: &Obj) -> Option<Obj> {
    child(player, "zee_rig").filter(|rig| RIG.extends(rig) || OLD_RIG.extends(rig))
}

pub(super) fn rig(client: &Obj) -> Option<Obj> {
    rig_of(&child(client, "player")?)
}

fn press(client: &mut Obj, field: &str, bit: i64, down: bool) {
    let held = client.get(field).try_to_relaxed::<i64>().unwrap_or(0);
    let now = if down { held | bit } else { held & !bit };
    client.set(field, &now.to_variant());
}

fn let_go(client: &mut Obj, bit: i64) -> bool {
    press(client, "_zee_buttons", bit, false);
    if child(client, "bridge").is_none() {
        return true;
    }
    press(client, "_net_buttons", bit, false);
    false
}

/// Fire let go. Connected, the server lets go of what the physics gun holds.
pub(super) fn primary_up(client: &mut Obj) {
    client.set("_spawn_firing", &false.to_variant());
    if !let_go(client, FIRE)
        || !flag(client, "_holding")
        || client.get("tool").to_string() != "phys"
    {
        return;
    }
    if let (Some(mut game), Some(player)) = (child(client, "playlot"), child(client, "player")) {
        game.call("phys_gun_release", &[player.to_variant()]);
    }
    client.set("_holding", &false.to_variant());
}

pub(super) fn secondary_up(client: &mut Obj) {
    if !let_go(client, ALT) || !flag(client, "_pulling") || client.get("tool").to_string() != "grav"
    {
        return;
    }
    if let Some(mut gun) = child(client, "player").and_then(|player| child(&player, "grav_gun")) {
        gun.call("drop", &[]);
    }
    client.set("_pulling", &false.to_variant());
}

/// Offline a toy's reload (the tool gun's third button) runs here, on the press. Connected it rides the bit the zee
/// weapons' reload does, and the server runs it.
pub(super) fn reload(client: &mut Obj, down: bool) {
    if down
        && child(client, "bridge").is_none()
        && rig(client).is_none()
        && let Some(mut weapon) = child(client, "weapon")
    {
        work(client, &mut weapon, "reload");
    }
    press(client, "_zee_buttons", RELOAD, down);
    press(client, "_net_buttons", RELOAD, down);
}

struct Sight {
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    eye: Vector3,
    aim: Vector3,
}

fn sight(player: &Obj) -> Option<Sight> {
    let (eye, aim) = hands::sight_line(player)?;
    let space = player
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|body| body.get_world_3d())
        .and_then(|mut world| world.get_direct_space_state());
    Some(Sight { space, eye, aim })
}

/// One of the held toy's buttons, and what it answered told to the player.
fn work(client: &mut Obj, weapon: &mut Obj, button: &str) {
    let Some(at) = child(client, "player").and_then(|player| sight(&player)) else {
        return;
    };
    let result = weapon.call(button, vslice![at.space, at.eye, at.aim]);
    if let Some(result) = object(&result) {
        super::client::report(client, &result);
    }
}

/// A refused gun's reason, on the HUD.
fn refuse(client: &Obj, result: &Obj) {
    if let (Some(mut hud), Some(error)) = (child(client, "hud"), child(result, "error")) {
        hud.call("notice", &[error.get("message")]);
    }
}

/// Right click with the physics gun: what it holds freezes where it is, and is let go.
fn freeze(client: &mut Obj, player: &Obj) {
    if !flag(client, "_holding") {
        return;
    }
    let Some(mut gun) = child(player, "phys_gun") else {
        return;
    };
    let frozen = object(&gun.call("freeze_held", &[]));
    client.set("_holding", &false.to_variant());
    if let Some(result) = frozen.filter(|result| !flag(result, "ok")) {
        refuse(client, &result);
    }
}

fn pull(client: &mut Obj, player: &Obj) {
    let (Some(mut gun), Some(mut game), Some(at)) = (
        child(player, "grav_gun"),
        child(client, "playlot"),
        sight(player),
    ) else {
        return;
    };
    let others = game.call("may_touch_others", &[]);
    let pulled = object(&gun.call("pull", vslice![at.space, at.eye, at.aim, others]));
    let ok = pulled.as_ref().is_some_and(|result| flag(result, "ok"));
    client.set("_pulling", &ok.to_variant());
    if let Some(result) = pulled.filter(|_| !ok) {
        refuse(client, &result);
    }
}

/// `GSAudioStock.gear_of_weapon`: the first class one of the id's words names.
fn gear_of_weapon(id: &str) -> StringName {
    #[cfg(feature = "audio")]
    return crate::port_gs_audio::gear_of_weapon(id);
    #[cfg(not(feature = "audio"))]
    {
        let _ = id;
        StringName::default()
    }
}

/// The red burst on a body the presentation ray never met. An older zee has no `play_body_hit`.
fn body_burst(client: &Obj, point: Vector3) {
    let Some(mut rig) = rig(client).filter(|rig| rig.has_method("shot_fx")) else {
        return;
    };
    let Some(mut fx) =
        object(&rig.call("shot_fx", &[])).filter(|fx| fx.has_method("play_body_hit"))
    else {
        return;
    };
    let from = child(client, "player")
        .and_then(|player| player.try_cast::<Node3D>().ok())
        .map_or(point + Vector3::UP, |body| {
            body.get_global_position() + Vector3::new(0.0, 1.6, 0.0)
        });
    fx.call("play_body_hit", vslice![point, point - from]);
}

/// The hand pose kind the fingers close in for a zee pose (`playlot_view_grip.gd` `POSE_KINDS`).
fn hand_kind(pose: &str) -> &'static str {
    match pose {
        "pistol" => "pistol",
        "heavy" => "launcher",
        "melee" => "knife",
        "thrown" => "grenade",
        "fists" => "fists",
        _ => "rifle",
    }
}

fn new_grip() -> Option<Obj> {
    let mut class = try_load::<Script>("res://addons/gs_player_char/core/gs_view_grip.gd").ok()?;
    object(&class.call("new", &[]))
}

/// At the hip the grip is the art's rest grip in the view model's own space: a gun just drawn is seated by it.
fn seat(client: &mut Obj, grip: Vector3) {
    let Some(mut view) = child(client, "zee_view").filter(|view| VIEW.extends(view)) else {
        return;
    };
    let own = VIEW.own(&view);
    let id = if own & 1 == 0 {
        view.get("_id")
    } else {
        view.call("equipped", &[])
    };
    if id == client.get("_seated_for") {
        return;
    }
    let aim = if own & 2 == 0 {
        view.get("_aim_fraction")
    } else {
        view.call("aim_fraction", &[])
    };
    if super::number(&aim).unwrap_or(0.0) <= 0.0 {
        client.set("_seated_for", &id);
        client.set("hand_seat_offset", &(HAND_SEAT - grip).to_variant());
    }
}

#[godot_api(secondary)]
impl GSSimPlaylotClientNode {
    /// The bridge's `combat_received`: somebody's health changed, or they died. Drawn, never decided. Anybody's body goes
    /// down the way the server picked and is drawn again with their health.
    #[func(gd_self)]
    fn _on_combat(this: Gd<Self>, state: VarDictionary) {
        static BASE: Stock = Stock::new("playlot_client_base.gd", &["rise"]);
        crate::calls::hit("GSSimPlaylotClientNode._on_combat");
        let whole = |key: &str| -> i64 {
            state
                .get(key)
                .and_then(|value| value.try_to_relaxed().ok())
                .unwrap_or_default()
        };
        let mut client: Obj = this.upcast();
        let (who, now) = (whole("player_id"), whole("health"));
        let died = state.get("died").is_some_and(|value| value.booleanize());
        let id = StringName::from(format!("u{who}").as_str());
        if died {
            let death = state.get("death").unwrap_or_default();
            client.call("fall", vslice![id, death]);
        } else if now > 0 {
            if BASE.own(&client) != 0 {
                client.call("rise", vslice![id]);
            } else if let Some(mut body) = child(&client, "playlot")
                .and_then(|game| {
                    game.get("players")
                        .try_to::<godot::builtin::AnyDictionary>()
                        .ok()
                })
                .and_then(|players| object(&players.get(&id.to_variant())?))
                .and_then(|player| child(&player, "character"))
                .and_then(|character| child(&character, "_parts"))
            {
                body.set("visible", &true.to_variant());
            }
        }

        let me = child(&client, "bridge")
            .and_then(|bridge| bridge.get("local_player_id").try_to_relaxed::<i64>().ok());
        if me != Some(who) {
            return;
        }
        let before: i64 = client.get("health").try_to_relaxed().unwrap_or_default();
        if now < before
            && let Some(mut platform) = child(&client, "platform")
        {
            #[allow(clippy::cast_precision_loss)] // health is eight bits
            platform.call("note_hit", vslice![(before - now) as f64]);
        }
        client.set("health", &now.to_variant());
        client.set("armour", &whole("armour").to_variant());
        if let Some(mut hud) = child(&client, "hud") {
            hud.call("set_alive", vslice![now > 0]);
            if died {
                hud.call("notice", vslice!["You were killed."]);
            }
        }
    }

    /// The weapon rig in the local player's hands, or null.
    #[func(gd_self)]
    fn _zee_rig(this: Gd<Self>) -> Option<Gd<Node>> {
        rig(&this.upcast())?.try_cast().ok()
    }

    /// Fire. The held button repeats a spawn (`_spawn_firing`) until `_primary_up`.
    #[func(gd_self)]
    fn _primary_down(this: Gd<Self>) {
        let mut client = this.upcast::<Object>();
        client.set("_spawn_firing", &true.to_variant());
        if let Some(mut toy) = child(&client, "toy_view") {
            toy.call("kick", &[]);
        }
        if child(&client, "bridge").is_some() {
            press(&mut client, "_net_buttons", FIRE, true);
            return;
        }
        let Some(mut player) = child(&client, "player") else {
            return;
        };
        // Offline nobody counts the shots: this client does, so its third-person device fires too.
        let fired = player
            .get("multi_fire")
            .try_to_relaxed::<i64>()
            .unwrap_or(0);
        player.set("multi_fire", &((fired + 1) & 15).to_variant());
        if rig_of(&player).is_some() {
            press(&mut client, "_zee_buttons", FIRE, true);
        } else if let Some(mut weapon) = child(&client, "weapon") {
            work(&mut client, &mut weapon, "primary");
        } else {
            match client.get("tool").to_string().as_str() {
                "phys" => _ = client.call("_grab", &[]),
                "grav" => _ = client.call("_punt", &[]),
                _ => {}
            }
        }
    }

    /// The alternate button. In spawn mode it opens the Q menu, pinned, to pick something else.
    #[func(gd_self)]
    fn _secondary_down(this: Gd<Self>) {
        let mut client = this.upcast::<Object>();
        let tool = client.get("tool").to_string();
        let gun = rig(&client).is_some();
        if tool == "spawn"
            && !gun
            && child(&client, "menu").is_some()
            && child(&client, "screens").is_some()
        {
            client.call("open_spawn_menu", &[]);
            return;
        }
        if child(&client, "bridge").is_some() {
            press(&mut client, "_net_buttons", ALT, true);
            return;
        }
        if gun {
            press(&mut client, "_zee_buttons", ALT, true);
            return;
        }
        if let Some(mut weapon) = child(&client, "weapon") {
            work(&mut client, &mut weapon, "secondary");
            return;
        }
        let Some(player) = child(&client, "player") else {
            return;
        };
        match tool.as_str() {
            "phys" => freeze(&mut client, &player),
            "grav" => pull(&mut client, &player),
            _ => {}
        }
    }

    #[func(gd_self)]
    fn _primary_up(this: Gd<Self>) {
        primary_up(&mut this.upcast());
    }

    #[func(gd_self)]
    fn _secondary_up(this: Gd<Self>) {
        secondary_up(&mut this.upcast());
    }

    #[func(gd_self)]
    fn _set_reload(this: Gd<Self>, down: bool) {
        reload(&mut this.upcast(), down);
    }

    /// The gear class the local player's tool rattles as; empty (the usual gear) for any other body.
    #[func(gd_self)]
    fn _gear_of(this: Gd<Self>, body: Variant) -> StringName {
        let client = this.upcast::<Object>();
        if object(&body) != child(&client, "player") {
            return StringName::default();
        }
        gear_of_weapon(&client.get("tool").to_string())
    }

    /// A hit the server confirmed: the marker, the burst on the body and the blood behind it.
    #[func(gd_self)]
    fn _on_hit(
        this: Gd<Self>,
        victim: i64,
        amount: f64,
        point: Vector3,
        killed: bool,
        headshot: bool,
    ) {
        let camera = this
            .get_viewport()
            .and_then(|viewport| viewport.get_camera_3d());
        let client = this.upcast::<Object>();
        if let Some(mut hud) = child(&client, "hud") {
            hud.call(
                "confirm_hit",
                vslice![victim, amount, point, killed, headshot],
            );
        }
        body_burst(&client, point);
        if let (Some(camera), Some(mut drawn)) = (camera, child(&client, "presentation"))
            && child(&drawn, "decals").is_some()
        {
            drawn.call(
                "on_body_hit",
                vslice![victim, point, camera.get_global_position()],
            );
        }
    }

    /// The weapon's own measured grip and fore-end, onto the arms: told every frame a zee gun is drawn. The grip is kept
    /// while the weapon and the number of hands on it hold.
    #[func(gd_self)]
    fn _on_hands_reached(
        this: Gd<Self>,
        anchor: Variant,
        grip: Vector3,
        fore: Vector3,
        pose: StringName,
    ) {
        let mut client = this.upcast::<Object>();
        seat(&mut client, grip);
        let pose = pose.to_string();
        let one = matches!(pose.as_str(), "melee" | "thrown" | "fists");
        let kept = child(&client, "held_grip").filter(|held| {
            held.get("anchor") == anchor && vector(held, "support").is_finite() != one
        });
        let fresh = kept.is_none();
        let Some(mut held) = kept.or_else(new_grip) else {
            return;
        };
        if fresh {
            held.set("anchor", &anchor);
        }
        held.set("grip", &grip.to_variant());
        if !one {
            held.set("support", &fore.to_variant());
        }
        // An older gs-player-char's grip has no kind: the write is then dropped.
        held.set("kind", &StringName::from(hand_kind(&pose)).to_variant());
        if fresh {
            client.set("held_grip", &held.to_variant());
            if let Some(mut arms) = child(&client, "view_arms") {
                arms.call("set_held", &[held.to_variant()]);
            }
        }
    }
}
