//! A map's static volume boxes (pushes, gravity, conveyors, pits, ladders, water) and, for a tick's
//! players at once, which of them stand clear of every box: a game skips its per-player volume
//! scripts for those. Bit for bit with the script reference (FC's `FcVolumePrefilter.clear_of_script`):
//! f32 math in the engine's order, `AABB.abs()`, then `position - below` and `end + above`, and
//! closed comparisons, so a point on a grown face counts as near.

pub mod bombs;
pub mod brushes;
pub mod covering;
pub mod scapes;
#[cfg(test)]
mod tests;

/// One axis-aligned box as `AABB.abs()` leaves it: a non-negative size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub position: [f32; 3],
    pub size: [f32; 3],
}

impl Bounds {
    /// From an engine AABB's position and size; a negative size is flipped as `AABB.abs()` does:
    /// `position + size.min(0)`, `size.abs()`.
    pub fn from_position_size(position: [f32; 3], size: [f32; 3]) -> Self {
        let mut p = position;
        let mut s = size;
        for a in 0..3 {
            p[a] = position[a] + size[a].min(0.0);
            s[a] = size[a].abs();
        }
        Self {
            position: p,
            size: s,
        }
    }

    /// Whether `point` lies in this box grown by `below` under its low corner and `above` over its
    /// high one, faces included.
    pub fn near(&self, point: [f32; 3], below: [f32; 3], above: [f32; 3]) -> bool {
        (0..3).all(|a| {
            let lo = self.position[a] - below[a];
            let hi = (self.position[a] + self.size[a]) + above[a];
            point[a] >= lo && point[a] <= hi
        })
    }
}

/// The volume boxes of one map.
#[derive(Clone, Debug, Default)]
pub struct VolumeSet {
    boxes: Vec<Bounds>,
    /// A caller's own bits a box, for [`VolumeSet::near_bits`]; 0 for a plain [`VolumeSet::add`].
    bits: Vec<i64>,
}

impl VolumeSet {
    pub fn clear(&mut self) {
        self.boxes.clear();
        self.bits.clear();
    }

    pub fn add(&mut self, b: Bounds) {
        self.add_masked(b, 0);
    }

    /// [`Self::add`] with `bits` that [`Self::near_bits`] reports.
    pub fn add_masked(&mut self, b: Bounds, bits: i64) {
        self.boxes.push(b);
        self.bits.push(bits);
    }

    /// The bits of every box `point` is near (see [`Bounds::near`]) or-ed together; every bit (-1) for a
    /// point that is not finite, so the caller's exact rules answer for it.
    pub fn near_bits(&self, point: [f32; 3], below: [f32; 3], above: [f32; 3]) -> i64 {
        if !point.iter().all(|c| c.is_finite()) {
            return -1;
        }
        self.boxes
            .iter()
            .zip(&self.bits)
            .filter(|(b, _)| b.near(point, below, above))
            .fold(0, |out, (_, bits)| out | bits)
    }

    pub fn len(&self) -> usize {
        self.boxes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.boxes.is_empty()
    }

    /// Whether `point` is near any box (see [`Bounds::near`]).
    pub fn near(&self, point: [f32; 3], below: [f32; 3], above: [f32; 3]) -> bool {
        self.boxes.iter().any(|b| b.near(point, below, above))
    }

    /// Whether `point` is finite and near no box.
    pub fn is_clear(&self, point: [f32; 3], below: [f32; 3], above: [f32; 3]) -> bool {
        point.iter().all(|c| c.is_finite()) && !self.near(point, below, above)
    }

    /// One byte per point: 1 when it is finite and near no box, else 0.
    pub fn clear_of(&self, points: &[[f32; 3]], below: [f32; 3], above: [f32; 3]) -> Vec<u8> {
        points
            .iter()
            .map(|p| u8::from(self.is_clear(*p, below, above)))
            .collect()
    }

    /// The indices, in order, of the boxes some upright column touches: feet at `feet`, `heights` tall
    /// (a face counts; a position that is no number touches every box).
    pub fn touched(&self, feet: &[[f32; 3]], heights: &[f32]) -> Vec<i32> {
        (0..self.boxes.len())
            .filter(|&i| {
                feet.iter()
                    .zip(heights)
                    .any(|(at, h)| column_hits(&self.boxes[i], at, *h, 0.0))
            })
            .map(|i| i as i32)
            .collect()
    }

    /// [`Self::touched`] with the columns that touch each box: for every touched box its index, how many
    /// columns touch it, then their indices in order.
    pub fn touched_columns(&self, feet: &[[f32; 3]], heights: &[f32]) -> Vec<i32> {
        self.touched_bodies(feet, heights, &[])
    }

    /// [`Self::touched_columns`] for bodies as wide as `radii` to each side; one without a radius is a line.
    pub fn touched_bodies(&self, feet: &[[f32; 3]], heights: &[f32], radii: &[f32]) -> Vec<i32> {
        let mut out = Vec::new();
        for (i, b) in self.boxes.iter().enumerate() {
            let head = out.len();
            out.extend([i as i32, 0]);
            for (k, (at, h)) in feet.iter().zip(heights).enumerate() {
                if column_hits(b, at, *h, radii.get(k).copied().unwrap_or(0.0)) {
                    out.push(k as i32);
                }
            }
            match out.len() - head - 2 {
                0 => out.truncate(head),
                n => out[head + 1] = n as i32,
            }
        }
        out
    }
}

/// Whether the column from `at` up `h` metres, `r` to each side, reaches the box.
fn column_hits(b: &Bounds, at: &[f32; 3], h: f32, r: f32) -> bool {
    let lo = b.position;
    let hi = [lo[0] + b.size[0], lo[1] + b.size[1], lo[2] + b.size[2]];
    !(at[0] + r < lo[0]
        || at[0] - r > hi[0]
        || at[2] + r < lo[2]
        || at[2] - r > hi[2]
        || at[1] > hi[1]
        || f64::from(at[1]) + f64::from(h) < f64::from(lo[1]))
}
