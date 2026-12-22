//! What one use answers: the stock behaviours' `_use` (hitscan, melee, projectile, thrown, beam) and the weapon bash.

use crate::arsenal::Slot;
use crate::def::{Action, Def};
use crate::turn::Context;
use gs_sim_math::Vec3;
use gs_sim_weapon::Frame;
use gs_sim_weapon::fire::fire;
use gs_sim_weapon::shot::{Shot, offset_direction, recoil, scatter};

/// `GSWeaponOutcome`'s kinds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    None,
    Shot,
    Swing,
    Beam,
    Spawn,
    Throw,
    /// The weapon's behaviour is a script with no native twin. Nothing was spent: run it in script.
    Script,
}

/// `GSWeaponSpawn`: something set flying.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spawn {
    pub projectile: i32,
    pub origin: Vec3,
    pub velocity: Vec3,
    pub gravity_scale: f64,
    pub radius: f64,
    pub life_ticks: i64,
    /// -1 = no fuse.
    pub fuse_ticks: i64,
    pub cooked_ticks: i64,
    /// The fuse ran out in the hand.
    pub cooked_off: bool,
    pub charge: f64,
}

/// One use. The rays, when it has any, are in the turn's buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Use {
    pub kind: Kind,
    /// Index into the game's [`Def`] list.
    pub def: usize,
    pub slot: i64,
    pub index: i64,
    pub tick: i64,
    pub origin: Vec3,
    pub direction: Vec3,
    pub damage: f64,
    pub damage_type: i32,
    pub max_range: f64,
    pub spread: f64,
    /// The cone after the use, for the HUD.
    pub shown: f64,
    pub splash_radius: f64,
    pub splash_damage: f64,
    pub splash_type: i32,
    pub splash_hurts_owner: bool,
    /// The view kick in degrees.
    pub recoil: (f32, f32),
    pub recoil_recovery: f64,
    pub recoil_signed: bool,
    pub spawn: Spawn,
}

