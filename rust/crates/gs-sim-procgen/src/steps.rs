//! The generator's own steps over a whole grid: cave noise, rooms by binary space partition, corridors
//! and scattered cells. Every number comes from the step's stream, in a fixed order, so one seed gives one map.

use crate::{FLOOR, SOLID, is_walkable};

/// A step's random stream.
pub trait Draw {
    /// The next number in `[0, 1)`.
    fn unit(&mut self) -> f64;

    /// The next whole number in `[lo, hi]`. Draws nothing when there is no choice.
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        if hi <= lo {
            return lo;
        }
        let span = i128::from(hi) - i128::from(lo) + 1;
        (i128::from(lo) + (self.unit() * span as f64) as i128 % span) as i64
    }
}

pub type Cell = (i32, i32);

/// A grid rectangle; its far edges are outside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn centre(self) -> Cell {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
}

/// Row-major cells with their size.
pub struct Grid {
    pub cells: Vec<u8>,
    pub width: i32,
    pub height: i32,
}

impl Grid {
    fn index(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return None;
        }
        Some(y as usize * self.width as usize + x as usize)
    }

    pub fn at(&self, x: i32, y: i32) -> u8 {
        self.index(x, y)
            .and_then(|i| self.cells.get(i).copied())
            .unwrap_or(SOLID)
    }

    fn put(&mut self, x: i32, y: i32, value: u8) {
        if let Some(cell) = self.index(x, y).and_then(|i| self.cells.get_mut(i)) {
            *cell = value;
        }
    }

    pub fn fill(&mut self, r: Rect, value: u8) {
        for y in r.y.max(0)..r.y.saturating_add(r.h).min(self.height) {
            for x in r.x.max(0)..r.x.saturating_add(r.w).min(self.width) {
                self.put(x, y, value);
            }
        }
    }
}

/// Every cell solid with a chance of `fill`: one draw a cell, the forced border's included.
pub fn noise(grid: &mut Grid, draw: &mut impl Draw, fill: f64, solid_border: bool) {
    for y in 0..grid.height {
        for x in 0..grid.width {
            let edge = x == 0 || y == 0 || x == grid.width - 1 || y == grid.height - 1;
            let solid = draw.unit() < fill || (solid_border && edge);
            grid.put(x, y, if solid { SOLID } else { FLOOR });
        }
    }
}

/// How an area is cut into rooms.
#[derive(Clone, Copy, Debug)]
pub struct Partition {
    pub min_leaf: i32,
    pub jitter: f64,
    pub margin: f64,
}

/// The rooms of the grid inside its border, in the order they are cut.
pub fn rooms(width: i32, height: i32, draw: &mut impl Draw, rule: Partition) -> Vec<Rect> {
    let mut leaves = Vec::new();
    let whole = Rect {
        x: 1,
        y: 1,
        w: width - 2,
        h: height - 2,
    };
    split(whole, draw, rule, &mut leaves, 0);
    leaves
        .into_iter()
        .map(|leaf| room_in(leaf, draw, rule.margin))
        .filter(|room| room.w >= 2 && room.h >= 2)
        .collect()
}

fn split(area: Rect, draw: &mut impl Draw, rule: Partition, out: &mut Vec<Rect>, depth: u32) {
    let least = rule.min_leaf.saturating_mul(2);
    // The depth cap too: a recursion that cannot end is a frozen game.
    if depth > 12 || (area.w < least && area.h < least) {
        out.push(area);
        return;
    }
    let across = area.w >= least && (area.h < least || area.w >= area.h);
    let extent = if across { area.w } else { area.h };
    let lo = (f64::from(extent) * (0.5 - rule.jitter)) as i64;
    let hi = (f64::from(extent) * (0.5 + rule.jitter)) as i64;
    let cut = (draw.range(lo, hi) as i32)
        .min(extent - rule.min_leaf)
        .max(rule.min_leaf);
    let (near, far) = if across {
        (
            Rect { w: cut, ..area },
            Rect {
                x: area.x + cut,
                w: area.w - cut,
                ..area
            },
        )
    } else {
        (
            Rect { h: cut, ..area },
            Rect {
                y: area.y + cut,
                h: area.h - cut,
                ..area
            },
        )
    };
    split(near, draw, rule, out, depth + 1);
    split(far, draw, rule, out, depth + 1);
}

