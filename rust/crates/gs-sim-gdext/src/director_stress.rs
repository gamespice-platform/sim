//! `GSSimDirectorStress`: every player's stress for GameSpice NPC AI Director's `GSNpcDirector`, held here while the
//! game reports its players as rows.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_npcai::skill::{Deed, Rules};
use gs_sim_npcai::stress::{Rates, STRIDE as ROW, Table};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDirectorStress {
    table: Table,
}

/// The distance from `point` to the closest of `players`; infinity with none.
pub(crate) fn nearest_of(players: &[Vector3], point: Vector3) -> f64 {
    let squared = players.iter().map(|p| {
        let (x, y, z) = (
            f64::from(point.x - p.x),
            f64::from(point.y - p.y),
            f64::from(point.z - p.z),
        );
        x * x + y * y + z * z
    });
    squared.fold(f64::INFINITY, f64::min).sqrt()
}

#[godot_api]
impl GSSimDirectorStress {
    #[constant]
    const API: i64 = 3;
    /// Numbers per player in [method take] and [method rows]: position (3), health, value, travelled, last loss,
    /// last health, last position (3), seeded.
    #[constant]
    const STRIDE: i64 = ROW as i64;

    /// A row for a player just reported; returns its slot, always the last.
    #[func]
    fn join(&mut self) -> i64 {
        crate::calls::hit("GSSimDirectorStress.join");
        self.table.join() as i64
    }

    /// Forgets a player; every later slot moves down by one.
    #[func]
    fn leave(&mut self, slot: i64) -> bool {
        crate::calls::hit("GSSimDirectorStress.leave");
        self.table.leave(slot_of(slot))
    }

    /// The slot of `id` in the director's `players`, joining a new one.
    #[func]
    pub(crate) fn join_id(
        &mut self,
        mut players: Dictionary<StringName, i64>,
        id: StringName,
    ) -> i64 {
        crate::calls::hit("GSSimDirectorStress.join_id");
        self.slot_for(&mut players, id)
    }

    /// [method join_id] for every name of a tick's rows.
    #[func]
    pub(crate) fn join_rows(
        &mut self,
        mut players: Dictionary<StringName, i64>,
        names: AnyArray,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimDirectorStress.join_rows");
        names
            .iter_shared()
            .map(|name| {
                let id = name
                    .try_to::<StringName>()
                    .unwrap_or_else(|_| StringName::from(&name.stringify()));
                i32::try_from(self.slot_for(&mut players, id)).unwrap_or(-1)
            })
            .collect()
    }

    /// Forgets `id`: its row, its entry in `players`, and one off every later slot there.
    #[func]
    pub(crate) fn forget(
        &mut self,
        mut players: Dictionary<StringName, i64>,
        id: StringName,
    ) -> bool {
        crate::calls::hit("GSSimDirectorStress.forget");
        let Some(slot) = players.remove(&id) else {
            return false;
        };
        self.table.leave(slot_of(slot));
        let later: Vec<(StringName, i64)> =
            players.iter_shared().filter(|&(_, s)| s > slot).collect();
        for (other, s) in later {
            players.set(&other, s - 1);
        }
        true
    }

    /// [method note] for `id`, when it is one of `players`.
    #[func]
    pub(crate) fn note_id(
        &mut self,
        players: Dictionary<StringName, i64>,
        id: StringName,
        deed: i64,
    ) -> bool {
        crate::calls::hit("GSSimDirectorStress.note_id");
        players.get(&id).is_some_and(|slot| self.note(slot, deed))
    }

    /// `report` for one player.
    #[func]
    pub(crate) fn report_one(&mut self, slot: i64, at: Vector3, health: f64) -> bool {
        crate::calls::hit("GSSimDirectorStress.report_one");
        self.table.report(slot_of(slot), [at.x, at.y, at.z], health)
    }

    /// One tick of everybody's skill, after `advance`.
    #[func]
    pub(crate) fn advance_skill(&mut self, delta: f64, rules: Variant) {
        crate::calls::hit("GSSimDirectorStress.advance_skill");
        if let Some(rules) = rules_of(&rules) {
            self.table.advance_skill(&rules, delta);
        }
    }

    /// Counts a death (0), a revive (1) or a kill (2) to a player's skill.
    #[func]
    fn note(&mut self, slot: i64, deed: i64) -> bool {
        crate::calls::hit("GSSimDirectorStress.note");
        let deed = match deed {
            0 => Deed::Death,
            1 => Deed::Revive,
            _ => Deed::Kill,
        };
        self.table.note(slot_of(slot), deed)
    }

    /// One player's skill multiplier; 1 for nobody.
    #[func]
    fn multiplier(&self, slot: i64, rules: Variant) -> f64 {
        crate::calls::hit("GSSimDirectorStress.multiplier");
        rules_of(&rules).map_or(1.0, |rules| self.table.multiplier(slot_of(slot), &rules))
    }

