//! Things lying in the world that a player takes by walking over them: `GSPickupField`, with the common effects done
//! here and everything else left to a script.

use gs_sim_math::Vec3;

/// What taking a pickup does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gives {
    /// Points for the game to count.
    Points(i64),
    /// Health; only someone hurt wants it.
    Health(f64),
    /// A share of every carried weapon's reserve; only someone short of ammunition wants it.
    Ammo(f64),
    /// A script decides: it is told who stands on it and takes it itself.
    Script,
}

/// One pickup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pickup {
    pub id: i64,
    pub gives: Gives,
    pub at: Vec3,
    pub radius: f64,
    pub height: f64,
    /// Ticks until it is back; 0 = it never is and goes when taken.
    pub respawn_ticks: i64,
    /// The tick it goes by itself, if it does.
    pub expires: Option<i64>,
    /// May be taken by someone who does not want it.
    pub wasteful: bool,
    pub available: bool,
    /// The tick it is back.
    pub back: Option<i64>,
}

/// What happened to a pickup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picked {
    /// `(pickup, player, what it gave)`.
    Taken(i64, i64, Gives),
    /// `(pickup, player)`: a script's own, under a player's feet.
    Touched(i64, i64),
    Back(i64),
    Expired(i64),
}

/// Who may take things, as the world answers it.
pub trait Taker {
    fn wants(&self, gives: &Gives) -> bool;
}

/// Every pickup of a match, in the order they were added.
#[derive(Clone, Debug, Default)]
pub struct Pickups {
    pub list: Vec<Pickup>,
    /// What happened, until the caller clears it.
    pub picked: Vec<Picked>,
}

impl Pickups {
    /// Adds one, in place of any with its id.
    pub fn add(&mut self, pickup: Pickup) {
        self.remove(pickup.id);
        self.list.push(pickup);
    }

    pub fn remove(&mut self, id: i64) -> bool {
        let before = self.list.len();
        self.list.retain(|p| p.id != id);
        self.list.len() != before
    }

    /// Brings back those whose wait is over.
    pub fn respawn(&mut self, tick: i64) {
        for one in &mut self.list {
            if !one.available && one.back.is_some_and(|b| tick >= b) {
                one.available = true;
                one.back = None;
                self.picked.push(Picked::Back(one.id));
            }
        }
    }

    /// Whether anything at all lies under `at`, whoever stands there.
    pub fn near(&self, at: Vec3) -> bool {
        self.list.iter().any(|p| p.available && p.reaches(at))
    }

    /// The first pickup from `from` on that `taker` stands on and may have.
    pub fn under(&self, from: usize, at: Vec3, taker: &impl Taker) -> Option<usize> {
        (from..self.list.len()).find(|&i| {
            let one = &self.list[i];
            one.available && one.reaches(at) && (one.wasteful || taker.wants(&one.gives))
        })
    }

    /// `id` takes the pickup at `index`; a script's own is only told.
    pub fn take(&mut self, index: usize, id: i64, tick: i64) {
        let one = &mut self.list[index];
        if one.gives == Gives::Script {
            self.picked.push(Picked::Touched(one.id, id));
            return;
        }
        self.picked.push(Picked::Taken(one.id, id, one.gives));
        one.lend(tick);
    }

    /// A script's answer to [`Picked::Touched`]: the pickup is gone until it is back.
    pub fn claim(&mut self, pickup: i64, tick: i64) -> bool {
        let one = self.list.iter_mut().find(|p| p.id == pickup && p.available);
        one.map(|p| p.lend(tick)).is_some()
    }

    /// Drops the taken ones that never come back and the ones whose time is over.
    pub fn sweep_out(&mut self, tick: i64) {
        let picked = &mut self.picked;
        self.list.retain(|p| {
            if !p.available && p.back.is_none() {
                return false;
            }
            let over = p.expires.is_some_and(|e| tick >= e);
            if over {
                picked.push(Picked::Expired(p.id));
            }
            !over
        });
    }
}

impl Pickup {
    fn reaches(&self, at: Vec3) -> bool {
        let (x, z) = (at.x - self.at.x, at.z - self.at.z);
        f64::from((at.y - self.at.y).abs()) <= self.height
            && f64::from(Vec3::new(x, 0.0, z).length()) <= self.radius
    }

    fn lend(&mut self, tick: i64) {
        self.available = false;
        self.back = (self.respawn_ticks > 0).then(|| tick + self.respawn_ticks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Any(bool);

    impl Taker for Any {
        fn wants(&self, _gives: &Gives) -> bool {
            self.0
        }
    }

    fn pack(id: i64, respawn_ticks: i64) -> Pickup {
        Pickup {
            id,
            gives: Gives::Health(50.0),
            at: Vec3::new(0.0, 0.0, 0.0),
            radius: 1.0,
            height: 2.0,
            respawn_ticks,
            expires: None,
            wasteful: false,
            available: true,
            back: None,
        }
    }

    #[test]
    fn a_pack_goes_and_comes_back() {
        let mut all = Pickups::default();
        all.add(pack(1, 10));
        let here = Vec3::new(0.5, 1.0, 0.0);
        assert_eq!(all.under(0, here, &Any(false)), None);
        assert_eq!(all.under(0, here, &Any(true)), Some(0));
        all.take(0, 7, 100);
        all.sweep_out(100);
        assert_eq!(all.under(0, here, &Any(true)), None);
        all.respawn(109);
        assert!(!all.list[0].available);
        all.respawn(110);
        assert!(all.list[0].available);
        assert_eq!(
            all.picked,
            [Picked::Taken(1, 7, Gives::Health(50.0)), Picked::Back(1)]
        );
    }

    #[test]
    fn a_kill_drop_is_taken_once_or_runs_out() {
        let mut all = Pickups::default();
        all.add(pack(1, 0));
        all.add(Pickup {
            expires: Some(50),
            ..pack(2, 0)
        });
        all.take(0, 7, 20);
        all.sweep_out(20);
        assert_eq!(all.list.len(), 1);
        all.sweep_out(50);
        assert!(all.list.is_empty());
        assert_eq!(all.picked.last(), Some(&Picked::Expired(2)));
    }
}
