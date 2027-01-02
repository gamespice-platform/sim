//! Local weapon prediction and sight presentation for Prop Hunt.
use super::{GSSimPhClient, Obj, flag, hunter, num, obj, spectating, whole};
use crate::{held_slot, stock::Stock};
use godot::classes::{Camera3D, Control, Input, Node, Node3D, input::MouseMode};
use godot::prelude::*;
static CLIENT: Stock = Stock::new(
    "ph_client.gd",
    &[
        "_aim_allowed",
        "_pointer_ours",
        "correct_drawn",
        "_server_count",
        "_on_hit",
        "_on_rig_used",
    ],
);
static HUD: Stock = Stock::new(
    "ph_hud.gd",
    &[
        "is_blindfolded",
        "follow_hands",
        "set_aim",
        "crosshair_opacity",
        "confirm_hit",
    ],
);

fn alive(player: &Obj) -> bool {
    static PLAYER: Stock = Stock::new("ph_player.gd", &["is_alive"]);
    if !PLAYER.extends(player) || PLAYER.own(player) != 0 {
        return player.clone().call("is_alive", &[]).booleanize();
    }
    obj(player, "health").is_none_or(|health| flag(&health, "alive"))
}
pub(super) fn allowed(host: &mut Obj) -> bool {
    if CLIENT.own(host) & 1 != 0 {
        return host.call("_aim_allowed", &[]).booleanize();
    }
    let pointer = if CLIENT.own(host) & 2 != 0 {
        host.call("_pointer_ours", &[]).booleanize()
    } else {
        Input::singleton().get_mouse_mode() == MouseMode::CAPTURED
    };
    if !pointer
        || !hunter(host)
        || flag(host, "third_person")
        || spectating(host)
        || !obj(host, "player").is_some_and(|p| alive(&p))
    {
        return false;
    }
    !obj(host, "hud").is_some_and(|mut hud| {
        if !HUD.extends(&hud) || HUD.own(&hud) & 1 != 0 {
            return hud.call("is_blindfolded", &[]).booleanize();
        }
        obj(&hud, "game").is_some_and(|game| whole(&game, "phase") == 1)
            && obj(&hud, "player").is_some_and(|p| alive(&p))
    })
}
fn sight(hud: &mut Obj, view: Option<Obj>) {
    if !HUD.extends(hud) || HUD.own(hud) & 14 != 0 {
        hud.call("follow_hands", vslice![view]);
        return;
    }
    let value = view
        .as_ref()
        .map_or(0., |v| num(v, "_aim_fraction"))
        .clamp(0., 1.);
    let scoped = view
        .as_ref()
        .is_some_and(|v| crate::gs_weapon::zee::aim::fraction(v) > 0.);
    hud.set("aim_fraction", &value.to_variant());
    if let Some(mut scope) = obj(hud, "scope") {
        scope.set("fraction", &(if scoped { value } else { 0. }).to_variant());
        if let Some(view) = view {
            #[cfg(all(
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present",
                feature = "survivors",
                feature = "zombie"
            ))]
            crate::zz_frame::hud::scope_view(&mut scope, &view, None);
            #[cfg(not(all(
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present",
                feature = "survivors",
                feature = "zombie"
            )))]
            scope.call("follow", vslice![view]);
        }
    }
    if let Some(mut dot) = obj(hud, "_crosshair").and_then(|v| v.try_cast::<Control>().ok()) {
        let mut colour = dot.get_modulate();
        let t = (value * 2.).min(1.);
        colour.a = if scoped {
            0.
        } else if flag(hud, "_fades") {
            (1. - t * t * (3. - 2. * t)) as f32
        } else {
            1.
        };
        dot.set_modulate(colour);
    }
}
pub(super) fn aim(host: &mut Obj) {
    let mut hands = obj(host, "view_model").filter(Gd::is_instance_valid);
    if let Some(view) = hands.as_mut() {
        let pressed = flag(host, "_aiming") && allowed(host);
        crate::gs_weapon::zee::aim::aim_input(view, pressed);
    }
    let scale = if spectating(host) {
        1.
    } else {
        hands
            .as_ref()
            .map_or(1., crate::gs_weapon::zee::aim::aim_fov_scale)
    };
    if let Some(mut camera) = obj(host, "camera").and_then(|c| c.try_cast::<Camera3D>().ok()) {
        camera.set_fov((num(host, "base_fov") * scale) as f32);
    }
    if let Some(mut hud) = obj(host, "hud") {
        sight(&mut hud, hands);
    }
}

