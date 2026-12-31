//! Forward objective signals in order and update the stock sweep and flag score.
use super::{GSSimObjectiveTick, int, list, object, owns_everything, set_live, yes};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static MANAGER: Stock = Stock::new(
    "gs_objective_manager.gd",
    &["_on_completed", "_check_sweep"],
);
static SET: Stock = Stock::new("gs_objective_set.gd", &["objective", "owns_everything"]);
static FLAG: Stock = Stock::new("gs_objective_flag.gd", &["home_team"]);
static CTF: Stock = Stock::new("gs_objective_ctf.gd", &["_on_event", "_leader", "_finish"]);
static PRESENCE: Stock = Stock::new(
    "gs_objective_presence.gd",
    &[
        "nearest",
        "participants",
        "is_alive",
        "team_of",
        "position_of",
    ],
);
static DEF: Stock = Stock::new("gs_objective_def.gd", &["path_length"]);
static OBJECTIVE: Stock = Stock::new("gs_objective.gd", &["id"]);

pub(super) fn gates(set: &Obj) -> bool {
    let objects = list(set, "objectives");
    let gates = list(set, "_gates");
    gates.len() == objects.len()
        && objects.iter_shared().enumerate().all(|(index, row)| {
            row.try_to::<Obj>()
                .is_ok_and(|obj| obj.get("team_gate") == gates.at(index))
        })
}

pub(super) fn length(def: &mut Obj) -> f64 {
    if !DEF.extends(def) || DEF.own(def) != 0 {
        return def.call("path_length", &[]).to();
    }
    GSSimObjectiveTick::path_length(def.clone())
}

pub(super) fn nearest(presence: &Obj, point: Vector3, within: f64, team: i64) -> GString {
    if !PRESENCE.extends(presence) || PRESENCE.own(presence) & 1 != 0 {
        return presence
            .clone()
            .call("nearest", &vslice![point, within, team])
            .to();
    }
    GSSimObjectiveTick::nearest(presence.clone(), point, within, team)
}

pub(super) fn leader(ctf: &mut Obj) -> i64 {
    if CTF.own(ctf) & 2 != 0 {
        ctf.call("_leader", &[]).to()
    } else {
        GSSimObjectiveTick::leader(ctf.clone())
    }
}

pub(super) fn finish(ctf: &mut Obj, team: i64, reason: StringName) {
    if CTF.own(ctf) & 4 != 0 {
        ctf.call("_finish", &vslice![team, reason]);
    } else {
        GSSimObjectiveTick::finish(ctf.clone(), team, reason);
    }
}

fn id(objective: &mut Obj) -> StringName {
    if OBJECTIVE.own(objective) != 0 {
        return objective.call("id", &[]).to();
    }
    object(objective, "def").map_or_else(StringName::default, |def| def.get("id").to())
}

fn flag(manager: &Obj, id: &StringName) -> Option<Obj> {
    let mut set = object(manager, "objectives")?;
    let obj = if !SET.extends(&set) || SET.own(&set) & 1 != 0 {
        set.call("objective", &vslice![id]).try_to::<Obj>().ok()?
    } else {
        set.get("_by_id")
            .to::<VarDictionary>()
            .get(id)?
            .try_to::<Obj>()
            .ok()?
    };
    FLAG.extends(&obj).then_some(obj)
}

fn send(manager: &mut Obj, name: &str, id: &StringName, a: Variant, b: Variant) {
    manager.emit_signal(name, &[id.to_variant(), a, b]);
}

#[godot_api(secondary)]
impl GSSimObjectiveTick {
    #[func(gd_self)]
    fn connect_all(this: Gd<Self>, manager: Obj) {
        let Some(set) = object(&manager, "objectives") else {
            return;
        };
        for row in list(&set, "objectives").iter_shared() {
            let Ok(mut objective) = row.try_to::<Obj>() else {
                continue;
            };
            let key = id(&mut objective);
            for signal in [
                "completed",
                "started",
                "interrupted",
                "blocked",
                "progressed",
                "event",
            ] {
                let listener = if signal == "completed" {
                    this.callable(signal).bind(&vslice![
                        manager,
                        key,
                        objective.instance_id().to_i64()
                    ])
                } else {
                    this.callable(signal).bind(&vslice![manager, key])
                };
                if !objective.is_connected(signal, &listener) {
                    objective.connect(signal, &listener);
                }
            }
        }
    }

