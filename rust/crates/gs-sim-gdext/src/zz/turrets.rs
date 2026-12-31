//! game-zombie-zone's sentry turrets for one tick: whose time is up, what each one sees, how it turns and when it
//! fires. The numbers live on the script's `GSSentry` (a snapshot, a tool and `describe` read them); a shot, a
//! removal and the damage stay the game's own functions.

#[cfg(all(feature = "volumes", feature = "survivors"))]
pub(crate) mod placement;
use godot::builtin::AnyArray;
use godot::prelude::*;

use super::hazards::{field, number, real, table, whole};
use crate::stock::Stock;
static TURRETS: Stock = Stock::new("zz_turrets.gd", &["shoot", "_hit", "remove"]);
static SENTRY: Stock = Stock::new("gs_sentry.gd", &["muzzle"]);

fn shoot(
    owner: &mut Gd<Object>,
    game: &Gd<Object>,
    id: Variant,
    entity: i64,
    at: Vector3,
    muzzle: Vector3,
    sentry: &mut Gd<Object>,
) {
    if !TURRETS.extends(owner) || TURRETS.own(owner) & 1 != 0 {
        owner.call("shoot", vslice![id, entity, at]);
        return;
    }
    let Some(row) = table(owner, "turrets")
        .get(&id)
        .and_then(|row| row.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    if TURRETS.own(owner) & 2 != 0 {
        owner.call("_hit", vslice![row, entity, at]);
    } else if let Some(mut combat) = object(game.get("combat")) {
        let kind = crate::gs_combat::direct::kind(&mut combat, "strike".into());
        if let Some(mut hit) = crate::gs_combat::direct::make(
            whole(&row, "owner"),
            entity,
            real(&row, "damage", 0.),
            kind,
        ) {
            let from = if SENTRY.own(sentry) != 0 {
                sentry.call("muzzle", &[]).to()
            } else {
                muzzle
            };
            hit.set("point", &at.to_variant());
            hit.set("direction", &(at - from).normalized_or_zero().to_variant());
            hit.set(
                "tick",
                &((crate::zz_asks::now(game) * field(game, "tick_rate")) as i64).to_variant(),
            );
            hit.set("weapon_id", &StringName::from("turret").to_variant());
            crate::gs_combat::direct::apply(&mut combat, hit);
        }
    }
    owner.emit_signal("fired", vslice![id, at]);
}
use crate::sight::{GSSimSightRay, SightQuery};
use crate::zz_survivor::{object, read};

/// A zombie a turret could shoot: its entity (looked up when it matters) and where it is aimed at.
struct Mark {
    npc: Gd<Object>,
    at: Vector3,
    away: f32,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzTurrets {
    query: SightQuery,
}

#[godot_api]
impl GSSimZzTurrets {
    /// Every turret `owner` (game/zz_turrets.gd) holds, `delta` seconds on. Calls `owner.remove(id)` for a spent one
    /// and `owner.shoot(id, victim, point)` for a shot.
    #[func]
    pub(crate) fn tick(&mut self, mut owner: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimZzTurrets.tick");
        let mut turrets = table(&owner, "turrets");
        if turrets.is_empty() {
            return;
        }
        let Some(mut game) = object(owner.get("game")) else {
            return;
        };
        let now = crate::zz_asks::now(&game);
        let chest = object(game.get("config"))
            .or_else(|| object(owner.call("_cfg", &[])))
            .map_or(0.0, |config| field(&config, "turret_chest_height"));
        let chest = Vector3::new(0.0, chest as f32, 0.0);
        let mut horde = object(game.get("horde"));
        #[cfg(all(
            feature = "survivors",
            feature = "brain",
            feature = "threat",
            feature = "seek"
        ))]
        let ray = super::bots::wall_ray(&game);
        #[cfg(not(all(
            feature = "survivors",
            feature = "brain",
            feature = "threat",
            feature = "seek"
        )))]
        let ray = game
            .call("wall_ray", &[])
            .try_to::<Gd<GSSimSightRay>>()
            .ok();
        // A copy of the pairs: `remove` takes one out of the table itself.
        let rows: Vec<(Variant, Variant)> = turrets.iter_shared().collect();
        for (id, row) in rows {
            let Some(mut sentry) = row
                .try_to::<VarDictionary>()
                .ok()
                .and_then(|row| row.get("sentry"))
                .and_then(object)
            else {
                continue;
            };
            let lifetime = field(&sentry, "lifetime");
            let ammo = read::<i64>(&sentry, "ammo");
            if (lifetime > 0.0 && now - field(&sentry, "born") >= lifetime) || ammo == 0 {
                if !TURRETS.extends(&owner) || TURRETS.own(&owner) & 4 != 0 {
                    owner.call("remove", &[id]);
                } else if turrets.remove(&id).is_some() {
                    owner.emit_signal("ended", &[id]);
                }
                continue;
            }
            let place = read::<Vector3>(&sentry, "position");
            let muzzle = place + Vector3::new(0.0, field(&sentry, "muzzle_height") as f32, 0.0);
            let reach = field(&sentry, "reach");
            let least = field(&sentry, "min_range");
            let mut marks = Vec::new();
            if let Some(horde) = &mut horde {
                let near = crate::zz_asks::zombies_near(horde, place, reach);
                marks = within(
                    &near.to_variant(),
                    chest,
                    muzzle,
                    least as f32,
                    reach as f32,
                );
            }
            let held = read::<i64>(&sentry, "target_id");
            let picked = self.pick(&marks, held, muzzle, &mut game, ray.as_ref());
            let Some((entity, at)) = picked else {
                if held != -1 {
                    sentry.set("target_id", &(-1i64).to_variant());
                }
                continue;
            };
            if entity != held {
                sentry.set("target_id", &entity.to_variant());
            }
            let to = at - muzzle;
            let want_yaw = f64::from(-to.x).atan2(f64::from(-to.z));
            let want_pitch = f64::from(to.y).atan2(f64::from(to.x).hypot(f64::from(to.z)));
            let step = field(&sentry, "turn_rate").to_radians() * delta;
            let yaw = turned(field(&sentry, "yaw"), want_yaw, step);
            let pitch = turned(field(&sentry, "pitch"), want_pitch, step);
            sentry.set("yaw", &yaw.to_variant());
            sentry.set("pitch", &pitch.to_variant());
            let off = apart(yaw, want_yaw)
                .abs()
                .max(apart(pitch, want_pitch).abs());
            if off.to_degrees() > field(&sentry, "tolerance") || now < field(&sentry, "_ready_at") {
                continue;
            }
            let ready = now + field(&sentry, "interval");
            sentry.set("_ready_at", &ready.to_variant());
            let shots = read::<i64>(&sentry, "shots") + 1;
            sentry.set("shots", &shots.to_variant());
            if ammo > 0 {
                sentry.set("ammo", &(ammo - 1).to_variant());
            }
            shoot(&mut owner, &game, id, entity, at, muzzle, &mut sentry);
        }
    }
}