    /// The population the party is worth, `peak` a player by skill, `t` of the way to `relax`.
    #[func]
    pub(crate) fn skilled_total(&self, rules: Variant, peak: f64, relax: f64, t: f64) -> f64 {
        crate::calls::hit("GSSimDirectorStress.skilled_total");
        rules_of(&rules).map_or(0.0, |rules| {
            self.table.skilled_total(&rules, peak, relax, t)
        })
    }

    /// [method gather], reported: drops from `director` who is gone, reads everybody's health (0 to 1) from `health_of`
    /// (`func(id) -> float`; invalid: all full) and hands it the rows. Returns `[names, positions]`; pass the names
    /// back as `last`.
    #[func(gd_self)]
    pub(crate) fn gather_report(
        mut this: Gd<Self>,
        mut director: Gd<Object>,
        players: AnyDictionary,
        prefix: GString,
        last: VarArray,
        health_of: Callable,
    ) -> VarArray {
        crate::calls::hit("GSSimDirectorStress.gather_report");
        let found = this
            .bind()
            .gather(players, prefix, StringName::default(), last);
        let (names, positions, lost, ids) = (found.at(0), found.at(1), found.at(2), found.at(3));
        static INPUT: crate::stock::Stock = crate::stock::Stock::new(
            "gs_npc_director_inputs.gd",
            &["forget_player", "report_rows"],
        );
        let stock = INPUT.extends(&director);
        let custom = INPUT.own(&director);
        for name in lost.to::<VarArray>().iter_shared() {
            if !stock || custom & 1 != 0 {
                director.call("forget_player", &[name]);
            } else if let Ok(players) = director.get("_players").try_to() {
                director.set("_row_slots", &PackedInt32Array::new().to_variant());
                this.bind_mut().forget(players, name.to());
            }
        }
        let asked = health_of.is_valid();
        let health: PackedFloat64Array = ids
            .to::<VarArray>()
            .iter_shared()
            .map(|id| {
                if asked {
                    health_of.call(&[id]).try_to_relaxed().unwrap_or(1.0)
                } else {
                    1.0
                }
            })
            .collect();
        #[cfg(all(feature = "npc_director", feature = "npc_ai_senses", feature = "crowd"))]
        if stock && custom & 2 == 0 {
            crate::director_tick::report_rows(&director, &names.to(), &positions.to(), health);
            return varray![&names, &positions];
        }
        director.call("report_rows", vslice![names, positions, health]);
        varray![&names, &positions]
    }

    /// One pass over the game's player table for a tick's report: `[names, positions, lost, ids]` for every player with
    /// a `controller.state`. A name is [param prefix] and the id; [param skip] is an id left out. `names` is
    /// [param last] itself while the same players are in it, which `GSNpcDirector.report_rows` compares by identity.
    /// `lost` are the names of [param last] whose player is still in the table but has no state any more.
    #[func]
    fn gather(
        &self,
        players: AnyDictionary,
        prefix: GString,
        skip: StringName,
        last: VarArray,
    ) -> VarArray {
        crate::calls::hit("GSSimDirectorStress.gather");
        let mut names: Vec<StringName> = Vec::new();
        let mut positions: Vec<Vector3> = Vec::new();
        let mut ids = VarArray::new();
        let mut lost = VarArray::new();
        for (id, player) in players.iter_shared() {
            let text = id.stringify();
            if !skip.is_empty() && text == GString::from(&skip) {
                continue;
            }
            let name = StringName::from(&format!("{prefix}{text}"));
            match position_of(&player) {
                Some(at) => {
                    names.push(name);
                    positions.push(at);
                    ids.push(&id);
                }
                None => {
                    let name = name.to_variant();
                    if last.iter_shared().any(|held| held == name) {
                        lost.push(&name);
                    }
                }
            }
        }
        let same = names.len() == last.len()
            && names
                .iter()
                .zip(last.iter_shared())
                .all(|(name, held)| name.to_variant() == held);
        let names = if same {
            last
        } else {
            names.iter().map(godot::meta::ToGodot::to_variant).collect()
        };
        varray![&names, &PackedVector3Array::from(positions), &lost, &ids]
    }

    /// Replaces every player with [param rows], in the director's order. False when they are not whole rows.
    #[func]
    fn take(&mut self, rows: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimDirectorStress.take");
        self.table.take(rows.as_slice())
    }

    #[func]
    fn rows(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimDirectorStress.rows");
        self.table.rows().into()
    }

