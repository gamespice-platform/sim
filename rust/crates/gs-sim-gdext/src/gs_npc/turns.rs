//! Whose turn it is to think: `GSNpcPacing`'s loop over the spawner's NPCs, in its order, with the ticks of every pacing
//! brain counted here. A brain changing another's pacing mid-tick commits the rows before it and rereads the rest.

use godot::prelude::*;
use gs_sim_zombie::pace::{Counters, Pacer};

use super::brains;
use crate::gs_npc_ai::npc as body;
use crate::names::{names, read};

names!(Keys { instance_id });

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn id_of(npc: &Gd<Object>) -> i64 {
    KEYS.with(|k| read(npc, &k.instance_id))
}

#[derive(Default)]
struct Rows {
    pacer: Pacer,
    on: bool,
    /// The NPC thinking now (0 between turns), and whether its own pacing changed during its turn.
    cur: i64,
    cur_changed: bool,
    /// The rows thought since the last commit, and how many ticks until each thinks again.
    thought: Vec<i64>,
    everies: Vec<i64>,
    /// This tick's due list from the read point on, the seconds each owes (below 0: unpaced), and the read point.
    due: Vec<i64>,
    owe: Vec<f64>,
    q: usize,
}

impl Rows {
    fn commit(&mut self, id: i64, through: bool) {
        self.pacer
            .commit_to(id, through, &self.thought, &self.everies);
        self.thought.clear();
        self.everies.clear();
    }

    fn reread(&mut self) {
        self.pacer.due_after(self.cur, &mut self.due, &mut self.owe);
        self.q = 0;
    }

    fn next(&mut self) -> Option<(i64, f64)> {
        let id = *self.due.get(self.q)?;
        let owed = self.owe[self.q];
        self.q += 1;
        self.cur = id;
        Some((id, owed))
    }