/// A room inside `leaf` with at least one cell of wall on every side: two rooms flush against one leaf
/// edge would be one room.
fn room_in(leaf: Rect, draw: &mut impl Draw, margin: f64) -> Rect {
    let shrink_x = (f64::from(leaf.w) * (draw.unit() * margin)) as i32;
    let shrink_y = (f64::from(leaf.h) * (draw.unit() * margin)) as i32;
    Rect {
        x: leaf.x + 1 + shrink_x / 2,
        y: leaf.y + 1 + shrink_y / 2,
        w: (leaf.w - 2 - shrink_x).max(0),
        h: (leaf.h - 2 - shrink_y).max(0),
    }
}

pub fn distance_squared(a: Cell, b: Cell) -> i64 {
    let (dx, dy) = (
        i64::from(a.0) - i64::from(b.0),
        i64::from(a.1) - i64::from(b.1),
    );
    dx * dx + dy * dy
}

/// How corridors are cut.
#[derive(Clone, Copy, Debug)]
pub struct Corridors {
    pub extra_loops: i64,
    pub width: i32,
    pub elbow: bool,
    pub floor: u8,
}

/// Joins every centre by a spanning tree (Prim's, the cheapest corridor out of the joined set first),
/// then up to `extra_loops` more. Adds each pair to `links`.
pub fn connect(
    grid: &mut Grid,
    centres: &[Cell],
    links: &mut Vec<Cell>,
    draw: &mut impl Draw,
    rule: Corridors,
) {
    if centres.len() < 2 {
        return;
    }
    // The cheapest edge into each centre still outside, as (distance, from); ties go to the lower index.
    let mut edge: Vec<Option<(i64, usize)>> = centres
        .iter()
        .enumerate()
        .map(|(b, at)| (b != 0).then(|| (distance_squared(centres[0], *at), 0)))
        .collect();
    while let Some((_, a, b)) = edge
        .iter()
        .enumerate()
        .filter_map(|(b, e)| e.map(|(d, a)| (d, a, b)))
        .min()
    {
        edge[b] = None;
        for (other, e) in edge.iter_mut().enumerate() {
            if let Some(best) = e {
                *best = (*best).min((distance_squared(centres[b], centres[other]), b));
            }
        }
        links.push((a as i32, b as i32));
        carve(grid, centres[a], centres[b], draw, rule);
    }
    let last = centres.len() as i64 - 1;
    for _ in 0..rule.extra_loops {
        let a = draw.range(0, last) as usize;
        let b = draw.range(0, last) as usize;
        let pair = (a.min(b) as i32, a.max(b) as i32);
        if a == b || links.contains(&pair) || links.contains(&(pair.1, pair.0)) {
            continue;
        }
        links.push(pair);
        carve(grid, centres[a], centres[b], draw, rule);
    }
}

fn carve(grid: &mut Grid, from: Cell, to: Cell, draw: &mut impl Draw, rule: Corridors) {
    // Drawn for a straight corridor too, so the setting does not shift the later numbers.
    let first = draw.unit() < 0.5;
    let corner = match (rule.elbow, first) {
        (false, _) => from,
        (true, true) => (to.0, from.1),
        (true, false) => (from.0, to.1),
    };
    line(grid, from, corner, rule);
    line(grid, corner, to, rule);
}

fn line(grid: &mut Grid, from: Cell, to: Cell, rule: Corridors) {
    let half = rule.width / 2;
    let mut at = from;
    let mut guard = 0;
    while at != to && guard < 10_000 {
        brush(grid, at, half, rule.floor);
        if at.0 != to.0 {
            at.0 += (to.0 - at.0).signum();
        } else {
            at.1 += (to.1 - at.1).signum();
        }
        guard += 1;
    }
    brush(grid, to, half, rule.floor);
}

/// Leaves the border alone: a corridor through it is a player walking out of the world.
fn brush(grid: &mut Grid, at: Cell, half: i32, floor: u8) {
    for y in at.1 - half..=at.1 + half {
        for x in at.0 - half..=at.0 + half {
            if x > 0 && y > 0 && x < grid.width - 1 && y < grid.height - 1 {
                grid.put(x, y, floor);
            }
        }
    }
}

