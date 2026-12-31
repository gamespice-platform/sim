//! The loops over every cell of a generated map (GameSpice Procedural Generation's `GSProcGenCave`,
//! `GSProcGenDoc` and `GSProcGenValidate`). Cells are bytes, row-major; whole numbers only, so a seed
//! gives the script's own grid.

pub mod steps;

pub const SOLID: u8 = 0;
pub const FLOOR: u8 = 1;
pub const DOOR: u8 = 2;
pub const WATER: u8 = 3;

/// When a cell of a cave is solid after a smoothing pass, by how many of its eight neighbours are.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub birth: i64,
    pub death: i64,
    /// Whether the outermost cells are always solid.
    pub solid_border: bool,
}

pub fn is_walkable(cell: u8) -> bool {
    matches!(cell, FLOOR | DOOR | WATER)
}

/// Whether `cells` is a whole `width` by `height` grid.
pub fn fits(cells: &[u8], width: usize, height: usize) -> bool {
    width > 0 && height > 0 && width.checked_mul(height) == Some(cells.len())
}

/// How many of the eight cells round (`x`, `y`) are solid; past the edge counts as solid.
fn solid_neighbours(cells: &[u8], width: usize, height: usize, x: usize, y: usize) -> i64 {
    let mut n = 0;
    for ny in [y.checked_sub(1), Some(y), Some(y + 1)] {
        for nx in [x.checked_sub(1), Some(x), Some(x + 1)] {
            if (nx, ny) == (Some(x), Some(y)) {
                continue;
            }
            let open = match (nx, ny) {
                (Some(nx), Some(ny)) if nx < width && ny < height => {
                    cells[ny * width + nx] != SOLID
                }
                _ => false,
            };
            n += i64::from(!open);
        }
    }
    n
}

/// `cells` after `iterations` passes, each read from the one before it and never from itself.
pub fn smooth(
    cells: &[u8],
    width: usize,
    height: usize,
    iterations: usize,
    limits: Limits,
) -> Vec<u8> {
    let mut now = cells.to_vec();
    if !fits(cells, width, height) {
        return now;
    }
    let mut next = now.clone();
    for _ in 0..iterations {
        for y in 0..height {
            for x in 0..width {
                let n = solid_neighbours(&now, width, height, x, y);
                let was_solid = now[y * width + x] == SOLID;
                let edge = x == 0 || y == 0 || x == width - 1 || y == height - 1;
                let solid = (limits.solid_border && edge)
                    || n >= if was_solid {
                        limits.death
                    } else {
                        limits.birth
                    };
                next[y * width + x] = if solid { SOLID } else { FLOOR };
            }
        }
        std::mem::swap(&mut now, &mut next);
    }
    now
}

/// Every walkable cell reachable four ways from (`x`, `y`), in the order a breadth-first walk (right,
/// left, down, up) meets them. Empty from a wall or outside.
pub fn flood(cells: &[u8], width: usize, height: usize, x: i64, y: i64) -> Vec<i32> {
    let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
        return Vec::new();
    };
    if !fits(cells, width, height)
        || x >= width
        || y >= height
        || !is_walkable(cells[y * width + x])
    {
        return Vec::new();
    }
    let mut seen = vec![false; cells.len()];
    let mut queue = vec![y * width + x];
    seen[queue[0]] = true;
    let mut head = 0;
    while head < queue.len() {
        let at = queue[head];
        head += 1;
        let (x, y) = (at % width, at / width);
        let around = [
            (x + 1 < width).then(|| at + 1),
            (x > 0).then(|| at - 1),
            (y + 1 < height).then(|| at + width),
            (y > 0).then(|| at - width),
        ];
        for n in around.into_iter().flatten() {
            if !seen[n] && is_walkable(cells[n]) {
                seen[n] = true;
                queue.push(n);
            }
        }
    }
    queue.into_iter().map(|at| at as i32).collect()
}

pub fn walkable(cells: &[u8]) -> usize {
    cells.iter().filter(|c| is_walkable(**c)).count()
}

/// `cells` with every walkable cell that is not in `reached` made solid.
pub fn seal(cells: &[u8], reached: &[i32]) -> Vec<u8> {
    let mut keep = vec![false; cells.len()];
    for at in reached {
        if let Some(k) = usize::try_from(*at).ok().and_then(|at| keep.get_mut(at)) {
            *k = true;
        }
    }
    cells
        .iter()
        .zip(keep)
        .map(|(c, keep)| if is_walkable(*c) && !keep { SOLID } else { *c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        birth: 5,
        death: 4,
        solid_border: true,
    };

    #[test]
    fn a_lone_wall_melts_and_the_border_stands() {
        let mut cells = vec![FLOOR; 49];
        cells[24] = SOLID;
        let out = smooth(&cells, 7, 7, 1, LIMITS);
        assert_eq!(out[24], FLOOR);
        assert!((0..7).all(|x| out[x] == SOLID && out[42 + x] == SOLID));
        assert_eq!(walkable(&out), 25);
    }

    #[test]
    fn past_the_edge_is_solid_and_no_pass_changes_nothing() {
        let open = Limits {
            solid_border: false,
            ..LIMITS
        };
        // A corner has five neighbours outside, an edge three.
        let out = smooth(&[FLOOR; 9], 3, 3, 1, open);
        assert_eq!(out, [0, 1, 0, 1, 1, 1, 0, 1, 0]);
        assert_eq!(smooth(&[WATER; 9], 3, 3, 0, open), [WATER; 9]);
    }

    #[test]
    fn a_flood_walks_right_left_down_up_and_stops_at_walls() {
        let cells = [
            1, 1, 0, 1, //
            1, 3, 0, 2, //
            4, 1, 0, 1,
        ];
        assert_eq!(flood(&cells, 4, 3, 1, 1), [5, 4, 9, 1, 0]);
        assert!(flood(&cells, 4, 3, 2, 0).is_empty());
        assert!(flood(&cells, 4, 3, -1, 0).is_empty());
        assert!(flood(&cells, 4, 3, 4, 0).is_empty());
        assert!(flood(&cells, 5, 3, 0, 0).is_empty());
    }

    #[test]
    fn sealing_keeps_what_was_reached_and_leaves_hazards() {
        let cells = [
            1, 1, 0, 1, //
            1, 3, 0, 2, //
            4, 1, 0, 1,
        ];
        let reached = flood(&cells, 4, 3, 1, 1);
        assert_eq!(seal(&cells, &reached), [1, 1, 0, 0, 1, 3, 0, 0, 4, 1, 0, 0]);
        assert_eq!(walkable(&cells) - reached.len(), 3);
    }
}
