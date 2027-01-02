//! `GSSimBotLists`: the lists a `GSBotWorld` keeps in script, walked here: its smoke, its sounds, the weapons on the
//! floor and the bodies as columns. All static, so a brain on a worker may ask.

use crate::sight::Sphere;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

/// Numbers a sound in the packed rows (`GSBotWorld.SOUND_STRIDE`); the last is when it was made.
const SOUND: usize = 7;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotLists {}

fn number(of: &AnyDictionary, key: &str) -> f64 {
    of.get(key).map_or(0.0, |v| crate::game_frame::float(&v))
}

fn place(of: &AnyDictionary, key: &str) -> Vector3 {
    of.get(key)
        .and_then(|v| v.try_to::<Vector3>().ok())
        .unwrap_or(Vector3::ZERO)
}

/// Drops the sounds older than `lifetime` off the front of both lists.
fn age(sounds: &mut Array<VarDictionary>, rows: &mut Vec<f64>, now: f64, lifetime: f64) {
    let gone = rows
        .as_chunks::<SOUND>()
        .0
        .iter()
        .take_while(|row| now - row[SOUND - 1] > lifetime)
        .count();
    for _ in 0..gone {
        sounds.pop_front();
    }
    rows.drain(..gone * SOUND);
}

#[godot_api]
impl GSSimBotLists {
    /// Whether a blocker of `GSBotWorld.sight_blockers` lies on the way from [param from] to [param to].
    #[func]
    pub(crate) fn hidden(blockers: AnyDictionary, from: Vector3, to: Vector3) -> bool {
        crate::calls::hit("GSSimBotLists.hidden");
        blockers.values_array().iter_shared().any(|blocker| {
            let Ok(blocker) = blocker.try_to::<AnyDictionary>() else {
                return false;
            };
            let sphere = Sphere {
                centre: place(&blocker, "center"),
                radius: number(&blocker, "radius"),
            };
            sphere.hit(from, to)
        })
    }

    /// Erases the blockers of `GSBotWorld.sight_blockers` that ended by [param now].
    #[func]
    pub(crate) fn clear_ended(mut blockers: VarDictionary, now: f64) {
        crate::calls::hit("GSSimBotLists.clear_ended");
        for id in blockers.keys_array().iter_shared() {
            let ended = blockers
                .get(&id)
                .and_then(|v| v.try_to::<AnyDictionary>().ok())
                .is_some_and(|blocker| now >= number(&blocker, "until"));
            if ended {
                blockers.remove(&id);
            }
        }
    }

    /// Adds a sound to [param sounds] and to its packed [param rows], drops those older than [param lifetime], and
    /// answers the rows.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sound(
        mut sounds: Array<VarDictionary>,
        rows: PackedFloat64Array,
        seq: i64,
        source: i64,
        position: Vector3,
        loudness: f64,
        now: f64,
        lifetime: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotLists.sound");
        let mut entry = VarDictionary::new();
        entry.set("position", position);
        entry.set("loudness", loudness);
        entry.set("source", source);
        entry.set("at", now);
        entry.set("seq", seq);
        sounds.push(&entry);
        let mut out = rows.as_slice().to_vec();
        out.extend([
            seq as f64,
            source as f64,
            f64::from(position.x),
            f64::from(position.y),
            f64::from(position.z),
            loudness,
            now,
        ]);
        age(&mut sounds, &mut out, now, lifetime);
        PackedFloat64Array::from(out.as_slice())
    }

    /// Drops the sounds older than [param lifetime] from [param sounds]; answers its packed rows without them.
    #[func]
    pub(crate) fn expire(
        mut sounds: Array<VarDictionary>,
        rows: PackedFloat64Array,
        now: f64,
        lifetime: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotLists.expire");
        let mut out = rows.as_slice().to_vec();
        age(&mut sounds, &mut out, now, lifetime);
        PackedFloat64Array::from(out.as_slice())
    }

    /// `GSBotWorld.drops` as `[ids, at, rows]` (rows: slot, value, ammo a drop).
    #[func]
    pub(crate) fn drops(drops: AnyArray) -> VarArray {
        crate::calls::hit("GSSimBotLists.drops");
        let (mut ids, mut at, mut rows) = (Vec::new(), Vec::new(), Vec::new());
        for drop in drops.iter_shared() {
            let Ok(drop) = drop.try_to::<AnyDictionary>() else {
                continue;
            };
            ids.push(number(&drop, "id") as i64);
            at.push(place(&drop, "position"));
            rows.extend([
                number(&drop, "slot").trunc(),
                number(&drop, "value"),
                number(&drop, "ammo"),
            ]);
        }
        varray![
            &PackedInt64Array::from(ids.as_slice()).to_variant(),
            &PackedVector3Array::from(at.as_slice()).to_variant(),
            &PackedFloat64Array::from(rows.as_slice()).to_variant(),
        ]
    }

    /// The bodies of [param all] as `GSBotWorld.set_rows` takes them: `[bodies, ids, points, teams, alive, eyes,
    /// positions]`. What is no `GSBotContact` is left out.
    #[func]
    pub(crate) fn bodies(all: AnyArray) -> VarArray {
        crate::calls::hit("GSSimBotLists.bodies");
        let mut bodies = VarArray::new();
        let (mut ids, mut teams, mut alive) = (Vec::new(), Vec::new(), Vec::new());
        let (mut points, mut eyes, mut positions) = (Vec::new(), Vec::new(), Vec::new());
        for item in all.iter_shared() {
            let Ok(body) = item.try_to::<Gd<Object>>() else {
                continue;
            };
            let aim_height = body.get("aim_height");
            if aim_height.is_nil() {
                continue;
            }
            let up = |height: &Variant| Vector3::UP * crate::game_frame::float(height) as f32;
            let position = body
                .get("position")
                .try_to::<Vector3>()
                .unwrap_or(Vector3::ZERO);
            ids.push(body.get("id").try_to_relaxed::<i64>().unwrap_or(0));
            teams.push(body.get("team").try_to_relaxed::<i64>().unwrap_or(0) as i32);
            alive.push(u8::from(body.get("alive").booleanize()));
            points.push(position + up(&aim_height));
            eyes.push(position + up(&body.get("eye_height")));
            positions.push(position);
            bodies.push(&item);
        }
        varray![
            &bodies.to_variant(),
            &PackedInt64Array::from(ids.as_slice()).to_variant(),
            &PackedVector3Array::from(points.as_slice()).to_variant(),
            &PackedInt32Array::from(teams.as_slice()).to_variant(),
            &PackedByteArray::from(alive.as_slice()).to_variant(),
            &PackedVector3Array::from(eyes.as_slice()).to_variant(),
            &PackedVector3Array::from(positions.as_slice()).to_variant(),
        ]
    }

    /// The first body of [param all] whose id is [param id], or null.
    #[func]
    pub(crate) fn with_id(all: AnyArray, id: i64) -> Variant {
        crate::calls::hit("GSSimBotLists.with_id");
        all.iter_shared()
            .find(|item| {
                item.try_to::<Gd<Object>>()
                    .is_ok_and(|body| body.get("id").try_to::<i64>().is_ok_and(|own| own == id))
            })
            .unwrap_or_else(Variant::nil)
    }
}