    /// Where the players at [param slots] are and what health they have left, row for row. False when the lengths
    /// differ or a slot is not there.
    #[func]
    pub(crate) fn report(
        &mut self,
        slots: PackedInt32Array,
        positions: PackedVector3Array,
        health: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimDirectorStress.report");
        if slots.len() != positions.len() || slots.len() != health.len() {
            return false;
        }
        let rows = positions.as_slice().iter().zip(health.as_slice());
        let mut all = true;
        for (&slot, (p, &left)) in slots.as_slice().iter().zip(rows) {
            let slot = usize::try_from(slot).unwrap_or(usize::MAX);
            all &= self.table.report(slot, [p.x, p.y, p.z], left);
        }
        all
    }

    /// Everybody's position as last reported, in order.
    #[func]
    pub(crate) fn positions(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimDirectorStress.positions");
        let rows = self.table.players().iter();
        rows.map(|r| Vector3::new(r.position[0], r.position[1], r.position[2]))
            .collect()
    }

    /// How far `point` is from the closest player; infinity with none.
    #[func]
    fn nearest(&self, point: Vector3) -> f64 {
        crate::calls::hit("GSSimDirectorStress.nearest");
        nearest_of(self.positions().as_slice(), point)
    }

    /// One tick of every player's estimate (`GSNpcDirectorStress.advance`). [param threats] counts the enemies near
    /// each, or is empty for none; any other length changes nothing and answers false.
    #[func]
    pub(crate) fn advance(
        &mut self,
        delta: f64,
        per_damage: f64,
        per_threat: f64,
        decay: f64,
        threats: PackedInt32Array,
    ) -> bool {
        crate::calls::hit("GSSimDirectorStress.advance");
        let rates = Rates {
            per_damage,
            per_threat,
            decay,
        };
        self.table.advance(&rates, threats.as_slice(), delta)
    }

    /// The worst player's stress, or everybody's average.
    #[func]
    pub(crate) fn stress(&self, of_worst: bool) -> f64 {
        crate::calls::hit("GSSimDirectorStress.stress");
        self.table.stress(of_worst)
    }

    /// Metres the least-travelled player has come since [method reset_travel].
    #[func]
    pub(crate) fn travel(&self) -> f64 {
        crate::calls::hit("GSSimDirectorStress.travel");
        self.table.travel()
    }

    #[func]
    pub(crate) fn reset_travel(&mut self) {
        crate::calls::hit("GSSimDirectorStress.reset_travel");
        self.table.reset_travel();
    }

    /// Health fraction each player lost on the latest [method advance], in order.
    #[func]
    fn losses(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimDirectorStress.losses");
        self.table.players().iter().map(|r| r.last_loss).collect()
    }
}

impl GSSimDirectorStress {
    fn slot_for(&mut self, players: &mut Dictionary<StringName, i64>, id: StringName) -> i64 {
        if let Some(slot) = players.get(&id) {
            return slot;
        }
        let slot = self.table.join() as i64;
        players.set(&id, slot);
        slot
    }
}

fn slot_of(slot: i64) -> usize {
    usize::try_from(slot).unwrap_or(usize::MAX)
}

const SKILL: [&str; 9] = [
    "skill_sample_seconds",
    "skill_death_weight",
    "skill_revive_weight",
    "skill_kill_weight",
    "skill_reference_load",
    "skill_min",
    "skill_max",
    "skill_smoothing",
    "skill_warmup_seconds",
];

fn number(value: &Variant) -> f64 {
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|n| n as f64))
        .unwrap_or(0.0)
}

/// The director's `skill_*` rules in the script's order (`GSNpcDirectorRules.skill_column`).
/// Either that column or the rules resource itself, read property by property.
fn rules_of(rules: &Variant) -> Option<Rules> {
    let column = match rules.try_to::<PackedFloat64Array>() {
        Ok(column) => column,
        Err(_) => {
            let rules = object(rules)?;
            SKILL.iter().map(|name| number(&rules.get(*name))).collect()
        }
    };
    let &[
        sample_seconds,
        death_weight,
        revive_weight,
        kill_weight,
        reference_load,
        min,
        max,
        smoothing,
        warmup_seconds,
    ] = column.as_slice()
    else {
        godot_error!(
            "GSSimDirectorStress: the skill rules hold {} numbers, not 9",
            column.len()
        );
        return None;
    };
    Some(Rules {
        sample_seconds,
        death_weight,
        revive_weight,
        kill_weight,
        reference_load,
        min,
        max,
        smoothing,
        warmup_seconds,
    })
}

/// The object in `value`, unless it is null or freed.
fn object(value: &Variant) -> Option<Gd<Object>> {
    value.try_to::<Option<Gd<Object>>>().ok().flatten()
}

/// Where a player is, `controller.state.position`.
fn position_of(player: &Variant) -> Option<Vector3> {
    let controller = object(&object(player)?.get("controller"))?;
    let state = object(&controller.get("state"))?;
    crate::fps_state::get(&state, "position").try_to::<Vector3>().ok()
}
