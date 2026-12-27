//! `GSSimSpawnWatch`: gs-spawn's mover watch on rows that stay here (`gs_sim_spawn::watch`). Two
//! calls a tick: `open` with every living id, `judge` with what the few rows it asked for are doing.

use godot::prelude::*;
use gs_sim_spawn::watch::{Rules, Seen, Watch};

/// The bits of a row's flags in [`GSSimSpawnWatch::judge`].
const GOAL: u8 = 1;
const NAV_ASKED: u8 = 2;
const OFF_NAV: u8 = 4;
const PATH_ASKED: u8 = 8;
const BLOCKED: u8 = 16;

/// The rules in the order gs-spawn's `gs_spawn_watch_rows.gd` packs them.
fn unpack(rules: &PackedFloat64Array) -> Option<Rules> {
    let &[
        enabled,
        sample_sec,
        max_per_tick,
        kill_y,
        stuck_radius,
        stuck_sec,
        probe_sec,
        off_nav_sec,
        unreachable_sec,
        far_distance,
        far_sec,
    ] = rules.as_slice()
    else {
        return None;
    };
    Some(Rules {
        enabled: enabled != 0.0,
        sample_sec,
        max_per_tick: max_per_tick as i64,
        kill_y,
        stuck_radius,
        stuck_sec,
        probe_sec,
        off_nav_sec,
        unreachable_sec,
        far_distance,
        far_sec,
    })
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpawnWatch {
    watch: Watch,
    rules: Option<Rules>,
}

#[godot_api]
impl GSSimSpawnWatch {
    #[constant]
    const GOAL: i64 = GOAL as i64;
    #[constant]
    const NAV_ASKED: i64 = NAV_ASKED as i64;
    #[constant]
    const OFF_NAV: i64 = OFF_NAV as i64;
    #[constant]
    const PATH_ASKED: i64 = PATH_ASKED as i64;
    #[constant]
    const BLOCKED: i64 = BLOCKED as i64;

    /// Sets the rules [method open] and [method judge] go by: enabled, sample seconds, most per tick,
    /// kill height, stuck radius and seconds, probe seconds, off-nav, unreachable seconds, far
    /// distance and seconds. False when there are not that many.
    /// The ids of a `GSNpcSpawner`'s living NPCs in its own order (what `all_npcs()` gathers), without
    /// a script call per NPC; null when [param spawner] keeps no `_npcs` rows.
    #[func]
    fn living(&self, spawner: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimSpawnWatch.living");
        let Ok(npcs) = spawner.get("_npcs").try_to::<VarDictionary>() else {
            return Variant::nil();
        };
        let mut out = PackedInt64Array::new();
        for (id, npc) in npcs.iter_shared() {
            let (Ok(id), Ok(npc)) = (id.try_to::<i64>(), npc.try_to::<Gd<Object>>()) else {
                continue;
            };
            // `GSNpcInstance.is_alive`: alive, with a node not yet freed.
            let alive = npc.get("alive").booleanize();
            if alive && npc.get("node").try_to::<Gd<Object>>().is_ok() {
                out.push(id);
            }
        }
        out.to_variant()
    }

    #[func]
    fn set_rules(&mut self, rules: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimSpawnWatch.set_rules");
        self.rules = unpack(&rules);
        self.rules.is_some()
    }

    /// The first half of a tick: [param ids] are every living mover; one no longer named is forgotten
    /// (see [method gone]). Returns the ids [method judge] wants to hear about, the due ones first.
    #[func]
    fn open(&mut self, ids: PackedInt64Array, delta: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimSpawnWatch.open");
        let Some(rules) = self.rules else {
            return PackedInt64Array::new();
        };
        PackedInt64Array::from(self.watch.open(ids.as_slice(), delta, &rules).as_slice())
    }

    /// The movers the last [method open] forgot.
    #[func]
    fn gone(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimSpawnWatch.gone");
        PackedInt64Array::from(self.watch.gone())
    }

    /// How many of the wanted are due; the rest are newcomers that only need a place.
    #[func]
    fn due(&self) -> i64 {
        crate::calls::hit("GSSimSpawnWatch.due");
        self.watch.due() as i64
    }

    /// One byte per due row, 1 where its navigation and path are to be probed this time.
    #[func]
    fn probing(&self) -> PackedByteArray {
        crate::calls::hit("GSSimSpawnWatch.probing");
        let Some(rules) = self.rules else {
            return PackedByteArray::new();
        };
        self.watch
            .probing(&rules)
            .into_iter()
            .map(u8::from)
            .collect()
    }

    /// The second half, one entry per id [method open] returned: where it is, its flags and its kind's
    /// number; [param players] are the living players. Returns three numbers a verdict: the entry, the
    /// `GSSpawnVerdict.Category` and the seconds.
    #[func]
    fn judge(
        &mut self,
        at: PackedVector3Array,
        flags: PackedByteArray,
        kinds: PackedByteArray,
        players: PackedVector3Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimSpawnWatch.judge");
        let Some(rules) = self.rules else {
            return PackedFloat64Array::new();
        };
        let seen: Vec<Seen> = at
            .as_slice()
            .iter()
            .zip(flags.as_slice())
            .zip(kinds.as_slice())
            .map(|((p, &f), &kind)| Seen {
                at: [p.x, p.y, p.z],
                kind,
                has_goal: f & GOAL != 0,
                off_nav: (f & NAV_ASKED != 0).then_some(f & OFF_NAV != 0),
                blocked: (f & PATH_ASKED != 0).then_some(f & BLOCKED != 0),
            })
            .collect();
        let players: Vec<[f32; 3]> = players.as_slice().iter().map(|p| [p.x, p.y, p.z]).collect();
        self.watch
            .judge(&seen, &players, &rules)
            .into_iter()
            .flat_map(|v| [v.row as f64, f64::from(v.category as u8), v.seconds])
            .collect()
    }

    /// The watch's clock.
    #[func]
    fn now(&self) -> f64 {
        crate::calls::hit("GSSimSpawnWatch.now");
        self.watch.now()
    }

    #[func]
    fn tracked(&self) -> i64 {
        crate::calls::hit("GSSimSpawnWatch.tracked");
        self.watch.tracked() as i64
    }

    #[func]
    fn ever_stuck(&self) -> i64 {
        crate::calls::hit("GSSimSpawnWatch.ever_stuck");
        self.watch.ever_stuck() as i64
    }

    /// Four numbers a kind, in the order first sampled: its number, seconds with a goal, seconds stuck
    /// and the longest stretch.
    #[func]
    fn kind_stats(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimSpawnWatch.kind_stats");
        self.watch
            .kinds()
            .iter()
            .flat_map(|k| [f64::from(k.kind), k.goal_sec, k.stuck_sec, k.longest])
            .collect()
    }

    /// The stuck spots snapped to 4 m, in the order first seen; [method spot_counts] goes with them.
    #[func]
    fn spots(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimSpawnWatch.spots");
        self.watch
            .spots()
            .iter()
            .map(|s| Vector3::new(s.0[0], s.0[1], s.0[2]))
            .collect()
    }

    #[func]
    fn spot_counts(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimSpawnWatch.spot_counts");
        self.watch.spots().iter().map(|s| s.1).collect()
    }
}