fn count(host: &mut Obj) -> Option<(i64, i64, i64, bool)> {
    if CLIENT.own(host) & 8 != 0 {
        let row = host
            .call("_server_count", &[])
            .try_to::<VarDictionary>()
            .ok()?;
        return Some((
            row.get("magazine")?.to(),
            row.get("reserve")?.to(),
            row.get("slot")?.to(),
            row.get("busy")?.booleanize(),
        ));
    }
    if flag(host, "_offline") {
        let rig = obj(&obj(host, "player")?, "weapons")?;
        if Some(&rig) == obj(host, "weapons").as_ref() {
            return None;
        }
        let arsenal = obj(&rig, "arsenal")?;
        let held = held_slot::current(&arsenal).try_to::<Obj>().ok()?;
        let def = obj(&held, "def")?;
        let kind = def.get("ammo_type");
        let reserve = if kind.to::<StringName>().is_empty() {
            0
        } else {
            held_slot::reserve(&arsenal, &kind).unwrap_or_default()
        };
        return Some((
            whole(&held, "magazine"),
            reserve,
            held_slot::current_slot(&arsenal).to(),
            held_slot::is_reloading(&arsenal) || held_slot::is_switching(&arsenal),
        ));
    }
    let bridge = obj(host, "bridge")?;
    let row = bridge
        .get("_behaviours")
        .to::<godot::builtin::AnyDictionary>()
        .get(whole(host, "_watch_id"))?
        .try_to::<Obj>()
        .ok()?;
    Some((
        whole(&row, "net_magazine"),
        whole(&row, "net_reserve"),
        whole(&row, "net_slot"),
        flag(&row, "net_reloading") || flag(&row, "net_switching"),
    ))
}
pub(super) fn correct(host: &mut Obj) -> bool {
    if CLIENT.own(host) & 4 != 0 {
        return host.call("correct_drawn", &[]).booleanize();
    }
    if num(host, "_drawn_quiet") < 0.6 {
        return false;
    }
    let Some(arsenal) = obj(host, "weapons").and_then(|w| obj(&w, "arsenal")) else {
        return false;
    };
    let Some((magazine, reserve, slot, false)) = count(host) else {
        return false;
    };
    if held_slot::current_slot(&arsenal).to::<i64>() != slot
        || held_slot::is_reloading(&arsenal)
        || held_slot::is_switching(&arsenal)
    {
        return false;
    }
    let Ok(mut held) = held_slot::current(&arsenal).try_to::<Obj>() else {
        return false;
    };
    let Some(def) = obj(&held, "def") else {
        return false;
    };
    let mut changed = false;
    let cap = whole(&def, "magazine");
    if cap > 0 && whole(&held, "magazine") != magazine {
        held.set("magazine", &magazine.clamp(0, cap).to_variant());
        changed = true;
    }
    let kind = def.get("ammo_type");
    if !kind.to::<StringName>().is_empty()
        && !flag(&def, "infinite_reserve")
        && held_slot::reserve(&arsenal, &kind) != Some(reserve)
        && let Some(mut ammo) = obj(&arsenal, "_ammo")
    {
        crate::gs_weapon::carry::set_pool(&mut ammo, &kind, reserve.max(0), false);
        changed = true;
    }
    changed
}

fn hit(host: &Obj, point: Vector3, killed: bool, head: bool) {
    if let Some(mut hud) = obj(host, "hud") {
        if !HUD.extends(&hud) || HUD.own(&hud) & 16 != 0 {
            hud.call("confirm_hit", vslice![killed, head]);
        } else if let Some(mut marker) =
            obj(&hud, "hit_marker").and_then(|v| v.try_cast::<Control>().ok())
        {
            crate::hud_piece::marker::flash(&mut marker, killed, head);
        }
    }
    let Some(mut rig) = obj(host, "weapons") else {
        return;
    };
    static RIG: Stock = Stock::new("zee_weapon_rig.gd", &["shot_fx"]);
    let fx = if RIG.extends(&rig) && RIG.own(&rig) == 0 {
        obj(&rig, "_fx")
    } else {
        rig.call("shot_fx", &[]).try_to().ok()
    };
    let Some(mut fx) = fx.and_then(|v| v.try_cast::<Node3D>().ok()) else {
        return;
    };
    let from = obj(host, "camera")
        .and_then(|v| v.try_cast::<Node3D>().ok())
        .map_or(point + Vector3::UP, |n| n.get_global_position());
    crate::gs_weapon::zee::fx::body_hit(&mut fx, point, point - from);
}

