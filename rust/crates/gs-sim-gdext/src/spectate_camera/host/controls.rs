//! Unhandled spectator controls and the manager's entry points.
use super::{GSSimSpectatorHost, Obj, may_roam, watching};
use crate::stock::Stock;
use godot::classes::{INode, InputEvent, InputEventMouseButton, Node};
use godot::global::MouseButton;
use godot::prelude::*;
static HOST: Stock = Stock::new(
    "gs_spectator_host.gd",
    &[
        "step",
        "cycle_mode",
        "is_spectating",
        "is_roaming",
        "can_roam",
        "_prefer_side",
        "advance",
        "_team_of",
    ],
);
static MANAGER: Stock = Stock::new(
    "gs_spectator_manager.gd",
    &[
        "advance",
        "view",
        "next_target",
        "previous_target",
        "can_roam",
        "move_free",
        "targets_for",
        "watch",
    ],
);
fn field(owner: &Obj, key: &str) -> Option<Obj> {
    owner.get(key).try_to().ok()
}
fn active(host: &Obj, key: &GString) -> bool {
    if HOST.own(host) & 4 != 0 {
        host.clone()
            .call("is_spectating", vslice![*key])
            .booleanize()
    } else {
        watching(host, key).0 != 0
    }
}
pub(crate) fn roaming(host: &Obj, key: &GString) -> bool {
    if HOST.extends(host) && HOST.own(host) & 8 == 0 {
        watching(host, key).0 == 6
    } else {
        host.clone().call("is_roaming", vslice![*key]).booleanize()
    }
}
fn can_roam(host: &Obj, key: &GString) -> bool {
    if host.get("guard_roam").booleanize() && !active(host, key) {
        return false;
    }
    let Some(mut manager) = field(host, "manager") else {
        return false;
    };
    if MANAGER.own(&manager) & 16 != 0 {
        manager.call("can_roam", vslice![*key]).booleanize()
    } else {
        may_roam(&manager, key)
    }
}
pub(crate) fn allowed(host: &Obj, key: &GString) -> bool {
    if HOST.extends(host) && HOST.own(host) & 16 == 0 {
        can_roam(host, key)
    } else {
        host.clone().call("can_roam", vslice![*key]).booleanize()
    }
}
pub(crate) fn free_pose(manager: &mut Obj, key: &GString, pose: Transform3D) {
    if !MANAGER.extends(manager) || MANAGER.own(manager) & 32 != 0 {
        manager.call("move_free", vslice![*key, pose.origin, pose.basis]);
        return;
    }
    let Some(mut view) = manager
        .get("_views")
        .to::<VarDictionary>()
        .get(key)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    if view.get("mode").to::<i64>() == 6 {
        view.set("free_position", &pose.origin.to_variant());
        view.set("free_basis", &pose.basis.to_variant());
    }
}
fn next(event: &Gd<InputEvent>) -> bool {
    event.get_device() != -1
        && event.is_pressed()
        && (event.is_class("InputEventScreenTouch")
            || event
                .clone()
                .try_cast::<InputEventMouseButton>()
                .is_ok_and(|click| click.get_button_index() == MouseButton::LEFT))
}
fn failure(host: &Obj, code: &str, text: &str) -> Variant {
    field(host, "_result_script").map_or(Variant::nil(), |mut script| {
        script.call("fail", vslice![code, text])
    })
}
fn unset(host: &Obj) -> Variant {
    failure(host, "state", "Spectating is not set up.")
}
fn targets(manager: &mut Obj, key: &GString) -> PackedStringArray {
    #[cfg(all(feature = "motor", feature = "players"))]
    if MANAGER.extends(manager) && MANAGER.own(manager) & 64 == 0 {
        return crate::spectate::manager::targets(manager, key);
    }
    manager
        .call("targets_for", vslice![*key])
        .try_to()
        .unwrap_or_default()
}
fn cycle(host: &Obj, key: &GString) -> Variant {
    static FC: Stock = Stock::new("fc_spectate.gd", &["cycle_mode"]);
    if FC.extends(host) && FC.own(host) == 0 {
        let Some(mut manager) = field(host, "manager") else {
            return unset(host);
        };
        let mode = make_view(host, key).map_or(0, |v| v.get("mode").to::<i64>());
        let wanted = match mode {
            5 => 6,
            6 => 4,
            _ => 5,
        };
        #[cfg(all(feature = "motor", feature = "players"))]
        return crate::spectate::manager::set_mode(&mut manager, key, wanted);
        #[cfg(not(all(feature = "motor", feature = "players")))]
        return manager.call("set_mode", vslice![key, wanted]);
    }
    let Some(mut manager) = field(host, "manager") else {
        return unset(host);
    };
    let mode = watching(host, key).0;
    if !matches!(mode, 4 | 5) {
        return failure(host, "state", "There is nobody in front of this camera.");
    }
    let wanted = if mode == 5 { 4i64 } else { 5 };
    #[cfg(all(feature = "motor", feature = "players"))]
    let result = crate::spectate::manager::set_mode(&mut manager, key, wanted);
    #[cfg(not(all(feature = "motor", feature = "players")))]
    let result = manager.call("set_mode", vslice![key, wanted]);
    if let Ok(value) = result.try_to::<Obj>()
        && value.get("ok").booleanize()
        && value.get("value").to::<i64>() != wanted
    {
        return failure(
            host,
            "forbidden",
            "This server only lets you watch through their eyes.",
        );
    }
    result
}
pub(crate) fn direction(host: &Obj, key: &GString, dir: i64) -> Variant {
    let Some(mut manager) = field(host, "manager") else {
        return unset(host);
    };
    let method = if dir > 0 {
        "next_target"
    } else {
        "previous_target"
    };
    let hook = if dir > 0 { 4 } else { 8 };
    #[cfg(all(feature = "motor", feature = "players"))]
    if MANAGER.extends(&manager) && MANAGER.own(&manager) & hook == 0 {
        return crate::spectate::manager::cycle(&mut manager, key, dir.signum());
    }
    manager.call(method, vslice![*key])
}
pub(crate) fn apply(
    host: &mut Obj,
    key: &GString,
    mode: i64,
    target: &GString,
    killer: &GString,
    death_at: Vector3,
) {
    static APPLY: Stock = Stock::new("gs_spectator_host.gd", &["apply_view"]);
    if APPLY.own(host) != 0 {
        host.call(
            "apply_view",
            vslice![*key, mode, *target, *killer, death_at],
        );
        return;
    }
    let Some(mut view) = make_view(host, key) else {
        return;
    };
    view.set("mode", &mode.clamp(0, 6).to_variant());
    view.set("target", &target.to_variant());
    view.set("killer", &killer.to_variant());
    view.set("death_position", &death_at.to_variant());
    view.set("until_tick", &(-1i64).to_variant());
    host.emit_signal("view_changed", vslice![*key]);
}
pub(crate) fn toggle(host: &mut Obj, key: &GString) -> Variant {
    static TOGGLE: Stock = Stock::new("gs_spectator_host.gd", &["toggle_roam"]);
    if TOGGLE.own(host) != 0 {
        return host.call("toggle_roam", vslice![*key]);
    }
    let Some(mut manager) = field(host, "manager") else {
        return unset(host);
    };
    if host.get("guard_roam").booleanize() {
        if !host.get("authoritative").booleanize() {
            return failure(host, "state", "A mirror is told, not asked.");
        }
        if !active(host, key) {
            return failure(host, "state", "You are playing, not watching.");
        }
    }
    if !can_roam(host, key) {
        return failure(host, "forbidden", "Free roam is off on this server.");
    }
    #[cfg(all(feature = "motor", feature = "players"))]
    {
        static ROAM: Stock = Stock::new("gs_spectator_manager.gd", &["toggle_roam"]);
        if ROAM.own(&manager) == 0 {
            return crate::spectate::manager::toggle(&mut manager, key);
        }
    }
    manager.call("toggle_roam", vslice![*key])
}
pub(crate) fn step(host: &mut Obj, key: &GString, dir: i64) -> Variant {
    if HOST.own(host) & 1 != 0 {
        return host.call("step", vslice![*key, dir]);
    }
    if field(host, "manager").is_none() {
        return unset(host);
    }
    if !host.get("authoritative").booleanize() {
        return failure(host, "state", "A mirror is told, not asked.");
    }
    if !active(host, key) {
        return failure(host, "state", "You are playing, not watching.");
    }
    if dir == 0 {
        if HOST.own(host) & 2 != 0 {
            return host.call("cycle_mode", vslice![*key]);
        }
        return cycle(host, key);
    }
    host.set("_stepping", &true.to_variant());
    let result = direction(host, key, dir);
    host.set("_stepping", &false.to_variant());
    result
}
fn side(host: &Obj, key: &GString) -> i64 {
    let Some(manager) = field(host, "manager") else {
        return 0;
    };
    super::call(&manager, "team_fn", key)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
fn prefer(host: &mut Obj, key: &GString, mode: i64, target: &GString) {
    if !host.get("prefer_own_side").booleanize()
        || !host.get("authoritative").booleanize()
        || host.get("_stepping").booleanize()
        || host.get("_preferring").booleanize()
        || target.is_empty()
        || !matches!(mode, 4 | 5)
    {
        return;
    }
    let mine = side(host, key);
    if mine <= 0 || side(host, target) == mine {
        return;
    }
    let Some(mut manager) = field(host, "manager") else {
        return;
    };
    let candidates = targets(&mut manager, key);
    for other in candidates.as_slice() {
        if side(host, other) != mine {
            continue;
        }
        host.set("_preferring", &true.to_variant());
        manager.call("watch", vslice![*key, *other, mode]);
        host.set("_preferring", &false.to_variant());
        return;
    }
}
fn changed(host: &mut Obj, key: &GString, mode: i64, target: &GString) {
    if HOST.own(host) & 32 != 0 {
        host.call("_prefer_side", vslice![*key, mode, *target]);
    } else {
        prefer(host, key, mode, target);
    }
    host.emit_signal("view_changed", vslice![*key]);
}
pub(crate) fn step_host(host: &mut Obj, tick: i64) {
    static MM: Stock = Stock::new("mm_spectate.gd", &["advance"]);
    if MM.extends(host) && MM.own(host) == 0 {
        host.set("_tick", &tick.to_variant());
    } else if HOST.own(host) & 64 != 0 {
        host.call("advance", vslice![tick]);
        return;
    }
    advance(host, tick);
}
pub(crate) fn live(host: &mut Obj) {
    static LIVE: Stock = Stock::new("gs_spectator_host.gd", &["advance_live"]);
    if LIVE.own(host) != 0 {
        host.call("advance_live", &[]);
        return;
    }
    let tick = super::games::tick(host);
    step_host(host, tick);
}
pub(crate) fn client(host: &mut Obj, tick: i64) {
    static CLIENT: Stock = Stock::new("gs_spectator_host.gd", &["advance_client"]);
    if CLIENT.own(host) != 0 {
        host.call("advance_client", vslice![tick]);
        return;
    }
    let Some(manager) = field(host, "manager") else {
        return;
    };
    #[cfg(all(feature = "motor", feature = "players"))]
    if let Some(walk) = crate::spectate::manager::walk(&manager) {
        crate::spectate::GSSimSpectate::client_step(
            walk,
            manager,
            tick,
            host.get("_seen_dead").to(),
        );
    }
}
pub(super) fn ended(host: &mut Obj, key: &GString, at: Vector3, by: &GString, tick: i64) {
    static DEATH: Stock = Stock::new("gs_spectator_host.gd", &["death"]);
    if DEATH.own(host) != 0 {
        host.call("death", vslice![*key, at, *by, tick]);
        return;
    }
    let Some(mut manager) = field(host, "manager") else {
        return;
    };
    let tick = if tick >= 0 {
        tick
    } else {
        super::games::tick(host)
    };
    #[cfg(all(feature = "motor", feature = "players"))]
    if crate::spectate::manager::death(&mut manager, key, at, by, tick) {
        return;
    }
    manager.call("on_death", vslice![*key, at, *by, tick]);
}
pub(super) fn spawned(host: &mut Obj, key: &GString) {
    static SPAWN: Stock = Stock::new("gs_spectator_host.gd", &["spawned"]);
    if SPAWN.own(host) != 0 {
        host.call("spawned", vslice![*key]);
        return;
    }
    if let Some(mut manager) = field(host, "manager") {
        #[cfg(all(feature = "motor", feature = "players"))]
        crate::spectate::stop(&mut manager, key, true);
        #[cfg(not(all(feature = "motor", feature = "players")))]
        manager.call("on_spawn", vslice![key]);
        host.get("_seen_dead").call("erase", vslice![*key]);
    }
}
pub(super) fn left(host: &mut Obj, key: &GString) {
    static LEFT: Stock = Stock::new("gs_spectator_host.gd", &["left"]);
    if LEFT.own(host) != 0 {
        host.call("left", vslice![*key]);
        return;
    }
    if let Some(mut manager) = field(host, "manager") {
        #[cfg(all(feature = "motor", feature = "players"))]
        {
            static LEAVE: Stock = Stock::new("gs_spectator_manager.gd", &["on_leave"]);
            if LEAVE.own(&manager) == 0 {
                crate::spectate::manager::leave(&mut manager, key);
            } else {
                manager.call("on_leave", vslice![*key]);
            }
        }
        #[cfg(not(all(feature = "motor", feature = "players")))]
        manager.call("on_leave", vslice![key]);
        host.get("_seen_dead").call("erase", vslice![*key]);
    }
}
fn advance(host: &Obj, tick: i64) {
    let Some(mut manager) = field(host, "manager") else {
        return;
    };
    #[cfg(all(feature = "motor", feature = "players"))]
    if MANAGER.extends(&manager) && MANAGER.own(&manager) & 1 == 0 {
        crate::spectate::manager::advance(&mut manager, tick);
        return;
    }
    manager.call("advance", vslice![tick]);
}
pub(crate) fn make_view(host: &Obj, key: &GString) -> Option<Obj> {
    let mut manager = field(host, "manager")?;
    #[cfg(all(feature = "motor", feature = "players"))]
    if MANAGER.extends(&manager) && MANAGER.own(&manager) & 2 == 0 {
        return crate::spectate::manager::view(&mut manager, key, true);
    }
    manager.call("view", vslice![*key]).try_to().ok()
}
#[godot_api]
impl INode for GSSimSpectatorHost {
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let node = self.to_gd().upcast::<Node>();
        let mut host = node.clone().upcast::<Object>();
        let Ok(key) = host.get("tap_key").try_to_relaxed::<GString>() else {
            return;
        };
        if key.is_empty() || !next(&event) {
            return;
        }
        let result = if HOST.own(&host) & 1 != 0 {
            host.call("step", vslice![key, 1])
        } else {
            step(&mut host, &key, 1)
        };
        if result
            .try_to::<Obj>()
            .is_ok_and(|status| status.get("ok").booleanize())
            && let Some(mut viewport) = node.get_viewport()
        {
            viewport.set_input_as_handled();
        }
    }
}
#[godot_api(secondary)]
impl GSSimSpectatorHost {
    #[func]
    fn is_next_press(event: Gd<InputEvent>) -> bool {
        next(&event)
    }
    #[func(gd_self)]
    fn advance(this: Gd<Self>, tick: i64) {
        advance(&this.upcast(), tick);
    }
    #[func(gd_self)]
    fn advance_live(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "advance_live");
        live(&mut this.upcast());
    }
    #[func(gd_self)]
    fn advance_client(this: Gd<Self>, tick: i64) {
        let _entered = crate::stock::entered(&this, "advance_client");
        client(&mut this.upcast(), tick);
    }
    #[func(gd_self)]
    fn is_roaming(this: Gd<Self>, key: GString) -> bool {
        watching(&this.upcast(), &key).0 == 6
    }
    #[func(gd_self)]
    fn toggle_roam(this: Gd<Self>, key: GString) -> Variant {
        let _entered = crate::stock::entered(&this, "toggle_roam");
        toggle(&mut this.upcast(), &key)
    }
    #[func(gd_self)]
    fn can_roam(this: Gd<Self>, key: GString) -> bool {
        can_roam(&this.upcast(), &key)
    }
    #[func(gd_self)]
    fn step(this: Gd<Self>, key: GString, direction: i64) -> Variant {
        let _entered = crate::stock::entered(&this, "step");
        step(&mut this.upcast(), &key, direction)
    }
    #[func(gd_self)]
    fn cycle_mode(this: Gd<Self>, key: GString) -> Variant {
        cycle(&this.upcast(), &key)
    }
    #[func(gd_self)]
    fn next_target(this: Gd<Self>, key: GString) -> Variant {
        direction(&this.upcast(), &key, 1)
    }
    #[func(gd_self)]
    fn previous_target(this: Gd<Self>, key: GString) -> Variant {
        direction(&this.upcast(), &key, -1)
    }
    #[func(gd_self)]
    fn _prefer_side(this: Gd<Self>, key: GString, mode: i64, target: GString) {
        prefer(&mut this.upcast(), &key, mode, &target);
    }
    #[func(gd_self)]
    fn _on_view_changed(this: Gd<Self>, key: GString, mode: i64, target: GString) {
        changed(&mut this.upcast(), &key, mode, &target);
    }
    #[func(gd_self)]
    fn _on_retargeted(
        this: Gd<Self>,
        key: GString,
        _from: GString,
        to: GString,
        _reason: StringName,
    ) {
        let mut host = this.upcast::<Object>();
        let mode = watching(&host, &key).0;
        changed(&mut host, &key, mode, &to);
    }
    #[func(gd_self)]
    fn apply_view(
        this: Gd<Self>,
        key: GString,
        mode: i64,
        target: GString,
        killer: GString,
        death_at: Vector3,
    ) {
        let _entered = crate::stock::entered(&this, "apply_view");
        let mut host = this.upcast::<Object>();
        apply(&mut host, &key, mode, &target, &killer, death_at);
    }
    #[func(gd_self)]
    fn death(
        this: Gd<Self>,
        key: GString,
        at: Vector3,
        #[opt(default=&GString::new())] by: GString,
        #[opt(default=-1)] tick: i64,
    ) {
        let _entered = crate::stock::entered(&this, "death");
        ended(&mut this.upcast(), &key, at, &by, tick);
    }
    #[func(gd_self)]
    fn spawned(this: Gd<Self>, key: GString) {
        let _entered = crate::stock::entered(&this, "spawned");
        spawned(&mut this.upcast(), &key);
    }
    #[func(gd_self)]
    fn left(this: Gd<Self>, key: GString) {
        let _entered = crate::stock::entered(&this, "left");
        left(&mut this.upcast(), &key);
    }
    #[func(gd_self)]
    fn watch(this: Gd<Self>, key: GString, target: GString) -> Variant {
        let host = this.upcast::<Object>();
        field(&host, "manager").map_or_else(
            || unset(&host),
            |mut manager| {
                #[cfg(all(feature = "motor", feature = "players"))]
                if MANAGER.extends(&manager) && MANAGER.own(&manager) & 128 == 0 {
                    return crate::spectate::manager::watch(&mut manager, &key, &target, 4);
                }
                manager.call("watch", vslice![key, target])
            },
        )
    }
    #[func(gd_self)]
    fn stop(this: Gd<Self>, key: GString) {
        if let Some(mut manager) = field(&this.upcast(), "manager") {
            #[cfg(all(feature = "motor", feature = "players"))]
            crate::spectate::stop(&mut manager, &key, false);
            #[cfg(not(all(feature = "motor", feature = "players")))]
            manager.call("stop", vslice![key]);
        }
    }
}
