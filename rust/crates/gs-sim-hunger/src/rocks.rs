//! The level's round blocks asked questions: is this spot free, how deep is a body in the rock,
//! which cells can be walked. Word for word the game's own layout maths.

use crate::{Bounds, Rules, V2};

/// A block: where it is and how wide.
pub type Rock = (V2, f32);

/// How deep a body may be in a rock and still count as free, in units.
pub const WEDGED_DEPTH: f64 = 1.0;

const UNREACHED: usize = usize::MAX;

/// Whether a body of `radius` at `at` overlaps any rock.
pub fn blocked(at: V2, radius: f64, rocks: &[Rock]) -> bool {
    rocks.iter().any(|&(centre, wide)| {
        let clearance = f64::from(wide) + radius;
        let away = at.minus(centre);
        f64::from(away.dot(away)) < clearance * clearance
    })
}

/// `at` pushed out of one rock, or nothing when it is clear of it.
fn pushed_out(at: V2, radius: f64, rock: Rock) -> Option<V2> {
    let clearance = f64::from(rock.1) + radius;
    let away = at.minus(rock.0);
    let distance = f64::from(away.length());
    if distance >= clearance {
        return None;
    }
    let normal = if distance > 0.001 {
        away.over(distance)
    } else {
        V2::RIGHT
    };
    Some(rock.0.plus(normal.times(clearance)))
}

/// `at` pushed out of every rock in turn, and whether any touched it.
pub fn push_out(at: V2, radius: f64, rocks: &[Rock]) -> (V2, bool) {
    let mut here = at;
    let mut hit = false;
    for &rock in rocks {
        if let Some(moved) = pushed_out(here, radius, rock) {
            here = moved;
            hit = true;
        }
    }
    (here, hit)
}

/// The deepest overlap with any rock, zero when clear.
pub fn depth(at: V2, radius: f64, rocks: &[Rock]) -> f64 {
    rocks.iter().fold(0.0_f64, |deepest, &(centre, wide)| {
        let here = f64::from(wide) + radius - f64::from(at.minus(centre).length());
        if here > deepest { here } else { deepest }
    })
}

/// The nearest free spot found by pushing out of the rocks and back into the arena.
pub fn nearest_clear(at: V2, radius: f64, bounds: Bounds, rocks: &[Rock]) -> V2 {
    let mut here = at;
    for _ in 0..12 {
        let (pushed, hit) = push_out(here, radius, rocks);
        here = bounds.clamp(pushed, radius);
        if !hit {
            break;
        }
    }
    here
}

/// Whether a body of `radius` can go straight from `from` to `to`, looked at every `step`.
pub fn clear_line(from: V2, to: V2, radius: f64, step: f64, rocks: &[Rock]) -> bool {
    let steps = ((f64::from(from.minus(to).length()) / step).ceil() as i64).max(1);
    (0..=steps).all(|index| {
        let share = index as f64 / steps as f64;
        !blocked(from.plus(to.minus(from).times(share)), radius, rocks)
    })
}

/// How far a body stays in a rock after it has been pushed out and held in the arena.
pub fn wedged_depth(at: V2, radius: f64, arena: Bounds, rocks: &[Rock]) -> f64 {
    let (pushed, _) = push_out(at, radius, rocks);
    depth(arena.clamp(pushed, radius), radius, rocks)
}

/// The most of `wanted` that a body of mass `now` can grow to where it stands.
pub fn mass_that_fits(
    at: V2,
    now: f64,
    wanted: f64,
    rules: &Rules,
    arena: Bounds,
    rocks: &[Rock],
) -> f64 {
    let wedged = |mass: f64| wedged_depth(at, rules.radius_for(mass), arena, rocks) > WEDGED_DEPTH;
    if !wedged(wanted) {
        return wanted;
    }
    if wedged(now) {
        return now;
    }
    let (mut low, mut high) = (now, wanted);
    for _ in 0..12 {
        let middle = (low + high) * 0.5;
        if wedged(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    low
}

/// The arena as a grid of cells, and the biggest connected part of it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Region {
    pub columns: i64,
    pub rows: i64,
    /// One byte a cell: 1 where the region is.
    pub seen: Vec<u8>,
    pub reached: i64,
    pub free: i64,
}

struct Cells<'a> {
    at: V2,
    cell: f64,
    radius: f64,
    columns: usize,
    rows: usize,
    free: Vec<bool>,
    rocks: &'a [Rock],
}

