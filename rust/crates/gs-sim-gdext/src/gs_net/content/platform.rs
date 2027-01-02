//! Session lookup uses the scoped player carried by a session. A global account id
//! is only consulted during admission.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::Obj;
use crate::game_frame::{GSSimGameModuleNode, obj};
use crate::stock::Stock;
use godot::classes::{Node, RefCounted, Script};
use godot::prelude::*;
static HUB: Stock = Stock::new("gs_platform.gd", &["player", "users", "avatars", "release"]);
thread_local! {
 static REGISTRY:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_registry.gd").ok();
}
pub(crate) fn service(name: &str) -> Option<Obj> {
    let script = REGISTRY.with(|r| r.clone())?;
    let mut services = script.get("_services").to::<VarDictionary>();
    let key = StringName::from(name);
    let player = services
        .get(&key)?
        .try_to::<Obj>()
        .ok()
        .filter(Gd::is_instance_valid);
    if player.is_none() {
        services.remove(&key);
    }
    player
}
fn release(hub: &mut Obj, key: &GString) {
    let mut players = hub.get("_players").to::<VarDictionary>();
    let present = if HUB.own(hub) & 1 != 0 {
        hub.call("player", vslice![*key]).try_to::<Obj>().is_ok()
    } else {
        players.contains_key(key)
    };
    if !present {
        return;
    }
    players.remove(key);
    for (mask, method, name) in [
        (2, "users", "gs_user_manager"),
        (4, "avatars", "gs_avatar_manager"),
    ] {
        let manager = if HUB.own(hub) & mask != 0 {
            hub.call(method, &[]).try_to::<Obj>().ok()
        } else {
            service(name)
        };
        if let Some(mut manager) = manager
            && manager.has_method("release")
        {
            manager.call("release", vslice![*key]);
        }
    }
    hub.emit_signal("player_released", vslice![*key]);
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimPlatformHub {
    base: Base<Node>,
}
#[godot_api]
impl GSSimPlatformHub {
    #[func]
    fn users(&self) -> Option<Obj> {
        service("gs_user_manager")
    }
    #[func]
    fn avatars(&self) -> Option<Obj> {
        service("gs_avatar_manager")
    }
    #[func(gd_self)]
    fn player(this: Gd<Self>, key: GString) -> Option<Obj> {
        this.upcast::<Object>()
            .get("_players")
            .to::<VarDictionary>()
            .get(&key)?
            .try_to()
            .ok()
    }
    #[func(gd_self)]
    fn release(this: Gd<Self>, key: GString) {
        release(&mut this.upcast(), &key)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimPlatformPlayer {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimPlatformPlayer {
    #[func(gd_self)]
    fn key(this: Gd<Self>) -> GString {
        obj(&this.upcast(), "profile")
            .map_or_else(GString::new, |profile| profile.get("user_key").stringify())
    }
    #[func(gd_self)]
    fn account_uid(this: Gd<Self>) -> GString {
        obj(&this.upcast(), "identity")
            .map_or_else(GString::new, |identity| identity.get("uid").stringify())
    }
    #[func(gd_self)]
    fn is_guest(this: Gd<Self>) -> bool {
        obj(&this.upcast(), "identity")
            .is_some_and(|identity| identity.get("is_guest").booleanize())
    }
    #[func(gd_self)]
    fn display_name(this: Gd<Self>) -> GString {
        let player = this.upcast::<Object>();
        for field in ["profile", "identity"] {
            if let Some(source) = obj(&player, field) {
                let name = source.get("display_name").stringify();
                if !name.is_empty() {
                    return name;
                }
            }
        }
        GString::from("unnamed")
    }
    #[func(gd_self)]
    fn is_ready(this: Gd<Self>) -> bool {
        this.upcast::<Object>().get("stage").try_to::<i64>().ok() == Some(4)
    }
    #[func(gd_self)]
    fn was_refused(this: Gd<Self>) -> bool {
        this.upcast::<Object>().get("stage").try_to::<i64>().ok() == Some(5)
    }
}
fn player(session: &Obj) -> Option<Obj> {
    let player = session
        .get("data")
        .to::<VarDictionary>()
        .get("platform")?
        .try_to::<Obj>()
        .ok()?;
    player.is_class("GSSimPlatformPlayer").then_some(player)
}
fn table(module: &Obj, key: &str) -> VarDictionary {
    module.get(key).to()
}
#[godot_api(secondary)]
impl GSSimGameModuleNode {
    #[func]
    fn player_for(&self, session: Option<Obj>) -> Option<Obj> {
        player(&session?)
    }
    #[func(gd_self)]
    fn key_for_userid(this: Gd<Self>, userid: i64) -> GString {
        table(&this.upcast(), "_keys_by_userid")
            .get(userid)
            .map_or_else(GString::new, |key| key.stringify())
    }
    #[func(gd_self)]
    fn _on_client_disconnected(this: Gd<Self>, session: Obj, _reason: GString) {
        let module = this.upcast::<Object>();
        let id = session.get("userid");
        table(&module, "_admitting").remove(&id);
        table(&module, "_holding").remove(&id);
        let mut keys = table(&module, "_keys_by_userid");
        let Some(key) = keys
            .get(&id)
            .map(|v| v.stringify())
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        keys.remove(&id);
        if let Some(mut hub) = obj(&module, "platform") {
            if HUB.own(&hub) & 8 != 0 {
                hub.call("release", vslice![key]);
            } else {
                release(&mut hub, &key)
            }
        }
    }
    #[func(gd_self)]
    fn _on_client_state_changed(this: Gd<Self>, session: Obj) {
        let mut module = this.upcast::<Object>();
        if obj(&session, "identity").is_none()
            || matches!(session.get("state").try_to::<i64>(), Ok(5 | 6))
            || obj(&module, "platform").is_none()
        {
            return;
        }
        let id = session.get("userid");
        let mut pending = table(&module, "_admitting");
        if pending.contains_key(&id) || table(&module, "_keys_by_userid").contains_key(&id) {
            return;
        }
        pending.set(&id, true);
        let gated = module.call("_hold", vslice![session]).booleanize();
        module.call("_admit", vslice![session, gated]);
    }
    #[func(gd_self)]
    fn _release(this: Gd<Self>, session: Obj) {
        let module = this.upcast::<Object>();
        let id = session.get("userid");
        let mut holding = table(&module, "_holding");
        if holding.get(&id).is_none_or(|v| v != session.to_variant()) {
            return;
        }
        holding.remove(&id);
        if let Some(mut server) = obj(&module, "server")
            && server.has_method("release_profile")
        {
            server.call("release_profile", vslice![session, "platform"]);
        }
    }
}
