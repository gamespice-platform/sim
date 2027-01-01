//! Damage, death and removal share one synchronous path. Listeners see an
//! intact body, and the NPC leaves the budget before removed is emitted.
use super::ticks::GSSimNpcSpawnerTick;
use crate::{
    game_frame::{num, obj},
    gs_npc_ai::{events as ai, npc},
    stock::Stock,
};
use godot::classes::Node;
use godot::prelude::*;

type Obj = Gd<Object>;
static SPAWNER: Stock = Stock::new(
    "gs_npc_spawner.gd",
    &["report_death", "remove", "get_npc", "_unbind"],
);
static PACING: Stock = Stock::new("gs_npc_pacing.gd", &["removed", "every"]);
static BODY: Stock = Stock::new("gs_npc_instance.gd", &["is_alive"]);

fn find(spawner: &mut Obj, id: i64) -> Option<Obj> {
    if SPAWNER.own(spawner) & 4 != 0 {
        return spawner.call("get_npc", vslice![id]).try_to().ok();
    }
    npc::by_id(spawner, id)
}

fn taken(spawner: &Obj, npc: &Obj, id: i64) {
    let Some(mut pacing) = obj(spawner, "_pacing") else {
        return;
    };
    if !PACING.extends(&pacing) || PACING.own(&pacing) & 1 != 0 {
        pacing.call("removed", vslice![*npc]);
    } else if let Ok(mut turns) = pacing
        .get("_turns")
        .try_to::<Gd<super::turns::GSSimNpcPacing>>()
    {
        turns.bind_mut().removed(id);
    }
}

pub(crate) fn pace_every(brain: &Obj, n: i64) {
    if !brain.get("_dir_paces").booleanize() {
        return;
    }
    let Some(npc) = obj(brain, "npc") else { return };
    let Some(spawner) = obj(brain, "director") else {
        return;
    };
    let Some(mut pacing) = obj(&spawner, "_pacing") else {
        return;
    };
    if !PACING.extends(&pacing) || PACING.own(&pacing) & 2 != 0 {
        pacing.call("every", vslice![npc, n]);
    } else if let Ok(turns) = pacing
        .get("_turns")
        .try_to::<Gd<super::turns::GSSimNpcPacing>>()
    {
        super::turns::GSSimNpcPacing::every(turns, Some(npc), n);
    }
}

pub(crate) fn remove(spawner: &mut Obj, id: i64, reason: StringName) -> bool {
    if !SPAWNER.extends(spawner) || SPAWNER.own(spawner) & 2 != 0 {
        return spawner.call("remove", vslice![id, reason]).booleanize();
    }
    remove_stock(spawner, id, reason)
}

fn remove_stock(spawner: &mut Obj, id: i64, reason: StringName) -> bool {
    if !spawner.get("authoritative").booleanize() {
        return false;
    }
    let mut npcs = spawner.get("_npcs").to::<VarDictionary>();
    let Some(mut npc) = npcs
        .get(id)
        .and_then(|v| v.try_to::<Obj>().ok())
        .filter(|n| BODY.extends(n))
    else {
        return false;
    };
    npcs.remove(id);
    taken(spawner, &npc, id);
    let mut kinds = spawner.get("_by_kind").to::<VarDictionary>();
    if let Some(def) = obj(&npc, "def") {
        let kind = def.get("id");
        if let Some(count) = kinds.get(&kind) {
            let left = count.to::<i64>() - 1;
            if left <= 0 {
                kinds.remove(&kind);
            } else {
                kinds.set(&kind, left);
            }
        }
    }
    let owners = spawner.get("_by_owner").to::<VarDictionary>();
    if let Some(list) = owners.get(&npc.get("owner_id")) {
        list.to::<godot::builtin::AnyArray>().erase(&id.to_variant());
    }
    spawner.emit_signal("removed", vslice![npc, reason]);
    npc.set("alive", &false.to_variant());
    if SPAWNER.own(spawner) & 8 != 0 {
        spawner.call("_unbind", vslice![npc]);
    } else {
        if let Some(mut brain) = obj(&npc, "brain") {
            ai::unbind(&mut brain);
        }
        npc.set("brain", &Variant::nil());
    }
    if let Some(mut node) = obj(&npc, "node").and_then(|node| node.try_cast::<Node>().ok()) {
        node.queue_free();
    }
    true
}

pub(crate) fn report(spawner: &mut Obj, id: i64, by: StringName) -> bool {
    if !SPAWNER.extends(spawner) || SPAWNER.own(spawner) & 1 != 0 {
        return spawner.call("report_death", vslice![id, by]).booleanize();
    }
    report_stock(spawner, id, by)
}

fn report_stock(spawner: &mut Obj, id: i64, by: StringName) -> bool {
    let Some(mut npc) = find(spawner, id) else {
        return false;
    };
    if !npc.get("alive").booleanize() {
        return false;
    }
    npc.set("health", &0.0.to_variant());
    let kill_count = (spawner.get("kill_count").to::<i64>() + 1).to_variant();
    spawner.set(
        "kill_count",
        &kill_count,
    );
    if let Some(mut brain) = obj(&npc, "brain") {
        ai::died(&mut brain, &by);
    }
    spawner.emit_signal("died", vslice![npc, by]);
    remove(spawner, id, StringName::from("killed"))
}

pub(crate) fn damage(spawner: &mut Obj, id: i64, amount: f64, by: StringName) -> f64 {
    if !spawner.get("authoritative").booleanize() || amount <= 0. {
        return 0.;
    }
    let Some(mut npc) = find(spawner, id) else {
        return 0.;
    };
    let alive = if BODY.own(&npc) != 0 {
        npc.call("is_alive", &[]).booleanize()
    } else {
        npc::is_alive(&npc)
    };
    if !alive {
        return 0.;
    }
    let before = num(&npc, "health");
    npc.set("health", &(before - amount).max(0.).to_variant());
    npc.set("engaged_at", &spawner.get("_now"));
    if let Some(mut brain) = obj(&npc, "brain") {
        ai::damaged(&mut brain, before - num(&npc, "health"), &by);
    }
    spawner.emit_signal("damaged", vslice![npc, before - num(&npc, "health"), by]);
    if num(&npc, "health") <= 0. {
        report(spawner, id, by);
    }
    before - num(&npc, "health")
}

#[godot_api(secondary)]
impl GSSimNpcSpawnerTick {
    #[func]
    fn remove(mut spawner: Obj, id: i64, reason: StringName) -> bool {
        remove_stock(&mut spawner, id, reason)
    }
    #[func]
    fn report_death(mut spawner: Obj, id: i64, by: StringName) -> bool {
        report_stock(&mut spawner, id, by)
    }
    #[func]
    fn damage(mut spawner: Obj, id: i64, amount: f64, by: StringName) -> f64 {
        damage(&mut spawner, id, amount, by)
    }
}
