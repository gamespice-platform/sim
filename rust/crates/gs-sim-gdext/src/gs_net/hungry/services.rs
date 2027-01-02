//! Hungario's server signals are attributed to the active session before delivery.
use super::{Obj, events, flag, hunters, lookup, monster, obj, whole};
use crate::{game_frame::GSSimGameModuleNode, stock::Stock};
use godot::{builtin::AnyArray, prelude::*};
static MODULE: Stock = Stock::new("hungry_module_events.gd", &["_welcome", "_voter_is_admin"]);
static STATS: Stock = Stock::new(
    "hungry_module_state.gd",
    &["_stat_key", "_note_mass", "_publish_rank"],
);
fn table(o: &Obj, key: &str) -> VarDictionary {
    o.get(key).to()
}
fn chat(module: &Obj) -> Option<Obj> {
    obj(module, "services").and_then(|s| obj(&s, "chat"))
}
fn welcome(module: &mut Obj, session: &Obj) {
    if MODULE.own(module) & 1 != 0 {
        module.call("_welcome", vslice![*session]);
        return;
    }
    let Some(bridge) = obj(module, "bridge") else {
        return;
    };
    let peer = whole(session, "peer_id");
    if !table(&bridge, "_ready_peers").contains_key(peer) {
        return;
    }
    if let Some(mut chat) = chat(module) {
        if let Ok(lines) = chat.call("backlog_for", vslice![peer]).try_to::<AnyArray>() {
            for line in lines.iter_shared() {
                if let Ok(wire) = line.try_to::<VarDictionary>() {
                    events::send_chat(&bridge, peer, &wire);
                }
            }
        }
        chat.call("join_notice", vslice![peer, StringName::from("all")]);
    }
    if let Some(hunters) = obj(module, "hunters") {
        let rows = table(&hunters, "_hunters");
        for (id, value) in rows.iter_shared() {
            let row = value.to::<VarDictionary>();
            let kind = hunters::index(&hunters, &row.at("kind").stringify());
            events::hazard(
                &bridge,
                Some(peer),
                id.to(),
                kind,
                row.at("at").to(),
                row.at("alive").booleanize(),
                Some(row.at("radius").to()),
            );
        }
    }
    if let Some(hazards) = obj(module, "hazards") {
        for (id, value) in table(&hazards, "_placements").iter_shared() {
            let row = value.to::<VarDictionary>();
            let Some(def) = row.get("def").and_then(|v| v.try_to::<Obj>().ok()) else {
                continue;
            };
            let kind = hunters::index(&hazards, &def.get("id").stringify());
            events::hazard(
                &bridge,
                Some(peer),
                id.to(),
                kind,
                row.at("at").to(),
                true,
                None,
            );
        }
    }
}
fn refusal(module: &Obj, peer: i64, channel: StringName, result: Option<Obj>) {
    let Some(result) = result.filter(|result| !flag(result, "ok")) else {
        return;
    };
    if let (Some(mut chat), Some(error)) = (chat(module), obj(&result, "error")) {
        chat.call("notice", vslice![peer, error.get("message"), channel]);
    }
}
fn vote(module: &mut Obj, peer: i64, token: &GString) {
    let Some(mut director) = obj(module, "maps").and_then(|maps| obj(&maps, "director")) else {
        return;
    };
    let Some(bridge) = obj(module, "bridge") else {
        return;
    };
    let player = lookup(&bridge, "_player_of_peer", peer);
    if player <= 0 {
        return;
    }
    let voter = StringName::from(player.to_string().as_str());
    let command = token.to_string();
    let mut parts = command.split(' ').filter(|s| !s.is_empty());
    let Some(kind) = parts.next() else { return };
    let argument = parts.next().map(StringName::from);
    let result = match (kind.to_lowercase().as_str(), argument) {
        ("rtv", _) => director.call("rock_the_vote", vslice![voter]),
        ("nominate", Some(id)) => director.call("nominate", vslice![voter, id]),
        ("vote", Some(id)) => director.call("cast_one", vslice![voter, id]),
        ("extend", _) => {
            if module.call("_voter_is_admin", vslice![voter]).booleanize() {
                director.call("extend", &[])
            } else {
                crate::gs_net::moderation::fail(
                    "forbidden",
                    "Only an admin can extend without a vote.",
                    "",
                )
                .to_variant()
            }
        }
        _ => return,
    };
    refusal(module, peer, StringName::from("all"), result.try_to().ok());
}
fn key(module: &Obj, id: i64) -> StringName {
    if STATS.own(module) & 1 != 0 {
        return module.clone().call("_stat_key", vslice![id]).to();
    }
    table(module, "_stat_keys")
        .get(id)
        .map_or_else(StringName::default, |key| {
            StringName::from(&key.stringify())
        })
}
fn record(module: &mut Obj, id: i64, name: &str, mass: Option<f64>) -> bool {
    let key = key(module, id);
    if key.is_empty() {
        return false;
    }
    let Some(mut stats) = obj(module, "stats") else {
        return false;
    };
    let field = StringName::from(name);
    if name == "hunted" {
        stats.call("record", vslice![key, field, 1f64]);
    } else {
        stats.call("record", vslice![key, field]);
    }
    if let Some(mass) = mass {
        stats.call("record", vslice![key, StringName::from("mass_eaten"), mass]);
        note_mass(module, id);
    }
    if !matches!(name, "items" | "hunted") {
        publish_rank(module, &key);
    }
    true
}
/// Republishes a player's rank score from the stored lifetime baseline plus this session.
fn publish_rank(module: &mut Obj, key: &StringName) {
    if STATS.own(module) & 4 != 0 {
        module.call("_publish_rank", vslice![*key]);
        return;
    }
    let (Some(mut rank), Some(mut stats)) = (obj(module, "rank"), obj(module, "stats")) else {
        return;
    };
    if !table(&stats, "_players").contains_key(key) {
        return;
    }
    #[cfg(feature = "rank")]
    if let Some(session) = crate::stat_tally::tracker::session(&mut stats, key)
        && crate::stat_tally::rank::publish(
            &mut rank,
            &key.to_variant(),
            &session,
            obj(&stats, "schema"),
        )
        .is_some()
    {
        return;
    }
    let values = stats.call("session_values", vslice![*key]);
    rank.call(
        "publish_lifetime",
        vslice![*key, values, stats.get("schema")],
    );
}
fn note_mass(module: &mut Obj, id: i64) {
    if STATS.own(module) & 2 != 0 {
        module.call("_note_mass", vslice![id]);
        return;
    }
    let key = key(module, id);
    if key.is_empty() {
        return;
    }
    let Some(monster) = obj(module, "game").and_then(|w| monster(&w, id)) else {
        return;
    };
    if let Some(mut stats) = obj(module, "stats") {
        stats.call(
            "record",
            vslice![
                key,
                StringName::from("top_mass"),
                super::pieces::mass(&monster)
            ],
        );
    }
}
#[godot_api(secondary)]
impl GSSimGameModuleNode {
    #[func(gd_self)]
    fn _on_peer_admitted(this: Gd<Self>, peer_id: i64, player_id: i64) {
        let mut module = this.upcast::<Object>();
        let Some(mut server) = obj(&module, "server") else {
            return;
        };
        let Ok(session) = server
            .call("session_by_userid", vslice![player_id])
            .try_to::<Obj>()
        else {
            return;
        };
        if whole(&session, "peer_id") != peer_id
            || !table(&module, "_joined").contains_key(whole(&session, "userid"))
        {
            return;
        }
        welcome(&mut module, &session);
    }
    #[func(gd_self)]
    fn _welcome(this: Gd<Self>, session: Obj) {
        let _entered = crate::stock::entered(&this, "_welcome");
        welcome(&mut this.upcast(), &session)
    }
    #[func(gd_self)]
    fn _on_say_requested(this: Gd<Self>, peer_id: i64, channel_id: StringName, text: GString) {
        let module = this.upcast::<Object>();
        let Some(mut router) = chat(&module) else {
            return;
        };
        let result =
            crate::gs_net::chat_router::submit(&mut router, peer_id, channel_id.clone(), text, 0);
        refusal(&module, peer_id, channel_id, result);
    }
    #[func(gd_self)]
    fn _on_voice_requested(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) {
        if let Some(mut relay) = obj(&this.upcast(), "services").and_then(|s| obj(&s, "voice")) {
            crate::voice_port::route::relay(&mut relay, peer_id, payload);
        }
    }
    #[func(gd_self)]
    fn _on_chat_accepted(this: Gd<Self>, message: Obj, _recipients: PackedInt32Array) {
        if whole(&message, "sender_peer") > 0 {
            this.upcast::<Object>()
                .set("_last_spoke", &message.get("sender_name"));
        }
    }
    #[func(gd_self)]
    fn _on_vote_requested(this: Gd<Self>, peer_id: i64, token: GString) {
        vote(&mut this.upcast(), peer_id, &token)
    }
    #[func(gd_self)]
    fn _on_vote_announced(this: Gd<Self>, line: GString) {
        if let Some(mut chat) = chat(&this.upcast()) {
            chat.call("announce", vslice![line, StringName::from("all")]);
        }
    }
    #[func(gd_self)]
    fn _on_hazard_placed(this: Gd<Self>, place_id: i64, def: Obj, at: Vector2) {
        let module = this.upcast::<Object>();
        if let (Some(bridge), Some(hazards)) = (obj(&module, "bridge"), obj(&module, "hazards")) {
            let kind = hunters::index(&hazards, &def.get("id").stringify());
            events::hazard(&bridge, None, place_id, kind, at, true, None);
        }
    }
    #[func(gd_self)]
    fn _on_hazard_cleared(this: Gd<Self>, place_id: i64) {
        if let Some(bridge) = obj(&this.upcast(), "bridge") {
            events::hazard(&bridge, None, place_id, 0, Vector2::ZERO, false, None);
        }
    }
    #[func(gd_self)]
    fn _on_hazard_struck(this: Gd<Self>, player_id: i64, _piece_id: i64, effect: StringName) {
        if effect.to_string() != "burst" {
            return;
        }
        if let Some(mut world) = obj(&this.upcast(), "game")
            && let Some(mut monster) = monster(&world, player_id)
        {
            super::actions::burst(&mut world, &mut monster, 0, 0);
        }
    }
    #[func(gd_self)]
    fn _on_earned(
        this: Gd<Self>,
        player_key: GString,
        id: StringName,
        title: GString,
        points: i64,
    ) {
        let mut module = this.upcast::<Object>();
        if let Some(bridge) = obj(&module, "bridge") {
            for (player, key) in table(&module, "_stat_keys").iter_shared() {
                if key.stringify() != player_key {
                    continue;
                }
                events::progress(&bridge, player.to(), &id, &title, points);
                module.call("_file_app_points", vslice![player]);
                return;
            }
        }
    }
    #[func(gd_self)]
    fn _stat_key(this: Gd<Self>, player_id: i64) -> StringName {
        let _entered = crate::stock::entered(&this, "_stat_key");
        key(&this.upcast(), player_id)
    }
    #[func(gd_self)]
    fn _note_mass(this: Gd<Self>, player_id: i64) {
        let _entered = crate::stock::entered(&this, "_note_mass");
        note_mass(&mut this.upcast(), player_id)
    }
    #[func(gd_self)]
    fn _on_piece_hunted(this: Gd<Self>, player_id: i64, _mass: f64) {
        record(&mut this.upcast(), player_id, "hunted", None);
    }
    #[func(gd_self)]
    fn _on_stat_food(this: Gd<Self>, player_id: i64, _grid_id: i64, mass: f64) {
        record(&mut this.upcast(), player_id, "food", Some(mass));
    }
    #[func(gd_self)]
    fn _on_stat_fruit(this: Gd<Self>, player_id: i64, _grid_id: i64, _kind: i64) {
        record(&mut this.upcast(), player_id, "fruit", None);
    }
    #[func(gd_self)]
    fn _on_stat_item(this: Gd<Self>, player_id: i64, _grid_id: i64, _item: StringName) {
        record(&mut this.upcast(), player_id, "items", None);
    }
    #[func(gd_self)]
    fn _on_stat_piece(this: Gd<Self>, eater_id: i64, _victim: i64, mass: f64) {
        record(&mut this.upcast(), eater_id, "pieces_eaten", Some(mass));
    }
    #[func(gd_self)]
    fn _on_stat_burst(this: Gd<Self>, _player_id: i64, by_player: i64, _pieces: i64) {
        record(&mut this.upcast(), by_player, "bursts", None);
    }
    #[func(gd_self)]
    fn _on_stat_death(this: Gd<Self>, player_id: i64, killer_id: i64) {
        let mut module = this.upcast::<Object>();
        record(&mut module, player_id, "deaths", None);
        if killer_id != player_id
            && record(&mut module, killer_id, "kills", None)
            && let Some(mut feed) = obj(&module, "_kill_feed")
        {
            feed.call("report_kill", vslice![killer_id, player_id]);
        }
    }
}
