//! `GSSimAirdriftCrew`: whole-table passes over the players that hunters, effects and the client's view ask for, one call
//! each a tick or a frame.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

use crate::names::{held, names};
use crate::roster_tick::{field, put};

type Obj = Gd<Object>;

names!(Keys {
    alive,
    arsenal_of,
    base_tunables,
    by_key = "_by_key",
    combat,
    controller,
    disabled,
    drops,
    entity_for,
    game,
    health,
    health_of,
    max_health,
    max_speed,
    move_speed = "_move_speed",
    columns = "_f",
    players,
    state,
    states = "_states",
    take_for,
    tunables,
    use_down,
    use_step,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `AirdriftUnits.METRES_PER_UNIT`.
const METRES_PER_UNIT: f64 = 0.01905;
/// How far over the feet a hunter looks for somebody.
const CHEST: f32 = 0.9;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftCrew {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimAirdriftCrew {
    /// What a hunter senses of every player but `skip`: `[names, positions, loudness]`. Loudness is a radius that grows with
    /// the speed over the ground. `names` is `last` itself while the same players are in it, which the spawner and the
    /// director compare by identity.
    #[func]
    pub(crate) fn sensed(
        &self,
        players: AnyDictionary,
        skip: StringName,
        last: VarArray,
    ) -> VarArray {
        crate::calls::hit("GSSimAirdriftCrew.sensed");
        let skip = skip.to_variant();
        let mut names: Vec<Variant> = Vec::new();
        let mut positions = Vec::new();
        let mut loudness = Vec::new();
        KEYS.with(|k| {
            for (id, player) in players.iter_shared() {
                if id == skip {
                    continue;
                }
                let Some(f) = columns_of(k, &player) else {
                    continue;
                };
                let units = f[3].hypot(f[5]) / METRES_PER_UNIT;
                names.push(id);
                positions.push(feet(&f) + Vector3::new(0.0, CHEST, 0.0));
                loudness.push((units / 250.0).clamp(0.0, 6.0) * 12.0);
            }
        });
        let same =
            names.len() == last.len() && names.iter().zip(last.iter_shared()).all(|(a, b)| *a == b);
        let names = if same {
            last
        } else {
            names.into_iter().collect()
        };
        varray![
            &names,
            &PackedVector3Array::from(positions),
            &PackedFloat64Array::from(loudness)
        ]
    }

    /// Where each of `names` stands and what share of its health is left: `[positions, health]`. Whole when `kits` (the
    /// combat layer's own table) holds no health for it.
    #[func]
    pub(crate) fn standing(
        &self,
        players: AnyDictionary,
        names: AnyArray,
        kits: AnyDictionary,
    ) -> VarArray {
        crate::calls::hit("GSSimAirdriftCrew.standing");
        let mut positions = Vec::with_capacity(names.len());
        let mut health = Vec::with_capacity(names.len());
        KEYS.with(|k| {
            for id in names.iter_shared() {
                let at = players.get(&id).and_then(|p| columns_of(k, &p));
                positions.push(at.map_or(Vector3::ZERO, |f| feet(&f)));
                health.push(share(k, &kits, &id));
            }
        });
        varray![
            &PackedVector3Array::from(positions),
            &PackedFloat64Array::from(health)
        ]
    }

    /// Every player's top speed: their own (`base_tunables`) times what the live effects of `manager` make of it. An
    /// effect is keyed by the entity `entities` gives the player (null with no combat layer), or the hash of the id.
    #[func]
    pub(crate) fn scaled_speeds(
        &self,
        players: AnyDictionary,
        manager: Obj,
        entities: Option<Obj>,
    ) {
        crate::calls::hit("GSSimAirdriftCrew.scaled_speeds");
        KEYS.with(|k| {
            let states: Option<AnyDictionary> = field(&manager, &k.states);
            let by_key: Option<AnyDictionary> = entities.and_then(|table| field(&table, &k.by_key));
            for (id, player) in players.iter_shared() {
                let Some(player) = object(&player) else {
                    continue;
                };
                let live = held::<Object>(&player, &k.controller)
                    .and_then(|c| held::<Object>(&c, &k.tunables));
                let base = held::<Object>(&player, &k.base_tunables);
                let (Some(mut live), Some(base)) = (live, base) else {
                    continue;
                };
                let Some(own) = field::<f64>(&base, &k.max_speed) else {
                    continue;
                };
                let entity = by_key
                    .as_ref()
                    .and_then(|table| table.get(&id))
                    .and_then(|v| v.try_to::<i64>().ok())
                    .filter(|entity| *entity != 0)
                    .unwrap_or_else(|| i64::from(id.stringify().to_variant().hash_u32()));
                let scale = states
                    .as_ref()
                    .and_then(|table| table.get(&entity.to_variant()))
                    .and_then(|state| object(&state))
                    .and_then(|state| field::<f64>(&state, &k.move_speed))
                    .unwrap_or(1.0);
                let speed = own * scale;
                if field::<f64>(&live, &k.max_speed) != Some(speed) {
                    put(&mut live, &k.max_speed, speed);
                }
            }
        });
    }

    /// The weapons on the floor for the players of `near` (a drop in reach) and for everybody in `layer`'s `use_down`, stepped
    /// with no drop near too so a hold ends: the use key first, else the drop at their feet. A key let go is forgotten once
    /// it has been stepped.
    #[func]
    pub(crate) fn pick_up(&self, layer: Obj, near: AnyArray, delta: f64) {
        crate::calls::hit("GSSimAirdriftCrew.pick_up");
        KEYS.with(|k| {
            let Some(down) = field::<AnyDictionary>(&layer, &k.use_down) else {
                return;
            };
            let mut ids: Vec<Variant> = near.iter_shared().collect();
            for (id, _) in down.iter_shared() {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            for id in &ids {
                let pressed = down.get(id).map(|v| v.booleanize());
                reach(k, &layer, id, pressed.unwrap_or(false), delta);
                if pressed == Some(false) {
                    down.clone().remove(id);
                }
            }
        });
    }

    /// Shows or hides every body but `own`. With `hide` only `shown` (the runner being spectated) is drawn; `inside`, whose
    /// eyes the camera is at, never is.
    #[func]
    pub(crate) fn show_others(
        &self,
        players: AnyDictionary,
        own: Option<Gd<Node3D>>,
        hide: bool,
        shown: StringName,
        inside: StringName,
    ) {
        crate::calls::hit("GSSimAirdriftCrew.show_others");
        let (shown, inside) = (shown.to_variant(), inside.to_variant());
        for (id, body) in players.iter_shared() {
            let Some(mut body) = body.try_to::<Option<Gd<Node3D>>>().ok().flatten() else {
                continue;
            };
            if own.as_ref() == Some(&body) {
                continue;
            }
            let visible = (!hide || id == shown) && id != inside;
            if body.is_visible() != visible {
                body.set_visible(visible);
            }
        }
    }
}

/// One living, armed player at a drop, or with a use key to follow.
fn reach(k: &Keys, layer: &Obj, id: &Variant, pressed: bool, delta: f64) -> Option<()> {
    let game = held::<Object>(layer, &k.game)?;
    let mut combat = held::<Object>(&game, &k.combat)?;
    let player = object(&field::<AnyDictionary>(&game, &k.players)?.get(id)?)?;
    let arsenal = object(&combat.call(&k.arsenal_of, std::slice::from_ref(id)))?;
    let health = object(&combat.call(&k.health_of, std::slice::from_ref(id)))?;
    if field(&arsenal, &k.disabled).unwrap_or(false) || !field(&health, &k.alive).unwrap_or(false) {
        return None;
    }
    let busy = layer.clone().call(
        &k.use_step,
        &[
            id.clone(),
            arsenal.to_variant(),
            player.to_variant(),
            pressed.to_variant(),
            delta.to_variant(),
        ],
    );
    if busy.booleanize() {
        return None;
    }
    let at = feet(&columns_of(k, &player.to_variant())?) + Vector3::new(0.0, 0.5, 0.0);
    let taker = combat.call(&k.entity_for, std::slice::from_ref(id));
    held::<Object>(layer, &k.drops)?
        .call(&k.take_for, &[arsenal.to_variant(), at.to_variant(), taker]);
    Some(())
}

fn object(value: &Variant) -> Option<Obj> {
    value.try_to::<Option<Obj>>().ok().flatten()
}

/// A player's `GSFpsState` columns: position 0-2, velocity 3-5.
fn columns_of(k: &Keys, player: &Variant) -> Option<PackedFloat64Array> {
    let controller = held::<Object>(&object(player)?, &k.controller)?;
    let state = held::<Object>(&controller, &k.state)?;
    field::<PackedFloat64Array>(&state, &k.columns).filter(|f| f.len() >= 6)
}

fn feet(f: &PackedFloat64Array) -> Vector3 {
    Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32)
}

/// `clamp(health / max(max_health, 1), 0, 1)`. A server with no deathmatch holds no health, and 0 for everybody would read
/// as a server about to die.
fn share(k: &Keys, kits: &AnyDictionary, id: &Variant) -> f64 {
    let health = kits
        .get(id)
        .and_then(|kit| kit.try_to::<AnyDictionary>().ok())
        .and_then(|kit| kit.get(&"health".to_variant()))
        .and_then(|health| object(&health));
    let Some(health) = health else {
        return 1.0;
    };
    let now: f64 = field(&health, &k.health).unwrap_or(0.0);
    let full: f64 = field(&health, &k.max_health).unwrap_or(1.0);
    (now / full.max(1.0)).clamp(0.0, 1.0)
}
