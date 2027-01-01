//! Catalogue selection, fitting validation and mutually exclusive mounts.
//! The wire layout and the visible choices share the same order.
use super::super::arsenal::GSSimArsenalTurn;
use super::{CATALOGUE, Obj, duplicate, fits, layout};
use godot::classes::Script;
use godot::prelude::*;

fn result() -> Option<Obj> {
    godot::tools::try_load::<Script>("res://addons/gs_core/core/gs_result.gd")
        .ok()?
        .call("new", &[])
        .try_to()
        .ok()
}

fn success(fit: &Obj) -> Option<Obj> {
    let mut result = result()?;
    result.set("ok", &true.to_variant());
    result.set("_value", &fit.to_variant());
    Some(result)
}

pub(crate) fn error(code: &str, message: &str, detail: &str) -> Option<Obj> {
    let mut error = godot::tools::try_load::<Script>("res://addons/gs_core/core/gs_error.gd")
        .ok()?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    error.set("code", &code.to_variant());
    error.set("message", &message.to_variant());
    error.set("detail", &detail.to_variant());
    let mut result = result()?;
    result.set("error", &error.to_variant());
    Some(result)
}

pub(crate) fn choices(cat: &mut Obj, def: &Obj) -> VarDictionary {
    if !CATALOGUE.extends(cat) || CATALOGUE.own(cat) & 8 != 0 {
        return cat.call("choices_for", vslice![*def]).to();
    }
    let mut out = VarDictionary::new();
    let layout = layout(cat, def);
    for (i, mount) in layout.mounts.iter_shared().enumerate() {
        out.set(
            &mount,
            &layout
                .choices
                .at(i)
                .to::<Array<StringName>>()
                .duplicate_shallow(),
        );
    }
    out
}

fn mounts(fitting: &Obj) -> Vec<(StringName, StringName)> {
    let mut out: Vec<_> = fitting
        .get("_fitted")
        .to::<VarDictionary>()
        .iter_shared()
        .map(|(key, value)| (key.to::<StringName>(), value.to::<StringName>()))
        .collect();
    out.sort_by_key(|(key, _)| key.to_string());
    out
}

fn check(cat: &Obj, def: &Obj, fitting: &Obj) -> Option<Obj> {
    let weapon = def.get("id").to::<StringName>();
    let target = fitting.get("weapon_id").to::<StringName>();
    if weapon != target {
        return error(
            "state",
            &format!("The fitting is for {target}, not {weapon}."),
            "",
        );
    }
    let fitted = fitting.get("_fitted").to::<VarDictionary>();
    let by_id = cat.get("_by_id").to::<VarDictionary>();
    let possible = def.get("mounts").to::<Array<StringName>>();
    for (mount, id) in mounts(fitting) {
        let Some(mut attachment) = by_id.get(&id).and_then(|v| v.try_to::<Obj>().ok()) else {
            return error(
                "invalid",
                &format!("There is no attachment {id}."),
                &id.to_string(),
            );
        };
        if attachment.get("mount").to::<StringName>() != mount || !possible.contains(&mount) {
            return error(
                "conflict",
                &format!("{id} cannot go on mount {mount} of {weapon}."),
                &id.to_string(),
            );
        }
        if !fits(&mut attachment, def) {
            return error(
                "forbidden",
                &format!("{id} does not fit {weapon}."),
                &id.to_string(),
            );
        }
        for blocked in attachment
            .get("blocks")
            .to::<Array<StringName>>()
            .iter_shared()
        {
            if fitted
                .get(&blocked)
                .is_some_and(|v| !v.stringify().is_empty())
            {
                return error(
                    "conflict",
                    &format!("{id} blocks mount {blocked}."),
                    &id.to_string(),
                );
            }
        }
    }
    success(fitting)
}

pub(crate) fn validate(cat: &mut Obj, def: &Obj, fitting: &Obj) -> Option<Obj> {
    if !CATALOGUE.extends(cat) || CATALOGUE.own(cat) & 64 != 0 {
        return cat
            .call("validate_fitting", vslice![*def, *fitting])
            .try_to()
            .ok();
    }
    check(cat, def, fitting)
}

fn choose(
    cat: &mut Obj,
    def: &Obj,
    fitting: &Obj,
    mount: &StringName,
    id: &StringName,
) -> Option<Obj> {
    let mut fitted = fitting
        .get("_fitted")
        .to::<VarDictionary>()
        .duplicate_shallow();
    let current = fitted
        .get(mount)
        .and_then(|v| v.try_to_relaxed::<StringName>().ok());
    if id.is_empty() || current.as_ref() == Some(id) {
        fitted.remove(mount);
        return success(&duplicate(fitting, &fitted)?);
    }
    let by_id = cat.get("_by_id").to::<VarDictionary>();
    if let Some(att) = by_id.get(id).and_then(|v| v.try_to::<Obj>().ok()) {
        fitted.remove(mount);
        let blocks = att.get("blocks").to::<Array<StringName>>();
        for (key, value) in fitted.duplicate_shallow().iter_shared() {
            let other = by_id.get(&value).and_then(|v| v.try_to::<Obj>().ok());
            if blocks.contains(&key.to::<StringName>())
                || other.is_some_and(|other| {
                    other
                        .get("blocks")
                        .to::<Array<StringName>>()
                        .contains(mount)
                })
            {
                fitted.remove(&key);
            }
        }
    }
    fitted.set(mount, id);
    let out = duplicate(fitting, &fitted)?;
    validate(cat, def, &out)
}

pub(crate) fn toggle(
    cat: &mut Obj,
    def: &Obj,
    fitting: &Obj,
    mount: &StringName,
    id: &StringName,
) -> Option<Obj> {
    if !CATALOGUE.extends(cat) || CATALOGUE.own(cat) & 1024 != 0 {
        return cat
            .call("toggle", vslice![*def, *fitting, *mount, *id])
            .try_to()
            .ok();
    }
    choose(cat, def, fitting, mount, id)
}

#[godot_api(secondary)]
impl GSSimArsenalTurn {
    #[func]
    fn attachment_choices(mut cat: Obj, def: Obj) -> VarDictionary {
        let _entered = crate::stock::entered(&cat, "choices_for");
        choices(&mut cat, &def)
    }
    #[func]
    fn validate_fitting(cat: Obj, def: Obj, fitting: Obj) -> Option<Obj> {
        check(&cat, &def, &fitting)
    }
    #[func]
    fn toggle_fitting(
        mut cat: Obj,
        def: Obj,
        fitting: Obj,
        mount: StringName,
        id: StringName,
    ) -> Option<Obj> {
        choose(&mut cat, &def, &fitting, &mount, &id)
    }
}
