//! gs-player-char's death reaction registry: the walks over its list.

use godot::builtin::AnyArray;
use godot::classes::Script;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimDeathList;

#[godot_api]
impl GSSimDeathList {
    /// The place of the reaction with `id` in `list`, or -1.
    #[func]
    fn index_of(list: AnyArray, id: StringName) -> i64 {
        crate::calls::hit("GSSimDeathList.index_of");
        list.iter_shared()
            .position(|r| {
                r.try_to::<Gd<Object>>()
                    .is_ok_and(|r| r.get("id").to::<StringName>() == id)
            })
            .map_or(-1, |i| i as i64)
    }

    /// Gives every reaction posed `launch` weight 0.
    #[func]
    fn silence(list: AnyArray, launch: i64) {
        crate::calls::hit("GSSimDeathList.silence");
        for mut reaction in list
            .iter_shared()
            .filter_map(|r| r.try_to::<Gd<Object>>().ok())
        {
            if reaction.get("pose").to::<i64>() == launch {
                reaction.set("weight", &0.0f64.to_variant());
            }
        }
    }

    /// `id=weight` (or `id:weight`) pairs, comma separated, onto `reactions` through its `find`.
    /// A bad pair is warned about on `log` and skipped. Returns how many were set.
    #[func]
    fn apply_weights(
        mut reactions: Gd<Object>,
        text: GString,
        mut log: Gd<Script>,
        channel: GString,
    ) -> i64 {
        crate::calls::hit("GSSimDeathList.apply_weights");
        let mut warn = |message: &str, item: &Variant| {
            let mut detail = VarDictionary::new();
            detail.set("item", item);
            log.call(
                "warn",
                &[
                    channel.to_variant(),
                    message.to_variant(),
                    detail.to_variant(),
                ],
            );
        };
        let split = |of: &Variant, by: &str| {
            of.call("split", &[by.to_variant(), false.to_variant()])
                .to::<PackedStringArray>()
        };
        let mut set = 0;
        for item in split(&text.to_variant(), ",").as_slice() {
            let item = item.to_variant();
            let stripped = item.call("strip_edges", &[]);
            let mut pair = split(&stripped, "=");
            if pair.len() != 2 {
                pair = split(&stripped, ":");
            }
            let [id, value] = pair.as_slice() else {
                warn("a reaction weight is not id=number; skipped", &item);
                continue;
            };
            let id = id.to_variant().call("strip_edges", &[]).to::<GString>();
            let found = reactions.call("find", &[StringName::from(&id).to_variant()]);
            let value = value.to_variant().call("strip_edges", &[]);
            match found.try_to::<Gd<Object>>() {
                Ok(mut reaction) if value.call("is_valid_float", &[]).booleanize() => {
                    let weight = value.call("to_float", &[]).to::<f64>().clamp(0.0, 100.0);
                    reaction.set("weight", &weight.to_variant());
                    set += 1;
                }
                _ => warn("unknown reaction or bad weight; skipped", &item),
            }
        }
        set
    }
}
