//! `GSSimNpcTurns`: gs-npc's loop over every NPC a tick, for whose turn it is to look.

use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_npcai::turns::is_turn;

use crate::names::{held, names, read};

names!(NpcKeys {
    alive,
    node,
    def,
    sense_quiet,
    target_id,
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcTurns {
    keys: NpcKeys,
}

#[godot_api]
impl GSSimNpcTurns {
    /// Which of [param npcs] (id -> `GSNpcInstance`) look this tick, in order: each living one with a definition, one
    /// tick in [param period], or in [param quiet] while it has no target and nothing is near.
    #[func]
    pub(crate) fn due(&self, npcs: AnyDictionary, ticks: i64, period: i64, quiet: i64) -> VarArray {
        crate::calls::hit("GSSimNpcTurns.due");
        let keys = &self.keys;
        let mut slot = 0;
        let mut out = VarArray::new();
        for (_, value) in npcs.iter_shared() {
            let Ok(Some(npc)) = value.try_to::<Option<Gd<Object>>>() else {
                continue;
            };
            if !read::<bool>(&npc, &keys.alive) || held::<Object>(&npc, &keys.node).is_none() {
                continue;
            }
            slot += 1;
            let idle = read::<bool>(&npc, &keys.sense_quiet)
                && read::<StringName>(&npc, &keys.target_id).is_empty();
            if is_turn(slot, ticks, if idle { quiet } else { period })
                && held::<Object>(&npc, &keys.def).is_some()
            {
                out.push(&value);
            }
        }
        out
    }
}
