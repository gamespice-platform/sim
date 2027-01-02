//! The map vote's turn: its clock, the leading score it watches and the ballot feed.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{AnyDictionary, Obj, mass, obj, whole};
use crate::stock::Stock;
use godot::prelude::*;

static MAPS: Stock = Stock::new("hungry_maps.gd", &["advance", "_report_score"]);
static FEED: Stock = Stock::new("gs_vote_ballot_feed.gd", &["poll"]);
static MONSTER: Stock = Stock::new("hungry_monster.gd", &["mass"]);

pub(super) fn tick(mut maps: Obj, delta: f64) {
    if MAPS.own(&maps) & 1 != 0 {
        maps.call("advance", vslice![delta]);
    } else {
        run(&mut maps, delta);
    }
}

/// The leading score, only when it moved. Against the clock's own memory: it zeroes on every restart, and a copy kept
/// here would hold back a score the clock had forgotten.
fn report(maps: &Obj) {
    let Some(mut director) = obj(maps, "director") else {
        return;
    };
    let Ok(score) = maps.get("score_fn").try_to::<Callable>() else {
        return;
    };
    if !score.is_valid() {
        return;
    }
    let top = score.call(&[]).try_to_relaxed::<i64>().unwrap_or_default();
    if obj(&director, "clock").is_some_and(|clock| whole(&clock, "top_score") != top) {
        director.call("note_score", vslice![top]);
    }
}

fn run(maps: &mut Obj, delta: f64) {
    if let Some(director) = obj(maps, "director") {
        crate::vote_tick::drive(director, delta);
        if MAPS.own(maps) & 2 != 0 {
            maps.call("_report_score", &[]);
        } else {
            report(maps);
        }
    }
    if let Some(mut feed) = obj(maps, "feed") {
        if FEED.own(&feed) != 0 {
            feed.call("poll", &[]);
        } else if let Ok(watch) = feed
            .get("_watch")
            .try_to::<Gd<crate::vote_tick::GSSimVoteTick>>()
        {
            crate::vote_tick::GSSimVoteTick::poll(watch, feed);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimHungryMaps {
    base: Base<Node>,
}

#[godot_api]
impl GSSimHungryMaps {
    #[func(gd_self)]
    fn advance(this: Gd<Self>, delta: f64) {
        run(&mut this.upcast(), delta)
    }

    #[func(gd_self)]
    fn _report_score(this: Gd<Self>) {
        report(&this.upcast())
    }

    /// How many are playing, by `player_count_fn`: an open ballot asks every tick.
    #[func(gd_self)]
    fn _player_count(this: Gd<Self>) -> i64 {
        let maps: Obj = this.upcast();
        maps.get("player_count_fn")
            .try_to::<Callable>()
            .ok()
            .filter(|count| count.is_valid())
            .and_then(|count| count.call(&[]).try_to_relaxed::<i64>().ok())
            .unwrap_or_default()
    }

    /// The people in the module's world, its bots left out: `player_count_fn`, bound to the module.
    #[func]
    fn head_count(module: Obj) -> i64 {
        let Some(world) = obj(&module, "world") else {
            return 0;
        };
        let everyone = world.get("_monsters").to::<AnyDictionary>().len() as i64;
        (everyone - module.get("_bots").to::<AnyDictionary>().len() as i64).max(0)
    }

    /// The biggest monster's mass in the module's world: `score_fn`, bound to the module because a mode change
    /// replaces the world.
    #[func]
    fn leading_score(module: Obj) -> i64 {
        let Some(world) = obj(&module, "world") else {
            return 0;
        };
        world
            .get("_monsters")
            .to::<AnyDictionary>()
            .values_shared()
            .filter_map(|monster| monster.try_to::<Obj>().ok())
            .map(|mut monster| {
                if MONSTER.own(&monster) != 0 {
                    monster.call("mass", &[]).to::<f64>()
                } else {
                    mass(&monster)
                }
            })
            .fold(0., f64::max) as i64
    }
}
