//! `GSSimMapBombs`: the bots at a Day of Defeat map's bomb targets. It says which target wins a control point, and once
//! an interval holds the use key for each bot standing at one its side has a job at. The script is called only then:
//! what planting and defusing do stays the map's rule (gs-map `GSMapUse`, `GSMapBombTarget`).

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_volumes::bombs::{Charge, in_reach, is_due};

struct Target {
    entity: Gd<Object>,
    /// Its index in the map and the map entity of the point its blast wins, -1 for none.
    index: i64,
    wins: i64,
    at: Vector3,
    /// Source team number that may plant here, 0 for either.
    bombing: i64,
}

impl Target {
    fn charge(&self) -> Charge {
        let on = |name: &str| self.entity.get(name).try_to::<bool>().unwrap_or(false);
        let usable = on("alive") && on("enabled") && !on("spent");
        let armed = usable && on("armed");
        let planted_by = if armed {
            self.entity.get("planted_by").try_to().unwrap_or(0)
        } else {
            0
        };
        Charge {
            usable,
            armed,
            planted_by,
            bombing: self.bombing,
        }
    }
}

/// A key press to make: the target's index, the bot, where the target is and the bot's side.
struct Press {
    index: i64,
    id: i64,
    at: Vector3,
    team: i64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapBombs {
    targets: Vec<Target>,
    /// The tick the bots are looked at next.
    due: i64,
}

fn field<T: FromGodot>(info: &AnyDictionary, key: &str) -> Option<T> {
    info.get(&key.to_variant())
        .and_then(|v| v.try_to::<T>().ok())
}

/// A server's bot by its number, or a player marked as one.
fn is_bot(id: i64, players: &AnyDictionary, bots_from: i64) -> bool {
    id >= bots_from
        || players
            .get(&id.to_variant())
            .and_then(|p| p.try_to::<Gd<Object>>().ok())
            .is_some_and(|p| p.has_meta("bot") || p.has_meta("offline_bot"))
}

impl GSSimMapBombs {
    fn presses(
        &self,
        bodies: &AnyArray,
        players: &AnyDictionary,
        bots_from: i64,
        reach: f32,
    ) -> Vec<Press> {
        let mut found = Vec::new();
        for target in &self.targets {
            let charge = target.charge();
            if !charge.usable {
                continue;
            }
            let at = [target.at.x, target.at.y, target.at.z];
            for info in bodies.iter_shared() {
                let Ok(info) = info.try_to::<AnyDictionary>() else {
                    continue;
                };
                let (Some(id), Some(feet)) = (
                    field::<i64>(&info, "id"),
                    field::<Vector3>(&info, "position"),
                ) else {
                    continue;
                };
                let height = field::<f64>(&info, "height").unwrap_or(1.8) as f32;
                let team = field::<i64>(&info, "team").unwrap_or(0);
                if in_reach([feet.x, feet.y, feet.z], height, at, reach)
                    && charge.job(team)
                    && is_bot(id, players, bots_from)
                {
                    found.push(Press {
                        index: target.index,
                        id,
                        at: target.at,
                        team,
                    });
                }
            }
        }
        found
    }
}

#[godot_api]
impl GSSimMapBombs {
    /// Adds bomb target [param entity] (a gs-map [code]GSMapBombTarget[/code]), entity [param index] of the map, at
    /// [param at]; its blast wins the point that is entity [param wins] (-1 for none) and side [param bombing] may plant
    /// there, 0 for either.
    #[func]
    fn add_target(&mut self, entity: Gd<Object>, index: i64, at: Vector3, wins: i64, bombing: i64) {
        crate::calls::hit("GSSimMapBombs.add_target");
        self.targets.push(Target {
            entity,
            index,
            wins,
            at,
            bombing,
        });
    }

    /// Where the target is whose blast wins the point that is map entity [param point]; null when none that still
    /// works does.
    #[func]
    fn goal(&self, point: i64) -> Variant {
        crate::calls::hit("GSSimMapBombs.goal");
        self.targets
            .iter()
            .find(|t| point >= 0 && t.wins == point && t.charge().usable)
            .map_or_else(Variant::nil, |t| t.at.to_variant())
    }

    /// Once per [param interval] steps of [param now]: calls [code]use.press_entity(target, id, id, at, team)[/code] for
    /// each bot of [param bodies] (gs-map body records) whose eye is within [param reach] of a target its side can
    /// plant or defuse. A bot is an id from [param bots_from] on, or a player of [param players] with the meta
    /// "bot" or "offline_bot".
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn step(
        mut this: Gd<Self>,
        r#use: Gd<Object>,
        bodies: AnyArray,
        players: AnyDictionary,
        bots_from: i64,
        reach: f64,
        now: i64,
        interval: i64,
    ) {
        crate::calls::hit("GSSimMapBombs.step");
        let presses = {
            let mut me = this.bind_mut();
            if me.targets.is_empty() || !is_due(now, me.due, interval) {
                return;
            }
            me.due = now + interval;
            me.presses(&bodies, &players, bots_from, reach as f32)
        };
        // Not borrowed any more: a press may end in a script that asks for a goal.
        let mut r#use = r#use;
        for p in presses {
            let id = p.id.to_variant();
            #[cfg(feature = "movers")]
            crate::map_use::press_entity(&mut r#use, p.index, id.clone(), id, p.at, p.team);
            #[cfg(not(feature = "movers"))]
            r#use.call(
                "press_entity",
                &[
                    p.index.to_variant(),
                    id.clone(),
                    id,
                    p.at.to_variant(),
                    p.team.to_variant(),
                ],
            );
        }
    }
}