    fn paced(&self, id: i64) -> Option<bool> {
        self.pacer.row(id).map(|r| r.paced)
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcPacing {
    rows: Rows,
}

#[godot_api]
impl GSSimNpcPacing {
    /// Whether pacing is on.
    #[func]
    fn is_on(&self) -> bool {
        crate::calls::hit("GSSimNpcPacing.is_on");
        self.rows.on
    }

    /// Turns pacing on or off, between ticks only. Off hands every paced brain its counters back.
    #[func(gd_self)]
    pub(super) fn set_on(mut this: Gd<Self>, on: bool, npcs: VarDictionary) {
        crate::calls::hit("GSSimNpcPacing.set_on");
        if this.bind().rows.on == on {
            return;
        }
        if !on {
            let rows = std::mem::take(&mut this.bind_mut().rows);
            for (id, npc) in live(&npcs) {
                if let (Some(r), Some(brain)) =
                    (rows.pacer.row(id).filter(|r| r.paced), brains::of(&npc))
                {
                    brains::pace_give(&brain, r.since, r.owed, r.every);
                }
            }
            return;
        }
        this.bind_mut().rows = Rows {
            on: true,
            ..Rows::default()
        };
        for (id, npc) in live(&npcs) {
            this.bind_mut().rows.pacer.add(id);
            if brains::wants_pace(&npc) {
                Self::toggle(&mut this, &npc, true);
            }
        }
    }

    /// A spawned NPC, in the spawner's order.
    #[func]
    pub(super) fn added(&mut self, id: i64) {
        crate::calls::hit("GSSimNpcPacing.added");
        if self.rows.on {
            self.rows.pacer.add(id);
        }
    }

    /// A removed NPC. Its brain is being let go, so its counters are dropped.
    #[func]
    pub(super) fn removed(&mut self, id: i64) {
        crate::calls::hit("GSSimNpcPacing.removed");
        if self.rows.on {
            self.rows.pacer.remove(id);
        }
    }

    /// `npc`'s pacing may have changed. `retake` reads the counters from the brain again even when it stays paced.
    #[func(gd_self)]
    pub(super) fn changed(mut this: Gd<Self>, npc: Option<Gd<Object>>, retake: bool) {
        crate::calls::hit("GSSimNpcPacing.changed");
        let Some(npc) = npc else { return };
        let id = id_of(&npc);
        let Some(paced) = this.bind().rows.paced(id) else {
            return;
        };
        let want = brains::wants_pace(&npc);
        if want == paced && !(want && retake) {
            return;
        }
        let looping = this.bind().rows.pacer.looping();
        if looping {
            let rows = &mut this.bind_mut().rows;
            if id == rows.cur {
                rows.cur_changed = true;
                return;
            }
            let cur = rows.cur;
            rows.commit(cur, false);
        }
        Self::toggle(&mut this, &npc, want);
        if looping {
            this.bind_mut().rows.reread();
        }
    }

    /// A brain set its think interval to `n` ticks outside its own think.
    #[func(gd_self)]
    pub(crate) fn every(mut this: Gd<Self>, npc: Option<Gd<Object>>, n: i64) {
        crate::calls::hit("GSSimNpcPacing.every");
        let Some(npc) = npc.filter(|npc| this.bind().rows.on && brains::wants_pace(npc)) else {
            return;
        };
        let id = id_of(&npc);
        let rows = &mut this.bind_mut().rows;
        // Its own think's result overwrites it.
        if id == rows.cur {
            return;
        }
        let looping = rows.pacer.looping();
        if looping {
            let cur = rows.cur;
            rows.commit(cur, false);
        }
        rows.pacer.set_every(id, n);
        if looping {
            rows.reread();
        }
    }

    /// One tick's thinking for every NPC in `npcs`. A brain that splits its think is appended to `split`, and what it
    /// gathered to `gathered`.
    #[func(gd_self)]
    pub(super) fn think(
        mut this: Gd<Self>,
        npcs: VarDictionary,
        delta: f64,
        mut split: VarArray,
        mut gathered: VarArray,
    ) {
        crate::calls::hit("GSSimNpcPacing.think");
        if !this.bind().rows.on {
            // Keys first: a brain may kill its own NPC, or another.
            let ids: Vec<Variant> = npcs.keys_array().iter_shared().collect();
            for id in ids {
                if let Some((_, brain)) = ready(&npcs, &id)
                    && let Some(data) = brains::think(&brain, delta)
                {
                    split.push(&brain);
                    gathered.push(&data);
                }
            }
            return;
        }
        {
            let mut held = this.bind_mut();
            let rows = &mut held.rows;
            rows.thought.clear();
            rows.everies.clear();
            rows.pacer.advance(delta, &mut rows.due, &mut rows.owe);
            rows.q = 0;
        }
        loop {
            let Some((id, owed)) = this.bind_mut().rows.next() else {
                break;
            };
            let Some((npc, brain)) = ready(&npcs, &id.to_variant()) else {
                this.bind_mut().rows.cur = 0;
                continue;
            };
            if owed >= 0.0 {
                let every = brains::think_paced(&brain, owed);
                let rows = &mut this.bind_mut().rows;
                rows.thought.push(id);
                rows.everies.push(every);
            } else if let Some(data) = brains::think(&brain, delta) {
                split.push(&brain);
                gathered.push(&data);
            }
            if std::mem::take(&mut this.bind_mut().rows.cur_changed) {
                this.bind_mut().rows.commit(id, true);
                let want = brains::wants_pace(&npc);
                let paced = this.bind().rows.paced(id);
                if paced.is_some_and(|paced| paced != want) {
                    Self::toggle(&mut this, &npc, want);
                }
                this.bind_mut().rows.reread();
            }
            this.bind_mut().rows.cur = 0;
        }
        let mut held = this.bind_mut();
        let rows = &mut held.rows;
        rows.pacer.settle(&rows.thought, &rows.everies);
        rows.thought.clear();
        rows.everies.clear();
    }

    /// The counters of NPC `id`: since, owed, every, paced (1 or 0); empty when it has no row.
    #[func]
    fn row(&self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimNpcPacing.row");
        self.rows
            .pacer
            .row(id)
            .map_or_else(PackedFloat64Array::new, |r| {
                PackedFloat64Array::from(
                    &[
                        r.since as f64,
                        r.owed,
                        r.every as f64,
                        f64::from(u8::from(r.paced)),
                    ][..],
                )
            })
    }
}

impl GSSimNpcPacing {
    fn toggle(this: &mut Gd<Self>, npc: &Gd<Object>, on: bool) {
        let id = id_of(npc);
        let brain = brains::of(npc);
        if on {
            let Some(brain) = brain else { return };
            let (since, owed, every) = brains::pace_take(&brain);
            this.bind_mut()
                .rows
                .pacer
                .set_paced(id, true, Counters { since, owed, every });
            return;
        }
        let none = Counters {
            since: 0,
            owed: 0.0,
            every: 1,
        };
        let old = this.bind_mut().rows.pacer.set_paced(id, false, none);
        if let (Some(old), Some(brain)) = (old, brain) {
            brains::pace_give(&brain, old.since, old.owed, old.every);
        }
    }
}

/// The NPC under `id` and its brain, when it is alive and has one.
fn ready(npcs: &VarDictionary, id: &Variant) -> Option<(Gd<Object>, Gd<Object>)> {
    let npc = npcs.get(id)?.try_to::<Gd<Object>>().ok()?;
    let brain = brains::of(&npc).filter(|_| body::is_alive(&npc))?;
    Some((npc, brain))
}

fn live(npcs: &VarDictionary) -> Vec<(i64, Gd<Object>)> {
    npcs.iter_shared()
        .filter_map(|(id, npc)| Some((id.try_to().ok()?, npc.try_to().ok()?)))
        .collect()
}
