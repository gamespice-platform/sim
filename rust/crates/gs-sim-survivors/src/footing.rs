//! The safety net under every survivor: one who falls below the map's floor plane, or who pushes against the world
//! without moving, is put back on the last ground they stood on (Zombie Zone's `zz_footing.gd`).

use crate::Vec3;
use std::collections::{HashMap, HashSet, VecDeque};

/// Metres a sample must be from here to be clear of whatever held them.
const CLEAR: f32 = 1.0;

/// The `zz_footing_*` settings, and the map's two heights.
#[derive(Clone, Copy, Debug)]
pub struct Net {
    pub rescue_falls: bool,
    pub stuck_seconds: f64,
    pub sample_every: f64,
    pub sample_move: f64,
    pub keep: usize,
    pub progress: f64,
    /// Under the floor plane and not under the kill height is out of the map.
    pub plane: f64,
    pub kill: f64,
}

/// One survivor on one tick.
#[derive(Clone, Copy, Debug)]
pub struct Stance {
    pub feet: Vec3,
    /// How often the server has put this one somewhere.
    pub warps: i64,
    pub grounded: bool,
    /// Up and not held.
    pub free: bool,
    pub pushing: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    Fell,
    NotANumber,
    Stuck,
}

/// Put this one back; `None` when no sample is clear, and a spawn has to do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PutBack {
    pub why: Why,
    pub at: Option<Vec3>,
}

#[derive(Debug)]
struct Watch {
    safe: VecDeque<Vec3>,
    since: f64,
    stuck: f64,
    anchor: Vec3,
    warps: i64,
}

impl Watch {
    fn settle(&mut self, at: Vec3) {
        self.anchor = at;
        self.stuck = 0.0;
    }

    fn sample(&mut self, net: &Net, feet: Vec3, delta: f64) {
        self.since += delta;
        if self.since < net.sample_every {
            return;
        }
        let moved = self
            .safe
            .back()
            .is_none_or(|last| f64::from(last.distance_to(feet)) >= net.sample_move);
        if moved {
            self.since = 0.0;
            self.safe.push_back(feet);
            if self.safe.len() > net.keep {
                self.safe.pop_front();
            }
        }
    }

    /// The oldest clear sample: the newest may be the trap's own mouth.
    fn put_back(&mut self, net: &Net, why: Why, feet: Vec3) -> PutBack {
        self.stuck = 0.0;
        let at = self
            .safe
            .iter()
            .copied()
            .find(|p| p.distance_to(feet) >= CLEAR && !net.is_out(*p));
        PutBack { why, at }
    }
}

impl Net {
    pub fn is_out(&self, feet: Vec3) -> bool {
        f64::from(feet.y) < self.plane && f64::from(feet.y) >= self.kill
    }
}

/// What the net remembers of each survivor.
#[derive(Default, Debug)]
pub struct Footing {
    seen: HashMap<i64, Watch>,
}

impl Footing {
    /// Forgets everyone not in `here`.
    pub fn keep_only(&mut self, here: &HashSet<i64>) {
        self.seen.retain(|id, _| here.contains(id));
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }

    /// One survivor's tick; `Some` when they have to be put back.
    pub fn step(&mut self, net: &Net, id: i64, now: &Stance, delta: f64) -> Option<PutBack> {
        let feet = now.feet;
        let watch = self.seen.entry(id).or_insert_with(|| Watch {
            safe: VecDeque::new(),
            since: 0.0,
            stuck: 0.0,
            anchor: feet,
            warps: now.warps,
        });
        // Put somewhere (a rescue, a respawn): the watch starts over.
        if now.warps != watch.warps {
            watch.warps = now.warps;
            watch.settle(feet);
        }
        if !(feet.x.is_finite() && feet.y.is_finite() && feet.z.is_finite()) {
            return Some(watch.put_back(net, Why::NotANumber, feet));
        }
        if net.rescue_falls && net.is_out(feet) {
            return Some(watch.put_back(net, Why::Fell, feet));
        }
        if now.grounded {
            watch.sample(net, feet, delta);
        } else {
            watch.since += delta;
        }
        let (east, south) = (feet.x - watch.anchor.x, feet.z - watch.anchor.z);
        let gone = (east * east + south * south).sqrt();
        if net.stuck_seconds <= 0.0 || !now.free || !now.pushing || f64::from(gone) > net.progress {
            watch.settle(feet);
            return None;
        }
        watch.stuck += delta;
        (watch.stuck >= net.stuck_seconds).then(|| watch.put_back(net, Why::Stuck, feet))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NET: Net = Net {
        rescue_falls: true,
        stuck_seconds: 2.0,
        sample_every: 1.0,
        sample_move: 1.5,
        keep: 2,
        progress: 0.6,
        plane: -4.0,
        kill: -30.0,
    };

    fn at(x: f32, y: f32) -> Stance {
        Stance {
            feet: Vec3::new(x, y, 0.0),
            warps: 0,
            grounded: true,
            free: true,
            pushing: true,
        }
    }

    fn walked() -> Footing {
        let mut footing = Footing::default();
        for x in 0..4 {
            assert_eq!(footing.step(&NET, 1, &at(x as f32 * 2.0, 0.0), 1.0), None);
        }
        footing
    }

    #[test]
    fn a_faller_goes_back_to_the_oldest_sample_kept() {
        let back = walked().step(&NET, 1, &at(6.0, -5.0), 1.0).unwrap();
        assert_eq!(back.why, Why::Fell);
        assert_eq!(back.at, Some(Vec3::new(4.0, 0.0, 0.0)));
        assert_eq!(walked().step(&NET, 1, &at(6.0, -31.0), 0.1), None);
    }

    #[test]
    fn pressing_into_a_wall_is_stuck_until_moved_by_someone_else() {
        let mut footing = walked();
        assert_eq!(footing.step(&NET, 1, &at(6.1, 0.0), 1.0), None);
        let warped = Stance {
            warps: 1,
            ..at(6.1, 0.0)
        };
        assert_eq!(footing.step(&NET, 1, &warped, 1.0), None);
        assert_eq!(
            footing.step(&NET, 1, &warped, 1.0).map(|b| b.why),
            Some(Why::Stuck)
        );
    }

    #[test]
    fn nobody_known_and_not_a_number_has_only_a_spawn() {
        let back = Footing::default().step(&NET, 1, &at(f32::NAN, 0.0), 1.0);
        assert_eq!(
            back,
            Some(PutBack {
                why: Why::NotANumber,
                at: None
            })
        );
    }
}