    #[func]
    fn disconnect_all(&self, manager: Obj) {
        let Some(set) = object(&manager, "objectives") else {
            return;
        };
        for row in list(&set, "objectives").iter_shared() {
            let Ok(mut objective) = row.try_to::<Obj>() else {
                continue;
            };
            for signal in [
                "completed",
                "started",
                "interrupted",
                "blocked",
                "progressed",
                "event",
            ] {
                for entry in objective.get_signal_connection_list(signal).iter_shared() {
                    if let Some(listener) = entry
                        .get("callable")
                        .and_then(|v| v.try_to::<Callable>().ok())
                    {
                        objective.disconnect(signal, &listener);
                    }
                }
            }
        }
    }

    #[func]
    fn completed(&self, team: i64, by: GString, mut manager: Obj, id: StringName, source: i64) {
        let Some(objective) = InstanceId::try_from_i64(source)
            .and_then(|instance| Gd::<Object>::try_from_instance_id(instance).ok())
        else {
            return;
        };
        if MANAGER.own(&manager) & 1 != 0 {
            manager.call("_on_completed", &vslice![id, objective, team, by]);
        } else {
            Self::completed_stock(manager, id, objective, team, by);
        }
    }

    #[func]
    fn completed_stock(mut manager: Obj, id: StringName, objective: Obj, team: i64, by: GString) {
        manager.emit_signal("objective_completed", &vslice![id, team, by]);
        if let Some(def) = object(&objective, "def") {
            if let Ok(score) = manager.get("score_fn").try_to::<Callable>()
                && score.is_valid()
                && team > 0
            {
                score.call(&vslice![
                    id,
                    team,
                    by,
                    def.get("score_points"),
                    def.get("player_points")
                ]);
            }
            if yes(&def, "wins_round") && int(&objective, "phase") == 4 {
                manager.emit_signal("round_objective_met", &vslice![id, team, by]);
            }
        }
        if MANAGER.own(&manager) & 2 != 0 {
            manager.call("_check_sweep", &vslice![team]);
        } else {
            Self::check_sweep(manager, team);
        }
    }

    #[func]
    fn check_sweep(mut manager: Obj, team: i64) {
        if team <= 0 {
            return;
        }
        let Some(mut set) = object(&manager, "objectives") else {
            return;
        };
        let owns = if !SET.extends(&set) || SET.own(&set) & 2 != 0 {
            set.call("owns_everything", &vslice![team]).booleanize()
        } else {
            owns_everything(&set, team)
        };
        if owns && int(&manager, "_announced_sweep") != team {
            manager.set("_announced_sweep", &team.to_variant());
            manager.emit_signal("all_captured", &vslice![team]);
        }
    }

    #[func]
    fn started(&self, team: i64, by: GString, mut manager: Obj, id: StringName) {
        send(
            &mut manager,
            "objective_started",
            &id,
            team.to_variant(),
            by.to_variant(),
        );
    }

    #[func]
    fn interrupted(&self, team: i64, why: StringName, mut manager: Obj, id: StringName) {
        send(
            &mut manager,
            "objective_interrupted",
            &id,
            team.to_variant(),
            why.to_variant(),
        );
    }

    #[func]
    fn blocked(&self, by: GString, team: i64, mut manager: Obj, id: StringName) {
        send(
            &mut manager,
            "objective_blocked",
            &id,
            by.to_variant(),
            team.to_variant(),
        );
    }

    #[func]
    fn progressed(&self, fraction: f64, team: i64, mut manager: Obj, id: StringName) {
        send(
            &mut manager,
            "objective_progressed",
            &id,
            fraction.to_variant(),
            team.to_variant(),
        );
    }

