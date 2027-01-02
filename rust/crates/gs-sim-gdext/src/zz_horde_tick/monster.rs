//! The stock host for mounted monster packs. Its target list uses the same survivor facts as the horde.
use super::{Obj, dict, obj};
use crate::{zz_asks, zz_survivor};
use godot::prelude::*;

fn alive(horde: &Obj, id: &Variant) -> bool {
    dict(horde, "_survivors")
        .get(id)
        .and_then(|v| v.try_to::<AnyDictionary>().ok())
        .and_then(|r| r.get("alive"))
        .is_some_and(|v| v.booleanize())
}

pub(super) fn tick(host: &mut Obj) {
    let Some(game) = obj(host, "horde").and_then(|h| obj(&h, "game")) else {
        return;
    };
    let mut slowed = host.get("_slowed").to::<VarDictionary>();
    let now = zz_asks::now(&game);
    for id in slowed.keys_array().iter_shared() {
        let until = slowed
            .get(&id)
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or_default();
        let player = zz_asks::player(&game, &id);
        let Some(player) = player.filter(|p| now < until && zz_survivor::is_alive(p)) else {
            slowed.remove(&id);
            continue;
        };
        if zz_survivor::is_up(&player) {
            crate::zz::hazards::hits::modify(&player, StringName::from("zz_tagged"));
        }
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimZzMonsterHost {}

#[godot_api]
impl GSSimZzMonsterHost {
    #[func(gd_self)]
    fn zhm_targets(this: Gd<Self>) -> VarArray {
        let mut out = VarArray::new();
        let Some(horde) = obj(&this.upcast(), "horde") else {
            return out;
        };
        for (id, info) in dict(&horde, "_survivors").iter_shared() {
            let Ok(info) = info.try_to::<AnyDictionary>() else {
                continue;
            };
            if !info.get("alive").is_some_and(|v| v.booleanize()) {
                continue;
            }
            let Some(at) = info
                .get("position")
                .and_then(|v| v.try_to::<Vector3>().ok())
            else {
                continue;
            };
            if at != Vector3::INF {
                out.push(&vdict! {"id" => &id,"position" => at}.to_variant())
            }
        }
        out
    }

    #[func(gd_self)]
    fn zhm_hit(
        this: Gd<Self>,
        npc: Option<Obj>,
        victim: StringName,
        amount: f64,
        kind: StringName,
        info: AnyDictionary,
    ) {
        let (Some(mut horde), Some(npc)) = (obj(&this.upcast(), "horde"), npc) else {
            return;
        };
        let id = victim.to_variant();
        if amount <= 0.0 || !alive(&horde, &id) {
            return;
        }
        let Some(mut game) = obj(&horde, "game") else {
            return;
        };
        let entity = zz_asks::npc_id(&game, &mut horde, &npc);
        if matches!(
            kind.to_string().as_str(),
            "tail" | "slam" | "charge" | "pounce" | "maul"
        ) && let Some(source) = info.get("source")
        {
            crate::zz::hazards::hits::knock(&mut game, &id, source.to(), amount, entity);
        } else if npc.get("alive").booleanize() {
            crate::zz::hazards::hits::strike(&mut game, Some(npc), entity, &id, amount, false);
        }
    }

    #[func(gd_self)]
    fn zhm_status(
        this: Gd<Self>,
        victim: StringName,
        status: StringName,
        seconds: f64,
        _info: AnyDictionary,
    ) {
        if status != "stun" && status != "slow" {
            return;
        }
        let host = this.upcast::<Object>();
        let Some(horde) = obj(&host, "horde") else {
            return;
        };
        if !alive(&horde, &victim.to_variant()) {
            return;
        }
        let Some(game) = obj(&horde, "game") else {
            return;
        };
        let mut slowed = host.get("_slowed").to::<VarDictionary>();
        let old = slowed
            .get(&victim)
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or_default();
        slowed.set(&victim, old.max(zz_asks::now(&game) + seconds));
    }

    #[func(gd_self)]
    fn tick(this: Gd<Self>) {
        tick(&mut this.upcast())
    }
}
