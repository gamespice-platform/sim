//! `GSSimPrey`: whom gs-npc's NPCs may hunt, gathered as columns once a tick, and the loops over them.
//!
//! The native half of gs-npc's `GSNpcPrey`: a game's `{id, position, faction, loudness}` rows or a node
//! group become the arrays `GSNpcSpawner.set_candidate_rows` takes, with no object per player.

use godot::builtin::AnyArray;
use godot::classes::{Node, Node2D, Node3D, SceneTree, Script};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_senses::prey::{Hit, Reach, nearest_sq, within};

use crate::gs_npc::ticks;
use crate::names::{held, names, read, read_array, write};
use crate::stock::Stock;

names!(Keys {
    spawner = "_spawner",
    native_fed,
    object_fed,
    perception = "_perception",
    listed = "_candidates",
    rows,
    packed,
    positions,
    names,
    position,
    id,
    d,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSNpcPrey`'s `FACTION` and `LOUDNESS`: what a row is when it does not say.
const FACTION: &str = "player";
const LOUDNESS: f64 = 12.0;

static NPCS: Stock = Stock::new(
    "gs_npc_instance.gd",
    &["is_alive", "has_target", "position"],
);

#[inline]
pub(crate) fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// A name given as either string type, as a script parameter typed `StringName` takes it.
fn name_of(value: &Variant) -> Option<StringName> {
    match value.get_type() {
        VariantType::STRING_NAME => value.try_to::<StringName>().ok(),
        VariantType::STRING => value.try_to::<GString>().ok().map(|s| StringName::from(&s)),
        _ => None,
    }
}

fn number_of(value: &Variant) -> Option<f64> {
    match value.get_type() {
        VariantType::FLOAT => value.try_to::<f64>().ok(),
        VariantType::INT => value.try_to::<i64>().ok().map(|n| n as f64),
        _ => None,
    }
}

/// One candidate as read, before it joins the columns.
struct Row {
    id: StringName,
    at: Vector3,
    loudness: f64,
}

/// The candidates of this tick as columns; [method gather] and [method gather_group] fill them.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPrey {
    ids: Vec<StringName>,
    names: VarArray,
    positions: PackedVector3Array,
    loudness: PackedFloat64Array,
    faction: StringName,
    rows: Vec<Row>,
    hits: Vec<Hit>,
    distances: PackedFloat64Array,
}

#[godot_api]
impl GSSimPrey {
    /// Reads dictionaries with `id` and `position`, and `faction` and `loudness` where they differ from the
    /// ones given. False, with the columns as they were, when a row has another shape or the factions differ.
    #[func]
    fn gather(&mut self, list: AnyArray, faction: StringName, loudness: f64) -> bool {
        crate::calls::hit("GSSimPrey.gather");
        self.rows.clear();
        let mut shared: Option<StringName> = None;
        for entry in list.iter_shared() {
            let Some((row, side)) = read_row(&entry, &faction, loudness) else {
                return false;
            };
            if shared.as_ref().is_some_and(|s| *s != side) {
                return false;
            }
            shared = Some(side);
            self.rows.push(row);
        }
        self.keep(shared.unwrap_or(faction));
        true
    }

    /// Reads the 3D nodes of [param group] by name and place. False without a tree.
    #[func]
    fn gather_group(
        &mut self,
        tree: Option<Gd<SceneTree>>,
        group: StringName,
        faction: StringName,
        loudness: f64,
    ) -> bool {
        crate::calls::hit("GSSimPrey.gather_group");
        let Some(tree) = tree else {
            return false;
        };
        self.rows.clear();
        for node in tree.get_nodes_in_group(&group).iter_shared() {
            if let Ok(body) = node.try_cast::<Node3D>() {
                self.rows.push(Row {
                    id: body.get_name(),
                    at: body.get_global_position(),
                    loudness,
                });
            }
        }
        self.keep(faction);
        true
    }

    /// `GSNpcPrey.feed`: hands `of`'s spawner this tick's candidates, as columns when every row has one faction.
    #[func(gd_self)]
    pub(crate) fn feed(mut this: Gd<Self>, of: Gd<Object>, list: AnyArray, candidate: Gd<Script>) {
        crate::calls::hit("GSSimPrey.feed");
        let gathered = this
            .bind_mut()
            .gather(list.clone(), StringName::from(FACTION), LOUDNESS);
        if gathered {
            Self::hand(&this, of);
            return;
        }
        if let Some(spawner) = KEYS.with(|k| fed(of, k, &k.object_fed)) {
            ticks::feed_objects(&spawner, list, candidate);
        }
    }

    /// [method feed] from the 3D nodes of `group`: each by its name, where it is.
    #[func(gd_self)]
    pub(crate) fn feed_group(
        mut this: Gd<Self>,
        of: Gd<Object>,
        tree: Option<Gd<SceneTree>>,
        group: StringName,
    ) {
        crate::calls::hit("GSSimPrey.feed_group");
        let gathered =
            this.bind_mut()
                .gather_group(tree, group, StringName::from(FACTION), LOUDNESS);
        if gathered {
            Self::hand(&this, of);
        }
    }

    /// The ids, in order. The same array for as long as the ids stay the same, so a reader may compare by
    /// identity; not to be written to.
    #[func]
    fn names(&self) -> VarArray {
        crate::calls::hit("GSSimPrey.names");
        self.names.clone()
    }

    #[func]
    fn positions(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimPrey.positions");
        self.positions.clone()
    }

    #[func]
    fn loudness(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimPrey.loudness");
        self.loudness.clone()
    }

    /// The faction every candidate of the last gathering has.
    #[func]
    fn faction(&self) -> StringName {
        crate::calls::hit("GSSimPrey.faction");
        self.faction.clone()
    }

    /// The indices of [param positions] an attack reaches, nearest first: within [param radius] metres on the
    /// ground and [param height] up or down, and ahead by at least the cosine [param cone] when above -1.5.
    #[func]
    fn within(
        &mut self,
        positions: PackedVector3Array,
        from: Vector3,
        forward: Vector3,
        radius: f64,
        height: f64,
        cone: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimPrey.within");
        let reach = Reach {
            from: v3(from),
            forward: v3(forward),
            radius,
            height,
            cone,
        };
        let list = positions.as_slice().iter().copied().map(v3);
        within(list, &reach, &mut self.hits);
        self.distances = self.hits.iter().map(|h| f64::from(h.distance)).collect();
        self.hits.iter().map(|h| h.index).collect()
    }

    /// `GSNpcPrey.targets_within` of `prey`: whom an attack from `from` reaches, nearest first, as `{id, position, d}`:
    /// within `radius` metres on the ground and `height` up or down, and ahead by at least the cosine `cone` when that
    /// is above -1.5.
    #[func]
    fn targets_within(
        prey: Gd<Object>,
        from: Vector3,
        forward: Vector3,
        radius: f64,
        height: f64,
        cone: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimPrey.targets_within");
        let reach = Reach {
            from: v3(from),
            forward: v3(forward),
            radius,
            height,
            cone,
        };
        targets(&prey, &reach)
    }

    /// The horizontal distance of each hit of the last [method within], in its order.
    #[func]
    fn distances(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimPrey.distances");
        self.distances.clone()
    }

    /// The first slot of [param ids], from [param start] on, whose NPC in [param npcs] the reclaim sweep takes:
    /// alive, without a target, not engaged since [param engaged_by], and no place of [param near] within the root of
    /// [param limit_sq]. [param near] is the candidates' positions, or their objects with a `position`. The size of
    /// [param ids] when there is none. An NPC whose class overrides them is asked its own methods.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn first_far(
        &self,
        npcs: VarDictionary,
        ids: VarArray,
        start: i64,
        _base: Gd<Script>,
        engaged_by: f64,
        near: Variant,
        limit_sq: f64,
    ) -> i64 {
        crate::calls::hit("GSSimPrey.first_far");
        let places = places_of(&near);
        for slot in (start.max(0) as usize)..ids.len() {
            let found = npcs.get(&ids.at(slot));
            let Some(npc) = found.and_then(|v| v.try_to::<Gd<Object>>().ok()) else {
                continue;
            };
            let own = asks_itself(&npc);
            let Some(at) = reclaimable(npc, own, engaged_by) else {
                continue;
            };
            let list = places.iter().copied().map(v3);
            if nearest_sq(list, v3(at)) > limit_sq {
                return slot as i64;
            }
        }
        ids.len() as i64
    }

    /// The squared distance from each of [param points] to the nearest of [param positions]; INF without any.
    #[func]
    fn nearest_sq(
        &self,
        points: PackedVector3Array,
        positions: PackedVector3Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimPrey.nearest_sq");
        let list = positions.as_slice();
        let nearest = |&p: &Vector3| nearest_sq(list.iter().copied().map(v3), v3(p));
        points.as_slice().iter().map(nearest).collect()
    }

    /// `GSNpcPrey.as_objects`: one `script` (`GSNpcSenses.Candidate`) per row, `faction` and `loudness` where a row
    /// names none.
    #[func]
    fn rows_as(
        list: VarArray,
        mut script: Gd<Script>,
        faction: StringName,
        loudness: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimPrey.rows_as");
        let mut out = VarArray::new();
        for value in list.iter_shared() {
            let Ok(row) = value.try_to::<godot::builtin::VarDictionary>() else {
                continue;
            };
            let id = row.get("id").unwrap_or_default();
            let at = row.get("position").unwrap_or_default();
            let side = row.get("faction").unwrap_or_else(|| faction.to_variant());
            let loud = row
                .get("loudness")
                .and_then(|v| {
                    v.try_to::<f64>()
                        .ok()
                        .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
                })
                .unwrap_or(loudness);
            out.push(&script.call("new", &[id, at, side, loud.to_variant()]));
        }
        out
    }
}

/// Counts a gathering of `of` (`GSNpcPrey`) in `counter` and answers its spawner.
fn fed(mut of: Gd<Object>, k: &Keys, counter: &StringName) -> Option<Gd<Object>> {
    let n = read::<i64>(&of, counter) + 1;
    write(&mut of, counter, n);
    held(&of, &k.spawner)
}

/// Whom of `prey`'s spawner's candidates `reach` holds, nearest first, as `{id, position, d}`. A missing candidate is
/// infinitely far.
pub(crate) fn targets(prey: &Gd<Object>, reach: &Reach) -> VarArray {
    KEYS.with(|k| {
        let Some(spawner) = held::<Object>(prey, &k.spawner) else {
            return VarArray::new();
        };
        let Some(perception) = held::<Object>(&spawner, &k.perception) else {
            return VarArray::new();
        };
        let packed = if read::<bool>(&perception, &k.rows) {
            held::<Object>(&perception, &k.packed)
        } else {
            None
        };
        let (ids, places): (Vec<Variant>, Vec<Vector3>) = match packed {
            Some(packed) => (
                read_array(&packed, &k.names).iter_shared().collect(),
                read::<PackedVector3Array>(&packed, &k.positions).to_vec(),
            ),
            None => read_array(&spawner, &k.listed)
                .iter_shared()
                .map(|c| match c.try_to::<Gd<Object>>() {
                    Ok(c) => (c.get(&k.id), read::<Vector3>(&c, &k.position)),
                    Err(_) => (Variant::nil(), Vector3::splat(f32::INFINITY)),
                })
                .unzip(),
        };
        let mut hits = Vec::new();
        within(places.iter().copied().map(v3), reach, &mut hits);
        hits.iter()
            .filter_map(|hit| {
                let i = usize::try_from(hit.index).ok()?;
                let mut row = VarDictionary::new();
                row.set(&k.id, ids.get(i)?);
                row.set(&k.position, places[i]);
                row.set(&k.d, f64::from(hit.distance));
                Some(row.to_variant())
            })
            .collect()
    })
}

/// `GSNpcPrey.as_objects`, at its own faction and loudness.
pub(crate) fn objects_of(list: &AnyArray, candidate: Gd<Script>) -> VarArray {
    let plain: VarArray = list.iter_shared().collect();
    GSSimPrey::rows_as(plain, candidate, StringName::from(FACTION), LOUDNESS)
}

impl GSSimPrey {
    /// Hands the gathered columns to the spawner of `of` (`GSNpcPrey`).
    fn hand(this: &Gd<Self>, of: Gd<Object>) {
        let Some(spawner) = KEYS.with(|k| fed(of, k, &k.native_fed)) else {
            return;
        };
        let (names, positions, loudness, faction) = {
            let own = this.bind();
            (
                own.names.clone().upcast_any_array(),
                own.positions.clone(),
                own.loudness.clone(),
                own.faction.clone(),
            )
        };
        ticks::set_rows(&spawner, &names, &positions, &loudness, &faction);
    }

    /// Makes the rows read the columns; a new names array only when the ids changed.
    fn keep(&mut self, faction: StringName) {
        self.faction = faction;
        self.positions = self.rows.iter().map(|r| r.at).collect();
        self.loudness = self.rows.iter().map(|r| r.loudness).collect();
        if self.ids.iter().eq(self.rows.iter().map(|r| &r.id)) {
            return;
        }
        self.ids = self.rows.iter().map(|r| r.id.clone()).collect();
        self.names = self.ids.iter().map(|id| id.to_variant()).collect();
    }
}

/// Where the candidates are: the array as it is, or each object's `position`.
pub(crate) fn places_of(near: &Variant) -> Vec<Vector3> {
    if let Ok(packed) = near.try_to::<PackedVector3Array>() {
        return packed.as_slice().to_vec();
    }
    let Ok(list) = near.try_to::<AnyArray>() else {
        return Vec::new();
    };
    list.iter_shared()
        .filter_map(|c| c.try_to::<Gd<Object>>().ok())
        .filter_map(|c| c.get("position").try_to::<Vector3>().ok())
        .collect()
}

/// Whether `npc`'s class has a say of its own in whether it is reclaimed.
pub(crate) fn asks_itself(npc: &Gd<Object>) -> bool {
    NPCS.own(npc) != 0
}

/// Where `npc` stands, when it is alive, hunts nothing and was last engaged by `engaged_by`. `own`: it is asked itself.
pub(crate) fn reclaimable(mut npc: Gd<Object>, own: bool, engaged_by: f64) -> Option<Vector3> {
    let alive = if own {
        npc.call("is_alive", &[]).booleanize()
    } else {
        npc.get("alive").booleanize()
    };
    let node = npc.get("node").try_to::<Gd<Node>>().ok();
    if !alive || (!own && !node.as_ref().is_some_and(|n| n.is_instance_valid())) {
        return None;
    }
    let targeted = if own {
        npc.call("has_target", &[]).booleanize()
    } else {
        !npc.get("target_id").stringify().is_empty()
    };
    if targeted || npc.get("engaged_at").try_to_relaxed::<f64>().unwrap_or(0.0) > engaged_by {
        return None;
    }
    if own {
        return npc.call("position", &[]).try_to::<Vector3>().ok();
    }
    let node = node?;
    match node.clone().try_cast::<Node3D>() {
        Ok(body) => Some(body.get_global_position()),
        Err(other) => Some(other.try_cast::<Node2D>().map_or(Vector3::ZERO, |flat| {
            let p = flat.get_global_position();
            Vector3::new(p.x, 0.0, p.y)
        })),
    }
}

fn read_row(entry: &Variant, faction: &StringName, loudness: f64) -> Option<(Row, StringName)> {
    let row = entry.try_to::<VarDictionary>().ok()?;
    let at = row.get("position")?.try_to::<Vector3>().ok()?;
    let id = name_of(&row.get("id")?)?;
    let side = match row.get("faction") {
        Some(given) => name_of(&given)?,
        None => faction.clone(),
    };
    let loudness = match row.get("loudness") {
        Some(given) => number_of(&given)?,
        None => loudness,
    };
    Some((Row { id, at, loudness }, side))
}
