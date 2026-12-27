//! Where precipitation stops: a square height map around the viewer of the highest static surface
//! over each cell, which GameSpice FX's weather shader tests its flakes against. This is the window
//! and its bookkeeping; the caller casts the rays.

/// Cells along one side of the map.
pub const CELLS: i32 = 256;
/// A cell with nothing over or under it.
pub const OPEN: f32 = -1.0e9;
/// The viewer may drift this share of the window from its centre before it is baked again.
const DRIFT: f32 = 0.25;
/// How far above the viewer a ray starts, metres.
const REACH: f32 = 60.0;

/// The mask being baked or last baked.
pub struct Roof {
    cell: f32,
    heights: Vec<f32>,
    first: (i32, i32),
    todo: Vec<u32>,
    next: usize,
    top: f32,
    centre: Option<(f32, f32)>,
}

impl Roof {
    /// A mask of square cells `cell` metres wide (at least 0.05).
    pub fn new(cell: f32) -> Self {
        Self {
            cell: cell.max(0.05),
            heights: Vec::new(),
            first: (0, 0),
            todo: Vec::new(),
            next: 0,
            top: 0.0,
            centre: None,
        }
    }

    /// The window's side in metres.
    pub fn span(&self) -> f32 {
        CELLS as f32 * self.cell
    }

    /// The world x and z of the window's low corner.
    pub fn origin(&self) -> (f32, f32) {
        (
            self.first.0 as f32 * self.cell,
            self.first.1 as f32 * self.cell,
        )
    }

    /// Whether rays are still to be cast.
    pub fn baking(&self) -> bool {
        self.next < self.todo.len()
    }

    /// Whether a new bake is due for a viewer at world `x`, `z`: none is running and there is no
    /// window yet or the viewer has drifted too far from its centre.
    pub fn stale(&self, x: f32, z: f32) -> bool {
        !self.baking()
            && self
                .centre
                .is_none_or(|(cx, cz)| (x - cx).hypot(z - cz) > self.span() * DRIFT)
    }

    /// Moves the window to the viewer and queues every cell the last finished bake does not cover,
    /// the rows nearest the viewer first.
    pub fn start(&mut self, x: f32, y: f32, z: f32) {
        let keep = self.centre.is_some() && !self.baking();
        let first = (
            (x / self.cell).floor() as i32 - CELLS / 2,
            (z / self.cell).floor() as i32 - CELLS / 2,
        );
        let moved = (first.0 - self.first.0, first.1 - self.first.1);
        let mut heights = vec![OPEN; (CELLS * CELLS) as usize];
        self.todo.clear();
        self.next = 0;
        for n in 0..CELLS {
            let row = CELLS / 2 + if n % 2 == 1 { -((n + 1) / 2) } else { n / 2 };
            for col in 0..CELLS {
                let at = (row * CELLS + col) as usize;
                let (ox, oz) = (col + moved.0, row + moved.1);
                if keep && (0..CELLS).contains(&ox) && (0..CELLS).contains(&oz) {
                    heights[at] = self.heights[(oz * CELLS + ox) as usize];
                } else {
                    self.todo.push(at as u32);
                }
            }
        }
        self.heights = heights;
        self.first = first;
        self.top = y + REACH;
        self.centre = Some((x, z));
    }

    /// The next ray to cast, straight down from `[x, top, z]` to `bottom`: `(x, top, z, bottom)`.
    pub fn ray(&self) -> Option<(f32, f32, f32, f32)> {
        let at = *self.todo.get(self.next)? as i32;
        let x = ((self.first.0 + at % CELLS) as f32 + 0.5) * self.cell;
        let z = ((self.first.1 + at / CELLS) as f32 + 0.5) * self.cell;
        Some((x, self.top, z, self.top - REACH * 4.0))
    }

    /// Writes what the ray [`Roof::ray`] gave has hit ([`OPEN`] for nothing) and moves on.
    pub fn put(&mut self, height: f32) {
        if let Some(&at) = self.todo.get(self.next) {
            self.heights[at as usize] = height;
            self.next += 1;
        }
    }

    /// The height at world `x`, `z`; [`OPEN`] outside the window.
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        let col = (x / self.cell).floor() as i32 - self.first.0;
        let row = (z / self.cell).floor() as i32 - self.first.1;
        if self.heights.is_empty() || !(0..CELLS).contains(&col) || !(0..CELLS).contains(&row) {
            return OPEN;
        }
        self.heights[(row * CELLS + col) as usize]
    }

    /// The heights, row by row along z; empty before the first bake.
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bake(roof: &mut Roof) -> usize {
        let mut rays = 0;
        while let Some((x, _, z, _)) = roof.ray() {
            roof.put(x * 1000.0 + z);
            rays += 1;
        }
        rays
    }

    #[test]
    fn every_cell_once_and_the_viewer_row_first() {
        let mut roof = Roof::new(0.5);
        assert!(roof.stale(10.0, 10.0));
        roof.start(10.0, 1.0, 10.0);
        let (_, top, z, _) = roof.ray().unwrap();
        assert_eq!((top, z), (61.0, 10.25));
        assert!(roof.baking() && !roof.stale(500.0, 0.0));
        assert_eq!(bake(&mut roof), 65536);
        assert!(roof.heights().iter().all(|h| *h != OPEN));
        assert_eq!(roof.height_at(10.1, 10.1), 10.25 * 1000.0 + 10.25);
        let edge = roof.span() / 2.0 - 0.25;
        assert!(roof.height_at(10.0, 10.0 - edge) != OPEN);
        assert!(roof.height_at(10.0, 10.0 + edge - 0.25) != OPEN);
        assert_eq!(roof.height_at(10.0, 10.0 + edge + 1.0), OPEN);
    }

    #[test]
    fn a_move_keeps_what_it_still_covers() {
        let mut roof = Roof::new(0.5);
        roof.start(0.0, 0.0, 0.0);
        bake(&mut roof);
        assert!(!roof.stale(10.0, 0.0) && roof.stale(40.0, 0.0));
        let old = roof.height_at(0.0, 0.0);
        roof.start(40.0, 0.0, 0.0);
        assert_eq!(roof.height_at(0.0, 0.0), old);
        assert_eq!(bake(&mut roof), 80 * 256);
    }

    #[test]
    fn an_unfinished_bake_is_not_kept() {
        let mut roof = Roof::new(1.0);
        roof.start(0.0, 0.0, 0.0);
        roof.put(1.0);
        roof.start(0.0, 0.0, 0.0);
        assert_eq!(bake(&mut roof), 65536);
    }
}
