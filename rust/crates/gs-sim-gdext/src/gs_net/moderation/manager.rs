//! Resolve the durable subject once, then look only at records indexed for it.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, Stock, fail, field, now, obj, record, subject, success, table};
use godot::classes::Node;
use godot::prelude::*;
static MANAGER: Stock = Stock::new(
    "gs_moderation_manager.gd",
    &[
        "active_for",
        "active_of_kind",
        "_announce_expired",
        "_subject_for",
        "_session_silenced",
        "is_voice_muted",
        "is_chat_muted",
        "is_voice_muted_key",
        "is_gagged_key",
        "_index",
        "_index_change",
        "_immunity_blocking",
        "_may_act_on",
        "_refusal",
        "_refuse",
    ],
);
static SERVER: Stock = Stock::new("gs_server.gd", &["session_of"]);
fn index(manager: &mut Obj, item: &Obj, change: bool) {
    let id = item.get("id").stringify();
    if change && MANAGER.own(manager) & 1024 != 0 {
        manager.call("_index_change", vslice![*item]);
        return;
    }
    if MANAGER.own(manager) & 512 != 0 {
        manager.call("_index", vslice![*item]);
    } else {
        table(manager, "_records").set(&id, item);
        let subject = item.get("subject").stringify();
        let mut map = table(manager, "_by_subject");
        let mut ids = map
            .get(&subject)
            .map(|v| v.to::<PackedStringArray>())
            .unwrap_or_default();
        if !ids.as_slice().contains(&id) {
            ids.push(&id);
            map.set(&subject, &ids)
        }
    }
    if change && field(manager, "_loading") > 0 {
        manager
            .get("_changed_while_loading")
            .call("set", vslice![id, *item]);
    }
}
fn expired(manager: &mut Obj, item: &Obj) {
    let id = item.get("id");
    let expiry = item.get("expires_at");
    let seen = manager.get("_announced_expired");
    if seen.call("get", vslice![id]) == expiry {
        return;
    }
    seen.call("set", vslice![id, expiry]);
    manager.emit_signal("expired", vslice![*item]);
}
fn active(manager: &mut Obj, key: &GString) -> Vec<Obj> {
    if MANAGER.own(manager) & 1 != 0 {
        return manager
            .call("active_for", vslice![*key])
            .to::<godot::builtin::AnyArray>()
            .iter_shared()
            .filter_map(|item| item.try_to().ok())
            .collect();
    }
    let Some(ids) = table(manager, "_by_subject").get(key) else {
        return Vec::new();
    };
    let ids = ids.to::<PackedStringArray>();
    let records = table(manager, "_records");
    let scope = manager.get("server_scope").stringify();
    let at = now();
    let mut out = Vec::new();
    for id in ids.as_slice() {
        let Some(item) = records.get(id).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        if !record::applies(&item, &scope) {
            continue;
        }
        if record::active(&item, at) {
            out.push(item);
            continue;
        }
        let expiry = field(&item, "expires_at");
        if !item.get("revoked").booleanize() && expiry > 0 && at >= expiry {
            if MANAGER.own(manager) & 4 != 0 {
                manager.call("_announce_expired", vslice![item]);
            } else {
                expired(manager, &item)
            }
        }
    }
    out
}
fn of_kind(manager: &mut Obj, key: &GString, kind: i64) -> Option<Obj> {
    if MANAGER.own(manager) & 2 != 0 {
        return manager
            .call("active_of_kind", vslice![*key, kind])
            .try_to()
            .ok();
    }
    active(manager, key)
        .into_iter()
        .find(|item| field(item, "kind") == kind)
}
fn mapped(manager: &mut Obj, peer: i64) -> GString {
    if MANAGER.own(manager) & 8 != 0 {
        return manager.call("_subject_for", vslice![peer]).stringify();
    }
    if let Ok(callback) = manager.get("key_for_peer").try_to::<Callable>()
        && callback.is_valid()
    {
        if callback
            .method_name()
            .is_some_and(|name| name == "_subject_for_peer")
            && let Some(owner) = callback.object()
            && let Some(key) = subject_key(&owner, peer)
        {
            return key;
        }
        return callback.call(vslice![peer]).stringify();
    }
    if !manager.get("_warned_about_mapping").booleanize() {
        manager.set("_warned_about_mapping", &true.to_variant());
        crate::log_line::line(
            "warn",
            "moderation",
            "no key_for_peer is set, so punishments are keyed on transport peer ids",
            &vdict! {"why"=>"a peer id is reused within minutes and means nothing after a disconnect"},
        );
    }
    GString::from(&peer.to_string())
}
pub(crate) fn subject_key(owner: &Obj, peer: i64) -> Option<GString> {
    static SERVICES: [Stock; 5] = [
        Stock::new("fc_services.gd", &["_subject_for_peer"]),
        Stock::new("airdrift_services.gd", &["_subject_for_peer"]),
        Stock::new(
            "hungry_services.gd",
            &["_subject_for_peer", "_player_for", "_session_for"],
        ),
        Stock::new(
            "playlot_services.gd",
            &["_subject_for_peer", "_session_for"],
        ),
        Stock::new(
            "gs_game_services.gd",
            &["_subject_for_peer", "_session_for"],
        ),
    ];
    let at = SERVICES.iter().position(|s| s.extends(owner))?;
    if SERVICES[at].own(owner) != 0 {
        return None;
    }
    let player = obj(owner, "server").and_then(|mut server| session(&mut server, peer));
    if let Some(player) = player {
        let uid = obj(&player, "identity")
            .map(|identity| identity.get("uid"))
            .filter(|value| !value.is_nil())
            .map_or_else(GString::new, |v| v.stringify());
        return Some(subject::uid(&uid));
    }
    if matches!(at, 2 | 3) {
        let id = obj(owner, "bridge")
            .and_then(|bridge| table(&bridge, "_player_of_peer").get(peer))
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or_default();
        if id != 0 {
            return Some(GString::from(&format!("uid:local:{id}")));
        }
    }
    Some(GString::new())
}
fn session(server: &mut Obj, peer: i64) -> Option<Obj> {
    if SERVER.own(server) & 1 != 0 {
        return server.call("session_of", vslice![peer]).try_to().ok();
    }
    table(server, "_sessions").get(peer)?.try_to().ok()
}
fn silence(peer: i64, voice: bool) -> bool {
    let Some(mut server) = crate::gs_net::content::platform::service("gs_server") else {
        return false;
    };
    let Some(mut session) = session(&mut server, peer) else {
        return false;
    };
    crate::server_frame::chat::silenced(&mut session)
        && session
            .get(if voice { "muted" } else { "gagged" })
            .booleanize()
}
fn blocked(manager: &mut Obj, peer: i64, voice: bool) -> bool {
    let key = mapped(manager, peer);
    let hooks = MANAGER.own(manager);
    let kind = if voice { 2 } else { 3 };
    let durable = if hooks & (if voice { 128 } else { 256 }) != 0 {
        manager
            .call(
                if voice {
                    "is_voice_muted_key"
                } else {
                    "is_gagged_key"
                },
                vslice![key],
            )
            .booleanize()
    } else {
        of_kind(manager, &key, kind).is_some()
    };
    if durable {
        return true;
    }
    if hooks & 16 != 0 {
        return manager
            .call("_session_silenced", vslice![peer, voice])
            .booleanize();
    }
    silence(peer, voice)
}
pub(crate) fn muted(manager: &mut Obj, peer: i64, voice: bool) -> Option<bool> {
    if !MANAGER.extends(manager) || MANAGER.own(manager) & (if voice { 32 } else { 64 }) != 0 {
        return None;
    }
    Some(blocked(manager, peer, voice))
}
/// The immunity an automatic guard issues with (GSModerationManager.SYSTEM_IMMUNITY). It
/// passes every rank and is recorded as 0, so a moderator or the console can lift what it did.
const SYSTEM_IMMUNITY: i64 = 0x7FFF_FFFF;
fn immunity(manager: &Obj, actor: i64, target: i64) -> bool {
    actor > target || (actor == target && manager.get("equal_immunity_may_act").booleanize())
}
fn protection(manager: &mut Obj, key: &GString, actor: i64) -> Option<Obj> {
    if MANAGER.own(manager) & 2048 != 0 {
        return manager
            .call("_immunity_blocking", vslice![*key, actor])
            .try_to()
            .ok();
    }
    active(manager, key).into_iter().find(|item| {
        let target = field(item, "issuer_immunity");
        target > 0
            && target < SYSTEM_IMMUNITY
            && !(if MANAGER.own(manager) & 4096 != 0 {
                manager
                    .call("_may_act_on", vslice![actor, target])
                    .booleanize()
            } else {
                immunity(manager, actor, target)
            })
    })
}
fn refusal(manager: &mut Obj, key: &GString) -> Option<Obj> {
    if MANAGER.own(manager) & 8192 != 0 {
        return manager.call("_refusal", vslice![*key]).try_to().ok();
    }
    if key.is_empty() {
        return None;
    }
    of_kind(manager, key, 0)
}
fn refused(item: &Obj) -> Option<Obj> {
    let who = subject::describe(&item.get("subject").stringify());
    let reason = record::message(item);
    let result = fail(
        "forbidden",
        &reason.to_string(),
        &format!("{who}, id {}", item.get("id").stringify()),
    )?;
    let mut error = obj(&result, "error")?;
    error.set("context", &record::encode(item).to_variant());
    Some(result)
}
pub(crate) fn admission(manager: &mut Obj, uid: &GString, address: &GString) -> Option<Obj> {
    let mut keys = Vec::new();
    if !address.is_empty() {
        keys.push(subject::address(address))
    }
    if !uid.is_empty() {
        let key = subject::uid(uid);
        if key != *uid {
            keys.push(key)
        }
        keys.push(uid.clone())
    }
    for key in keys {
        if let Some(item) = refusal(manager, &key) {
            if MANAGER.own(manager) & 16384 != 0 {
                return manager.call("_refuse", vslice![item]).try_to().ok();
            }
            return refused(&item);
        }
    }
    success(Variant::nil())
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimModerationManager {
    base: Base<Node>,
}
#[godot_api]
impl GSSimModerationManager {
    #[func(gd_self)]
    fn _index(this: Gd<Self>, punishment: Obj) {
        let _entered = crate::stock::entered(&this, "_index");
        index(&mut this.upcast(), &punishment, false)
    }
    #[func(gd_self)]
    fn _index_change(this: Gd<Self>, punishment: Obj) {
        let _entered = crate::stock::entered(&this, "_index_change");
        index(&mut this.upcast(), &punishment, true)
    }
    #[func(gd_self)]
    fn active_for(this: Gd<Self>, subject: GString) -> godot::builtin::AnyArray {
        let _entered = crate::stock::entered(&this, "active_for");
        let mut manager = this.upcast::<Object>();
        let rows = active(&mut manager, &subject);
        let output = manager.get("_empty_records").call("duplicate", &[]);
        for item in rows {
            output.call("append", vslice![item]);
        }
        output.to()
    }
    #[func(gd_self)]
    fn _announce_expired(this: Gd<Self>, punishment: Obj) {
        expired(&mut this.upcast(), &punishment)
    }
    #[func(gd_self)]
    fn active_of_kind(this: Gd<Self>, subject: GString, kind: i64) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "active_of_kind");
        of_kind(&mut this.upcast(), &subject, kind)
    }
    #[func(gd_self)]
    fn is_banned_key(this: Gd<Self>, subject: GString) -> bool {
        of_kind(&mut this.upcast(), &subject, 0).is_some()
    }
    #[func(gd_self)]
    fn is_voice_muted_key(this: Gd<Self>, subject: GString) -> bool {
        of_kind(&mut this.upcast(), &subject, 2).is_some()
    }
    #[func(gd_self)]
    fn is_gagged_key(this: Gd<Self>, subject: GString) -> bool {
        of_kind(&mut this.upcast(), &subject, 3).is_some()
    }
    #[func(gd_self)]
    fn is_voice_muted(this: Gd<Self>, peer: i64) -> bool {
        blocked(&mut this.upcast(), peer, true)
    }
    #[func(gd_self)]
    fn is_chat_muted(this: Gd<Self>, peer: i64) -> bool {
        blocked(&mut this.upcast(), peer, false)
    }
    #[func]
    fn _session_silenced(&self, peer: i64, voice: bool) -> bool {
        silence(peer, voice)
    }
    #[func(gd_self)]
    fn subject_for_peer(this: Gd<Self>, peer: i64) -> GString {
        mapped(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn _subject_for(this: Gd<Self>, peer: i64) -> GString {
        let _entered = crate::stock::entered(&this, "_subject_for");
        mapped(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn _may_act_on(this: Gd<Self>, actor_immunity: i64, target_immunity: i64) -> bool {
        immunity(&this.upcast(), actor_immunity, target_immunity)
    }
    #[func(gd_self)]
    fn _immunity_blocking(this: Gd<Self>, subject: GString, actor_immunity: i64) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_immunity_blocking");
        protection(&mut this.upcast(), &subject, actor_immunity)
    }
    #[func(gd_self)]
    fn _refusal(this: Gd<Self>, subject: GString) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "_refusal");
        refusal(&mut this.upcast(), &subject)
    }
    #[func]
    fn _refuse(&self, punishment: Obj) -> Option<Obj> {
        refused(&punishment)
    }
    #[func(gd_self)]
    fn check_admission(this: Gd<Self>, uid: GString, address: GString) -> Option<Obj> {
        admission(&mut this.upcast(), &uid, &address)
    }
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn _prepare_issue(
        this: Gd<Self>,
        kind: i64,
        subject: GString,
        reason: GString,
        issuer: GString,
        duration_sec: i64,
        issuer_immunity: i64,
        evidence: VarDictionary,
    ) -> Option<Obj> {
        let mut manager = this.upcast::<Object>();
        if subject.to_string().trim().is_empty() {
            return fail("invalid", "A punishment needs somebody to be against.", "");
        }
        if subject.to_string().starts_with("ip:") && !subject::bannable(&subject) {
            return fail(
                "invalid",
                "That address cannot be punished.",
                &subject::describe(&subject).to_string(),
            );
        }
        let limit = field(&manager, "max_duration_sec");
        if limit > 0 && (duration_sec <= 0 || duration_sec > limit) {
            let asked = if duration_sec <= 0 {
                "permanent".to_owned()
            } else {
                record::duration(duration_sec)
            };
            return fail(
                "forbidden",
                "That is longer than this server allows.",
                &format!("asked for {asked}, limit is {}", record::duration(limit)),
            );
        }
        if let Some(blocking) = protection(&mut manager, &subject, issuer_immunity) {
            return fail(
                "forbidden",
                "That player is protected by a higher immunity.",
                &format!(
                    "theirs {}, yours {issuer_immunity}",
                    field(&blocking, "issuer_immunity")
                ),
            );
        }
        let mut factory = record::fresh()?.get_script()?;
        let mut record = factory
            .call(
                "create",
                vslice![
                    kind,
                    subject,
                    reason,
                    issuer,
                    duration_sec,
                    manager.get("server_scope")
                ],
            )
            .try_to::<Obj>()
            .ok()?;
        let recorded = if issuer_immunity < SYSTEM_IMMUNITY {
            issuer_immunity
        } else {
            0
        };
        record.set("issuer_immunity", &recorded.to_variant());
        record.set("evidence", &evidence.duplicate_deep().to_variant());
        success(record.to_variant())
    }
    #[func(gd_self)]
    fn _install_issue(this: Gd<Self>, punishment: Obj) {
        let mut manager = this.upcast::<Object>();
        index(&mut manager, &punishment, true);
        manager.emit_signal("punished", vslice![punishment]);
    }
}
