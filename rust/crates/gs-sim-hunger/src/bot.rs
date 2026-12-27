//! What a Hungario bot does with what it sees: `HungryBot.command_for` after its look, to the
//! bit (`f32` places, `f64` script floats).

use crate::scatter::{hash, unit};
use crate::{V2, clampf};

/// The numbers every bot shares for a tick.
#[derive(Clone, Copy, Debug)]
pub struct BotRules {
    pub corner: V2,
    pub size: V2,
    /// `FLEE_MARGIN` scaled by the profile's reaction.
    pub flee_margin: f64,
    pub split_reach: f64,
    pub throw_reach: f64,
    pub eat_ratio: f64,
    pub min_split_mass: f64,
    /// 0 is unlimited.
    pub max_pieces: i64,
    pub aim_floor: f64,
    pub aim_error: f64,
    pub max_reach: f64,
}

/// One bot's head and what its look found.
#[derive(Clone, Copy, Debug)]
pub struct BotSight {
    pub id: i64,
    pub tick: i64,
    pub origin: V2,
    pub radius: f64,
    pub mass: f64,
    pub piece_count: i64,
    pub carrying: bool,
    pub snack: V2,
    pub snack_score: f64,
    pub threat: V2,
    pub threat_distance: f64,
    /// The prey's place and mass.
    pub prey: Option<(V2, f64)>,
    pub prey_distance: f64,
    pub enemy: Option<V2>,
    pub enemy_distance: f64,
}

/// The command's fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BotCommand {
    pub aim: V2,
    pub reach: f64,
    pub split: bool,
    pub action: bool,
}

/// `HungryBot._throw_error`, degrees.
fn throw_error(id: i64, tick: i64, floor: f64, error: f64) -> f64 {
    let h = hash(id, 0x7A + tick / 16);
    let size = floor + (error - floor) * unit(h);
    if unit(hash(h, 1)) < 0.5 { size } else { -size }
}

pub fn decide(r: &BotRules, s: &BotSight) -> BotCommand {
    let origin = s.origin;
    let centre = r.corner.plus(r.size.times(0.5));
    let mut snack_score = s.snack_score;
    let mut target = origin;
    let mut deciding = true;
    let mut split = false;
    let mut action = false;
    let flee_range = s.radius * 6.0 + r.flee_margin;

    if s.threat_distance < f64::INFINITY && f64::from(s.snack.minus(s.threat).length()) < flee_range
    {
        snack_score = f64::NEG_INFINITY;
    }

    if s.threat_distance < flee_range {
        let away = origin.minus(s.threat).normalized();
        let inward = centre.minus(origin).normalized();
        target = origin.plus(away.times(2.0).plus(inward).normalized().times(400.0));
        deciding = false;
    }

    if let (true, Some((at, mass))) = (deciding, s.prey) {
        target = at;
        let can_split =
            (r.max_pieces == 0 || s.piece_count < r.max_pieces) && s.mass >= r.min_split_mass;
        if s.prey_distance < s.radius * r.split_reach
            && can_split
            && s.mass * 0.5 >= mass * r.eat_ratio
        {
            split = true;
        }
        deciding = false;
    }

    if deciding && snack_score > f64::NEG_INFINITY {
        target = s.snack;
        deciding = false;
    }

    if deciding {
        let phase = s.tick as f64 * 0.006 + unit(hash(s.id, 0xB07)) * std::f64::consts::TAU;
        target = centre.plus(V2::from_angle(phase).times(f64::from(r.size.x)).times(0.3));
    }

    let throwing = match s.enemy {
        Some(at) if s.enemy_distance < r.throw_reach && s.carrying => {
            target = at;
            action = s.tick % 2 == 0;
            true
        }
        _ => false,
    };

    // Off the wall.
    let margin = s.radius + 40.0;
    let end = r.corner.plus(r.size);
    target = V2::new(
        clampf(
            f64::from(target.x),
            f64::from(r.corner.x) + margin,
            f64::from(end.x) - margin,
        ) as f32,
        clampf(
            f64::from(target.y),
            f64::from(r.corner.y) + margin,
            f64::from(end.y) - margin,
        ) as f32,
    );

    let mut offset = target.minus(origin);
    if throwing {
        let degrees = throw_error(s.id, s.tick, r.aim_floor, r.aim_error);
        let angle = (degrees * (std::f64::consts::PI / 180.0)) as f32;
        let (sin, cos) = (angle.sin(), angle.cos());
        offset = V2::new(
            offset.x * cos - offset.y * sin,
            offset.x * sin + offset.y * cos,
        );
    }
    let aim = if f64::from(offset.dot(offset)) > 0.000001 {
        offset.normalized()
    } else {
        V2::ZERO
    };
    let length = f64::from(offset.length());

    BotCommand {
        aim,
        reach: if length < r.max_reach {
            length
        } else {
            r.max_reach
        },
        split,
        action,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> BotRules {
        BotRules {
            corner: V2::ZERO,
            size: V2::new(4000.0, 4000.0),
            flee_margin: 180.0,
            split_reach: 3.2,
            throw_reach: 700.0,
            eat_ratio: 1.25,
            min_split_mass: 40.0,
            max_pieces: 16,
            aim_floor: 1.0,
            aim_error: 4.0,
            max_reach: 1200.0,
        }
    }

    fn sight() -> BotSight {
        BotSight {
            id: 3,
            tick: 10,
            origin: V2::new(2000.0, 2000.0),
            radius: 20.0,
            mass: 100.0,
            piece_count: 1,
            carrying: false,
            snack: V2::new(2100.0, 2000.0),
            snack_score: 1.0,
            threat: V2::ZERO,
            threat_distance: f64::INFINITY,
            prey: None,
            prey_distance: f64::INFINITY,
            enemy: None,
            enemy_distance: f64::INFINITY,
        }
    }

    #[test]
    fn steers_to_the_snack() {
        let c = decide(&rules(), &sight());
        assert_eq!(c.aim, V2::new(1.0, 0.0));
        assert_eq!(c.reach, 100.0);
        assert!(!c.split && !c.action);
    }

    #[test]
    fn flees_a_near_threat() {
        let mut s = sight();
        s.threat = V2::new(2100.0, 2000.0);
        s.threat_distance = 100.0;
        assert!(decide(&rules(), &s).aim.x < 0.0);
    }

    #[test]
    fn splits_onto_prey_and_throws_on_even_ticks() {
        let mut s = sight();
        s.prey = Some((V2::new(2000.0, 2030.0), 20.0));
        s.prey_distance = 30.0;
        assert!(decide(&rules(), &s).split);
        s.enemy = Some(V2::new(2000.0, 2030.0));
        s.enemy_distance = 30.0;
        s.carrying = true;
        assert!(decide(&rules(), &s).action);
        s.tick = 11;
        assert!(!decide(&rules(), &s).action);
    }
}
