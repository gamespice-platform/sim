//! `GSSimZzOnlookers`: what Zombie Zone's client draws and hears of the others every frame (`zz_client.gd`), one call each
//! over the players' dictionary.

use crate::flash_crowd::GSSimFlashCrowd;
use crate::names::{held, names, read};
use crate::zz_survivor::{aim, is_alive, object, stand};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

/// What a hand holds up to shock somebody (`ZzPlayer.using`).
const DEFIB: &str = "defib";

names!(Keys {
    flashlight,
    using,
    beams = "_beams",
    lit = "_lit",
    ids = "_ids",
    native = "_native",
    set_lit,
    place,
    remove
});

/// Everybody but `own`, with their key.
fn others(players: &AnyDictionary, own: Option<&Gd<Object>>) -> Vec<(Variant, Gd<Object>)> {
    players
        .iter_shared()
        .filter_map(|(id, player)| Some((id, object(player)?)))
        .filter(|(_, player)| Some(player) != own)
        .collect()
}

fn number(of: &AnyDictionary, key: &str) -> f64 {
    let value = of.get(key).unwrap_or_default();
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|v| v as f64))
        .unwrap_or(0.0)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzOnlookers {
    k: Keys,
    /// Who held a defibrillator up at the last `charges`.
    charging: Vec<Variant>,
}

#[godot_api]
impl GSSimZzOnlookers {
    /// Everybody but `own`.
    #[func]
    fn others(&self, players: AnyDictionary, own: Option<Gd<Object>>) -> VarArray {
        crate::calls::hit("GSSimZzOnlookers.others");
        others(&players, own.as_ref())
            .iter()
            .map(|(_, player)| player.to_variant())
            .collect()
    }

    /// The feet of whoever but `own` held up a defibrillator since the last call, within `reach` metres of `own`.
    #[func]
    pub(crate) fn charges(
        &mut self,
        players: AnyDictionary,
        own: Gd<Object>,
        reach: f64,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimZzOnlookers.charges");
        let mut now = Vec::new();
        let mut out = PackedVector3Array::new();
        for (id, other) in others(&players, Some(&own)) {
            if read::<StringName>(&other, &self.k.using) != DEFIB || !is_alive(&other) {
                continue;
            }
            if reach > 0.0
                && !self.charging.contains(&id)
                && let (Some((feet, _)), Some((mine, _))) = (stand(&other), stand(&own))
                && f64::from(feet.distance_to(mine)) <= reach
            {
                out.push(feet);
            }
            now.push(id);
        }
        self.charging = now;
        out
    }

    /// Everybody's flashlight beam in `crowd` (`GSFlashlightCrowd`): placed at their eyes along their aim, `own` unlit.
    /// The crowd's script hears of a switch and of somebody gone, nothing else.
    #[func]
    pub(crate) fn beams(
        &self,
        players: AnyDictionary,
        own: Option<Gd<Object>>,
        mut crowd: Gd<Object>,
    ) {
        crate::calls::hit("GSSimZzOnlookers.beams");
        let k = &self.k;
        let lit_now: VarDictionary = read(&crowd, &k.lit);
        let mut places = Vec::new();
        for (id, player) in players.iter_shared() {
            let Some(player) = object(player) else {
                continue;
            };
            let (Some((_, eye)), Some(along)) = (stand(&player), aim(&player)) else {
                continue;
            };
            let lit = Some(&player) != own.as_ref()
                && read::<bool>(&player, &k.flashlight)
                && is_alive(&player);
            if lit_now.get(&id) != Some(lit.to_variant()) {
                let place = [id.clone(), eye.to_variant(), along.to_variant()];
                crowd.call(&k.place, &place);
                crowd.call(&k.set_lit, &[id.clone(), lit.to_variant()]);
            }
            places.push((id, eye, along));
        }
        let beams: VarDictionary = read(&crowd, &k.beams);
        for id in beams.keys_array().iter_shared() {
            if !players.contains_key(&id) {
                crowd.call(&k.remove, &[id]);
            }
        }
        let Some(mut native) = held::<GSSimFlashCrowd>(&crowd, &k.native) else {
            return;
        };
        let ids: AnyDictionary = match crowd.get(&k.ids).try_to() {
            Ok(ids) => ids,
            Err(_) => return,
        };
        let mut native = native.bind_mut();
        for (id, eye, along) in places {
            if let Some(beam) = ids.get(&id).and_then(|beam| beam.try_to::<i64>().ok()) {
                native.put(beam, eye, along);
            }
        }
    }

    /// Whether `at` is in one of `boxes`; both faces count as inside.
    #[func]
    pub(crate) fn in_a_box(boxes: AnyArray, at: Vector3) -> bool {
        crate::calls::hit("GSSimZzOnlookers.in_a_box");
        boxes
            .iter_shared()
            .filter_map(|zone| zone.try_to::<Aabb>().ok())
            .any(|zone| {
                let (low, high) = (zone.position, zone.position + zone.size);
                let within = |p: f32, a: f32, b: f32| p >= a && p <= b;
                within(at.x, low.x, high.x)
                    && within(at.y, low.y, high.y)
                    && within(at.z, low.z, high.z)
            })
    }

    /// Which of `listed` (a map document's barricades) is the nearest to `eye` within `reach` and not whole, or -1.
    /// `strengths` is the game's (id -> {health, max}), `standing` the map's (id -> {bounds}).
    #[func]
    pub(crate) fn to_mend(
        listed: AnyArray,
        strengths: AnyDictionary,
        standing: AnyDictionary,
        eye: Vector3,
        reach: f64,
    ) -> i64 {
        crate::calls::hit("GSSimZzOnlookers.to_mend");
        let table = |of: Option<Variant>| of.and_then(|of| of.try_to::<AnyDictionary>().ok());
        let (mut best, mut gap) = (-1, reach);
        for (i, entry) in listed.iter_shared().enumerate() {
            let Some(id) = table(Some(entry)).and_then(|entry| entry.get("id")) else {
                continue;
            };
            let id = id.stringify().to_variant();
            let Some(strength) = table(strengths.get(&id)) else {
                continue;
            };
            if number(&strength, "health") >= number(&strength, "max") {
                continue;
            }
            let zone: Aabb = table(standing.get(&id))
                .and_then(|entry| entry.get("bounds"))
                .and_then(|zone| zone.try_to().ok())
                .unwrap_or_default();
            let nearest = eye
                .coord_max(zone.position)
                .coord_min(zone.position + zone.size);
            let apart = f64::from(nearest.distance_to(eye));
            if apart < gap {
                (best, gap) = (i as i64, apart);
            }
        }
        best
    }
}
