//! What `GSEffectManager` and `GSEffectState` forward here when a hit, a pickup or a round changes what is on somebody.
use super::{GSSimEffects, aggregate, apply};
use crate::game_frame::obj;
use godot::builtin::{AnyArray, VarArray};
use godot::prelude::*;

#[godot_api(secondary)]
impl GSSimEffects {
    #[constant]
    const MIRROR: i64 = apply::MIRROR;
    #[constant]
    const UNKNOWN: i64 = apply::UNKNOWN;
    #[constant]
    const IMMUNE: i64 = apply::IMMUNE;
    #[constant]
    const IGNORED: i64 = apply::IGNORED;
    #[constant]
    const FULL: i64 = apply::FULL;

    /// Puts `id` on `entity`: the instance it is now, or the refusal as one of this class's constants.
    #[func]
    fn apply_effect(mut manager: Gd<Object>, id: StringName, entity: i64, source: i64) -> Variant {
        crate::calls::hit("GSSimEffects.apply_effect");
        match apply::give(&mut manager, &id, entity, source) {
            Ok(inst) => inst.to_variant(),
            Err(why) => why.to_variant(),
        }
    }

    /// Takes `id` off, from `source` only when it is not negative: how many went, -1 for an entity never affected.
    #[func]
    fn remove_effect(mut manager: Gd<Object>, id: StringName, entity: i64, source: i64) -> i64 {
        aggregate::take(&mut manager, &id, entity, source)
    }

    /// Takes off everything with `tag`: how many went.
    #[func]
    fn remove_tagged(
        mut manager: Gd<Object>,
        state: Gd<Object>,
        tag: GString,
        reason: StringName,
    ) -> i64 {
        apply::cleanse(&mut manager, &state, &tag, &reason)
    }

    /// Takes off everything `flag` (`clear_on_death`, `clear_on_round`) says goes, and works the scales out again.
    #[func]
    fn clear_marked(
        mut manager: Gd<Object>,
        state: Gd<Object>,
        flag: GString,
        reason: StringName,
    ) {
        apply::clear_marked(&mut manager, &state, &flag.to_string(), &reason);
    }

    /// The scales and flags of `state` from its instances.
    #[func]
    fn recompute_state(mut state: Gd<Object>) {
        aggregate::stock(&mut state);
    }

    /// [method recompute_state], then the manager's `scales_changed`.
    #[func]
    fn recompute(mut manager: Gd<Object>, mut state: Gd<Object>) {
        aggregate::committed(&mut manager, &mut state);
    }

    /// Lowers the manager's `_next_due` to the first tick anything on `state` expires or pulses.
    #[func]
    fn note_state(mut manager: Gd<Object>, state: Gd<Object>) {
        for inst in state.get("instances").to::<AnyArray>().iter_shared() {
            if let Ok(inst) = inst.try_to::<Gd<Object>>() {
                apply::note_due(&mut manager, &inst);
            }
        }
    }

    /// The wire row of every instance on `state`.
    #[func]
    fn state_rows(state: Gd<Object>) -> VarArray {
        let mut out = VarArray::new();
        for inst in state.get("instances").to::<AnyArray>().iter_shared() {
            let Ok(inst) = inst.try_to::<Gd<Object>>() else {
                continue;
            };
            let id = obj(&inst, "def").map_or_else(GString::new, |_| {
                GString::from(&aggregate::id(&inst).to::<StringName>())
            });
            let row = vdict! {
                "i" => &id, "s" => &inst.get("source"), "e" => &inst.get("expires_at"), "n" => &inst.get("stacks"),
                "a" => &inst.get("applied_at"),
            };
            out.push(&row.to_variant());
        }
        out
    }
}
