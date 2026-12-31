pub(super) mod art;
pub(super) mod build;
pub(super) mod dress;
use super::{shot, view::GSSimModernView};
use crate::stock::Stock;
use godot::classes::Node3D;
use godot::prelude::*;

type Obj = Gd<Object>;
type View = Gd<Node3D>;

static VIEW: Stock = Stock::new(
    "zz_view_model.gd",
    &["_on_switched", "_on_carried_changed", "_dress"],
);
static ARSENAL: Stock = Stock::new("gs_weapon_arsenal_carry.gd", &["fitting_at"]);

fn fit(mut arsenal: Obj, slot: &Obj, id: &Variant, previous: &Obj) -> Option<Obj> {
    if !ARSENAL.extends(&arsenal) || ARSENAL.own(&arsenal) != 0 {
        let number = arsenal.get("_current");
        return arsenal.call("fitting_at", &[number]).try_to().ok();
    }
    let source = slot.get("fitting").try_to::<Obj>().ok();
    let mut script = source.as_ref().unwrap_or(previous).get_script()?;
    let mut fit = script.call("new", &[]).try_to::<Obj>().ok()?;
    fit.set("weapon_id", id);
    if let Some(source) = source {
        let fitted = source.get("_fitted").to::<VarDictionary>();
        fit.set("_fitted", &fitted.duplicate_shallow().to_variant());
    }
    Some(fit)
}

fn key(fit: &Obj) -> GString {
    #[cfg(feature = "weapon")]
    return crate::gs_weapon::fitting::key(fit);
    #[cfg(not(feature = "weapon"))]
    fit.clone().call("key", &[]).to()
}

pub(super) fn changed(mut view: View, switch: Option<(i64, i64)>) {
    let mask = VIEW.own(&view);
    if let Some((from, to)) = switch {
        if mask & 1 != 0 {
            view.call("_on_switched", &vslice![from, to]);
            return;
        }
    } else if mask & 2 != 0 {
        view.call("_on_carried_changed", &[]);
        return;
    }
    let Some((arsenal, slot, def)) = shot::current(&view) else {
        return;
    };
    let id = def.get("id");
    if switch.is_none() && id != view.get("weapon_id") {
        return;
    }
    let Ok(previous) = view.get("fitting").try_to::<Obj>() else {
        return;
    };
    let Some(fitting) = fit(arsenal, &slot, &id, &previous) else {
        return;
    };
    if switch.is_none() && previous.get("weapon_id") == id && key(&previous) == key(&fitting) {
        return;
    }
    view.set("fitting", &fitting.to_variant());
    if switch.is_some() {
        build::show(view, id.to(), true);
    } else {
        if mask & 4 != 0 {
            view.call("_dress", &[]);
        } else {
            dress::apply(view.clone(), false);
        }
        GSSimModernView::apply(view);
    }
}
