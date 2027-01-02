//! Public spectator decisions and tick hooks for the same views used by the camera.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{GSSimSpectate, MANAGER, NAMES, callable, policy, present, quit, show, transition};
use crate::spectate_camera::GSSimSpectateCamera;
use crate::stock::Stock;
use godot::classes::Node;
use godot::prelude::*;
type Obj = Gd<Object>;
static HOOKS: Stock = Stock::new(
    "gs_spectator_manager.gd",
    &[
        "set_mode",
        "can_roam",
        "_cycle",
        "watch",
        "next_target",
        "camera_of",
        "forget",
        "recheck",
    ],
);
fn field(host: &Obj, key: &str) -> Option<Obj> {
    host.get(key).try_to().ok()
}
fn number(host: &Obj, key: &str) -> i64 {
    host.get(key).try_to().unwrap_or_default()
}
fn flag(host: &Obj, key: &str) -> bool {
    host.get(key).booleanize()
}
fn result(host: &Obj, value: Variant) -> Variant {
    field(host, "_result_script").map_or(Variant::nil(), |mut script| {
        script.call("success", &[value])
    })
}
fn fail(host: &Obj, code: &str, text: &str) -> Variant {
    field(host, "_result_script").map_or(Variant::nil(), |mut script| {
        script.call("fail", vslice![code, text])
    })
}
pub(crate) fn walk(host: &Obj) -> Option<Gd<GSSimSpectate>> {
    let mut native = field(host, "native")?;
    if let Ok(walk) = native.get("_walk").try_to() {
        return Some(walk);
    }
    let walk = GSSimSpectate::new_gd();
    native.set("_walk", &walk.to_variant());
    Some(walk)
}
pub(crate) fn advance(host: &mut Obj, tick: i64) {
    if let Some(walk) = walk(host) {
        GSSimSpectate::advance(walk, host.clone(), tick);
    }
}
fn wake(host: &mut Obj) {
    if HOOKS.own(host) & 128 != 0 {
        host.call("recheck", &[]);
    } else {
        host.set("_wake", &(-1i64).to_variant());
    }
}
fn views(host: &Obj) -> VarDictionary {
    host.get("_views").to()
}
fn existing(host: &Obj, key: &GString) -> Option<Obj> {
    views(host).get(key)?.try_to().ok()
}
fn create(host: &mut Obj, key: &GString, changing: bool) -> Option<Obj> {
    if changing {
        wake(host);
    }
    if let Some(view) = existing(host, key) {
        return Some(view);
    }
    let view = field(host, "_view_script")?
        .call("new", vslice![*key])
        .try_to::<Obj>()
        .ok()?;
    views(host).set(key, &view);
    Some(view)
}
pub(crate) fn view(host: &mut Obj, key: &GString, changing: bool) -> Option<Obj> {
    if MANAGER.own(host) & 8 != 0 {
        return host.call("view", vslice![*key, changing]).try_to().ok();
    }
    create(host, key, changing)
}
fn list(host: &Obj) -> PackedStringArray {
    NAMES.with(|k| present(host, k))
}
fn state(host: &Obj) -> Option<(Gd<GSSimSpectate>, i64)> {
    let rules = field(host, "rules")?;
    let walk = walk(host)?;
    GSSimSpectate::refresh(&walk, host, &NAMES.with(std::rc::Rc::clone));
    Some((walk, policy(host, &rules)))
}
fn policy_error(host: &Obj, key: &GString, walk: &GSSimSpectate, bits: i64) -> Option<Variant> {
    if bits & 128 != 0 {
        return Some(fail(
            host,
            "forbidden",
            "This server does not allow spectating.",
        ));
    }
    let alive = walk.alive(key);
    if alive && bits & 4 == 0 {
        return Some(fail(
            host,
            "state",
            "A living player is playing, not watching.",
        ));
    }
    if !alive && bits & 8 == 0 {
        return Some(fail(
            host,
            "forbidden",
            "Dead players may not watch on this server.",
        ));
    }
    if bits & 16 == 0 && walk.side(key) <= 0 {
        return Some(fail(host, "forbidden", "Join a side before watching."));
    }
    None
}
fn allowed(host: &mut Obj, key: &GString) -> Variant {
    if MANAGER.own(host) & 512 != 0 {
        return host.call("may_spectate", vslice![*key]);
    }
    let Some((walk, bits)) = state(host) else {
        return Variant::nil();
    };
    policy_error(host, key, &walk.bind(), bits).unwrap_or_else(|| result(host, Variant::nil()))
}
fn exists(host: &mut Obj, key: &GString) -> bool {
    if MANAGER.own(host) & 1024 != 0 {
        host.call("_exists", vslice![*key]).booleanize()
    } else {
        !key.is_empty() && list(host).as_slice().contains(key)
    }
}
fn check(host: &mut Obj, key: &GString, target: &GString) -> Variant {
    if target == key {
        return fail(host, "invalid", "Nobody watches themselves.");
    }
    let allow = allowed(host, key);
    if !allow.try_to::<Obj>().is_ok_and(|res| flag(&res, "ok")) {
        return allow;
    }
    if !exists(host, target) {
        return fail(
            host,
            "invalid",
            &format!("There is nobody called '{target}'."),
        );
    }
    let Some((walk, bits)) = state(host) else {
        return Variant::nil();
    };
    let walk = walk.bind();
    if bits & 32 == 0 && walk.ask[0].is_valid() && !walk.alive(target) {
        return fail(host, "state", &format!("{target} is dead."));
    }
    if bits & 64 != 0
        && walk.ask[1].is_valid()
        && walk.side(key) > 0
        && walk.side(key) != walk.side(target)
    {
        return fail(
            host,
            "forbidden",
            "This server only lets you watch your own side.",
        );
    }
    let filter = NAMES.with(|k| callable(host, &k.target_filter));
    if filter.is_valid() && !filter.call(vslice![*key, *target]).booleanize() {
        return fail(host, "forbidden", &format!("{target} may not be watched."));
    }
    result(host, Variant::nil())
}
pub(crate) fn targets(host: &mut Obj, key: &GString) -> PackedStringArray {
    let mut out = PackedStringArray::new();
    let mut present = list(host);
    present.sort();
    if MANAGER.own(host) & 0x700 != 0 {
        for target in present.as_slice() {
            if host
                .call("may_watch", vslice![*key, *target])
                .try_to::<Obj>()
                .is_ok_and(|res| flag(&res, "ok"))
            {
                out.push(target);
            }
        }
        return out;
    }
    let Some((walk, bits)) = state(host) else {
        return out;
    };
    let filter = NAMES.with(|k| callable(host, &k.target_filter));
    for target in present.as_slice() {
        if !target.is_empty() && walk.bind().may_watch(key, target, &present, bits, &filter) {
            out.push(target);
        }
    }
    out
}
fn permitted(host: &mut Obj, mode: i64) -> i64 {
    if MANAGER.own(host) & 2048 != 0 {
        return host.call("_permitted_mode", vslice![mode]).to();
    }
    let bits = field(host, "rules").map_or(0, |rules| policy(host, &rules));
    if bits & 128 != 0 {
        3
    } else if mode == 6 && bits & 2 == 0 || mode == 5 && bits & 64 != 0 {
        4
    } else {
        mode
    }
}
pub(crate) fn watch(host: &mut Obj, key: &GString, target: &GString, mode: i64) -> Variant {
    if !flag(host, "authoritative") {
        return fail(
            host,
            "state",
            "A mirroring spectator manager is told, not asked.",
        );
    }
    let permission = if MANAGER.own(host) & 256 != 0 {
        host.call("may_watch", vslice![*key, *target])
    } else {
        check(host, key, target)
    };
    if !permission.try_to::<Obj>().is_ok_and(|res| flag(&res, "ok")) {
        return permission;
    }
    let wanted = permitted(host, mode);
    if let Some(view) = view(host, key, true) {
        show(host, &view, wanted, target.clone(), -1);
    }
    result(host, Variant::nil())
}
fn camera(host: &Obj, key: &GString) -> Transform3D {
    if HOOKS.own(host) & 32 != 0 {
        return host.clone().call("camera_of", vslice![*key]).to();
    }
    host.get("_camera")
        .try_to::<Gd<GSSimSpectateCamera>>()
        .map_or(Transform3D::IDENTITY, |camera| {
            GSSimSpectateCamera::camera(camera, host.clone(), key.clone())
        })
}
fn mode(host: &mut Obj, key: &GString, mode: i64) -> Variant {
    let Some(mut v) = view(host, key, true) else {
        return Variant::nil();
    };
    if mode == 6 && field(host, "rules").is_none_or(|rules| policy(host, &rules) & 2 == 0) {
        return fail(host, "forbidden", "Roaming is not allowed on this server.");
    }
    let allow = allowed(host, key);
    if !allow.try_to::<Obj>().is_ok_and(|res| flag(&res, "ok")) {
        return allow;
    }
    let wanted = permitted(host, mode);
    if wanted == 6 && number(&v, "mode") != 6 {
        let from = camera(host, key);
        if from != Transform3D::IDENTITY {
            v.set("free_position", &from.origin.to_variant());
            v.set("free_basis", &from.basis.orthonormalized().to_variant());
        }
    }
    let target = if matches!(wanted, 2 | 4 | 5) {
        v.get("target").to()
    } else {
        GString::new()
    };
    show(host, &v, wanted, target, -1);
    result(host, wanted.to_variant())
}
pub(crate) fn set_mode(host: &mut Obj, key: &GString, mode_id: i64) -> Variant {
    if HOOKS.own(host) & 1 != 0 {
        host.call("set_mode", vslice![*key, mode_id])
    } else {
        mode(host, key, mode_id)
    }
}
pub(crate) fn toggle(host: &mut Obj, key: &GString) -> Variant {
    if view(host, key, true).is_none_or(|v| number(&v, "mode") != 6) {
        return set_mode(host, key, 6);
    }
    let back = cycle(host, key, 1);
    if back.try_to::<Obj>().is_ok_and(|r| flag(&r, "ok")) {
        let state = view(host, key, true).map_or(0, |v| number(&v, "mode"));
        return result(host, state.to_variant());
    }
    set_mode(host, key, 3)
}
pub(crate) fn cycle(host: &mut Obj, key: &GString, step: i64) -> Variant {
    let list = candidates(host, key);
    if list.is_empty() {
        return fail(host, "state", "There is nobody to watch.");
    }
    let Some(view) = view(host, key, true) else {
        return Variant::nil();
    };
    let current = view.get("target").to::<GString>();
    let at = list.as_slice().iter().position(|name| name == &current);
    let index = at.map_or(0, |i| {
        (i as i64 + step).rem_euclid(list.len() as i64) as usize
    });
    let mode = number(&view, "mode");
    let mode = if matches!(mode, 2 | 4 | 5) { mode } else { 4 };
    if HOOKS.own(host) & 8 != 0 {
        return host.call("watch", vslice![*key, list[index], mode]);
    }
    watch(host, key, &list[index], mode)
}
fn hand_over(host: &mut Obj, view: &Obj, at: Option<i64>, reason: Option<StringName>) {
    let Some(rules) = field(host, "rules") else {
        return;
    };
    let Some(walk) = walk(host) else { return };
    GSSimSpectate::refresh(&walk, host, &NAMES.with(std::rc::Rc::clone));
    transition(&walk, host, &rules, view, at, reason);
}
/// Stock `_after_death_cam`. These three are what runs when a game overrides any step of them, so each step asks its hook.
fn after_death(host: &mut Obj, v: &Obj, at: i64) {
    let killer = v.get("killer").to::<GString>();
    let freeze = field(host, "rules").map_or(0, |rules| number(&rules, "freeze_cam_ticks"));
    if freeze > 0 && !killer.is_empty() && exists(host, &killer) {
        show(host, v, 2, killer, at + freeze);
    } else if MANAGER.own(host) & 32 != 0 {
        host.call("_hand_over", vslice![*v]);
    } else {
        on_to_next(host, v);
    }
}
fn candidates(host: &mut Obj, key: &GString) -> PackedStringArray {
    if MANAGER.own(host) & 128 != 0 {
        host.call("targets_for", vslice![*key]).to()
    } else {
        targets(host, key)
    }
}
/// Stock `_hand_over`.
fn on_to_next(host: &mut Obj, v: &Obj) {
    let list = candidates(host, &v.get("key").to());
    if list.is_empty() {
        show(host, v, 3, GString::new(), -1);
    } else {
        let wanted = permitted(host, 4);
        show(host, v, wanted, list[0].clone(), -1);
    }
}
/// Stock `_retarget`.
fn retarget(host: &mut Obj, v: &Obj, reason: &StringName) {
    let mut v = v.clone();
    let key = v.get("key").to::<GString>();
    let from = v.get("target");
    let list = candidates(host, &key);
    let target = if list.is_empty() {
        v.set("mode", &3i64.to_variant());
        GString::new()
    } else {
        v.set("until_tick", &(-1i64).to_variant());
        if !matches!(number(&v, "mode"), 2 | 4 | 5) {
            let wanted = permitted(host, 4);
            v.set("mode", &wanted.to_variant());
        }
        list[0].clone()
    };
    v.set("target", &target.to_variant());
    host.emit_signal("retargeted", vslice![key, from, target, *reason]);
}
pub(crate) fn death(host: &mut Obj, key: &GString, at: Vector3, by: &GString, tick: i64) -> bool {
    if !MANAGER.extends(host) || MANAGER.own(host) & 1 != 0 {
        return false;
    }
    died(host, key, at, by.clone(), tick);
    true
}
fn died(host: &mut Obj, key: &GString, location: Vector3, by: GString, tick: i64) {
    let Some(mut v) = view(host, key, true) else {
        return;
    };
    v.set("death_position", &location.to_variant());
    v.set("killer", &by.to_variant());
    if let Ok(mut camera) = host.get("_camera").try_to::<Gd<GSSimSpectateCamera>>() {
        camera.bind_mut().reset(key.clone());
    }
    if !flag(host, "authoritative") {
        godot_error!("GSSpectatorManager.on_death on a mirror");
        return;
    }
    let Some(rules) = field(host, "rules") else {
        return;
    };
    if policy(host, &rules) & 128 != 0 {
        show(host, &v, 3, GString::new(), -1);
        return;
    }
    let at = if tick >= 0 {
        tick
    } else {
        number(host, "_tick")
    };
    let wait = number(&rules, "death_cam_ticks");
    if wait > 0 {
        show(host, &v, 1, GString::new(), at + wait);
    } else {
        hand_over(host, &v, Some(at), None);
    }
}
fn forget(host: &Obj, key: &GString) {
    views(host).remove(key);
    if let Ok(mut camera) = host.get("_camera").try_to::<Gd<GSSimSpectateCamera>>() {
        camera.bind_mut().forget(key.clone());
    }
}
pub(crate) fn leave(host: &mut Obj, key: &GString) {
    wake(host);
    if HOOKS.own(host) & 64 != 0 {
        host.call("forget", vslice![*key]);
    } else {
        forget(host, key);
    }
    if field(host, "rules").is_none_or(|rules| !flag(&rules, "auto_retarget")) {
        return;
    }
    for row in views(host).values_array().iter_shared() {
        if let Ok(v) = row.try_to::<Obj>()
            && v.get("target").to::<GString>() == *key
        {
            hand_over(host, &v, None, Some(StringName::from("left")));
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimSpectatorManager {
    base: Base<Node>,
}
#[godot_api]
impl GSSimSpectatorManager {
    #[func(gd_self)]
    fn advance(this: Gd<Self>, tick: i64) {
        advance(&mut this.upcast(), tick);
    }
    #[func(gd_self)]
    fn view(this: Gd<Self>, key: GString, #[opt(default = true)] changing: bool) -> Option<Obj> {
        create(&mut this.upcast(), &key, changing)
    }
    #[func(gd_self)]
    fn recheck(this: Gd<Self>) {
        this.upcast::<Object>().set("_wake", &(-1i64).to_variant());
    }
    #[func(gd_self)]
    fn viewers(this: Gd<Self>) -> PackedStringArray {
        let mut out = PackedStringArray::new();
        for (key, raw) in views(&this.upcast()).iter_shared() {
            if let Ok(view) = raw.try_to::<Obj>()
                && number(&view, "mode") != 0
            {
                out.push(&key.stringify());
            }
        }
        out.sort();
        out
    }
    #[func(gd_self)]
    fn is_spectating(this: Gd<Self>, key: GString) -> bool {
        existing(&this.upcast(), &key).is_some_and(|v| number(&v, "mode") != 0)
    }
    #[func(gd_self)]
    fn forget(this: Gd<Self>, key: GString) {
        forget(&this.upcast(), &key);
    }
    #[func(gd_self)]
    fn may_spectate(this: Gd<Self>, key: GString) -> Variant {
        let _entered = crate::stock::entered(&this, "may_spectate");
        allowed(&mut this.upcast(), &key)
    }
    #[func(gd_self)]
    fn may_watch(this: Gd<Self>, key: GString, target: GString) -> Variant {
        check(&mut this.upcast(), &key, &target)
    }
    #[func(gd_self)]
    fn watch(
        this: Gd<Self>,
        key: GString,
        target: GString,
        #[opt(default = 4)] mode: i64,
    ) -> Variant {
        watch(&mut this.upcast(), &key, &target, mode)
    }
    #[func(gd_self)]
    fn set_mode(this: Gd<Self>, key: GString, mode_id: i64) -> Variant {
        mode(&mut this.upcast(), &key, mode_id)
    }
    #[func(gd_self)]
    fn _permitted_mode(this: Gd<Self>, mode: i64) -> i64 {
        let _entered = crate::stock::entered(&this, "_permitted_mode");
        permitted(&mut this.upcast(), mode)
    }
    #[func(gd_self)]
    fn can_roam(this: Gd<Self>, key: GString) -> bool {
        let host = this.upcast::<Object>();
        field(&host, "rules").is_some_and(|rules| policy(&host, &rules) & 2 != 0)
            && allowed(&mut host.clone(), &key)
                .try_to::<Obj>()
                .is_ok_and(|r| flag(&r, "ok"))
    }
    #[func(gd_self)]
    fn toggle_roam(this: Gd<Self>, key: GString) -> Variant {
        let mut host = this.upcast::<Object>();
        toggle(&mut host, &key)
    }
    #[func(gd_self)]
    fn stop(this: Gd<Self>, key: GString) {
        quit(&mut this.upcast(), &key);
    }
    #[func(gd_self)]
    fn targets_for(this: Gd<Self>, key: GString) -> PackedStringArray {
        targets(&mut this.upcast(), &key)
    }
    #[func(gd_self)]
    fn next_target(this: Gd<Self>, key: GString) -> Variant {
        cycle(&mut this.upcast(), &key, 1)
    }
    #[func(gd_self)]
    fn previous_target(this: Gd<Self>, key: GString) -> Variant {
        cycle(&mut this.upcast(), &key, -1)
    }
    #[func(gd_self)]
    fn _cycle(this: Gd<Self>, key: GString, step: i64) -> Variant {
        cycle(&mut this.upcast(), &key, step)
    }
    #[func(gd_self)]
    fn on_death(
        this: Gd<Self>,
        key: GString,
        location: Vector3,
        #[opt(default=&GString::new())] by: GString,
        #[opt(default=-1)] tick: i64,
    ) {
        died(&mut this.upcast(), &key, location, by, tick);
    }
    #[func(gd_self)]
    fn _after_death_cam(this: Gd<Self>, v: Obj, at: i64) {
        after_death(&mut this.upcast(), &v, at);
    }
    #[func(gd_self)]
    fn _hand_over(this: Gd<Self>, v: Obj) {
        on_to_next(&mut this.upcast(), &v);
    }
    #[func(gd_self)]
    fn on_spawn(this: Gd<Self>, key: GString) {
        let mut host = this.upcast::<Object>();
        wake(&mut host);
        if MANAGER.own(&host) & 4 != 0 {
            host.call("stop", vslice![key]);
        } else {
            quit(&mut host, &key);
        }
    }
    #[func(gd_self)]
    fn on_leave(this: Gd<Self>, key: GString) {
        leave(&mut this.upcast(), &key);
    }
    #[func(gd_self)]
    fn _retarget(this: Gd<Self>, v: Obj, reason: StringName) {
        retarget(&mut this.upcast(), &v, &reason);
    }
    #[func(gd_self)]
    fn camera_of(this: Gd<Self>, key: GString) -> Transform3D {
        let _entered = crate::stock::entered(&this, "camera_of");
        camera(&this.upcast(), &key)
    }
    #[func(gd_self)]
    fn camera_2d_of(this: Gd<Self>, key: GString) -> VarArray {
        let pose = camera(&this.upcast(), &key);
        let forward = -pose.basis.col_c();
        varray![
            Vector2::new(pose.origin.x, pose.origin.z),
            forward.x.atan2(forward.z)
        ]
    }
    #[func(gd_self)]
    fn move_free(this: Gd<Self>, key: GString, position: Vector3, basis: Basis) -> Variant {
        let mut host = this.upcast::<Object>();
        let Some(mut view) = view(&mut host, &key, false) else {
            return Variant::nil();
        };
        if number(&view, "mode") != 6 {
            return fail(&host, "state", &format!("{key} is not roaming."));
        }
        view.set("free_position", &position.to_variant());
        view.set("free_basis", &basis.to_variant());
        result(&host, Variant::nil())
    }
    #[func(gd_self)]
    fn _exists(this: Gd<Self>, key: GString) -> bool {
        !key.is_empty() && list(&this.upcast()).as_slice().contains(&key)
    }
}
