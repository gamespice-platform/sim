//! `GSSimScoreRank`: gs-match's `GSScoreboard.ranked()`. Stateless.

use godot::builtin::AnyArray;
use godot::prelude::*;

use crate::names::{names, read};

names!(Keys {
    score,
    kills,
    deaths,
    key
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The display order of scoreboard records.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimScoreRank {}

#[godot_api]
impl GSSimScoreRank {
    /// The records best first: score, kills (high first), deaths (low first), key (code points).
    #[func]
    pub(crate) fn ranked(&self, records: AnyArray) -> Array<Gd<Object>> {
        crate::calls::hit("GSSimScoreRank.ranked");
        let records: Vec<Gd<Object>> = records
            .iter_shared()
            .filter_map(|record| record.try_to().ok())
            .collect();
        let keys: Vec<String> = KEYS.with(|names| {
            records
                .iter()
                .map(|record| read::<GString>(record, &names.key).to_string())
                .collect()
        });
        let rows: Vec<gs_sim_rank::Row> = KEYS.with(|names| {
            records
                .iter()
                .zip(&keys)
                .map(|(record, key)| gs_sim_rank::Row {
                    score: read(record, &names.score),
                    kills: read(record, &names.kills),
                    deaths: read(record, &names.deaths),
                    key,
                })
                .collect()
        });
        gs_sim_rank::order(&rows)
            .iter()
            .map(|&row| records[row as usize].clone())
            .collect()
    }

    /// Indices into the four parallel arrays, best first: score, kills (high first), deaths (low first), key (code points).
    #[func]
    fn order(
        &self,
        scores: PackedInt64Array,
        kills: PackedInt64Array,
        deaths: PackedInt64Array,
        keys: PackedStringArray,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimScoreRank.order");
        let n = scores.len();
        if kills.len() != n || deaths.len() != n || keys.len() != n {
            godot_error!("GSSimScoreRank.order: the four arrays differ in length");
            return PackedInt32Array::new();
        }
        let names: Vec<String> = keys.as_slice().iter().map(|k| k.to_string()).collect();
        let (s, k, d) = (scores.as_slice(), kills.as_slice(), deaths.as_slice());
        let rows: Vec<gs_sim_rank::Row> = (0..n)
            .map(|i| gs_sim_rank::Row {
                score: s[i],
                kills: k[i],
                deaths: d[i],
                key: &names[i],
            })
            .collect();
        PackedInt32Array::from(gs_sim_rank::order(&rows).as_slice())
    }
}
