//! Public monster, piece and projectile accessors use the same data as the native world turn.
use super::{Obj, actions, dress, num, obj, pieces, whole};
use crate::hunger::body::GSSimHungerBody;
use godot::{builtin::AnyArray, prelude::*};
thread_local! {
    static BODY:Gd<GSSimHungerBody>=GSSimHungerBody::new_gd();
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimHungryMonster {}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimHungryPiece {}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimHungryProjectile {}
fn members(monster: &Obj) -> AnyArray {
    monster.get("pieces").to()
}
fn effects(monster: &Obj) -> VarDictionary {
    monster.get("effects").to()
}
fn active(monster: &Obj, flag: i64, tick: i64) -> bool {
    effects(monster)
        .get(flag)
        .is_some_and(|v| v.to::<i64>() > tick)
}
pub(super) fn carry(monster: &Obj, item: &StringName) -> bool {
    let mut carried = monster.get("carried").to::<Array<StringName>>();
    if carried.len() >= 3 {
        return false;
    }
    carried.push(item);
    true
}

pub(super) fn spend(monster: &Obj) -> StringName {
    let mut carried = monster.get("carried").to::<Array<StringName>>();
    let Some(item) = carried.get(0) else {
        return StringName::default();
    };
    carried.remove(0);
    item
}

pub(super) fn starter(monster: &Obj) -> StringName {
    obj(monster, "loadout")
        .and_then(|doc| {
            doc.get("entries")
                .to::<VarDictionary>()
                .get(&StringName::from("starter"))
        })
        .map(|v| StringName::from(&v.stringify()))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| StringName::from("pepper"))
}
pub(super) fn add(monster: &mut Obj, piece: &Obj) {
    monster.get("pieces").call("append", vslice![*piece]);
    monster.set("alive", &true.to_variant());
    let best = num(monster, "best_mass").max(pieces::mass(monster));
    monster.set("best_mass", &best.to_variant());
}
pub(super) fn remove(monster: &mut Obj, id: i64) -> bool {
    let index = members(monster).iter_shared().position(|v| {
        v.try_to::<Obj>()
            .is_ok_and(|piece| whole(&piece, "id") == id)
    });
    let Some(index) = index else { return false };
    let list = monster.get("pieces");
    list.call("remove_at", vslice![index as i64]);
    if list.booleanize() {
        return false;
    }
    monster.set("alive", &false.to_variant());
    true
}
#[godot_api]
impl GSSimHungryMonster {
    #[func(gd_self)]
    fn starter_item(this: Gd<Self>) -> StringName {
        starter(&this.upcast())
    }
    #[func(gd_self)]
    fn wear_loadout(this: Gd<Self>, document: Option<Obj>) {
        let _entered = crate::stock::entered(&this, "wear_loadout");
        let mut monster = this.upcast::<Object>();
        if let Some(document) = document {
            dress::wear(&mut monster, document);
        } else {
            monster.set("loadout", &Variant::nil());
            monster.set("trait_id", &StringName::from("nimble").to_variant());
        }
    }
    #[func(gd_self)]
    fn mass(this: Gd<Self>) -> f64 {
        BODY.with(|body| body.bind().mass(members(&this.upcast())))
    }
    #[func(gd_self)]
    fn centre(this: Gd<Self>) -> Vector2 {
        BODY.with(|body| body.bind().centre(members(&this.upcast())))
    }
    #[func(gd_self)]
    fn drawn_centre(this: Gd<Self>, alpha: f64) -> Vector2 {
        BODY.with(|body| body.bind().drawn_centre(members(&this.upcast()), alpha))
    }
    #[func(gd_self)]
    fn spread_radius(this: Gd<Self>) -> f64 {
        BODY.with(|body| body.bind().spread(members(&this.upcast())))
    }
    #[func(gd_self)]
    fn rider_piece(this: Gd<Self>) -> Option<Obj> {
        let _entered = crate::stock::entered(&this, "rider_piece");
        actions::rider(&this.upcast())
    }
    #[func(gd_self)]
    fn piece_count(this: Gd<Self>) -> i64 {
        members(&this.upcast()).len() as i64
    }
    #[func(gd_self)]
    fn find_piece(this: Gd<Self>, piece_id: i64) -> Option<Obj> {
        members(&this.upcast()).iter_shared().find_map(|v| {
            v.try_to::<Obj>()
                .ok()
                .filter(|piece| whole(piece, "id") == piece_id)
        })
    }
    #[func(gd_self)]
    fn add_piece(this: Gd<Self>, piece: Obj) {
        add(&mut this.upcast(), &piece)
    }
    #[func(gd_self)]
    fn remove_piece(this: Gd<Self>, piece_id: i64) -> bool {
        remove(&mut this.upcast(), piece_id)
    }
    #[func(gd_self)]
    fn clear_pieces(this: Gd<Self>) {
        let mut monster = this.upcast::<Object>();
        monster.get("pieces").call("clear", &[]);
        monster.set("alive", &false.to_variant());
    }
    #[func(gd_self)]
    fn take_item(this: Gd<Self>, item: StringName) -> bool {
        carry(&this.upcast(), &item)
    }
    #[func(gd_self)]
    fn spend_item(this: Gd<Self>) -> StringName {
        spend(&this.upcast())
    }
    #[func(gd_self)]
    fn next_item(this: Gd<Self>) -> StringName {
        this.upcast::<Object>()
            .get("carried")
            .to::<Array<StringName>>()
            .get(0)
            .unwrap_or_default()
    }
    #[func(gd_self)]
    fn carried_names(this: Gd<Self>) -> PackedStringArray {
        let mut names = PackedStringArray::new();
        for item in this
            .upcast::<Object>()
            .get("carried")
            .to::<AnyArray>()
            .iter_shared()
        {
            names.push(&item.stringify());
        }
        names
    }
    #[func(gd_self)]
    fn apply_effect(this: Gd<Self>, flag: i64, until_tick: i64) {
        let _entered = crate::stock::entered(&this, "apply_effect");
        pieces::effect(&mut this.upcast(), flag, until_tick)
    }
    #[func(gd_self)]
    fn has_effect(this: Gd<Self>, flag: i64, tick: i64) -> bool {
        active(&this.upcast(), flag, tick)
    }
    #[func(gd_self)]
    fn clear_effect(this: Gd<Self>, flag: i64) {
        effects(&this.upcast()).remove(flag);
    }
    #[func(gd_self)]
    fn speed_multiplier(this: Gd<Self>, #[opt(default = 0)] _tick: i64) -> f64 {
        let monster = this.upcast::<Object>();
        let mut scale = match monster.get("trait_id").stringify().to_string().as_str() {
            "sturdy" => 0.95,
            "greedy" => 1.,
            _ => 1.08,
        };
        let flags = whole(&monster, "flags");
        if let Some(predicted) = obj(&monster, "predicted") {
            if flags & 2 != 0 {
                scale *= num(&predicted, "rush_multiplier");
            }
            if flags & 16 != 0 {
                scale *= num(&predicted, "frost_multiplier");
            }
        }
        scale
    }
    #[func(gd_self)]
    fn eat_ratio_multiplier(this: Gd<Self>, tick: i64) -> f64 {
        if active(&this.upcast(), 4, tick) {
            0.80
        } else {
            1.
        }
    }
    #[func(gd_self)]
    fn adopt_flags(this: Gd<Self>, piece_flags: i64) {
        this.upcast::<Object>()
            .set("flags", &(piece_flags & 94).to_variant())
    }
    #[func(gd_self)]
    fn effect_flags(this: Gd<Self>, tick: i64) -> i64 {
        let monster = this.upcast();
        [2, 4, 8, 16, 64]
            .into_iter()
            .filter(|flag| active(&monster, *flag, tick))
            .sum()
    }
}
#[godot_api]
impl GSSimHungryPiece {
    #[func(gd_self)]
    fn mass(this: Gd<Self>) -> f64 {
        obj(&this.upcast(), "state").map_or(0., |state| num(&state, "mass"))
    }
    #[func(gd_self)]
    fn radius(this: Gd<Self>) -> f64 {
        obj(&this.upcast(), "state").map_or(0., |state| num(&state, "radius"))
    }
    #[func(gd_self)]
    fn position(this: Gd<Self>) -> Vector2 {
        obj(&this.upcast(), "state").map_or(Vector2::ZERO, |state| state.get("position").to())
    }
    #[func(gd_self)]
    fn drawn_position(this: Gd<Self>, alpha: f64) -> Vector2 {
        let piece = this.upcast();
        let Some(state) = obj(&piece, "state") else {
            return Vector2::ZERO;
        };
        BODY.with(|body| body.bind().drawn(&piece, &state, alpha))
    }
    #[func(gd_self)]
    fn set_mass(this: Gd<Self>, value: f64, rules: Obj) {
        let _entered = crate::stock::entered(&this, "set_mass");
        pieces::set_mass(&this.upcast(), &rules, value)
    }
    #[func(gd_self)]
    fn can_merge(this: Gd<Self>, tick: i64) -> bool {
        tick >= whole(&this.upcast(), "merge_tick")
    }
}
pub(super) fn distance(shot: &Obj, tick: i64, rate: i64) -> f64 {
    900. * (tick - whole(shot, "spawn_tick")).max(0) as f64 / rate.max(1) as f64
}
#[godot_api]
impl GSSimHungryProjectile {
    #[func(gd_self)]
    fn distance_at(this: Gd<Self>, tick: i64, tick_rate: i64) -> f64 {
        distance(&this.upcast(), tick, tick_rate)
    }
    #[func(gd_self)]
    fn position_at(this: Gd<Self>, tick: i64, tick_rate: i64) -> Vector2 {
        let _entered = crate::stock::entered(&this, "position_at");
        super::adopt::position(&this.upcast(), tick, tick_rate)
    }
    #[func(gd_self)]
    fn expired(this: Gd<Self>, tick: i64, tick_rate: i64) -> bool {
        distance(&this.upcast(), tick, tick_rate) >= 1150.
    }
}