    #[func]
    fn event(&self, what: StringName, data: VarDictionary, mut manager: Obj, id: StringName) {
        send(
            &mut manager,
            "objective_event",
            &id,
            what.to_variant(),
            data.to_variant(),
        );
    }

    #[func]
    fn ctf_event(&self, id: StringName, what: StringName, data: VarDictionary, mut ctf: Obj) {
        if CTF.own(&ctf) & 1 != 0 {
            ctf.call("_on_event", &vslice![id, what, data]);
        } else {
            Self::ctf_event_stock(ctf, id, what, data);
        }
    }

    #[func]
    fn ctf_event_stock(mut ctf: Obj, id: StringName, what: StringName, data: VarDictionary) {
        let Some(mut flag) = object(&ctf, "manager").and_then(|manager| flag(&manager, &id)) else {
            return;
        };
        let home = if FLAG.own(&flag) != 0 {
            flag.call("home_team", &[]).to::<i64>()
        } else {
            object(&flag, "def").map_or(0, |d| int(&d, "initial_team"))
        };
        ctf.emit_signal("flag_event", &vslice![home, what, data]);
        if what != "captured" || !yes(&ctf, "authoritative") {
            return;
        }
        let team = data.get("team").map_or(0, |v| v.to::<i64>());
        let by = data.get("by").map_or_else(GString::new, |v| v.stringify());
        let mut scores = ctf.get("scores").to::<VarDictionary>();
        let count = scores.get(team).map_or(0, |v| v.to::<i64>()) + 1;
        scores.set(team, count);
        ctf.emit_signal("captured", &vslice![team, by, count]);
        let limit = object(&ctf, "rules").map_or(0, |rules| int(&rules, "capture_limit"));
        if limit > 0 && count >= limit && !yes(&ctf, "finished") {
            finish(&mut ctf, team, StringName::from("capture_limit"));
        }
    }

    #[func]
    fn leader(ctf: Obj) -> i64 {
        let mut best = 0;
        let mut top = -1;
        let mut tied = false;
        for (team, score) in ctf.get("scores").to::<VarDictionary>().iter_shared() {
            let score = score.to::<i64>();
            if score > top {
                best = team.to::<i64>();
                top = score;
                tied = false;
            } else if score == top {
                tied = true;
            }
        }
        if tied { 0 } else { best }
    }

    #[func]
    fn finish(mut ctf: Obj, team: i64, reason: StringName) {
        ctf.set("finished", &true.to_variant());
        ctf.set("winner", &team.to_variant());
        if let Some(mut manager) = object(&ctf, "manager") {
            set_live(&mut manager, false);
        }
        ctf.emit_signal("ended", &vslice![team, reason]);
    }

    #[func]
    fn gates(set: Obj) -> bool {
        gates(&set)
    }

    #[func]
    fn owns_everything(set: Obj, team: i64) -> bool {
        owns_everything(&set, team)
    }

    #[func]
    fn path_length(def: Obj) -> f64 {
        def.get("payload_path")
            .to::<PackedVector3Array>()
            .as_slice()
            .windows(2)
            .map(|pair| f64::from(pair[0].distance_to(pair[1])))
            .sum()
    }

    #[func]
    fn nearest(mut presence: Obj, point: Vector3, within: f64, team: i64) -> GString {
        let hooks = PRESENCE.own(&presence);
        let keys = if hooks & 2 != 0 {
            presence.call("participants", &[]).to::<PackedStringArray>()
        } else {
            let callback = presence.get("participants_fn").to::<Callable>();
            if !callback.is_valid() {
                return GString::new();
            }
            callback.call(&[]).to::<PackedStringArray>()
        };
        let mut best = GString::new();
        let mut distance = f64::INFINITY;
        let mut asked = crate::gs_objective::Asked {
            presence,
            own: hooks & 28 != 0,
        };
        for key in keys.as_slice() {
            if !asked.alive(key) || team > 0 && asked.team(key) != team {
                continue;
            }
            let gap = f64::from(asked.at(key).distance_to(point));
            if (within <= 0.0 || gap <= within) && gap < distance {
                best = key.clone();
                distance = gap;
            }
        }
        best
    }
}
