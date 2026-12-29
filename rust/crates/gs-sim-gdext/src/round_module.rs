//! The server module tick the round games share (prop hunt, murder mystery, deathrun, hide and seek, wipeout):
//! the map vote's clock, the roster timer and the pings written to the players.

use godot::builtin::VarDictionary;
use godot::prelude::*;

type Obj = Gd<Object>;

fn obj(of: &Obj, name: &str) -> Option<Obj> {
    of.get(name)
        .try_to::<Option<Obj>>()
        .ok()
        .flatten()
        .filter(|o| o.is_instance_valid())
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoundModule {}

#[godot_api]
impl GSSimRoundModule {
    #[func]
    fn game_tick(mut module: Obj, delta: f64, roster_interval: f64) {
        crate::calls::hit("GSSimRoundModule.game_tick");
        if let Some(mut vote) = obj(&module, "vote") {
            vote.call("advance", &[delta.to_variant()]);
        }
        let since = module
            .get("_since_roster_check")
            .try_to::<f64>()
            .unwrap_or_default()
            + delta;
        let due = since >= roster_interval;
        module.set(
            "_since_roster_check",
            &(if due { 0.0 } else { since }).to_variant(),
        );
        if due {
            module.call("_keep_the_round_full", &[]);
            module.call("_note_pings", &[]);
        }
    }

    #[func]
    fn note_pings(module: Obj) {
        crate::calls::hit("GSSimRoundModule.note_pings");
        let (Some(world), Some(mut server)) = (obj(&module, "game"), obj(&module, "server")) else {
            return;
        };
        let Ok(players) = world.get("players").try_to::<VarDictionary>() else {
            return;
        };
        let sessions = server.call("playing_sessions", &[]);
        let count = sessions
            .call("size", &[])
            .try_to::<i64>()
            .unwrap_or_default();
        for i in 0..count {
            let Ok(session) = sessions.call("get", &[i.to_variant()]).try_to::<Obj>() else {
                continue;
            };
            let userid = session.get("userid").try_to::<i64>().unwrap_or_default();
            let who = players
                .get(&StringName::from(format!("u{userid}").as_str()))
                .and_then(|v| v.try_to::<Option<Obj>>().ok().flatten());
            if let Some(mut who) = who {
                who.set("ping_ms", &session.get("ping_ms"));
            }
        }
    }
}
