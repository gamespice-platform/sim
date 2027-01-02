//! The course's dropped weapons (`airdrift_weapon_layer.gd`): the drop key and its hold, the use key over a weapon and the
//! walk over one, for everybody at once. The layer keeps the keys and the rules; the asks and the deaths are its events.

use godot::builtin::AnyDictionary;
use godot::classes::Script;
use godot::prelude::*;

use crate::any_dict;
use crate::drop_reach;
use crate::gs_weapon::keys::GSSimWeaponKeys;
use crate::names::{held, names, read, read_dict};
use crate::roster_tick::field;
use crate::stock::Stock;

type Obj = Gd<Object>;

names!(Keys {
    alive,
    arsenal,
    combat,
    controller,
    disabled,
    down = "_down",
    drop_keys = "_drop_keys",
    drops,
    entity,
    entries = "_entries",
    game,
    health,
    is_authority,
    keys = "_keys",
    kits = "_kit",
    players,
    reset_key,
    rules,
    step,
    use_down,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static LAYER: Stock = Stock::new("airdrift_weapon_layer.gd", &["reset_key"]);
static USE_KEY: Stock = Stock::new("gs_weapon_use_key.gd", &["step"]);
static DROP_KEY: Stock = Stock::new("gs_weapon_drop_key.gd", &["step"]);

/// How much further from a drop the eyes the use key looks from can be than the point half a metre over the feet.
const EYE_REACH: f64 = 1.0;
/// How far over the feet a drop is reached from.
const LIFT: f64 = 0.5;

/// A player with a kit, and where they look from.
struct Armed {
    arsenal: Obj,
    alive: bool,
    entity: i64,
    feet: Vector3,
    velocity: Vector3,
    eye: Vector3,
    aim: Vector3,
}

fn object(value: Option<Variant>) -> Option<Obj> {
    value?.try_to::<Option<Obj>>().ok().flatten()
}

fn armed(k: &Keys, layer: &Obj, id: &Variant) -> Option<Armed> {
    let game = held::<Object>(layer, &k.game)?;
    let combat = held::<Object>(&game, &k.combat)?;
    let player = object(field::<AnyDictionary>(&game, &k.players)?.get(id))?;
    let kit = any_dict::element(&field::<AnyDictionary>(&combat, &k.kits)?.get(id)?);
    let health = object(kit.get(&k.health))?;
    let look = super::hands::look(&held::<Object>(&player, &k.controller)?)?;
    Some(Armed {
        arsenal: object(kit.get(&k.arsenal))?,
        alive: read(&health, &k.alive),
        entity: kit.get(&k.entity)?.try_to().ok()?,
        feet: look.feet,
        velocity: look.velocity,
        eye: look.eye,
        aim: look.aim,
    })
}

/// The player's own key in the layer's `table`, made on its first use.
fn key_of(layer: &Obj, table: &StringName, id: &Variant, source: &str) -> Option<Obj> {
    let keys = layer.get(table);
    if let Some(key) = object(keys.try_to::<AnyDictionary>().ok()?.get(id)) {
        return Some(key);
    }
    let mut script = godot::tools::try_load::<Script>(source).ok()?;
    let key = object(Some(script.call("new", &[])))?;
    keys.call("set", &[id.clone(), key.to_variant()]);
    Some(key)
}

/// The layer's `reset_key`: a hold cancelled once and then gone, so the ticks after it find nothing to do.
fn forget_key(k: &Keys, layer: &Obj, id: &Variant) {
    if LAYER.own(layer) != 0 {
        layer.clone().call(&k.reset_key, std::slice::from_ref(id));
        return;
    }
    let kept = layer.get(&k.drop_keys);
    if let Some(held) = kept
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|keys| keys.get(id))
    {
        if let Some(mut key) = object(Some(held)) {
            key.call("reset", &[]);
        }
        kept.call("erase", std::slice::from_ref(id));
    }
    let down = layer.get(&k.down);
    if down
        .try_to::<AnyDictionary>()
        .is_ok_and(|down| down.contains_key(id))
    {
        down.call("erase", std::slice::from_ref(id));
    }
}

/// The drop key of one player for `delta`: the id of the weapon thrown, or 0. Somebody dead or unarmed has their hold
/// forgotten.
pub(super) fn drop_key(layer: &Obj, id: &Variant, pressed: bool, delta: f64) -> i64 {
    KEYS.with(|k| {
        let drops = held::<Object>(layer, &k.drops);
        let who = armed(k, layer, id).filter(|who| who.alive);
        let (Some(drops), Some(who)) = (drops, who) else {
            forget_key(k, layer, id);
            return 0;
        };
        let source = "res://addons/gs_weapon/drops/gs_weapon_drop_key.gd";
        let Some(mut key) = key_of(layer, &k.drop_keys, id, source) else {
            return 0;
        };
        if DROP_KEY.own(&key) != 0 {
            let args = vslice![
                drops,
                who.arsenal,
                who.eye,
                who.aim,
                who.entity,
                pressed,
                delta,
                Variant::nil(),
                who.velocity
            ];
            return key.call(&k.step, args).try_to_relaxed().unwrap_or(0);
        }
        GSSimWeaponKeys {}.drop_key(
            key,
            drops,
            Some(who.arsenal),
            who.eye,
            who.aim,
            who.entity,
            pressed,
            delta,
            None,
            who.velocity,
        )
    })
}

fn use_with(k: &Keys, layer: &Obj, id: &Variant, who: &Armed, pressed: bool, delta: f64) -> bool {
    let source = "res://addons/gs_weapon/drops/gs_weapon_use_key.gd";
    let (Some(drops), Some(mut key)) = (
        held::<Object>(layer, &k.drops),
        key_of(layer, &k.keys, id, source),
    ) else {
        return false;
    };
    if USE_KEY.own(&key) != 0 {
        let args = vslice![
            drops,
            who.arsenal,
            who.eye,
            who.aim,
            who.entity,
            pressed,
            delta,
            Variant::nil(),
            0i64
        ];
        return key.call(&k.step, args).booleanize();
    }
    #[allow(clippy::cast_possible_truncation)] // an entity id
    let taker = Vector2i::new(who.entity as i32, 0);
    let arsenal = Some(who.arsenal.clone());
    GSSimWeaponKeys {}.use_key(
        key, drops, arsenal, who.eye, who.aim, taker, pressed, delta, None,
    )
}

/// The use key of one player for `delta`: true while it is busy with a drop.
pub(super) fn use_key(layer: &Obj, id: &Variant, pressed: bool, delta: f64) -> bool {
    KEYS.with(|k| {
        armed(k, layer, id).is_some_and(|who| use_with(k, layer, id, &who, pressed, delta))
    })
}

/// One living, armed player at a drop, or with a use key to follow: the use key first, else the drop at their feet.
fn reach(k: &Keys, layer: &Obj, id: &Variant, pressed: bool, delta: f64) -> Option<()> {
    let who = armed(k, layer, id)?;
    if !who.alive || read(&who.arsenal, &k.disabled) {
        return None;
    }
    if use_with(k, layer, id, &who, pressed, delta) {
        return None;
    }
    let mut drops = held::<Object>(layer, &k.drops)?;
    let at = who.feet + Vector3::new(0.0, LIFT as f32, 0.0);
    crate::weapon_ticks::pickup::take_for(
        &mut drops,
        Some(who.arsenal),
        at,
        who.entity,
        &Variant::nil(),
    );
    Some(())
}

/// The server's tick over the floor weapons. Players near one, and everybody whose use key is down or was just let go, are
/// stepped; a use key let go is forgotten once it has been.
pub(super) fn tick(layer: &Obj, delta: f64) -> Option<()> {
    KEYS.with(|k| {
        let mut drops = held::<Object>(layer, &k.drops)?;
        let game = held::<Object>(layer, &k.game)?;
        if !read::<bool>(&drops, &k.is_authority) || held::<Object>(&game, &k.combat).is_none() {
            return None;
        }
        // A throw may let go of a key, so the ids are taken first.
        let holding: Vec<Variant> = read_dict(layer, &k.down)
            .keys_array()
            .iter_shared()
            .collect();
        for id in &holding {
            drop_key(layer, id, true, delta);
        }
        if read_dict(&drops, &k.entries).is_empty() {
            return None;
        }
        let rules = held::<Object>(layer, &k.rules)?;
        let any = Variant::nil();
        let radius = drop_reach::radius_for(&rules, &any, true)
            .max(drop_reach::radius_for(&rules, &any, false) + EYE_REACH);
        let players = field::<AnyDictionary>(&game, &k.players)?;
        let near = drop_reach::players_within(&mut drops, players, LIFT, radius);
        let down = field::<AnyDictionary>(layer, &k.use_down)?;
        let mut ids: Vec<Variant> = near.iter_shared().collect();
        for (id, _) in down.iter_shared() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        for id in &ids {
            let pressed = down.get(id).map(|v| v.booleanize());
            reach(k, layer, id, pressed.unwrap_or(false), delta);
            if pressed == Some(false) {
                layer
                    .get(&k.use_down)
                    .call("erase", std::slice::from_ref(id));
            }
        }
        Some(())
    })
}
