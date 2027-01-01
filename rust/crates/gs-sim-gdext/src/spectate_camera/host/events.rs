//! Death and spawn reactions for stock spectator hosts.
use super::{
    GSSimSpectatorHost, Obj, controls,
    games::{self, Game},
};
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::prelude::*;

static FC: Stock = Stock::new(
    "fc_spectate.gd",
    &[
        "on_kill_event",
        "_die",
        "_on_killed",
        "_on_spawned",
        "client_tick",
    ],
);
fn killed(host: &mut Obj, key: GString, by: GString, local: bool) {
    let Some(manager) = obj(host, "manager") else {
        return;
    };
    let position = games::player(Game::Fc, host, &key)
        .and_then(|p| obj(&p, "controller"))
        .and_then(|c| obj(&c, "state"))
        .map(|s| s.get("position").to::<Vector3>());
    if local && position.is_none() {
        return;
    }
    let at = position.unwrap_or(Vector3::ZERO);
    if FC.own(host) & 2 != 0 {
        host.call("_die", vslice![key, at, by]);
        return;
    }
    let delay = host
        .get_script()
        .and_then(|s| s.get("killview_delay").try_to::<f64>().ok())
        .unwrap_or_else(|| host.get("death_cam_seconds").to::<f64>() - 0.25);
    let ticks = ((delay + 0.25).max(1.0) * host.get("tick_rate").to::<i64>() as f64) as i64;
    if let Some(mut rules) = obj(&manager, "rules") {
        rules.set("death_cam_ticks", &ticks.to_variant());
    }
    let killer = if by == key { GString::new() } else { by };
    controls::ended(host, &key, at, &killer, -1);
}
pub(crate) fn kill(host: &mut Obj, info: &Variant) {
    if !FC.extends(host) || FC.own(host) & 1 != 0 {
        host.call("on_kill_event", vslice![*info]);
        return;
    }
    let Ok(info) = info.try_to::<AnyDictionary>() else {
        return;
    };
    let id = |name: &str| info.get(name).map_or(0, |v| v.to::<i64>());
    let victim = GString::from(&id("victim_id").to_string());
    let by = id("killer_id");
    killed(
        host,
        victim,
        if by == 0 {
            GString::new()
        } else {
            GString::from(&by.to_string())
        },
        true,
    );
}
pub(crate) fn client_tick(host: &mut Obj, tick: i64) {
    if !FC.extends(host) || FC.own(host) & 16 != 0 {
        host.call("client_tick", vslice![tick]);
        return;
    }
    controls::client(host, tick);
}
#[godot_api(secondary)]
impl GSSimSpectatorHost {
    #[func(gd_self)]
    fn tick(this: Gd<Self>, _delta: f64) {
        controls::live(&mut this.upcast());
    }
    #[func(gd_self)]
    fn client_tick(this: Gd<Self>, tick: i64) {
        controls::client(&mut this.upcast(), tick);
    }
    #[func(gd_self)]
    fn on_kill_event(this: Gd<Self>, info: AnyDictionary) {
        let _entered = crate::stock::entered(&this, "on_kill_event");
        kill(&mut this.upcast(), &info.to_variant());
    }
    #[func(gd_self)]
    fn _on_killed(this: Gd<Self>, entry: Obj) {
        killed(
            &mut this.upcast(),
            entry.get("victim_key").stringify(),
            entry.get("killer_key").stringify(),
            false,
        );
    }
    #[func(gd_self)]
    fn _on_spawned(this: Gd<Self>, player: Obj) {
        controls::spawned(&mut this.upcast(), &player.get("player_id").stringify());
    }
    #[func(gd_self)]
    fn on_died(
        this: Gd<Self>,
        player_id: StringName,
        by: StringName,
        fell: bool,
        at: Vector3,
        deck_height: f64,
        tick: i64,
    ) {
        let mut host = this.upcast::<Object>();
        if !host.get("authoritative").booleanize() {
            return;
        }
        let location = if fell {
            Vector3::new(at.x, deck_height as f32 + 4.0, at.z)
        } else {
            at
        };
        controls::ended(
            &mut host,
            &GString::from(&player_id),
            location,
            &GString::from(&by),
            tick,
        );
    }
    #[func(gd_self)]
    fn target_of(this: Gd<Self>, viewer: StringName) -> StringName {
        StringName::from(&super::watching(&this.upcast(), &GString::from(&viewer)).1)
    }
    #[func(gd_self)]
    fn on_death(this: Gd<Self>, victim: StringName, at: Vector3, by: StringName) {
        controls::ended(
            &mut this.upcast(),
            &GString::from(&victim),
            at,
            &GString::from(&by),
            -1,
        );
    }
    #[func(gd_self)]
    fn on_spawn(this: Gd<Self>, id: StringName) {
        controls::spawned(&mut this.upcast(), &GString::from(&id));
    }
    #[func(gd_self)]
    fn _on_player_removed(this: Gd<Self>, id: StringName) {
        controls::left(&mut this.upcast(), &GString::from(&id));
    }
}