fn sound(host: &Obj, at: Vector3, kind: i64) {
    let Some(mut audio) = obj(host, "audio") else {
        return;
    };
    static AUDIO: Stock = Stock::new("ph_audio.gd", &["on_weapon", "_at"]);
    if !AUDIO.extends(&audio) || AUDIO.own(&audio) != 0 {
        audio.call("on_weapon", vslice![at, kind]);
        return;
    }
    let id = StringName::from(match kind {
        1 => "weapon_shot",
        2 => "weapon_swing",
        3 => "weapon_launch",
        4 => "weapon_beam",
        5 => "weapon_throw",
        _ => return,
    });
    #[cfg(feature = "audio")]
    if let Some(manager) = obj(&audio, "manager").and_then(|v| v.try_cast::<Node>().ok())
        && let Some(desk) = crate::shot_player::desk_of(&manager)
    {
        desk.bind().play_at(&id, at, 1., 1.);
        return;
    }
    audio.call("on_weapon", vslice![at, kind]);
}
#[godot_api(secondary)]
impl GSSimPhClient {
    /// The server's count for the local gun (`magazine`, `reserve`, `slot`, `busy`); empty without one.
    #[func]
    fn server_count(&mut self) -> VarDictionary {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        count(&mut host).map_or_else(VarDictionary::new, |(magazine, reserve, slot, busy)| {
            vdict! { "magazine" => magazine, "reserve" => reserve, "slot" => slot, "busy" => busy }
        })
    }
    #[func]
    fn correct_drawn(&mut self) -> bool {
        let _entered = crate::stock::entered(&self.to_gd(), "correct_drawn");
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        correct(&mut host)
    }
    #[func]
    fn _on_hit(&self, point: Vector3, killed: bool, headshot: bool) {
        hit(&self.to_gd().upcast(), point, killed, headshot);
    }
    #[func]
    fn offline_hit(&self, id: StringName, point: Vector3, killed: bool, headshot: bool) {
        if id == "local" {
            hit(&self.to_gd().upcast(), point, killed, headshot);
        }
    }
    #[func]
    fn _on_rig_used(&self, outcome: Obj, armed: Gd<Node3D>) {
        if armed.is_instance_valid() {
            sound(
                &self.to_gd().upcast(),
                armed.get_global_position(),
                crate::gs_weapon::record::number(&outcome.get("kind").to()),
            );
        }
    }
    #[func]
    fn drawn_used(&self, outcome: Obj) {
        let host = self.to_gd().upcast::<Object>();
        if let Some(camera) = obj(&host, "camera").and_then(|v| v.try_cast::<Node3D>().ok()) {
            sound(
                &host,
                camera.get_global_position(),
                crate::gs_weapon::record::number(&outcome.get("kind").to()),
            );
        }
    }
    #[func]
    fn remote_used(&self, session: i64, _times: i64, kind: i64) {
        let host = self.to_gd().upcast::<Object>();
        if session == whole(&host, "_watch_id") {
            return;
        }
        let Some(game) = obj(&host, "game") else {
            return;
        };
        let id = StringName::from(format!("u{session}").as_str());
        if let Some(who) = game
            .get("players")
            .to::<godot::builtin::AnyDictionary>()
            .get(&id)
            .and_then(|v| v.try_to::<Gd<Node3D>>().ok())
        {
            sound(&host, who.get_global_position(), kind);
        }
    }
}

static ARM: Stock = Stock::new(
    "ph_client.gd",
    &[
        "_arm_locally",
        "_give_locally",
        "_select_locally",
        "_on_armed",
        "_on_weapon_lost",
        "_hear_rig",
    ],
);

