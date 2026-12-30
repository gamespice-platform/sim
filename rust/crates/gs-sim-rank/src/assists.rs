//! Who hurt whom lately: gs-stats' `GSStatsPoints` assists. A victim keeps each attacker's sum and the last time they
//! hit, in the order they first did.

struct Hurt<K> {
    who: K,
    sum: f64,
    last: f64,
}

pub struct Assists<K> {
    victims: Vec<(K, Vec<Hurt<K>>)>,
}

impl<K> Default for Assists<K> {
    fn default() -> Self {
        Self {
            victims: Vec::new(),
        }
    }
}

impl<K: Clone + PartialEq> Assists<K> {
    /// Adds a hit; one on oneself, or of nothing, is none.
    pub fn note(&mut self, attacker: K, victim: K, amount: f64, now: f64) {
        if attacker == victim || amount <= 0.0 {
            return;
        }
        let at = match self.victims.iter().position(|(v, _)| *v == victim) {
            Some(at) => at,
            None => {
                self.victims.push((victim, Vec::new()));
                self.victims.len() - 1
            }
        };
        let hurts = &mut self.victims[at].1;
        match hurts.iter_mut().find(|h| h.who == attacker) {
            Some(h) => {
                h.sum += amount;
                h.last = now;
            }
            None => hurts.push(Hurt {
                who: attacker,
                sum: amount,
                last: now,
            }),
        }
    }

    /// Everybody but the killer who did at least `least` and hit within `window` seconds.
    pub fn helpers(&self, killer: &K, victim: &K, now: f64, least: f64, window: f64) -> Vec<K> {
        self.victims
            .iter()
            .filter(|(v, _)| v == victim)
            .flat_map(|(_, hurts)| hurts)
            .filter(|h| h.who != *killer && h.sum >= least && now - h.last <= window)
            .map(|h| h.who.clone())
            .collect()
    }

    /// A victim starts over: they died.
    pub fn heal(&mut self, victim: &K) {
        self.victims.retain(|(v, _)| v != victim);
    }

    /// Somebody left: as a victim and as everybody's attacker.
    pub fn forget(&mut self, who: &K) {
        self.heal(who);
        for (_, hurts) in &mut self.victims {
            hurts.retain(|h| h.who != *who);
        }
    }

    pub fn clear(&mut self) {
        self.victims.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_did_enough_lately() {
        let mut a = Assists::default();
        a.note(2, 1, 15.0, 0.0);
        a.note(2, 1, 5.0, 4.0);
        a.note(3, 1, 19.0, 4.0);
        a.note(4, 1, 90.0, 4.0);
        a.note(1, 1, 90.0, 4.0);
        a.note(5, 1, 0.0, 4.0);
        assert_eq!(a.helpers(&4, &1, 14.0, 20.0, 10.0), vec![2]);
        assert_eq!(a.helpers(&4, &1, 14.5, 20.0, 10.0), Vec::<i32>::new());
        a.forget(&2);
        assert_eq!(a.helpers(&9, &1, 5.0, 1.0, 10.0), vec![3, 4]);
        a.heal(&1);
        assert!(a.helpers(&9, &1, 5.0, 1.0, 10.0).is_empty());
    }
}
