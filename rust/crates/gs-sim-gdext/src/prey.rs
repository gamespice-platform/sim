//! `GSSimPrey`: whom gs-npc's NPCs may hunt, gathered as columns once a tick, and the loops over them.
//!
//! The native half of gs-npc's `GSNpcPrey`: a game's `{id, position, faction, loudness}` rows or a node
//! group become the arrays `GSNpcSpawner.set_candidate_rows` takes, with no object per player.

use godot::classes::{Node3D, SceneTree};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_senses::prey::{Hit, Reach, nearest_sq, within};

#[inline]
fn v3(v: Vector3) -> Vec3 {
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
    fn gather(&mut self, list: VarArray, faction: StringName, loudness: f64) -> bool {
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

    /// The horizontal distance of each hit of the last [method within], in its order.
    #[func]
    fn distances(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimPrey.distances");
        self.distances.clone()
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
}

impl GSSimPrey {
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