impl GSSimZzTurrets {
    /// The zombie already being shot at while it can still be seen, else the nearest that can.
    fn pick(
        &mut self,
        marks: &[Mark],
        held: i64,
        muzzle: Vector3,
        game: &mut Gd<Object>,
        ray: Option<&Gd<GSSimSightRay>>,
    ) -> Option<(i64, Vector3)> {
        let entities = object(game.get("entities"))?;
        let entity = |mark: &Mark| -> i64 {
            let Some(node) = object(mark.npc.get("node")) else {
                return 0;
            };
            crate::zz_asks::node_id(&mut entities.clone(), &node)
        };
        let ids: Vec<i64> = if held > 0 {
            marks.iter().map(entity).collect()
        } else {
            Vec::new()
        };
        let kept = ids.iter().position(|&id| id == held);
        if let Some(i) = kept
            && self.sees(muzzle, marks[i].at, game, ray)
        {
            return Some((held, marks[i].at));
        }
        for (i, mark) in marks.iter().enumerate() {
            if Some(i) == kept || !self.sees(muzzle, mark.at, game, ray) {
                continue;
            }
            let id = ids.get(i).copied().unwrap_or_else(|| entity(mark));
            if id != 0 {
                return Some((id, mark.at));
            }
        }
        None
    }

    fn sees(
        &mut self,
        from: Vector3,
        to: Vector3,
        game: &mut Gd<Object>,
        ray: Option<&Gd<GSSimSightRay>>,
    ) -> bool {
        let Some(ray) = ray else {
            let with = [from.to_variant(), to.to_variant()];
            return game.call("clear_between", &with).booleanize();
        };
        let conf = ray.bind().conf();
        conf.clear_to(&mut self.query, from, to)
    }
}

/// The zombies of `near` from `least` to `most` metres off, nearest first.
fn within(near: &Variant, chest: Vector3, from: Vector3, least: f32, most: f32) -> Vec<Mark> {
    let Ok(near) = near.try_to::<AnyArray>() else {
        return Vec::new();
    };
    let mut marks: Vec<Mark> = near
        .iter_shared()
        .filter_map(|npc| {
            let npc = object(npc)?;
            let node = object(npc.get("node"))?.try_cast::<Node3D>().ok()?;
            let at = node.get_global_position() + chest;
            let away = from.distance_to(at);
            (least..=most)
                .contains(&away)
                .then_some(Mark { npc, at, away })
        })
        .collect();
    marks.sort_by(|a, b| a.away.total_cmp(&b.away));
    marks
}

/// The engine's `angle_difference`.
fn apart(from: f64, to: f64) -> f64 {
    let turn = std::f64::consts::TAU;
    let off = (to - from) % turn;
    (2.0 * off) % turn - off
}

fn turned(from: f64, to: f64, step: f64) -> f64 {
    from + apart(from, to).clamp(-step, step)
}
