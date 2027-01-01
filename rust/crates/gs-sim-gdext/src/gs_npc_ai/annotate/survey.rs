//! A game's stand-ins waiting for the survey of a new map: the script's `_prepare()` is called where one piece of that work
//! ends and the next begins, and the annotator's slices in between are run here, a fixed number a tick (never by the
//! clock, so a seeded round plays the same).
use super::{Obj, int, now, real, set, step};
use crate::game_frame::obj;
use crate::net_glue::whole;
use crate::stock::Stock;
use godot::prelude::*;

const ROUTES: i64 = 7;
const CHOKEPOINTS: i64 = 8;

/// How one game's stand-ins survey a map. Their script keeps the map it baked and the one it surveyed as `_baked` and
/// `_surveyed`, the tick of the survey as `_survey_at` and the annotation as `_job`.
pub(crate) struct Survey {
    /// The script, whose one hook is `_prepare`.
    pub(crate) script: Stock,
    /// The field with the map `_job` belongs to.
    pub(crate) begun: &'static str,
    /// The field that sums the milliseconds spent on the annotation.
    pub(crate) ms: &'static str,
    /// The field that counts the slices run.
    pub(crate) steps: Option<&'static str>,
    /// Slices a tick.
    pub(crate) slices: i64,
    /// How many of them a slice of the routes or the choke points counts for.
    pub(crate) heavy: i64,
    /// Whether the survey is prepared ahead of its tick, and the annotation begins the tick after it is made.
    pub(crate) ahead: bool,
}

impl Survey {
    /// One tick of it for `bots`, the stand-ins' script of `game`.
    pub(crate) fn run(&self, game: &Obj, bots: &mut Obj) {
        let own = self.script.own(bots) != 0;
        if !self.script.extends(bots) {
            bots.call("_prepare", &[]);
            return;
        }
        let Some(map) = obj(game, "map") else {
            if own {
                bots.call("_prepare", &[]);
            }
            return;
        };
        let id = game
            .get("map_doc")
            .try_to::<VarDictionary>()
            .ok()
            .and_then(|doc| doc.get("id"))
            .map_or_else(GString::new, |id| id.stringify());
        let key = format!("{id}|{}", map.instance_id().to_i64());
        let is = |bots: &Obj, field: &str| bots.get(field).stringify().to_string() == key;
        if !own {
            if is(bots, "_surveyed") {
                return;
            }
            if !self.ahead
                && is(bots, "_baked")
                && whole(game, "_tick") < whole(bots, "_survey_at")
            {
                return;
            }
        }
        let working = obj(bots, "_job").is_some() && is(bots, self.begun);
        if working && self.work(bots) && !own {
            return;
        }
        bots.call("_prepare", &[]);
        if !self.ahead
            && !working
            && obj(bots, "_job").is_some()
            && !is(bots, "_surveyed")
            && is(bots, self.begun)
            && !self.work(bots)
        {
            bots.call("_prepare", &[]);
        }
    }

    /// This tick's slices of `_job`. True while there is more.
    fn work(&self, bots: &mut Obj) -> bool {
        let Some(mut job) = obj(bots, "_job") else {
            return false;
        };
        let began = now();
        let (mut left, mut ran) = (self.slices, 0);
        while left > 0 && unsettled(&job) {
            let cost = match int(&job, "_phase") {
                ROUTES | CHOKEPOINTS => self.heavy,
                _ => 1,
            };
            if cost > left && left < self.slices {
                break;
            }
            left -= cost;
            ran += 1;
            if !step(&mut job) {
                break;
            }
        }
        let spent = real(bots, self.ms) + (now() - began) as f64 / 1000.0;
        set(bots, self.ms, spent);
        if let Some(steps) = self.steps {
            let total = int(bots, steps) + ran;
            set(bots, steps, total);
        }
        unsettled(&job)
    }
}

/// Whether a `GSJob` is still waiting or running.
fn unsettled(job: &Obj) -> bool {
    matches!(int(job, "state"), 0 | 1)
}
