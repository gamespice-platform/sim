//! How deep somebody stands in a map's water.

use gs_sim_math::Vec3;

/// `ZzPlayer.WaterLevel`, by value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum Level {
    None = 0,
    Feet = 1,
    Waist = 2,
    Eyes = 3,
}

/// The map's water, each box its low corner and its high one.
#[derive(Default)]
pub struct WaterBoxes {
    boxes: Vec<(Vec3, Vec3)>,
}

/// Over the feet a hand's breadth, where wading begins.
const ANKLE: Vec3 = Vec3::new(0.0, 0.1, 0.0);

impl WaterBoxes {
    /// Replaces the water with `(position, size)` boxes; the high corner is their `f32` sum, as `AABB.has_point`'s.
    pub fn load(&mut self, boxes: impl Iterator<Item = (Vec3, Vec3)>) {
        self.boxes.clear();
        self.boxes.extend(boxes.map(|(at, size)| (at, at + size)));
    }

    pub fn len(&self) -> usize {
        self.boxes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.boxes.is_empty()
    }

    fn any(&self, p: Vec3) -> bool {
        self.boxes.iter().any(|(lo, hi)| {
            let out =
                p.x < lo.x || p.y < lo.y || p.z < lo.z || p.x > hi.x || p.y > hi.y || p.z > hi.z;
            !out
        })
    }

    /// `ZzPlayer.level_at`: the deepest of the eyes, `waist` over the feet and the ankles that is under water.
    pub fn level(&self, feet: Vec3, eye: Vec3, waist: f64) -> Level {
        if self.any(eye) {
            Level::Eyes
        } else if self.any(feet + Vec3::new(0.0, waist as f32, 0.0)) {
            Level::Waist
        } else if self.any(feet + ANKLE) {
            Level::Feet
        } else {
            Level::None
        }
    }

    /// `ZzGame.water_pace_at`: 2 a metre deep, 1 over the ankles, 0 dry.
    pub fn depth(&self, feet: Vec3) -> i64 {
        if self.any(feet + Vec3::new(0.0, 1.0, 0.0)) {
            2
        } else {
            i64::from(self.any(feet + ANKLE))
        }
    }
}
