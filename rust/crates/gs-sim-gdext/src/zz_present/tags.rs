//! The names over the bodies of one frame, gathered and written to `GSHealthTagBatch` once. A batch of another script has
//! its `add` asked for each, so an override sees every tag.

use godot::prelude::*;

const STOCK_BATCH: &str = "/gs_health_tag_batch.gd";

#[derive(Default)]
pub(super) struct TagRows {
    rows: Vec<(Variant, Vector3, f64, Variant)>,
}

impl TagRows {
    pub(super) fn push(&mut self, tag: Variant, at: Vector3, fraction: f64, player_name: Variant) {
        self.rows.push((tag, at, fraction, player_name));
    }

    /// Every row is a friend's.
    pub(super) fn write(self, batch: &Variant) {
        if self.rows.is_empty() {
            return;
        }
        let Ok(mut batch) = batch.try_to::<Gd<Object>>() else {
            return;
        };
        let stock = batch
            .get_script()
            .is_some_and(|s| s.get_path().to_string().ends_with(STOCK_BATCH));
        if !stock {
            for (tag, at, fraction, player_name) in self.rows {
                let with = [
                    tag,
                    at.to_variant(),
                    fraction.to_variant(),
                    player_name,
                    true.to_variant(),
                ];
                batch.call("add", &with);
            }
            return;
        }
        let mut tags = VarArray::new();
        let mut places = Vec::with_capacity(self.rows.len());
        let mut fractions = Vec::with_capacity(self.rows.len());
        let mut names = Vec::with_capacity(self.rows.len());
        for (tag, at, fraction, player_name) in self.rows {
            tags.push(&tag);
            places.push(at);
            fractions.push(fraction);
            names.push(player_name.try_to_relaxed::<GString>().unwrap_or_default());
        }
        let friends = vec![1u8; places.len()];
        // A typed array is shared with the batch; a packed array is a value, written back.
        batch
            .get("_tags")
            .call("append_array", &[tags.to_variant()]);
        let mut all = batch
            .get("_places")
            .try_to::<PackedVector3Array>()
            .unwrap_or_default();
        all.extend_array(&PackedVector3Array::from(places.as_slice()));
        batch.set("_places", &all.to_variant());
        let mut all = batch
            .get("_fractions")
            .try_to::<PackedFloat64Array>()
            .unwrap_or_default();
        all.extend_array(&PackedFloat64Array::from(fractions.as_slice()));
        batch.set("_fractions", &all.to_variant());
        let mut all = batch
            .get("_names")
            .try_to::<PackedStringArray>()
            .unwrap_or_default();
        all.extend_array(&PackedStringArray::from(names.as_slice()));
        batch.set("_names", &all.to_variant());
        let mut all = batch
            .get("_friends")
            .try_to::<PackedByteArray>()
            .unwrap_or_default();
        all.extend_array(&PackedByteArray::from(friends.as_slice()));
        batch.set("_friends", &all.to_variant());
    }
}
