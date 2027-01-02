//! Hazard mirrors rebuild collision and effect rows together after a placement changes.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{Obj, client::GSSimHungryClientNode, obj, whole};
use crate::stock::Stock;
use godot::prelude::*;
static HAZARDS: Stock = Stock::new(
    "hungry_hazards.gd",
    &["adopt", "drop", "_on_placements_changed"],
);
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimHungryHazards {
    base: Base<Node>,
}
fn rows(owner: &Obj) -> VarDictionary {
    owner.get("_placements").to()
}
fn metadata(placement: &VarDictionary) -> (String, f64) {
    let Some(def) = placement
        .get("def")
        .and_then(|value| value.try_to::<Obj>().ok())
    else {
        return ("block".into(), 0.);
    };
    let meta = def.get("meta").to::<VarDictionary>();
    let effect = meta
        .get("effect")
        .map_or_else(|| String::from("block"), |v| v.stringify().to_string());
    let radius = meta
        .get("radius")
        .map_or(0., |v| crate::game_frame::float(&v));
    (effect, radius)
}
fn changed(owner: &mut Obj) {
    if HAZARDS.own(owner) & 4 != 0 {
        owner.call("_on_placements_changed", &[]);
        return;
    }
    let mut obstacles = PackedVector3Array::new();
    let mut places = PackedVector3Array::new();
    let mut effects = PackedInt64Array::new();
    for (_, value) in rows(owner).iter_shared() {
        let row = value.to::<VarDictionary>();
        let at = row.at("at").to::<Vector2>();
        let (effect, radius) = metadata(&row);
        let circle = Vector3::new(at.x, at.y, radius as f32);
        places.push(circle);
        let index = match effect.as_str() {
            "block" => 0,
            "burst" => 1,
            _ => -1,
        };
        effects.push(index);
        if index == 0 {
            obstacles.push(circle);
        }
    }
    owner.set("_obstacles", &obstacles.to_variant());
    owner.set("_places", &places.to_variant());
    owner.set("_effects", &effects.to_variant());
}
fn adopt(owner: &mut Obj, id: i64, kind: StringName, at: Vector2) {
    if HAZARDS.own(owner) & 1 != 0 {
        owner.call("adopt", vslice![id, kind, at]);
        return;
    }
    let Some(mut catalogue) = obj(owner, "_hazard_catalogue") else {
        return;
    };
    let Ok(def) = catalogue.call("get_prop", vslice![kind]).try_to::<Obj>() else {
        godot_warn!("Unknown server hazard {} at placement {}", kind, id);
        return;
    };
    rows(owner).set(id, &vdict! {"def"=>&def.clone(),"at"=>at,"owner"=>0i64});
    changed(owner);
    owner.emit_signal("placed", vslice![id, def, at]);
}
fn clear(owner: &mut Obj, id: i64) {
    if HAZARDS.own(owner) & 2 != 0 {
        owner.call("drop", vslice![id]);
        return;
    }
    if rows(owner).remove(id).is_none() {
        return;
    }
    changed(owner);
    owner.emit_signal("cleared", vslice![id]);
}
#[godot_api]
impl GSSimHungryHazards {
    #[func(gd_self)]
    fn _on_removed(this: Gd<Self>, instance: Obj, _reason: StringName) {
        let mut owner = this.upcast::<Object>();
        let instance_id = whole(&instance, "instance_id");
        let id = super::lookup(&owner, "_place_of_instance", instance_id);
        if id == 0 {
            return;
        }
        owner
            .get("_place_of_instance")
            .to::<VarDictionary>()
            .remove(instance_id);
        owner
            .get("_instance_of_place")
            .to::<VarDictionary>()
            .remove(id);
        rows(&owner).remove(id);
        changed(&mut owner);
        owner.emit_signal("cleared", vslice![id]);
    }
    #[func(gd_self)]
    fn resolve(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "resolve");
        let owner = this.upcast();
        if let Some(world) = obj(&owner, "world") {
            super::module::hazards(owner, &world);
        }
    }
    #[func(gd_self)]
    fn _on_placements_changed(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_on_placements_changed");
        changed(&mut this.upcast())
    }
    #[func(gd_self)]
    fn adopt(this: Gd<Self>, place_id: i64, hazard_id: StringName, at: Vector2) {
        let _entered = crate::stock::entered(&this, "adopt");
        adopt(&mut this.upcast(), place_id, hazard_id, at)
    }
    #[func(gd_self)]
    fn drop(this: Gd<Self>, place_id: i64) {
        let _entered = crate::stock::entered(&this, "drop");
        clear(&mut this.upcast(), place_id)
    }
    #[func(gd_self)]
    fn forget_all(this: Gd<Self>) {
        let mut owner = this.upcast();
        rows(&owner).clear();
        changed(&mut owner);
    }
    #[func(gd_self)]
    fn placements(this: Gd<Self>) -> VarDictionary {
        rows(&this.upcast()).duplicate_shallow()
    }
    #[func(gd_self)]
    fn count(this: Gd<Self>) -> i64 {
        rows(&this.upcast()).len() as i64
    }
    #[func(gd_self)]
    fn has(this: Gd<Self>, place_id: i64) -> bool {
        rows(&this.upcast()).contains_key(place_id)
    }
    #[func(gd_self)]
    fn obstacles(this: Gd<Self>) -> PackedVector3Array {
        this.upcast::<Object>().get("_obstacles").to()
    }
    #[func(gd_self)]
    fn lures(this: Gd<Self>) -> PackedVector2Array {
        let mut out = PackedVector2Array::new();
        for (_, v) in rows(&this.upcast()).iter_shared() {
            let row = v.to::<VarDictionary>();
            if metadata(&row).0 == "lure" {
                out.push(row.at("at").to::<Vector2>());
            }
        }
        out
    }
}
#[godot_api(secondary)]
impl GSSimHungryClientNode {
    #[func(gd_self)]
    fn _on_hazard(this: Gd<Self>, state: VarDictionary) {
        let Some(mut hazards) = obj(&this.upcast(), "hazards") else {
            return;
        };
        let id = state.at("place_id").to();
        if state.at("present").booleanize() {
            let kind = super::hunters::name(&hazards, state.at("kind_index").to());
            adopt(&mut hazards, id, kind, state.at("position").to());
        } else {
            clear(&mut hazards, id);
        }
    }
}