impl Cells<'_> {
    fn centre(&self, index: usize) -> V2 {
        let across = ((index % self.columns) as f64 + 0.5) * self.cell;
        let down = ((index / self.columns) as f64 + 0.5) * self.cell;
        self.at.plus(V2::new(across as f32, down as f32))
    }

    /// Whether a body in `index` can step by (`right`, `down`), and to which cell.
    fn step(&self, index: usize, right: i64, down: i64) -> Option<usize> {
        let (column, row) = (index % self.columns, index / self.columns);
        let to_column = column.checked_add_signed(right as isize)?;
        let to_row = row.checked_add_signed(down as isize)?;
        if to_column >= self.columns || to_row >= self.rows {
            return None;
        }
        let next = to_row * self.columns + to_column;
        if !self.free[next] {
            return None;
        }
        if right == 0 || down == 0 {
            return Some(next);
        }
        let open = self.free[row * self.columns + to_column]
            || self.free[to_row * self.columns + column]
            || !blocked(
                self.centre(index).plus(self.centre(next)).times(0.5),
                self.radius,
                self.rocks,
            );
        open.then_some(next)
    }
}

const STEPS: [(i64, i64); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

/// The biggest connected free part of the arena for a body of `radius`, in cells of `cell`.
/// `at` and `size` are the arena's rectangle as the engine holds it.
pub fn main_region(at: V2, size: V2, radius: f64, cell: f64, rocks: &[Rock]) -> Region {
    let columns = (f64::from(size.x) / cell).floor().max(0.0) as usize;
    let rows = (f64::from(size.y) / cell).floor().max(0.0) as usize;
    let mut cells = Cells {
        at,
        cell,
        radius,
        columns,
        rows,
        free: vec![false; columns * rows],
        rocks,
    };
    // Rect2.grow(-radius), then has_point.
    let by = (-radius) as f32;
    let low = V2::new(at.x - by, at.y - by);
    let high = V2::new(low.x + (size.x + by * 2.0), low.y + (size.y + by * 2.0));
    for index in 0..cells.free.len() {
        let here = cells.centre(index);
        let inside = here.x >= low.x && here.y >= low.y && here.x < high.x && here.y < high.y;
        cells.free[index] = inside && !blocked(here, radius, rocks);
    }
    let total = cells.free.iter().filter(|&&free| free).count();

    let mut part = vec![UNREACHED; cells.free.len()];
    let (mut best, mut best_count) = (UNREACHED, 0_usize);
    let mut waiting = Vec::new();
    for start in 0..cells.free.len() {
        if !cells.free[start] || part[start] != UNREACHED {
            continue;
        }
        part[start] = start;
        waiting.push(start);
        let mut count = 0;
        while let Some(index) = waiting.pop() {
            count += 1;
            for (right, down) in STEPS {
                if let Some(next) = cells.step(index, right, down)
                    && part[next] == UNREACHED
                {
                    part[next] = start;
                    waiting.push(next);
                }
            }
        }
        if count > best_count {
            (best, best_count) = (start, count);
        }
        if best_count * 2 > total {
            break;
        }
    }
    Region {
        columns: columns as i64,
        rows: rows as i64,
        seen: part
            .iter()
            .map(|&from| u8::from(best_count > 0 && from == best))
            .collect(),
        reached: best_count as i64,
        free: total as i64,
    }
}

/// The hunters' walking grid: the free points in row order, and which of them join, as pairs of
/// indexes into the points. `at` and `size` are the arena's rectangle.
pub fn nav_grid(
    at: V2,
    size: V2,
    clearance: f64,
    spacing: f64,
    rocks: &[Rock],
) -> (Vec<V2>, Vec<(i32, i32)>) {
    let by = (-clearance) as f32;
    let corner = V2::new(at.x - by, at.y - by);
    let inner = V2::new(size.x + by * 2.0, size.y + by * 2.0);
    let columns = (f64::from(inner.x) / spacing).floor() as i64 + 1;
    let rows = (f64::from(inner.y) / spacing).floor() as i64 + 1;
    if columns <= 0 || rows <= 0 {
        return (Vec::new(), Vec::new());
    }
    let mut points = Vec::new();
    let mut index_at = vec![-1_i32; (columns * rows) as usize];
    for row in 0..rows {
        for column in 0..columns {
            let here = corner.plus(V2::new(column as f32, row as f32).times(spacing));
            if !blocked(here, clearance, rocks) {
                index_at[(row * columns + column) as usize] = points.len() as i32;
                points.push(here);
            }
        }
    }
    let mut joins = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            let here = index_at[(row * columns + column) as usize];
            if here < 0 {
                continue;
            }
            for (right, down) in [(1, 0), (0, 1), (1, 1), (-1, 1)] {
                let (to_column, to_row) = (column + right, row + down);
                if to_column < 0 || to_column >= columns || to_row >= rows {
                    continue;
                }
                let there = index_at[(to_row * columns + to_column) as usize];
                if there < 0 {
                    continue;
                }
                let (from, to) = (points[here as usize], points[there as usize]);
                if clear_line(from, to, clearance, spacing * 0.5, rocks) {
                    joins.push((here, there));
                }
            }
        }
    }
    (points, joins)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arena() -> Bounds {
        Bounds::new(V2::new(-100.0, -100.0), V2::new(200.0, 200.0))
    }

    #[test]
    fn a_body_is_blocked_only_while_it_overlaps() {
        let rocks = [(V2::ZERO, 10.0)];
        assert!(blocked(V2::new(14.0, 0.0), 5.0, &rocks));
        assert!(!blocked(V2::new(15.0, 0.0), 5.0, &rocks));
        assert_eq!(depth(V2::new(12.0, 0.0), 5.0, &rocks), 3.0);
        assert_eq!(depth(V2::new(20.0, 0.0), 5.0, &rocks), 0.0);
    }

    #[test]
    fn the_centre_of_a_rock_pushes_right() {
        let at = nearest_clear(V2::ZERO, 5.0, arena(), &[(V2::ZERO, 10.0)]);
        assert_eq!(at, V2::new(15.0, 0.0));
    }

    #[test]
    fn growth_stops_at_the_rocks() {
        // Two rocks 40 apart leave a radius of 20 between them.
        let rocks = [(V2::new(-30.0, 0.0), 10.0), (V2::new(30.0, 0.0), 10.0)];
        let narrow = Bounds::new(V2::new(-100.0, -20.0), V2::new(200.0, 40.0));
        let rules = Rules {
            base_radius: 4.0,
            radius_exponent: 0.5,
            ..Rules::default()
        };
        assert_eq!(
            mass_that_fits(V2::ZERO, 4.0, 9.0, &rules, narrow, &rocks),
            9.0
        );
        let most = mass_that_fits(V2::ZERO, 4.0, 400.0, &rules, narrow, &rocks);
        assert!(most > 4.0 && most < 400.0);
        assert!(wedged_depth(V2::ZERO, rules.radius_for(most), narrow, &rocks) <= WEDGED_DEPTH);
    }

    #[test]
    fn a_wall_leaves_the_bigger_side() {
        // A wall of rocks at x = 40 cuts the arena in two.
        let wall: Vec<Rock> = (-10..=10)
            .map(|row| (V2::new(40.0, row as f32 * 10.0), 10.0))
            .collect();
        let region = main_region(
            V2::new(-100.0, -100.0),
            V2::new(200.0, 200.0),
            5.0,
            10.0,
            &wall,
        );
        assert_eq!((region.columns, region.rows), (20, 20));
        assert!(region.reached > 0 && region.reached < region.free);
        let marked: i64 = region.seen.iter().map(|&cell| i64::from(cell)).sum();
        assert_eq!(marked, region.reached);
        // The left side is the bigger one: cell (5, 10) is in it, cell (17, 10) is not.
        assert_eq!(region.seen[10 * 20 + 5], 1);
        assert_eq!(region.seen[10 * 20 + 17], 0);
    }

    #[test]
    fn the_walking_grid_goes_round_a_rock() {
        let (at, size) = (V2::new(-100.0, -100.0), V2::new(200.0, 200.0));
        let (open, joins) = nav_grid(at, size, 10.0, 60.0, &[]);
        assert_eq!(open.len(), 16);
        assert_eq!(joins.len(), 12 + 12 + 9 + 9);
        let (fewer, _) = nav_grid(at, size, 10.0, 60.0, &[(V2::new(-30.0, -30.0), 5.0)]);
        assert_eq!(fewer.len(), 15);
    }
}
