//! Signal receivers for events produced during a server tick. The wire table is shared with snapshots.
use super::{GSSimFcTransportNode, Obj, Wire, field, player};
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, int, whole};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

fn emit(mut bridge: Obj, kind: i64, body: PackedByteArray) {
    crate::fatal_contact::send::event(&mut bridge, 0, kind, body);
}

pub(super) fn weapon(bridge: &Obj, id: StringName) -> i64 {
    if id.is_empty() {
        return 0;
    }
    crate::fc_tick::bridge::weapon_ids(bridge)
        .iter_shared()
        .position(|name| name == id)
        .map_or(0, |at| at as i64 + 1)
}

fn shot_tick(bridge: &Obj, attacker: i64) -> i64 {
    static GAME: Stock = Stock::new("fc_game.gd", &["resolving_shot"]);
    static PLAYER: Stock = Stock::new("fc_player_net.gd", &["shot_tick_of"]);
    let Some(mut game) = obj(bridge, "game") else {
        return -1;
    };
    let shot = if GAME.own(&game) != 0 || !GAME.extends(&game) {
        game.call("resolving_shot", &[attacker.to_variant()])
            .try_to::<Obj>()
            .ok()
    } else {
        obj(&game, "_resolving_shot").filter(|shot| whole(shot, "attacker") == attacker)
    };
    let Some(shot) = shot else {
        return -1;
    };
    let tick = whole(&shot, "tick");
    let Ok(mut net) = bridge
        .get("_behaviours")
        .call("get", &[attacker.to_variant()])
        .try_to::<Obj>()
    else {
        return tick;
    };
    if PLAYER.own(&net) != 0 || !PLAYER.extends(&net) {
        return int(&net.call("shot_tick_of", &[shot.to_variant()]));
    }
    let late = whole(&net, "late_fire_on_tick");
    if late >= 0 && tick == late {
        whole(&net, "late_fire_tick")
    } else {
        tick
    }
}