fn give(host: &mut Obj, id: &StringName) {
    if id.is_empty() {
        return;
    }
    if ARM.own(host) & 2 != 0 {
        host.call("_give_locally", vslice![*id]);
        return;
    }
    let Some(mut rig) = obj(host, "weapons") else {
        return;
    };
    static RIG: Stock = Stock::new("zee_weapon_rig.gd", &["give"]);
    if !RIG.extends(&rig) || RIG.own(&rig) != 0 || !flag(&rig, "_ready_for_use") {
        rig.call("give", vslice![*id]);
        return;
    }
    if let Some(mut arsenal) = obj(&rig, "arsenal") {
        let result = crate::gs_weapon::inventory::give(&mut arsenal, id, true);
        if !result.get("ok").booleanize() {
            godot_warn!(
                "The drawn rig refused {}: {}",
                id,
                result.get("error").stringify()
            );
        }
    }
}
fn select(host: &mut Obj, id: &StringName) {
    if id.is_empty() || whole(host, "_slot") != 0 {
        return;
    }
    if ARM.own(host) & 4 != 0 {
        host.call("_select_locally", vslice![*id]);
        return;
    }
    if let Some(def) = obj(host, "weapons")
        .and_then(|rig| obj(&rig, "arsenal"))
        .and_then(|arsenal| crate::gs_weapon::inventory::definition(&arsenal, id))
    {
        host.set("_slot", &def.get("slot"));
    }
}
fn arm(host: &mut Obj, session: i64, id: &StringName) {
    if session != whole(host, "_watch_id") || obj(host, "player").is_none() {
        return;
    }
    if ARM.own(host) & 1 != 0 || obj(host, "weapons").is_none() {
        host.call("_arm_locally", vslice![*id]);
    } else {
        give(host, id);
        select(host, id);
    }
}
fn lost(host: &mut Obj, session: i64, id: &StringName) {
    if session != whole(host, "_watch_id") {
        return;
    }
    let Some(mut arsenal) = obj(host, "weapons").and_then(|rig| obj(&rig, "arsenal")) else {
        return;
    };
    if let Some(def) = crate::gs_weapon::inventory::definition(&arsenal, id) {
        crate::gs_weapon::inventory::drop_slot(
            &mut arsenal,
            whole(&def, "slot"),
            &crate::any_dict::no_array(),
        );
    }
}

#[godot_api(secondary)]
impl GSSimPhClient {
    #[func]
    fn _on_armed(&mut self, session_id: i64, weapon_id: StringName) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        arm(&mut host, session_id, &weapon_id);
    }
    #[func]
    fn _on_weapon_lost(&mut self, session_id: i64, weapon_id: StringName) {
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        lost(&mut host, session_id, &weapon_id);
    }
    #[func]
    fn _give_locally(&mut self, weapon_id: StringName) {
        let _entered = crate::stock::entered(&self.to_gd(), "_give_locally");
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        give(&mut host, &weapon_id);
    }
    #[func]
    fn _select_locally(&mut self, weapon_id: StringName) {
        let _entered = crate::stock::entered(&self.to_gd(), "_select_locally");
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        select(&mut host, &weapon_id);
    }
    #[func]
    fn local_picked(&mut self, player_id: StringName, weapon: StringName) {
        if player_id != "local" {
            return;
        }
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let session = whole(&host, "_watch_id");
        if ARM.own(&host) & 8 != 0 {
            host.call("_on_armed", vslice![session, weapon]);
        } else {
            arm(&mut host, session, &weapon);
        }
    }
    #[func]
    fn local_lost(&mut self, player_id: StringName, weapon: StringName) {
        if player_id != "local" {
            return;
        }
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let session = whole(&host, "_watch_id");
        if ARM.own(&host) & 16 != 0 {
            host.call("_on_weapon_lost", vslice![session, weapon]);
        } else {
            lost(&mut host, session, &weapon);
        }
    }
    #[func]
    fn player_armed(&mut self, player_id: StringName, weapon: StringName) {
        if player_id == "local" {
            self.local_picked(player_id, weapon);
            return;
        }
        let mut host = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let Some(game) = obj(&host, "game") else {
            return;
        };
        let Some(player) = game
            .get("players")
            .to::<godot::builtin::AnyDictionary>()
            .get(&player_id)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            return;
        };
        if ARM.own(&host) & 32 != 0 {
            host.call("_hear_rig", vslice![player]);
            return;
        }
        if obj(&host, "audio").is_none() {
            return;
        }
        let Some(mut rig) = obj(&player, "weapons") else {
            return;
        };
        let callback = host.callable("_on_rig_used").bindv(&varray![&player]);
        if !rig.is_connected("used", &callback) {
            rig.connect("used", &callback);
        }
    }
}
