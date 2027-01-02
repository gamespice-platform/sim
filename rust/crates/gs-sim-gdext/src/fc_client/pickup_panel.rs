//! `GSSimFcPickupPanel`: the [E] panel over the dropped weapon the local player looks at, and the crosshair's ring while
//! the use key is held, once a frame. The view and the hold live on the client as the metas `pickup_view` and
//! `pickup_hold`.

use godot::builtin::AnyDictionary;
use godot::classes::Node;
use godot::prelude::*;

use crate::fc_tick::{drop_input, global, who};
use crate::game_frame::obj;
use crate::gs_weapon::keys::GSSimWeaponKeys;
use crate::stock::Stock;
use crate::weapon_ticks::{drops, pickup};

type Obj = Gd<Object>;

static DEF: Stock = Stock::new("gs_weapon_def.gd", &["name_or_id"]);

const VIEW: &str = "pickup_view";
const HOLD: &str = "pickup_hold";
const WIRING: &str = "res://game/fc_weapon_drop_wiring.gd";

/// The panel's text size: that of the HUD's own prompt (gs-weapon draws 1.6).
const TEXT_SCALE: f64 = 1.0;

/// The hold a game without a drop layer asks for, in seconds.
const HOLD_TIME: f64 = 0.6;

fn made(class: &'static str) -> Option<Obj> {
    global(class)?.call("new", &[]).try_to().ok()
}

fn kept(client: &Gd<Node>, name: &str) -> Option<Obj> {
    if !client.has_meta(name) {
        return None;
    }
    client.get_meta(name).try_to().ok()
}

/// What the panel calls weapon `id`: the name the local player's catalogue gives it.
fn title(client: InstanceId, id: &Variant) -> GString {
    let def = Gd::<Node>::try_from_instance_id(client)
        .ok()
        .and_then(|client| obj(&client.upcast(), "player"))
        .and_then(|player| obj(&player, "arsenal"))
        .and_then(|arsenal| obj(&arsenal, "catalogue"))
        .and_then(|mut all| {
            all.call("get_def", std::slice::from_ref(id))
                .try_to::<Obj>()
                .ok()
        });
    match def {
        Some(mut def) if !DEF.extends(&def) || DEF.own(&def) != 0 => {
            def.call("name_or_id", &[]).stringify()
        }
        Some(def) => {
            let shown = def.get("display_name").stringify();
            if shown.is_empty() {
                def.get("id").stringify()
            } else {
                shown
            }
        }
        None => id.stringify(),
    }
}

/// The client's panel and hold, made the first time.
fn parts(client: &mut Gd<Node>, game: &Obj) -> Option<(Obj, Obj)> {
    if let (Some(view), Some(hold)) = (kept(client, VIEW), kept(client, HOLD)) {
        return Some((view, hold));
    }
    let mut view = made("GSWeaponPickupView")?;
    let hold = made("GSWeaponUseHold")?;
    view.set("text_scale", &TEXT_SCALE.to_variant());
    view.set("name", &"PickupView".to_variant());
    view.set("visible", &false.to_variant());
    // It reads the client's player when asked, so a respawn needs no rebind.
    let of = client.instance_id();
    let name_of = Callable::from_fn("pickup_name", move |args: &[&Variant]| {
        args.first().map_or_else(GString::new, |id| title(of, id))
    });
    view.set("name_of", &name_of.to_variant());
    let mut game = game.clone().try_cast::<Node>().ok()?;
    game.add_child(&view.clone().try_cast::<Node>().ok()?);
    client.set_meta(VIEW, &view.to_variant());
    client.set_meta(HOLD, &hold.to_variant());
    Some((view, hold))
}

/// The prompt as this game's use key acts on it: the gun already carried with no room for its rounds is a plain replace
/// on a tap, no hold.
fn as_tapped(info: VarDictionary, replaces: bool) -> VarDictionary {
    let any: AnyDictionary = info.to_variant().to();
    if !drop_input::full_same_gun(replaces, &any) {
        return info;
    }
    let mut out = info.duplicate_shallow();
    out.set("mode", "swap");
    out.set("hold", false);
    out
}

