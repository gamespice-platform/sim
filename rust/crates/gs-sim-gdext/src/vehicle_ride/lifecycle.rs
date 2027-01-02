//! Keep the resident vehicle present through its removal signals, then break the chassis link.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::*;
use crate::vehicle_mind::destructible;
static LIFE: Stock = Stock::new(
    "gs_vehicle_spawner.gd",
    &[
        "destroy",
        "remove",
        "_destroy_now",
        "_remove_now",
        "_evacuate",
        "_unbind",
        "is_adopted",
        "_is_queued",
        "damage",
    ],
);
fn evacuate(spawner: &mut Obj, vehicle: &mut Obj) {
    if LIFE.own(spawner) & 16 != 0 {
        spawner.call("_evacuate", vslice![*vehicle]);
        return;
    }
    let Some(mut ride) = obj(spawner, "ride") else {
        return;
    };
    let riders = vehicle
        .get("occupants")
        .to::<VarDictionary>()
        .values_array();
    for rider in riders.iter_shared() {
        exit(&mut ride, vehicle, &rider.to(), true);
    }
}
fn unbind(spawner: &mut Obj, vehicle: &mut Obj) {
    if LIFE.own(spawner) & 32 != 0 {
        spawner.call("_unbind", vslice![*vehicle]);
        return;
    }
    if let Some(mut chassis) = obj(vehicle, "chassis") {
        chassis.set("vehicle", &Variant::nil());
    }
    vehicle.set("chassis", &Variant::nil());
    vehicle.set("autopilot", &Variant::nil());
}
pub(super) fn remove_now(
    spawner: &mut Obj,
    vehicle: &mut Obj,
    id: i64,
    reason: &StringName,
) -> bool {
    let hooks = LIFE.own(spawner);
    if hooks & 8 != 0 {
        return spawner
            .call("_remove_now", vslice![*vehicle, id, *reason])
            .booleanize();
    }
    if !vehicle.get("occupants").to::<VarDictionary>().is_empty() {
        evacuate(spawner, vehicle);
    }
    spawner.get("_vehicles").to::<VarDictionary>().remove(id);
    let owner = vehicle.get("owner_id");
    if let Some(ids) = spawner.get("_by_owner").to::<VarDictionary>().get(&owner) {
        ids.call("erase", vslice![id]);
    }
    spawner.emit_signal("removed", vslice![*vehicle, *reason]);
    vehicle.set("alive", &false.to_variant());
    unbind(spawner, vehicle);
    let adopted = vehicle
        .get("meta")
        .to::<VarDictionary>()
        .get_or_nil(&StringName::from("gs_vehicle_adopted"))
        .booleanize();
    if !adopted && let Some(mut node) = obj(vehicle, "node").and_then(|n| n.try_cast::<Node>().ok())
    {
        node.queue_free();
    }
    true
}
pub(super) fn destroy_now(spawner: &mut Obj, vehicle: &mut Obj, id: i64, by: &StringName) -> bool {
    if LIFE.own(spawner) & 4 != 0 {
        return spawner
            .call("_destroy_now", vslice![*vehicle, id, *by])
            .booleanize();
    }
    vehicle.set("health", &0f64.to_variant());
    let destroy_count = (whole(spawner, "destroy_count") + 1).to_variant();
    spawner.set("destroy_count", &destroy_count);
    evacuate(spawner, vehicle);
    spawner.emit_signal("destroyed", vslice![*vehicle, *by]);
    remove(spawner, id, &StringName::from("destroyed"), false)
}
pub(super) fn remove(spawner: &mut Obj, id: i64, reason: &StringName, destroy: bool) -> bool {
    let hooks = LIFE.own(spawner);
    if !LIFE.extends(spawner) || hooks & (if destroy { 1 } else { 2 }) != 0 {
        return spawner
            .call(
                if destroy { "destroy" } else { "remove" },
                vslice![id, *reason],
            )
            .booleanize();
    }
    if !destroy && !flag(spawner, "authoritative") {
        return false;
    }
    let Some(mut vehicle) = vehicle(spawner, id) else {
        return false;
    };
    if destroy && !flag(&vehicle, "alive") {
        return false;
    }
    if !flag(spawner, "_stepping") && !vehicle.get("occupants").to::<VarDictionary>().is_empty() {
        let kind = StringName::from(if destroy { "destroy" } else { "remove" });
        let mut queue = spawner.get("_deferred").to::<Array<VarDictionary>>();
        let queued = if hooks & 128 != 0 {
            spawner.call("_is_queued", vslice![kind, id]).booleanize()
        } else {
            queue
                .iter_shared()
                .any(|v| v.at("kind") == kind.to_variant() && v.at("id").to::<i64>() == id)
        };
        if !queued {
            let mut row = vdict! {"kind" => &kind,"id" => id};
            row.set(if destroy { "by" } else { "reason" }, reason);
            queue.push(&row);
        }
        return true;
    }
    if destroy {
        destroy_now(spawner, &mut vehicle, id, reason)
    } else {
        remove_now(spawner, &mut vehicle, id, reason)
    }
}
pub(crate) fn damage(spawner: &mut Obj, id: i64, amount: f64, by: &StringName) -> f64 {
    if !LIFE.extends(spawner) || LIFE.own(spawner) & 256 != 0 {
        return spawner.call("damage", vslice![id, amount, *by]).to();
    }
    let Some(mut vehicle) = vehicle(spawner, id).filter(lives) else {
        return 0.;
    };
    if !flag(spawner, "authoritative") || !destructible(&mut vehicle) || amount <= 0. {
        return 0.;
    }
    let before = num(&vehicle, "health");
    let health = (before - amount).max(0.);
    vehicle.set("health", &health.to_variant());
    if health <= 0. {
        remove(spawner, id, by, true);
    }
    before - num(&vehicle, "health")
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimVehicleSpawnerNode {
    base: Base<Node>,
}
#[godot_api]
impl GSSimVehicleSpawnerNode {
    #[func(gd_self)]
    fn damage(
        this: Gd<Self>,
        instance_id: i64,
        amount: f64,
        #[opt(default=&StringName::default())] by: StringName,
    ) -> f64 {
        let _entered = crate::stock::entered(&this, "damage");
        damage(&mut this.upcast(), instance_id, amount, &by)
    }
    #[func(gd_self)]
    fn destroy(
        this: Gd<Self>,
        instance_id: i64,
        #[opt(default=&StringName::default())] by: StringName,
    ) -> bool {
        let _entered = crate::stock::entered(&this, "destroy");
        remove(&mut this.upcast(), instance_id, &by, true)
    }
    #[func(gd_self)]
    fn remove(
        this: Gd<Self>,
        instance_id: i64,
        #[opt(default=&StringName::from("admin"))] reason: StringName,
    ) -> bool {
        let _entered = crate::stock::entered(&this, "remove");
        remove(&mut this.upcast(), instance_id, &reason, false)
    }
    #[func(gd_self)]
    fn _run_deferred(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_run_deferred");
        deferred(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _destroy_now(this: Gd<Self>, mut vehicle: Obj, instance_id: i64, by: StringName) -> bool {
        let _entered = crate::stock::entered(&this, "_destroy_now");
        destroy_now(&mut this.upcast(), &mut vehicle, instance_id, &by)
    }
    #[func(gd_self)]
    fn _remove_now(this: Gd<Self>, mut vehicle: Obj, instance_id: i64, reason: StringName) -> bool {
        let _entered = crate::stock::entered(&this, "_remove_now");
        remove_now(&mut this.upcast(), &mut vehicle, instance_id, &reason)
    }
    #[func(gd_self)]
    fn _evacuate(this: Gd<Self>, mut vehicle: Obj) {
        let _entered = crate::stock::entered(&this, "_evacuate");
        evacuate(&mut this.upcast(), &mut vehicle);
    }
}
