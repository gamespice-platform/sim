//! The server module tick the round games share (prop hunt, murder mystery, deathrun, hide and seek, wipeout):
//! the map vote's clock, the roster timer and the pings written to the players.

use crate::stock::Stock;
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

static DEATHRUN: Stock = Stock::new("dr_module.gd", &["_game_tick", "_note_pings"]);
static HIDE: Stock = Stock::new("hs_module.gd", &["_game_tick", "_note_pings"]);
static MURDER: Stock = Stock::new("mm_module.gd", &["_game_tick", "_note_pings"]);
static PROPS: Stock = Stock::new(
    "ph_module.gd",
    &["_game_tick", "_note_pings", "_keep_the_round_full"],
);
fn kind(module: &Obj) -> Option<&'static Stock> {
    [&DEATHRUN, &HIDE, &MURDER, &PROPS]
        .into_iter()
        .find(|stock| stock.extends(module))
}
pub(crate) fn tick(module: &Obj, delta: f64) -> bool {
    if kind(module).is_none_or(|stock| stock.own(module) & 1 != 0) {
        return false;
    }
    GSSimRoundModule::game_tick(module.clone(), delta, 2.);
    true
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoundModule {}

#[godot_api]
impl GSSimRoundModule {
    /// Keeps `module` at the stand-ins its quota asks for: a person who joins takes the place of
    /// the newest one, a person who leaves gives it back.
    #[func]
    pub(crate) fn stand_ins(mut module: Obj) {
        crate::calls::hit("GSSimRoundModule.stand_ins");
        crate::gs_bot::quota::stand_ins(&mut module);
    }
    #[func]
    pub(crate) fn game_tick(mut module: Obj, delta: f64, roster_interval: f64) {
        crate::calls::hit("GSSimRoundModule.game_tick");
        if let Some(vote) = obj(&module, "vote") {
            crate::vote_tick::drive(vote, delta);
        }
        let since = module
            .get("_since_roster_check")
            .try_to_relaxed::<f64>()
            .unwrap_or_default()
            + delta;
        let due = since >= roster_interval;
        module.set(
            "_since_roster_check",
            &(if due { 0.0 } else { since }).to_variant(),
        );
        if due {
            #[cfg(all(feature = "course", feature = "hazards", feature = "survivors"))]
            if crate::wipeout::module::due(&mut module) {
                return;
            }
            if PROPS.extends(&module) && PROPS.own(&module) & 4 == 0 {
                Self::stand_ins(module.clone());
            } else {
                module.call("_keep_the_round_full", &[]);
            }
            if kind(&module).is_some_and(|stock| stock.own(&module) & 2 == 0) {
                Self::note_pings(module);
            } else {
                module.call("_note_pings", &[]);
            }
        }
    }

    #[func]
    pub(crate) fn note_pings(module: Obj) {
        crate::calls::hit("GSSimRoundModule.note_pings");
        let (Some(world), Some(server)) = (obj(&module, "game"), obj(&module, "server")) else {
            return;
        };
        let Ok(players) = world.get("players").try_to::<VarDictionary>() else {
            return;
        };
        for session in crate::session_list::playing(&server) {
            let userid = session
                .get("userid")
                .try_to_relaxed::<i64>()
                .unwrap_or_default();
            let who = players
                .get(&StringName::from(format!("u{userid}").as_str()))
                .and_then(|v| v.try_to::<Option<Obj>>().ok().flatten());
            if let Some(mut who) = who {
                who.set("ping_ms", &session.get("ping_ms"));
            }
        }
    }
}