#[godot_api(secondary)]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    fn send_event(this: Gd<Self>, peer_id: i64, kind: i64, body: PackedByteArray) {
        let bridge = this.upcast::<Object>();
        if let Ok(sender) = bridge
            .get("_send_native")
            .try_to::<Gd<crate::fatal_contact::send::GSSimFcSend>>()
        {
            crate::fatal_contact::send::GSSimFcSend::event(sender, bridge, peer_id, kind, body);
        }
    }

    #[func(gd_self)]
    fn send_request(
        this: Gd<Self>,
        kind: i64,
        #[opt(default=PackedByteArray::new())] body: PackedByteArray,
    ) {
        let bridge = this.upcast::<Object>();
        if let Ok(sender) = bridge
            .get("_send_native")
            .try_to::<Gd<crate::fatal_contact::send::GSSimFcSend>>()
        {
            sender.bind().request(bridge, kind, body);
        }
    }

    #[func(gd_self)]
    fn _on_hit_confirmed(
        this: Gd<Self>,
        attacker: i64,
        victim: i64,
        amount: f64,
        point: Vector3,
        headshot: bool,
        lethal: bool,
    ) {
        let bridge = this.upcast::<Object>();
        if !obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
            return;
        }
        let Ok(mut hits) = bridge.get("_pending_hits").try_to::<VarDictionary>() else {
            return;
        };
        let mut mine = hits
            .get(attacker)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .unwrap_or_default();
        let prior = mine
            .get(victim)
            .and_then(|v| v.try_to::<VarArray>().ok())
            .unwrap_or_else(|| varray![0.0, point, false, false, -1]);
        let head = prior.at(2).booleanize();
        let at = if headshot || !head {
            point.to_variant()
        } else {
            prior.at(1)
        };
        let tick = int(&prior.at(4)).max(shot_tick(&bridge, attacker));
        let amount = crate::game_frame::float(&prior.at(0)) + amount;
        mine.set(
            victim,
            &varray![
                amount,
                &at,
                head || headshot,
                prior.at(3).booleanize() || lethal,
                tick
            ],
        );
        hits.set(attacker, &mine);
    }

    #[func(gd_self)]
    fn _on_stomped(
        this: Gd<Self>,
        attacker: i64,
        victim: i64,
        fall_speed: f64,
        point: Vector3,
        sound: StringName,
        effect: StringName,
    ) {
        emit(
            this.upcast(),
            21,
            Wire::write_stomp(
                attacker,
                victim,
                fall_speed,
                point,
                GString::from(&sound),
                GString::from(&effect),
            ),
        );
    }

    #[func(gd_self)]
    fn _on_medals_awarded(
        this: Gd<Self>,
        killer: i64,
        victim: i64,
        medals: AnyArray,
        points: i64,
        streak: i64,
    ) {
        emit(
            this.upcast(),
            15,
            Wire::write_award(killer, victim, points, streak, medals),
        );
    }

    #[func(gd_self)]
    fn _on_grenade_effect(this: Gd<Self>, info: VarDictionary) {
        let strength = info
            .get("strength")
            .map_or(1.0, |v| crate::game_frame::float(&v));
        emit(
            this.upcast(),
            22,
            Wire::write_grenade_fx(
                int(&field(&info, "fx")),
                field(&info, "position").to(),
                crate::game_frame::float(&field(&info, "radius")),
                crate::game_frame::float(&field(&info, "seconds")),
                int(&field(&info, "victim")),
                strength,
            ),
        );
    }

    #[func(gd_self)]
    fn _on_launched(this: Gd<Self>, spawn: Obj) {
        let bridge = this.upcast::<Object>();
        let index = weapon(&bridge, spawn.get("id").to());
        emit(bridge, 10, Wire::write_launch(spawn, index));
    }

    #[func(gd_self)]
    fn _on_more(this: Gd<Self>, body: PackedByteArray) {
        emit(this.upcast(), 31, body);
    }

    #[func(gd_self)]
    fn _on_bullet_spawned(
        this: Gd<Self>,
        id: i64,
        owner_id: i64,
        weapon_id: StringName,
        origin: Vector3,
        velocity: Vector3,
    ) {
        let bridge = this.upcast::<Object>();
        let index = weapon(&bridge, weapon_id);
        emit(
            bridge,
            18,
            Wire::write_bullet(id, owner_id, index, origin, velocity),
        );
    }

    #[func(gd_self)]
    fn _on_bullet_hit(
        this: Gd<Self>,
        id: i64,
        _owner: i64,
        _info: Variant,
        _distance: f64,
        _mass: f64,
        _tuning: Variant,
    ) {
        emit(this.upcast(), 19, Wire::write_bullet_end(id));
    }

    #[func(gd_self)]
    fn _on_bullet_ended(this: Gd<Self>, id: i64) {
        emit(this.upcast(), 19, Wire::write_bullet_end(id));
    }

    #[func(gd_self)]
    fn _on_movement_rules_changed(this: Gd<Self>, rules: AnyDictionary) {
        let bridge = this.upcast::<Object>();
        if obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
            emit(bridge, 11, Wire::write_rules(rules));
        }
    }

    #[func(gd_self)]
    fn _on_jail_changed(this: Gd<Self>) {
        let bridge = this.upcast::<Object>();
        if !obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
            return;
        }
        let Some(jail) = obj(&bridge, "game")
            .and_then(|game| obj(&game, "map"))
            .and_then(|map| obj(&map, "jail"))
        else {
            return;
        };
        emit(
            bridge,
            17,
            Wire::write_jail(
                flag(&jail, "enabled"),
                whole(&jail, "open_ticks"),
                whole(&jail, "cooldown_ticks"),
                whole(&jail, "opened_at"),
            ),
        );
    }

    #[func(gd_self)]
    fn _on_match_state_changed(this: Gd<Self>, _from: i64, to: i64) {
        let mut bridge = this.upcast::<Object>();
        if to == 5
            && let Some(native) = obj(&bridge, "_bridge_native")
                .and_then(|v| v.try_cast::<crate::fc_tick::bridge::GSSimFcBridge>().ok())
        {
            native.bind().send_scores(bridge.clone(), 0, 0, true);
        }
        crate::fc_tick::bridge::announce(&mut bridge);
    }

    #[func(gd_self)]
    fn _on_player_killed(this: Gd<Self>, entry: Obj) {
        let bridge = this.upcast::<Object>();
        let killer = entry
            .get("killer_key")
            .stringify()
            .to_string()
            .parse::<i64>()
            .ok();
        let victim = entry
            .get("victim_key")
            .stringify()
            .to_string()
            .parse::<i64>()
            .ok();
        let weapon = entry.get("cause").stringify();
        if let (Some(killer), Some(victim), Some(mut view), Some(game), Some(_)) = (
            killer,
            victim,
            obj(&bridge, "killview"),
            obj(&bridge, "game"),
            obj(&bridge, "net"),
        ) {
            let mut info = VarDictionary::new();
            let name = player(&game, killer).map_or_else(GString::new, |player| {
                player.get("display_name").stringify()
            });
            info.set("killer", &name);
            info.set("weapon", &weapon);
            let time =
                num(&game, "_tick") / num(&game, "tick_rate").max(1.0) + num(&game, "clock_shift");
            let result = view.call(
                "note_kill",
                &[
                    killer.to_variant(),
                    victim.to_variant(),
                    time.to_variant(),
                    info.to_variant(),
                ],
            );
            if let Ok(result) = result.try_to::<Obj>()
                && !flag(&result, "ok")
                && let Some(error) = obj(&result, "error")
                && let Some(mut log) = obj(&bridge, "_wire_log")
            {
                let mut detail = VarDictionary::new();
                detail.set("why", &error.get("message"));
                log.call("trace", &vslice!["arena.net", "no kill view", detail]);
            }
        }
        let critical = entry.has_meta("critical") && entry.get_meta("critical").booleanize();
        let death = if entry.has_meta("death") {
            entry.get_meta("death").try_to().ok()
        } else {
            None
        };
        emit(
            bridge,
            3,
            Wire::write_kill(
                killer.unwrap_or(0),
                victim.unwrap_or(0),
                weapon,
                flag(&entry, "headshot"),
                critical,
                death,
            ),
        );
    }

    #[func(gd_self)]
    fn _send_map_state(this: Gd<Self>, peer: Variant, mut payload: VarDictionary) {
        let mut bridge = this.upcast::<Object>();
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        let Some(map) = obj(&game, "map") else {
            return;
        };
        payload.set("map", &map.get("id").stringify());
        payload.set("rate", &game.get("tick_rate"));
        let text = godot::classes::Json::stringify(&payload.to_variant());
        let bytes = PackedByteArray::from(text.to_string().as_bytes());
        if bytes.len() > 1 << 20 {
            godot_error!("[arena.net] map state too large for one event, dropped");
            return;
        }
        crate::fatal_contact::send::event(&mut bridge, int(&peer), 26, bytes);
    }
}
