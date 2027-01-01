//! Poll the mesh and annotation jobs, land each once, and mark the graph
//! with the current brute's dimensions before building the plan.
use super::GSSimZzHordeTick;
use super::{Obj, Stock, flag, int, obj, zz_asks};
use godot::prelude::*;

static NOTES: Stock = Stock::new(
    "zz_nav_notes.gd",
    &["_bake_landed", "_annotated", "_bake_failed"],
);
static BOT: Stock = Stock::new("gs_bot_nav_core.gd", &["is_baking"]);
static JOB: Stock = Stock::new("gs_job.gd", &["is_settled"]);
static HORDE: Stock = Stock::new("zz_horde_base.gd", &["_mark_narrow"]);
static GRAPH: Stock = Stock::new("zz_nav_graph.gd", &["mark_narrow_slice"]);

fn fail(notes: &mut Obj, result: &Obj) -> bool {
    if NOTES.own(notes) & 4 != 0 {
        return notes.call("_bake_failed", vslice![*result]).booleanize();
    }
    if let Some(error) = obj(result, "error") {
        notes.set("bake_error", &error.get("message"));
    }
    notes.set("state", &4i64.to_variant());
    false
}

pub(super) fn land_bake(notes: &mut Obj) -> bool {
    if NOTES.own(notes) & 1 != 0 {
        return notes.call("_bake_landed", &[]).booleanize();
    }
    let Some(mut bot) = obj(notes, "_bot") else {
        return false;
    };
    let baking = if BOT.extends(&bot) && BOT.own(&bot) == 0 {
        flag(&bot, "_baking")
    } else {
        bot.call("is_baking", &[]).booleanize()
    };
    if baking {
        return false;
    }
    let Some(result) = obj(notes, "_bot_result") else {
        return false;
    };
    notes.set("_bot", &Variant::nil());
    notes.set("_bot_result", &Variant::nil());
    if !flag(&result, "ok") {
        return fail(notes, &result);
    }
    notes.call("_baked", vslice![bot]).booleanize()
}

pub(super) fn settled(notes: &mut Obj, annotator: &mut Obj) -> bool {
    let done = if JOB.extends(annotator) && JOB.own(annotator) == 0 {
        matches!(int(annotator, "state"), 2 | 3)
    } else {
        annotator.call("is_settled", &[]).booleanize()
    };
    if !done {
        return false;
    }
    if NOTES.own(notes) & 2 != 0 {
        return notes.call("_annotated", &[]).booleanize();
    }
    if !obj(annotator, "result").is_some_and(|result| flag(&result, "ok")) {
        notes.set("state", &4i64.to_variant());
        return false;
    }
    let Some(mut annotations) = obj(annotator, "annotations") else {
        return false;
    };
    notes.set("annotations", &annotations.to_variant());
    let ms = zz_asks::dict(&annotations, "stats")
        .get(&"ms".to_variant())
        .map_or(0., |v| super::float(&v));
    notes.set("annotate_ms", &ms.to_variant());
    let _ = godot::classes::DirAccess::make_dir_recursive_absolute("user://nav");
    let path = format!("user://nav/{}.json", annotations.get("key").to_string());
    annotations.call("save", vslice![path]);
    notes.set("_annotator", &Variant::nil());
    notes.set("state", &3i64.to_variant());
    true
}

pub(super) fn narrow(horde: &mut Obj, budget: i64) -> bool {
    if HORDE.own(horde) != 0 {
        return horde.call("_mark_narrow", vslice![budget]).booleanize();
    }
    let Some(spawner) = obj(horde, "spawner") else {
        return true;
    };
    let Some(mut graph) = obj(&spawner, "nav").filter(|nav| GRAPH.extends(nav)) else {
        return true;
    };
    if !flag(&graph, "narrow_marked") {
        let Some(game) = obj(horde, "game") else {
            return false;
        };
        let Some(space) = game
            .clone()
            .try_cast::<godot::classes::Node3D>()
            .ok()
            .and_then(|node| node.get_world_3d())
            .and_then(|world| world.get_direct_space_state())
        else {
            return false;
        };
        let Some(mut physics) = obj(&game, "physics") else {
            return false;
        };
        let world = physics
            .call("layer_mask", vslice![StringName::from("world")])
            .to::<i64>();
        let props = physics
            .call("layer_mask", vslice![StringName::from("prop")])
            .to::<i64>();
        #[cfg(feature = "npc_ai_think")]
        let meta = obj(&spawner, "catalogue")
            .and_then(|mut catalogue| {
                crate::gs_npc::spawning::def_of(&mut catalogue, &StringName::from("brute"))
            })
            .map(|def| zz_asks::dict(&def, "meta"))
            .unwrap_or_else(crate::any_dict::no_dict);
        #[cfg(not(feature = "npc_ai_think"))]
        let meta = obj(&spawner, "catalogue")
            .and_then(|mut c| {
                c.call("get_npc", vslice![StringName::from("brute")])
                    .try_to::<Obj>()
                    .ok()
            })
            .map(|def| zz_asks::dict(&def, "meta"))
            .unwrap_or_else(crate::any_dict::no_dict);
        let field = |name: &str, fallback: f64| {
            meta.get(&name.to_variant())
                .map_or(fallback, |v| super::float(&v))
        };
        let radius = field("radius", 0.7) as f32;
        let height = field("fit_height", field("height", 2.1)) as f32;
        #[cfg(feature = "survivors")]
        let done = if GRAPH.own(&graph) == 0 {
            crate::zz_narrow::GSSimZzNarrow::new_gd().bind().slice(
                graph.clone(),
                space,
                world | props,
                1 << 12,
                radius,
                height,
                budget,
            )
        } else {
            graph
                .call(
                    "mark_narrow_slice",
                    vslice![space, world | props, radius, height, budget],
                )
                .booleanize()
        };
        #[cfg(not(feature = "survivors"))]
        let done = graph
            .call(
                "mark_narrow_slice",
                vslice![space, world | props, radius, height, budget],
            )
            .booleanize();
        if !done {
            return false;
        }
    }
    horde.set("narrow_points", &graph.get("narrow_count"));
    true
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func]
    fn mark_narrow(mut horde: Obj, budget: i64) -> bool {
        let _entered = crate::stock::entered(&horde, "_mark_narrow");
        narrow(&mut horde, budget)
    }
    #[func]
    fn notes_tick(mut notes: Obj) -> bool {
        let _entered = crate::stock::entered(&notes, "tick");
        super::advance_notes(&mut notes)
    }
    #[func]
    fn land_plan(mut notes: Obj) -> i64 {
        let _entered = crate::stock::entered(&notes, "land_plan");
        super::land_plan(&mut notes)
    }
}
