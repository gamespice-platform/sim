//! The module runs after network input. Bots are rebalanced every 64 ticks, and the vote
//! consumes simulation time. The solo kill camera reads the same eye history as the server.
use crate::game_frame::obj;
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::Node;
use godot::prelude::*;
type Obj = Gd<Object>;

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimAirdriftModuleNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimAirdriftModuleNode {
    fn physics_process(&mut self, delta: f64) {
        let Some(module) = self.base().get_parent() else {
            return;
        };
        let _free = self.base_mut();
        tick(module.upcast(), delta);
    }
}

fn tick(mut module: Obj, delta: f64) {
    if !flag(&module, "loaded") {
        return;
    }
    let Some(mut bridge) = obj(&module, "bridge") else {
        return;
    };
    if let Some(spawner) = obj(&module, "game")
        .and_then(|game| obj(&game, "hunters"))
        .and_then(|hunters| obj(&hunters, "spawner"))
        && obj(&module, "console").is_some()
    {
        if obj(&module, "_npc_lod")
            .and_then(|lod| obj(&lod, "spawner"))
            .as_ref()
            != Some(&spawner)
        {
            module.call("_attach_npc_lod", &[spawner.to_variant()]);
        }
        if let Some(lod) = obj(&module, "_npc_lod")
            && let Ok(dials) = lod
                .get("_dials")
                .try_to::<Gd<crate::npc_lod_dials::GSSimNpcLodDials>>()
        {
            crate::npc_lod_dials::GSSimNpcLodDials::follow(dials, lod, delta);
        }
    }
    let tick = whole(&module, "_tick") + 1;
    module.set("_tick", &tick.to_variant());
    if !crate::gs_net::airdrift::server_tick(&bridge, tick) {
        bridge.call("server_tick", &[tick.to_variant()]);
    }
    if tick % 64 == 1 {
        module.call("_keep_bots", &[]);
    }
    if let Some(mut vote) = obj(&module, "vote") {
        static VOTE: Stock = Stock::new("gs_vote_timed_game.gd", &["advance"]);
        if VOTE.extends(&vote)
            && VOTE.own(&vote) == 0
            && let Some(director) = obj(&vote, "director")
            && let Ok(native) = director
                .get("_native_tick")
                .try_to::<Gd<crate::vote_tick::GSSimVoteTick>>()
        {
            crate::vote_tick::GSSimVoteTick::timed_game(native, vote, delta);
        } else {
            vote.call("advance", &[delta.to_variant()]);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimAirdriftKillViewNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimAirdriftKillViewNode {
    fn physics_process(&mut self, _delta: f64) {
        let mut node = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let (Some(solo), Some(game)) = (obj(&node, "_solo"), obj(&node, "_game")) else {
            return;
        };
        if !obj(&game, "killview_rules").is_some_and(|rules| flag(&rules, "enabled")) {
            return;
        }
        let clips = crate::gs_net::airdrift::killview::collect(&solo, whole(&game, "_tick"));
        if clips.is_empty() {
            return;
        }
        let (Some(player), Some(mut entities)) = (
            obj(&node, "_client").and_then(|client| obj(&client, "player")),
            obj(&game, "entities"),
        ) else {
            return;
        };
        let id = entities.call("id_for_key", &[player.get("player_id")]);
        for clip in clips.iter_shared() {
            let row = clip.to::<AnyDictionary>();
            if row.get("victim").as_ref() == Some(&id) {
                node.call(
                    "_on_clip",
                    &[
                        row.get("clip").unwrap_or_default(),
                        row.get("info").unwrap_or_default(),
                    ],
                );
            }
        }
    }
}
