//! `GSSimShotTally`: the counters of Fatal Contact's `fc_shot_stats.gd` and the class of every miss. The script pushes
//! one call per shot.

use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_weapon::shot_tally::{Fate, Near, Row, Tally, judge};

use crate::names::{names, read, read_array};
use crate::shots::GSSimShots;

const FATES: [&str; 6] = [
    "damaged",
    "refused",
    "prevented",
    "miss_aim",
    "miss_blocked",
    "miss_on_line",
];

fn dict(row: &Row) -> VarDictionary {
    let mut out = VarDictionary::new();
    out.set("fired", row.fired);
    for (name, count) in FATES.iter().zip(row.by) {
        out.set(*name, count);
    }
    out
}

fn near_of(row: &PackedFloat64Array) -> Option<Near> {
    match row.as_slice() {
        [id, lateral, along, ..] => Some(Near {
            id: *id as i64,
            lateral: *lateral,
            along: *along,
        }),
        _ => None,
    }
}

names!(ShotNames {
    attacker,
    tick,
    origin,
    direction,
    pellets,
    impacts,
    damages,
    refused,
    refusal,
    health_lost,
    armour_absorbed,
});

thread_local! {
    static SHOT: ShotNames = ShotNames::default();
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimShotTally {
    tally: Tally,
    /// Reason and count, in the order first seen.
    refusals: Vec<(String, i64)>,
}

#[godot_api]
impl GSSimShotTally {
    #[constant]
    const API: i64 = 1;

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimShotTally.clear");
        self.tally.clear();
        self.refusals.clear();
    }

    /// Files a shot that was damaged (0), refused (1) or prevented (2).
    #[func]
    fn count(&mut self, attacker: i64, what: i64) {
        crate::calls::hit("GSSimShotTally.count");
        if let Some(fate) = Fate::of(what) {
            self.tally.count(attacker, fate);
        }
    }

    /// Counts one refused shot ([param kind] `"shot"`) or damage (`"damage"`) under its reason.
    #[func]
    fn refuse(&mut self, kind: GString, reason: GString) {
        crate::calls::hit("GSSimShotTally.refuse");
        let key = format!("{kind}: {reason}");
        match self.refusals.iter_mut().find(|r| r.0 == key) {
            Some(r) => r.1 += 1,
            None => self.refusals.push((key, 1)),
        }
    }

    /// Files a shot that touched nobody, measured by the [param shots] that traced it. [param impact] is how far it
    /// flew before the level stopped it, `INF` when nothing did.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn missed(
        &mut self,
        attacker: i64,
        tick: i64,
        origin: Vector3,
        direction: Vector3,
        chest: Vector3,
        impact: f64,
        shots: Gd<GSSimShots>,
    ) {
        crate::calls::hit("GSSimShotTally.missed");
        let near = shots
            .bind()
            .nearest_to_line(origin, direction, chest, attacker);
        self.tally.missed(attacker, tick, impact, near_of(&near));
    }

    /// As [method missed], with the `[entity, lateral, along]` the script measured; empty for nobody.
    #[func]
    fn missed_near(&mut self, attacker: i64, tick: i64, impact: f64, near: PackedFloat64Array) {
        crate::calls::hit("GSSimShotTally.missed_near");
        self.tally.missed(attacker, tick, impact, near_of(&near));
    }

    /// Files a shot that touched nobody, judged by the living of [param people] (id to a node with `is_alive`) where
    /// they stand now, a rewind included: the pellet that went within [param radius] of one's chest ([param chest] over
    /// their feet) decides. No [param pellets] is one along [param direction].
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn miss(
        &mut self,
        attacker: i64,
        tick: i64,
        origin: Vector3,
        direction: Vector3,
        pellets: Array<Vector3>,
        impacts: Array<Vector3>,
        chest: Vector3,
        radius: f64,
        people: AnyDictionary,
    ) {
        crate::calls::hit("GSSimShotTally.miss");
        let v3 = |v: Vector3| [v.x, v.y, v.z];
        let mut nodes: Vec<(i64, Gd<Node3D>)> = people
            .iter_shared()
            .filter_map(|(id, node)| {
                let id = id.try_to::<i64>().ok()?;
                let node = node.try_to::<Gd<Node3D>>().ok()?;
                (id != attacker && node.is_instance_valid()).then_some((id, node))
            })
            .collect();
        nodes.sort_by_key(|n| n.0);
        let chests: Vec<(i64, [f32; 3])> = nodes
            .iter()
            .map(|(id, node)| (*id, v3(node.get_global_position() + chest)))
            .collect();
        let mut lines: Vec<[f32; 3]> = pellets.iter_shared().map(v3).collect();
        if lines.is_empty() {
            lines.push(v3(direction));
        }
        let stops: Vec<[f32; 3]> = impacts.iter_shared().map(v3).collect();
        let is_alive = StringName::from("is_alive");
        let judged = judge(v3(origin), &lines, &stops, radius, &chests, |id| {
            nodes
                .iter_mut()
                .find(|n| n.0 == id)
                .is_some_and(|n| n.1.call(&is_alive, &[]).booleanize())
        });
        let (near, impact) = judged.map_or((None, f64::INFINITY), |(near, at)| (Some(near), at));
        self.tally.missed(attacker, tick, impact, near);
    }

    /// Files a resolved [param shot] (a `GSShot`) by what its damages say: one that took health or armour, else one that
    /// was prevented, else a miss, judged as [method miss] does.
    #[func]
    fn resolved(&mut self, shot: Gd<Object>, chest: Vector3, radius: f64, people: AnyDictionary) {
        crate::calls::hit("GSSimShotTally.resolved");
        let attacker: i64 = SHOT.with(|k| read(&shot, &k.attacker));
        let (applied, prevented) = SHOT.with(|k| self.harm(&shot, k));
        if applied {
            self.tally.count(attacker, Fate::Damaged);
            return;
        }
        if prevented {
            self.tally.count(attacker, Fate::Prevented);
            return;
        }
        let points = |name: &StringName| {
            shot.get(name)
                .try_to::<Array<Vector3>>()
                .unwrap_or_default()
        };
        let (tick, origin, direction, pellets, impacts) = SHOT.with(|k| {
            (
                read(&shot, &k.tick),
                read(&shot, &k.origin),
                read(&shot, &k.direction),
                points(&k.pellets),
                points(&k.impacts),
            )
        });
        self.miss(
            attacker, tick, origin, direction, pellets, impacts, chest, radius, people,
        );
    }

    /// One shooter's counts; a new shooter gets a row of zeros.
    #[func]
    fn row(&mut self, attacker: i64) -> VarDictionary {
        crate::calls::hit("GSSimShotTally.row");
        dict(self.tally.row(attacker))
    }

    /// Shooter to counts, in the order they first fired.
    #[func]
    fn rows(&self) -> VarDictionary {
        crate::calls::hit("GSSimShotTally.rows");
        let mut out = VarDictionary::new();
        for (id, row) in self.tally.rows() {
            out.set(*id, &dict(row));
        }
        out
    }

    #[func]
    fn refusals(&self) -> VarDictionary {
        crate::calls::hit("GSSimShotTally.refusals");
        let mut out = VarDictionary::new();
        for (key, count) in &self.refusals {
            out.set(key.as_str(), *count);
        }
        out
    }

    /// The kept shots that were on line and hit nothing, oldest first.
    #[func]
    fn on_line(&self) -> Array<VarDictionary> {
        crate::calls::hit("GSSimShotTally.on_line");
        self.tally
            .log()
            .map(|e| {
                let mut out = VarDictionary::new();
                out.set("attacker", e.attacker);
                out.set("tick", e.tick);
                out.set("victim", e.victim);
                out.set("lateral", e.lateral);
                out.set("distance", e.distance);
                out.set("impact", e.impact);
                out
            })
            .collect()
    }
}

impl GSSimShotTally {
    /// Whether any of a shot's damages took something, and whether any was refused; each refusal is counted.
    fn harm(&mut self, shot: &Gd<Object>, k: &ShotNames) -> (bool, bool) {
        let (mut applied, mut prevented) = (false, false);
        for damage in read_array(shot, &k.damages).iter_shared() {
            let Ok(damage) = damage.try_to::<Gd<Object>>() else {
                continue;
            };
            if read(&damage, &k.refused) {
                prevented = true;
                self.refuse("damage".into(), damage.get(&k.refusal).stringify());
            } else if read::<f64>(&damage, &k.health_lost)
                + read::<f64>(&damage, &k.armour_absorbed)
                > 0.0
            {
                applied = true;
            }
        }
        (applied, prevented)
    }
}
