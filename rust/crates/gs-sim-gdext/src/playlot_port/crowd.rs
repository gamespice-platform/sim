//! Questions Playlot asks of every player each tick or frame, one call each.

use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;

use crate::names::{held, names, read, write};

names!(Keys {
    downed,
    state,
    multi_mode,
    multi_device,
    downed_rows = "_downed",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSDowned.State.DOWN` and `REVIVING`: on the ground and still in the round.
const ON_THE_GROUND: [i64; 2] = [1, 2];

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotCrowd {}

#[godot_api]
impl GSSimPlaylotCrowd {
    /// Writes `downed` on every player of `players` (id to player) from `effects`' downed rows, and answers the ids of
    /// those on the ground, in the table's order. `table` turns an entity id into a player id; it is asked only about
    /// somebody who is down. A null `effects` means nobody is.
    #[func]
    pub(crate) fn mark_downed(
        &self,
        players: AnyDictionary,
        effects: Option<Gd<Object>>,
        table: Option<Gd<Object>>,
    ) -> Array<StringName> {
        crate::calls::hit("GSSimPlaylotCrowd.mark_downed");
        KEYS.with(|k| {
            let down = effects
                .zip(table)
                .map(|(effects, table)| down_ids(k, &effects, table))
                .unwrap_or_default();
            let mut out = Array::new();
            for (id, player) in players.iter_shared() {
                let Some(mut player) = super::object(&player) else {
                    continue;
                };
                let id = id
                    .try_to::<StringName>()
                    .unwrap_or_else(|_| StringName::from(&id.stringify()));
                let is_down = down.contains(&id);
                if read::<bool>(&player, &k.downed) != is_down {
                    write(&mut player, &k.downed, is_down);
                }
                if is_down {
                    out.push(&id);
                }
            }
            out
        })
    }

    /// The id of the first player of `players`, in the table's order, within `reach` of `at`; null when nobody is.
    #[func]
    fn first_within(&self, players: AnyDictionary, at: Vector3, reach: f64) -> Variant {
        crate::calls::hit("GSSimPlaylotCrowd.first_within");
        for (id, player) in players.iter_shared() {
            let Some(body) = super::object(&player).and_then(|p| p.try_cast::<Node3D>().ok())
            else {
                continue;
            };
            if f64::from(body.get_global_position().distance_to(at)) <= reach {
                return id;
            }
        }
        Variant::nil()
    }

    /// The players whose multitool is out or was: a mode in hand, or a device already mounted.
    #[func]
    fn with_multitool(&self, players: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimPlaylotCrowd.with_multitool");
        KEYS.with(|k| {
            let mut out = VarArray::new();
            for (_, value) in players.iter_shared() {
                let Some(player) = super::object(&value) else {
                    continue;
                };
                if read::<i64>(&player, &k.multi_mode) >= 0
                    || held::<Object>(&player, &k.multi_device).is_some()
                {
                    out.push(&value);
                }
            }
            out
        })
    }
}

/// The player ids of `effects`' rows that are on the ground.
fn down_ids(k: &Keys, effects: &Gd<Object>, mut table: Gd<Object>) -> Vec<StringName> {
    crate::any_dict::element(&read::<Variant>(effects, &k.downed_rows))
        .iter_shared()
        .filter(|(_, row)| {
            super::object(row)
                .is_some_and(|row| ON_THE_GROUND.contains(&read::<i64>(&row, &k.state)))
        })
        .filter_map(|(entity, _)| {
            table
                .call("key_for_id", &[entity])
                .try_to::<StringName>()
                .ok()
        })
        .collect()
}
