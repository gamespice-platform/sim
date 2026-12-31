//! What games ask a `GSNpcSpawner` between ticks: who lives, who is near, whose they are, and where its candidates
//! stand (`GSNpcPerception`). An overridden `GSNpcInstance` method is asked, as in the tick.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Script;
use godot::prelude::*;

use crate::gs_npc::ticks::GSSimNpcSpawnerTick;
use crate::gs_npc_ai::npc;
use crate::names::{held, names, read, read_array, read_dict, write};

names!(Keys {
    by_owner = "_by_owner",
    candidate_positions = "_candidate_positions",
    cost,
    def,
    faction = "_faction",
    index = "_index",
    list = "_candidates",
    listed = "_listed",
    loudness,
    make = "new",
    names,
    npcs = "_npcs",
    packed,
    positions,
    rows,
    spawner = "s",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSNpcSpawner.world_cost`: what every NPC in the world counts against the budget.
pub(crate) fn world_cost(spawner: &Gd<Object>) -> i64 {
    KEYS.with(|k| {
        read_dict(spawner, &k.npcs)
            .values_array()
            .iter_shared()
            .filter_map(|npc| npc.try_to::<Gd<Object>>().ok())
            .filter_map(|npc| held::<Object>(&npc, &k.def))
            .map(|def| read::<i64>(&def, &k.cost))
            .sum()
    })
}

fn gathered(npcs: impl Iterator<Item = Gd<Object>>) -> VarArray {
    npcs.map(|npc| npc.to_variant()).collect()
}

#[godot_api(secondary)]
impl GSSimNpcSpawnerTick {
    /// Every living NPC, in spawn order.
    #[func]
    fn all_npcs(spawner: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimNpcSpawnerTick.all_npcs");
        gathered(npc::living(&spawner).into_iter())
    }

    /// The NPCs `owner` spawned that are still in the world.
    #[func]
    fn npcs_of(spawner: Gd<Object>, owner: StringName) -> VarArray {
        crate::calls::hit("GSSimNpcSpawnerTick.npcs_of");
        KEYS.with(|k| {
            let ids = read_dict(&spawner, &k.by_owner)
                .get(&owner.to_variant())
                .and_then(|ids| ids.try_to::<AnyArray>().ok());
            let Some(ids) = ids else {
                return VarArray::new();
            };
            let npcs = read_dict(&spawner, &k.npcs);
            gathered(
                ids.iter_shared()
                    .filter_map(|id| npcs.get(&id)?.try_to::<Gd<Object>>().ok()),
            )
        })
    }

    /// The living NPCs within `radius` of `point`, compared as Godot does: the f32 squared distance widened.
    #[func]
    fn npcs_near(spawner: Gd<Object>, point: Vector3, radius: f64) -> VarArray {
        crate::calls::hit("GSSimNpcSpawnerTick.npcs_near");
        let reach = radius * radius;
        let near = |npc: &Gd<Object>| {
            f64::from(npc::position(npc).distance_squared_to(point)) <= reach
        };
        gathered(npc::living(&spawner).into_iter().filter(near))
    }

    #[func]
    fn world_cost(spawner: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimNpcSpawnerTick.world_cost");
        world_cost(&spawner)
    }

    /// Where the candidate `id` of `perception` (`GSNpcPerception`) is, or `fallback`.
    #[func]
    fn candidate_at(perception: Gd<Object>, id: StringName, fallback: Vector3) -> Vector3 {
        crate::calls::hit("GSSimNpcSpawnerTick.candidate_at");
        KEYS.with(|k| {
            if !read::<bool>(&perception, &k.rows) {
                return held::<Object>(&perception, &k.spawner)
                    .and_then(|s| read_dict(&s, &k.candidate_positions).get(&id.to_variant()))
                    .and_then(|at| at.try_to().ok())
                    .unwrap_or(fallback);
            }
            if id.is_empty() {
                return fallback;
            }
            held::<Object>(&perception, &k.packed)
                .and_then(|packed| {
                    let index: AnyDictionary = read_dict(&packed, &k.index);
                    let row = index.get(&id.to_variant())?.try_to::<i64>().ok()?;
                    let positions: PackedVector3Array = read(&packed, &k.positions);
                    positions.get(usize::try_from(row).ok()?)
                })
                .unwrap_or(fallback)
        })
    }

    /// The spawner's candidates as `candidate` (`GSNpcSenses.Candidate`) objects. Rows are made into them once a tick.
    #[func]
    fn candidates(mut perception: Gd<Object>, mut candidate: Gd<Script>) -> AnyArray {
        crate::calls::hit("GSSimNpcSpawnerTick.candidates");
        KEYS.with(|k| {
            let Some(mut spawner) = held::<Object>(&perception, &k.spawner) else {
                return VarArray::new().upcast_any_array();
            };
            if read::<bool>(&perception, &k.rows)
                && !read::<bool>(&perception, &k.listed)
                && let Some(packed) = held::<Object>(&perception, &k.packed)
            {
                write(&mut perception, &k.listed, true);
                let faction = perception.get(&k.faction);
                let positions: PackedVector3Array = read(&packed, &k.positions);
                let loudness: PackedFloat64Array = read(&packed, &k.loudness);
                let made: VarArray = read_array(&packed, &k.names)
                    .iter_shared()
                    .zip(positions.as_slice())
                    .zip(loudness.as_slice())
                    .map(|((id, at), loud)| {
                        let args = [id, at.to_variant(), faction.clone(), loud.to_variant()];
                        candidate.call(&k.make, &args)
                    })
                    .collect();
                write(&mut spawner, &k.list, made);
            }
            read_array(&spawner, &k.list)
        })
    }
}
