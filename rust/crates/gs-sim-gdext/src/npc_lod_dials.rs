//! `GSSimNpcLodDials`: `GSGameNpcLod`'s cvars written onto the NPC scheduler's config after one changed.

use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcLodDials {
    watched: bool,
}

fn object(v: Variant) -> Option<Gd<Object>> {
    v.try_to::<Option<Gd<Object>>>()
        .ok()
        .flatten()
        .filter(Gd::is_instance_valid)
}

#[godot_api]
impl GSSimNpcLodDials {
    /// Writes [param cvars]' values (typed by [param types]) onto the scheduler of [param lod], building it through
    /// `lod._build_scheduler()` the first time `npc_lod` is on; connects the cvars' `changed` once.
    #[func]
    fn apply(this: Gd<Self>, mut lod: Gd<Object>, cvars: VarDictionary, types: VarDictionary) {
        crate::calls::hit("GSSimNpcLodDials.apply");
        let Some(mut console) = object(lod.get("console")) else {
            return;
        };
        let mut solver = this.clone();
        let watched = solver.bind().watched;
        if !watched {
            solver.bind_mut().watched = true;
            let changed = Callable::from_object_method(&lod, "_on_cvar_changed");
            for name in cvars.keys_array().iter_shared() {
                if let Some(mut cv) = object(console.call("find_cvar", &[name])) {
                    cv.connect("changed", &changed);
                }
            }
        }
        lod.set("_dirty", &false.to_variant());
        let mut number = |method: &str, name: &Variant, default: Variant| {
            console.call(method, &[name.clone(), default])
        };
        if let Some(mut limits) = object(lod.get("spawner")).and_then(|s| object(s.get("limits"))) {
            let quiet = number("get_int", &"npc_sense_quiet".to_variant(), 1.to_variant());
            limits.set("sense_quiet_mult", &quiet);
        }
        let on = number("get_int", &"npc_lod".to_variant(), 0.to_variant()).booleanize();
        lod.set("_lod_on", &on.to_variant());
        if object(lod.get("scheduler")).is_none()
            && (!on || !lod.call("_build_scheduler", &[]).booleanize())
        {
            return;
        }
        let Some(mut config) = object(lod.get("scheduler")).and_then(|s| object(s.get("config")))
        else {
            return;
        };
        let mut applied = lod
            .get("_applied")
            .try_to::<VarDictionary>()
            .unwrap_or_default();
        for (name, spec) in cvars.iter_shared() {
            let field = spec
                .try_to::<VarArray>()
                .ok()
                .and_then(|s| s.get(3))
                .map(|f| f.to_string())
                .unwrap_or_default();
            if field.is_empty() {
                continue;
            }
            let raw = number("get_float", &name, 0.0.to_variant())
                .try_to::<f64>()
                .unwrap_or(0.0);
            let value = match types.get(&name).map(|t| t.to_string()).as_deref() {
                Some("bool") => (raw != 0.0).to_variant(),
                #[allow(clippy::cast_possible_truncation)] // a tick count
                Some("int") => (raw as i64).to_variant(),
                _ => raw.to_variant(),
            };
            if applied.get(&name).as_ref() != Some(&value) {
                applied.set(&name, &value);
                config.set(field.as_str(), &value);
            }
        }
    }

    /// Drops the scheduler [param lod] built.
    #[func]
    fn release(&mut self, mut lod: Gd<Object>) {
        crate::calls::hit("GSSimNpcLodDials.release");
        if let Some(scheduler) = object(lod.get("scheduler")) {
            if let Ok(mut node) = scheduler.try_cast::<Node>() {
                node.queue_free();
            }
        }
        lod.set("scheduler", &Variant::nil());
        if let Ok(mut applied) = lod.get("_applied").try_to::<VarDictionary>() {
            applied.clear();
        }
        lod.set("_dirty", &true.to_variant());
    }
}