/// What the player looks at, empty for nothing.
fn looked_at(game: &mut Obj, player: Option<Obj>) -> VarDictionary {
    let none = VarDictionary::new();
    let (Some(mut lying), Some(mut player)) = (obj(game, "weapon_drops"), player) else {
        return none;
    };
    if !who::living(&mut player) {
        return none;
    }
    let Some(arsenal) = obj(&player, "arsenal") else {
        return none;
    };
    if drops::count(&mut lying) <= 0 {
        return none;
    }
    let Ok(camera) = player.get("camera").try_to::<Gd<Node3D>>() else {
        return none;
    };
    let id = player.get("player_id");
    let class = drop_input::class_def(game, &id);
    let team = if who::has_sides(game) {
        who::side(game, id.try_to().unwrap_or_default())
    } else {
        0
    };
    let eye = camera.get_global_transform();
    let info = pickup::prompt(
        &mut lying,
        Some(arsenal),
        eye.origin,
        eye.basis * Vector3::FORWARD,
        &class,
        team,
    );
    let replaces = global(WIRING).is_some_and(|w| w.get("tap_replaces_full").booleanize());
    as_tapped(info, replaces)
}

/// One frame of the panel. `replaying`: a replay draws a past moment, so no live prompt hangs over its weapons.
pub(super) fn show(client: &mut Gd<Node>, pressed: bool, delta: f64, replaying: bool) {
    let me: Obj = client.clone().upcast();
    let Some(mut game) = obj(&me, "game") else {
        return;
    };
    let Some((mut view, mut hold)) = parts(client, &game) else {
        return;
    };
    let info = if replaying {
        VarDictionary::new()
    } else {
        looked_at(&mut game, obj(&me, "player"))
    };
    let time = obj(&game, "weapon_drops")
        .and_then(|lying| obj(&lying, "rules"))
        .map_or(HOLD_TIME, |rules| {
            crate::game_frame::float(&rules.get("hold_time"))
        });
    hold.set("hold_time", &time.to_variant());
    let asks = !info.is_empty()
        && (info.get("mode").is_some_and(|m| m.stringify() == "ammo")
            || info.get("hold").is_some_and(|h| h.booleanize()));
    GSSimWeaponKeys {}.hold(hold.clone(), pressed, delta, asks);
    let hud = obj(&me, "hud");
    if !info.is_empty()
        && let Some(keys) = hud
            .as_ref()
            .and_then(|hud| hud.get("keys").try_to::<AnyDictionary>().ok())
    {
        let key = keys
            .get(&StringName::from("use").to_variant())
            .map_or_else(|| GString::from("E"), |key| key.stringify());
        view.set("key_text", &key.to_variant());
    }
    // One ring: the crosshair's. The panel's own circle stays off, or two rings fill at once.
    if (!info.is_empty() || view.get("visible").booleanize())
        && let Ok(mut view) = view.clone().try_cast::<Node3D>()
    {
        crate::port_gs_weapon::prompt::show(&mut view, &info, 0.0);
    }
    if let Some(mut crosshair) = hud.and_then(|hud| obj(&hud, "crosshair")) {
        crosshair.set("hold_progress", &hold.get("progress"));
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcPickupPanel {}

#[godot_api]
impl GSSimFcPickupPanel {
    /// One frame of `client`'s panel, the use key `pressed` or not.
    #[func]
    fn step(mut client: Gd<Node>, pressed: bool, delta: f64) {
        crate::calls::hit("GSSimFcPickupPanel.step");
        let replaying = super::spectator::replaying(&client);
        show(&mut client, pressed, delta, replaying);
    }

    /// A drop layer's prompt as the use key acts on it.
    #[func]
    fn tapped(info: VarDictionary, replaces: bool) -> VarDictionary {
        crate::calls::hit("GSSimFcPickupPanel.tapped");
        as_tapped(info, replaces)
    }
}
