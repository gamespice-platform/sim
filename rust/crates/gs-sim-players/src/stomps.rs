//! `GSStomp.find` over everybody at once: whose head each fast faller lands on, and who may stomp again when.

use std::collections::HashMap;

/// `GSStompRules`' numbers, with the wait already in ticks.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rules {
    pub head_tolerance: f64,
    pub cooldown_ticks: i64,
    pub same_team: bool,
}

/// A living player as a landing sees them; `team` is -1 in a free-for-all.
#[derive(Debug, Clone, Copy)]
pub struct Body {
    pub id: i64,
    pub team: i64,
    pub feet: [f32; 3],
    pub height: f64,
    pub radius: f64,
}

/// Who may stomp again when.
#[derive(Debug, Default)]
pub struct Stomps {
    last: HashMap<i64, i64>,
}

impl Stomps {
    /// Each faller (id, speed) of `falls` who lands on a head, as (faller, the one landed on, speed), in their order.
    /// `bodies` go by ascending id: the first of two equally near heads is taken.
    pub fn find(
        &mut self,
        rules: &Rules,
        falls: impl Iterator<Item = (i64, f64)>,
        bodies: &[Body],
        tick: i64,
    ) -> Vec<(i64, i64, f64)> {
        let mut out = Vec::new();
        for (id, fall) in falls {
            let last = self.last.get(&id).copied().unwrap_or(-1_000_000);
            if tick - last < rules.cooldown_ticks {
                continue;
            }
            let Some(own) = bodies.iter().find(|b| b.id == id) else {
                continue;
            };
            if let Some(victim) = under(rules, own, bodies) {
                self.last.insert(id, tick);
                out.push((id, victim, fall));
            }
        }
        out
    }

    /// Drops the wait of everybody `here` does not name: they left the match.
    pub fn keep(&mut self, here: impl Fn(i64) -> bool) {
        self.last.retain(|&id, _| here(id));
    }
}

/// The body whose head `own`'s feet stand closest to.
fn under(rules: &Rules, own: &Body, bodies: &[Body]) -> Option<i64> {
    let mut best: Option<(i64, f64)> = None;
    for b in bodies {
        if b.id == own.id || (!rules.same_team && own.team >= 0 && b.team == own.team) {
            continue;
        }
        let gap = (f64::from(own.feet[1]) - (f64::from(b.feet[1]) + b.height)).abs();
        let (dx, dz) = (own.feet[0] - b.feet[0], own.feet[2] - b.feet[2]);
        let flat = f64::from((dx * dx + dz * dz).sqrt());
        if gap <= rules.head_tolerance
            && flat <= own.radius + b.radius
            && best.is_none_or(|(_, least)| gap < least)
        {
            best = Some((b.id, gap));
        }
    }
    best.map(|(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        head_tolerance: 0.35,
        cooldown_ticks: 10,
        same_team: false,
    };

    fn body(id: i64, team: i64, feet: [f32; 3]) -> Body {
        Body {
            id,
            team,
            feet,
            height: 1.8,
            radius: 0.4,
        }
    }

    #[test]
    fn the_nearest_enemy_head_is_landed_on() {
        let bodies = [
            body(1, 1, [0.0, 1.8, 0.0]),
            body(2, 1, [0.0, 0.0, 0.0]),
            body(3, 2, [0.5, 0.2, 0.0]),
            body(4, 2, [0.0, 0.1, 0.5]),
            body(5, 2, [0.9, 0.0, 0.0]),
        ];
        let mut s = Stomps::default();
        let falls = [(1, 6.0)];
        let found = s.find(&RULES, falls.into_iter(), &bodies, 100);
        assert_eq!(found, [(1, 4, 6.0)]);
        // The wait holds, then ends.
        assert!(s.find(&RULES, falls.into_iter(), &bodies, 109).is_empty());
        assert_eq!(s.find(&RULES, falls.into_iter(), &bodies, 110).len(), 1);
        s.keep(|id| id == 1);
        assert!(s.find(&RULES, falls.into_iter(), &bodies, 111).is_empty());
        s.keep(|id| id == 2);
        assert_eq!(s.find(&RULES, falls.into_iter(), &bodies, 111).len(), 1);
        let friends = Rules {
            same_team: true,
            ..RULES
        };
        let found = s.find(&friends, falls.into_iter(), &bodies, 200);
        assert_eq!(found, [(1, 2, 6.0)]);
    }

    #[test]
    fn a_free_for_all_spares_nobody_and_a_dead_faller_lands_on_nobody() {
        let bodies = [
            body(1, -1, [0.0, 1.8, 0.0]),
            body(2, -1, [0.0, 0.0, 0.0]),
            body(3, -1, [0.0, 0.0, 0.0]),
        ];
        let mut s = Stomps::default();
        let falls = [(9, 6.0), (1, 5.0)];
        let found = s.find(&RULES, falls.into_iter(), &bodies, 0);
        assert_eq!(found, [(1, 2, 5.0)]);
    }
}