/// The use itself, before it is paid for.
#[allow(clippy::too_many_arguments)]
pub(crate) fn act(
    def: &Def,
    at: usize,
    number: i64,
    slot: &mut Slot,
    ctx: &Context,
    charge: f64,
    index: i64,
    held_ticks: i64,
    frame: &Frame,
    rays: &mut Vec<Vec3>,
) -> Use {
    rays.clear();
    let b = &def.ballistics;
    let p = &ctx.posture;
    let (tuning, kick) = match &ctx.posed {
        Some(p) => (&p.tuning, &p.recoil),
        None => (&def.tuning, &def.recoil),
    };
    let mut out = Use {
        def: at,
        slot: number,
        index,
        tick: p.tick,
        origin: ctx.origin,
        direction: ctx.direction,
        damage: b.damage,
        damage_type: b.damage_type,
        max_range: b.max_range,
        splash_radius: b.splash_radius,
        splash_damage: b.splash_damage,
        ..Use::default()
    };
    let mut shot = Shot {
        direction: ctx.direction,
        entity: ctx.entity,
        tick: p.tick,
        index,
        pellet_count: 1,
        ..Shot::default()
    };
    match def.action {
        Action::Hitscan => {
            out.kind = Kind::Shot;
            out.damage = b.damage_at(charge);
            out.splash_type = b.splash_type;
            out.splash_hurts_owner = b.splash_hurts_owner;
            shot.pellet_count = b.pellets;
            shot.fixed = b.fixed_pattern;
            let rules = kick.as_ref().filter(|r| r.pattern).map(|r| &r.row);
            let fired = fire(
                tuning,
                p,
                frame,
                rules,
                &mut slot.spread,
                &mut slot.recoil,
                &mut shot,
                rays,
            );
            out.direction = fired.direction;
            out.spread = fired.spread;
            out.shown = fired.shown;
            if let Some(r) = rules {
                out.recoil = fired.view;
                out.recoil_recovery = r.recovery;
                out.recoil_signed = true;
            } else if let Some(r) = kick {
                let scale = r.row.posture(p) as f32;
                out.recoil = (r.pitch as f32 * scale, r.yaw as f32 * scale);
            }
        }
        Action::Melee {
            arc_degrees,
            rays: n,
        } => {
            out.kind = Kind::Swing;
            out.damage = b.damage_at(charge);
            (out.splash_radius, out.splash_damage) = (0.0, 0.0);
            shot.pellet_count = n.max(1);
            shot.fixed = true;
            shot.spread = arc_degrees * 0.5;
            out.spread = shot.spread;
            scatter(&shot, rays);
        }
        Action::Beam {
            ramp_ticks,
            ramp_from,
        } => {
            out.kind = Kind::Beam;
            (out.splash_radius, out.splash_damage) = (0.0, 0.0);
            let ramp = def.ticks(ramp_ticks, frame.rate);
            if ramp > 0 {
                let t = (held_ticks as f64 / ramp as f64).clamp(0.0, 1.0);
                out.damage *= gs_sim_weapon::lerpf(ramp_from, 1.0, t);
            }
            shot.spread = tuning.spread_for(p.speed, p.airborne, p.crouched);
            out.spread = shot.spread;
            scatter(&shot, rays);
        }
        Action::Projectile { projectile } => {
            out.kind = Kind::Spawn;
            out.damage = b.damage_at(charge);
            let mut dir = ctx.direction;
            if let Some(r) = kick {
                if r.pattern {
                    let kick = recoil(&r.row, p, &mut slot.recoil);
                    dir = offset_direction(dir, kick.offset.0, kick.offset.1);
                    out.recoil = kick.view;
                    out.recoil_recovery = r.row.recovery;
                    out.recoil_signed = true;
                } else {
                    out.recoil = (r.pitch as f32, r.yaw as f32);
                }
            }
            out.direction = dir;
            out.spawn = Spawn {
                projectile,
                origin: ctx.origin,
                velocity: dir.scale(b.speed_at(charge)),
                gravity_scale: b.gravity_scale,
                radius: b.radius,
                life_ticks: def.ticks(b.life_ticks, frame.rate),
                fuse_ticks: -1,
                charge,
                ..Spawn::default()
            };
        }
        Action::Thrown {
            projectile,
            fuse_ticks,
            cook_speed,
        } => {
            out.kind = Kind::Throw;
            let fuse = def.ticks(fuse_ticks, frame.rate);
            let cooked = (charge * def.ticks(def.charge_ticks, frame.rate) as f64).round() as i64;
            let left = (fuse - cooked).max(0);
            let speed = if cook_speed {
                b.speed_at(charge)
            } else {
                b.speed
            };
            out.spawn = Spawn {
                projectile,
                origin: ctx.origin,
                velocity: if left > 0 {
                    ctx.direction.scale(speed)
                } else {
                    Vec3::default()
                },
                gravity_scale: b.gravity_scale.max(1.0),
                radius: b.radius,
                life_ticks: def.ticks(b.life_ticks, frame.rate).max(left + 1),
                fuse_ticks: left,
                cooked_ticks: cooked,
                cooked_off: left <= 0,
                charge,
            };
        }
        Action::Script => out.kind = Kind::Script,
    }
    out
}

/// A blow with the weapon in hand: fc-weapons' `AwWeaponBash`, on any weapon that names a bash damage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bash {
    pub damage: f64,
    pub reach: f64,
    pub cooldown_ticks: i64,
    pub damage_type: i32,
    pub arc_degrees: f64,
    pub rays: i64,
    pub recoil: (f32, f32),
}

impl Bash {
    /// The blow; it costs no ammo and its cooldown is the caller's.
    pub fn swing(&self, def: usize, ctx: &Context, index: i64, rays: &mut Vec<Vec3>) -> Use {
        rays.clear();
        let shot = Shot {
            direction: ctx.direction,
            spread: self.arc_degrees * 0.5,
            entity: ctx.entity,
            tick: ctx.posture.tick,
            index,
            pellet_count: self.rays,
            fixed: true,
        };
        scatter(&shot, rays);
        Use {
            kind: Kind::Swing,
            def,
            index,
            tick: ctx.posture.tick,
            origin: ctx.origin,
            direction: ctx.direction,
            damage: self.damage,
            damage_type: self.damage_type,
            max_range: self.reach,
            spread: shot.spread,
            recoil: self.recoil,
            ..Use::default()
        }
    }
}
