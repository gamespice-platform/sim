//! `GSSimCrowdGrid`: gs-npc-ai's `GSNpcAiCrowdGrid` with the same methods and the same
//! answers to the bit (`gs_sim_crowd::Grid`), plus `fill` to add a whole tick's crowd in one call.

use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_crowd::Grid;
use gs_sim_math::Vec3;

use crate::gs_npc_ai::npc;
use crate::names::{names, read};

names!(NpcKeys { instance_id });

thread_local! {
    static NPC: NpcKeys = NpcKeys::default();
}

#[inline]
fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[inline]
fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

static INSTANCE: crate::stock::Stock =
    crate::stock::Stock::new("gs_npc_instance.gd", &["position"]);

crate::names::names!(Near {
    alive,
    node,
    position
});

thread_local! {
    static NEAR: Near = Near::default();
}

/// One tick's crowd; [method setup] sets the cell side (2 m until then).
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCrowdGrid {
    pub(crate) grid: Grid,
    scratch: Vec<i32>,
}

impl GSSimCrowdGrid {
    /// Everyone standing at `at`, in place of who was here before.
    pub(crate) fn refill(&mut self, crowd: &[(i64, Vector3)]) {
        self.grid.clear();
        for &(id, at) in crowd {
            self.grid.add(id, v3(at));
        }
    }
}

#[godot_api]
impl GSSimCrowdGrid {
    /// Empties the grid with [param cell]-metre cells (at least 0.1).
    #[func]
    pub(crate) fn setup(&mut self, cell: f64) {
        crate::calls::hit("GSSimCrowdGrid.setup");
        self.grid = Grid::new(cell);
    }

    /// The cell side in metres.
    #[func]
    fn cell(&self) -> f64 {
        crate::calls::hit("GSSimCrowdGrid.cell");
        self.grid.cell()
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimCrowdGrid.clear");
        self.grid.clear();
    }

    /// Adds [param id] standing at [param at]; its index for the tick.
    #[func]
    fn add(&mut self, id: i64, at: Vector3) -> i32 {
        crate::calls::hit("GSSimCrowdGrid.add");
        self.grid.add(id, v3(at))
    }

    /// Adds every id at its position, in order, as that many [method add] calls.
    #[func]
    fn fill(&mut self, ids: PackedInt64Array, at: PackedVector3Array) {
        crate::calls::hit("GSSimCrowdGrid.fill");
        for (id, p) in ids.as_slice().iter().zip(at.as_slice()) {
            self.grid.add(*id, v3(*p));
        }
    }

    /// The whole crowd of a tick: empties the grid, then adds every living `GSNpcInstance` of [param npcs] under its
    /// `instance_id` where its body stands.
    #[func]
    fn fill_npcs(&mut self, npcs: AnyArray) {
        crate::calls::hit("GSSimCrowdGrid.fill_npcs");
        self.grid.clear();
        NPC.with(|k| {
            for npc in npcs.iter_shared() {
                let Ok(npc) = npc.try_to::<Gd<Object>>() else {
                    continue;
                };
                if npc::is_alive(&npc) {
                    let id = read::<i64>(&npc, &k.instance_id);
                    self.grid.add(id, v3(npc::position(&npc)));
                }
            }
        });
    }

    /// [method fill] from each node's global position; a node below [param kill_y] or not at a finite place is
    /// left out, and the rows left out are the answer, in order.
    #[func]
    fn fill_nodes(
        &mut self,
        ids: PackedInt64Array,
        nodes: Array<Gd<Node3D>>,
        kill_y: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimCrowdGrid.fill_nodes");
        let mut out = Vec::new();
        for (row, (id, node)) in ids.as_slice().iter().zip(nodes.iter_shared()).enumerate() {
            let p = node.get_global_position();
            if f64::from(p.y) < kill_y || !p.is_finite() {
                out.push(row as i32);
            } else {
                self.grid.add(*id, v3(p));
            }
        }
        PackedInt32Array::from(out.as_slice())
    }

    #[func]
    fn size(&self) -> i32 {
        crate::calls::hit("GSSimCrowdGrid.size");
        self.grid.size() as i32
    }

    #[func]
    fn has(&self, id: i64) -> bool {
        crate::calls::hit("GSSimCrowdGrid.has");
        self.grid.index_of(id) >= 0
    }

    #[func]
    pub(crate) fn index_of(&self, id: i64) -> i32 {
        crate::calls::hit("GSSimCrowdGrid.index_of");
        self.grid.index_of(id)
    }

    #[func]
    pub(crate) fn forget(&mut self, index: i32) {
        crate::calls::hit("GSSimCrowdGrid.forget");
        self.grid.forget(index);
    }

    #[func]
    fn position_of(&self, index: i32) -> Vector3 {
        crate::calls::hit("GSSimCrowdGrid.position_of");
        gv(self.grid.position_of(index))
    }