/// Up to `count` walkable cells, each at least `separation` from `taken` and from each other.
pub fn scatter(
    grid: &Grid,
    draw: &mut impl Draw,
    mut taken: Vec<Cell>,
    count: i64,
    attempts_each: i64,
    separation: i64,
) -> Vec<Cell> {
    let mut placed = Vec::new();
    let limit = separation.saturating_mul(separation);
    for _ in 0..count.saturating_mul(attempts_each) {
        if placed.len() as i64 >= count {
            break;
        }
        let x = draw.range(1, i64::from(grid.width - 2).max(1)) as i32;
        let y = draw.range(1, i64::from(grid.height - 2).max(1)) as i32;
        let cell = (x, y);
        if !is_walkable(grid.at(x, y))
            || (separation > 0
                && taken
                    .iter()
                    .any(|other| distance_squared(cell, *other) < limit))
        {
            continue;
        }
        taken.push(cell);
        placed.push(cell);
    }
    placed
}

/// `0..count` shuffled, Fisher-Yates downward.
pub fn shuffled(count: usize, draw: &mut impl Draw) -> Vec<usize> {
    let mut out: Vec<usize> = (0..count).collect();
    for i in (1..count).rev() {
        out.swap(i, draw.range(0, i as i64) as usize);
    }
    out
}

/// The room whose centre is furthest from the first room's; the lowest index on a tie.
pub fn furthest(rooms: &[Rect]) -> Option<usize> {
    let first = rooms.first()?.centre();
    let mut best = (0, -1);
    for (i, room) in rooms.iter().enumerate() {
        let d = distance_squared(room.centre(), first);
        if d > best.1 {
            best = (i, d);
        }
    }
    Some(best.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flood;

    struct Lcg(u64);

    impl Draw for Lcg {
        fn unit(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 11) as f64 / 9_007_199_254_740_992.0
        }
    }

    fn solid(width: i32, height: i32) -> Grid {
        Grid {
            cells: vec![SOLID; (width * height) as usize],
            width,
            height,
        }
    }

    #[test]
    fn joined_rooms_are_one_piece_inside_the_border() {
        for seed in 0..20 {
            let mut draw = Lcg(seed);
            let mut grid = solid(64, 48);
            let rule = Partition {
                min_leaf: 9,
                jitter: 0.2,
                margin: 0.25,
            };
            let found = rooms(64, 48, &mut draw, rule);
            assert!(found.len() >= 4);
            for room in &found {
                grid.fill(*room, FLOOR);
            }
            let centres: Vec<Cell> = found.iter().map(|r| r.centre()).collect();
            let mut links = Vec::new();
            let corridors = Corridors {
                extra_loops: 3,
                width: 1,
                elbow: true,
                floor: FLOOR,
            };
            connect(&mut grid, &centres, &mut links, &mut draw, corridors);
            assert!(links.len() >= centres.len() - 1);
            let (x, y) = centres[0];
            let reached = flood(&grid.cells, 64, 48, i64::from(x), i64::from(y));
            assert_eq!(reached.len(), crate::walkable(&grid.cells));
            assert!((0..64).all(|x| grid.at(x, 0) == SOLID && grid.at(x, 47) == SOLID));
        }
    }

    #[test]
    fn scattered_cells_keep_their_distance() {
        let mut grid = solid(32, 32);
        let inside = Rect {
            x: 1,
            y: 1,
            w: 30,
            h: 30,
        };
        grid.fill(inside, FLOOR);
        let cells = scatter(&grid, &mut Lcg(7), vec![(5, 5)], 10, 40, 4);
        assert_eq!(cells.len(), 10);
        for (i, a) in cells.iter().enumerate() {
            assert!(distance_squared(*a, (5, 5)) >= 16);
            assert!(cells[..i].iter().all(|b| distance_squared(*a, *b) >= 16));
        }
    }

    #[test]
    fn no_choice_draws_nothing() {
        let mut draw = Lcg(3);
        assert_eq!(draw.range(4, 4), 4);
        assert_eq!(draw.0, 3);
    }
}