    #[func]
    fn id_of(&self, index: i32) -> i64 {
        crate::calls::hit("GSSimCrowdGrid.id_of");
        self.grid.id_of(index)
    }

    /// Indices within [param radius] of [param point]; a new array, [param _out] is not written
    /// (the script's is, so callers use the return).
    #[func]
    fn near(&mut self, point: Vector3, radius: f64, _out: PackedInt32Array) -> PackedInt32Array {
        crate::calls::hit("GSSimCrowdGrid.near");
        self.grid.near(v3(point), radius, &mut self.scratch);
        PackedInt32Array::from(self.scratch.as_slice())
    }

    #[func]
    fn separation(
        &self,
        self_index: i32,
        from: Vector3,
        radius: f64,
        query: f64,
        tie_break: Vector3,
    ) -> Vector3 {
        crate::calls::hit("GSSimCrowdGrid.separation");
        gv(self
            .grid
            .separation(self_index, v3(from), radius, query, v3(tie_break)))
    }

    /// [method separation] for [param id]'s entry, zero when it is not in the grid: one call for two.
    #[func]
    pub(crate) fn separation_of(
        &self,
        id: i64,
        from: Vector3,
        radius: f64,
        query: f64,
        tie_break: Vector3,
    ) -> Vector3 {
        crate::calls::hit("GSSimCrowdGrid.separation_of");
        gv(self.grid.separation(
            self.grid.index_of(id),
            v3(from),
            radius,
            query,
            v3(tie_break),
        ))
    }

    /// A zombie's heading before avoidance (gs-npc-ai's `_spaced_direction` over this grid): the seek
    /// from [param here] to [param goal] plus 0.6 of [param id]'s spacing push, the tie-break
    /// [param forward] turned a quarter turn, flat and unit or zero. INF when [param id] is not in
    /// the grid, for the script's own pass.
    #[func]
    pub(crate) fn spaced_direction(
        &self,
        id: i64,
        here: Vector3,
        goal: Vector3,
        spacing: f64,
        forward: Vector3,
    ) -> Vector3 {
        crate::calls::hit("GSSimCrowdGrid.spaced_direction");
        self.grid
            .spaced_direction(
                self.grid.index_of(id),
                v3(here),
                v3(goal),
                spacing,
                v3(forward),
            )
            .map_or(Vector3::INF, gv)
    }

    /// For each of [param points], how many of [param at] lie within [param radius] in 3D (gs-npc's
    /// `GSNpcSpawner.count_near_each` to the bit). Stateless: the grid is not read.
    #[func]
    fn count_within(
        &mut self,
        points: PackedVector3Array,
        at: PackedVector3Array,
        radius: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimCrowdGrid.count_within");
        let p: Vec<Vec3> = points.as_slice().iter().map(|q| v3(*q)).collect();
        let a: Vec<Vec3> = at.as_slice().iter().map(|q| v3(*q)).collect();
        gs_sim_crowd::count_within(&p, &a, radius, &mut self.scratch);
        PackedInt32Array::from(self.scratch.as_slice())
    }

    #[func]
    fn describe(&self) -> VarDictionary {
        crate::calls::hit("GSSimCrowdGrid.describe");
        let mut d = VarDictionary::new();
        d.set("entries", self.grid.size() as i64);
        d.set("cells", self.grid.cells() as i64);
        d.set("cell", self.grid.cell());
        d
    }

    /// `GSNpcProximity.count_near_each`: per point, the living NPCs of `spawner` within `radius`.
    #[func]
    fn count_near(
        &mut self,
        spawner: Gd<Object>,
        points: PackedVector3Array,
        radius: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimCrowdGrid.count_near");
        near(&spawner, &points, radius, &mut self.scratch);
        PackedInt32Array::from(self.scratch.as_slice())
    }
}

/// Per point, the living NPCs of `spawner` within `radius`, into `counts`.
pub(crate) fn near(
    spawner: &Gd<Object>,
    points: &PackedVector3Array,
    radius: f64,
    counts: &mut Vec<i32>,
) {
    let mut at = Vec::new();
    let npcs = spawner
        .get("_npcs")
        .call("values", &[])
        .try_to::<godot::builtin::VarArray>()
        .unwrap_or_default();
    NEAR.with(|k| {
        for value in npcs.iter_shared() {
            let Ok(Some(mut npc)) = value.try_to::<Option<Gd<Object>>>() else {
                continue;
            };
            if !read::<bool>(&npc, &k.alive) {
                continue;
            }
            let Some(node) = crate::names::held::<Object>(&npc, &k.node) else {
                continue;
            };
            let here = if INSTANCE.own(&npc) != 0 {
                npc.call(&k.position, &[]).try_to().unwrap_or_default()
            } else {
                npc::stands(&node).0
            };
            at.push(v3(here));
        }
    });
    let p: Vec<Vec3> = points.as_slice().iter().map(|q| v3(*q)).collect();
    gs_sim_crowd::count_within(&p, &at, radius, counts);
}
