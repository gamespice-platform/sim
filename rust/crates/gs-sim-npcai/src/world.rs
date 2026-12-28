//! `GSNpcAiSounds` (the noises a brain hears) and `GSNpcAiHeatmap` (where players go), in the
//! script's order and precision: positions are engine `f32`, clocks and weights `f64`.

use std::collections::BTreeMap;

type Point = [f32; 3];

fn distance_squared(a: Point, b: Point) -> f32 {
    let (x, y, z) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    x * x + y * y + z * z
}

struct Sound<T> {
    id: i64,
    expires: f64,
    at: Point,
    radius: f64,
    item: T,
}

/// The sounds of one world, oldest first; ids rise along the list.
pub struct Board<T> {
    list: Vec<Sound<T>>,
}

impl<T> Default for Board<T> {
    fn default() -> Self {
        Self { list: Vec::new() }
    }
}

impl<T: Clone> Board<T> {
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        item: T,
        id: i64,
        now: f64,
        expires: f64,
        at: Point,
        radius: f64,
        capacity: usize,
    ) {
        self.list.retain(|s| s.expires >= now);
        self.list.push(Sound {
            id,
            expires,
            at,
            radius,
            item,
        });
        if self.list.len() > capacity {
            self.list.remove(0);
        }
    }

    pub fn audible(
        &self,
        at: Point,
        now: f64,
        hearing: f64,
        after: i64,
    ) -> impl Iterator<Item = &T> {
        let from = self.list.partition_point(|s| s.id <= after);
        self.list[from..]
            .iter()
            .filter(move |s| {
                let reach = s.radius * hearing.max(0.0);
                s.expires >= now && f64::from(distance_squared(at, s.at)) <= reach * reach
            })
            .map(|s| &s.item)
    }

    pub fn all(&self) -> impl Iterator<Item = &T> {
        self.list.iter().map(|s| &s.item)
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }
}

/// The grid a map's heat is measured on.
#[derive(Clone, Copy)]
pub struct Grid {
    pub cell: f64,
    pub half_life: f64,
}

impl Grid {
    fn cell_of(&self, at: Point) -> (i64, i64) {
        (
            (f64::from(at[0]) / self.cell).floor() as i64,
            (f64::from(at[2]) / self.cell).floor() as i64,
        )
    }

    fn centre_of(&self, cell: (i64, i64)) -> Point {
        [
            ((cell.0 as f64 + 0.5) * self.cell) as f32,
            0.0,
            ((cell.1 as f64 + 0.5) * self.cell) as f32,
        ]
    }

    fn decayed(&self, (weight, at): (f64, f64), now: f64) -> f64 {
        if self.half_life <= 0.0 || now <= at {
            return weight;
        }
        weight * 0.5f64.powf((now - at) / self.half_life)
    }
}

/// One channel: cell to (weight, when it was last added to).
#[derive(Default)]
pub struct Channel {
    cells: BTreeMap<(i64, i64), (f64, f64)>,
}

impl Channel {
    pub fn record(&mut self, grid: Grid, at: Point, now: f64, weight: f64, capacity: usize) {
        let key = grid.cell_of(at);
        let held = self.cells.get(&key).map_or(0.0, |&c| grid.decayed(c, now));
        self.cells.insert(key, (held + weight, now));
        if self.cells.len() > capacity {
            let coldest = self
                .cells
                .iter()
                .map(|(&k, &c)| (k, grid.decayed(c, now)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|c| c.0);
            if let Some(key) = coldest {
                self.cells.remove(&key);
            }
        }
    }

    pub fn value_at(&self, grid: Grid, at: Point, now: f64) -> f64 {
        self.cells
            .get(&grid.cell_of(at))
            .map_or(0.0, |&c| grid.decayed(c, now))
    }

    pub fn hottest(
        &self,
        grid: Grid,
        near: Point,
        radius: f64,
        now: f64,
        count: usize,
        minimum: f64,
    ) -> Vec<Point> {
        let radius_sq = radius * radius;
        let mut scored: Vec<(f64, Point)> = self
            .cells
            .iter()
            .filter_map(|(&key, &c)| {
                let centre = grid.centre_of(key);
                if f64::from(distance_squared(centre, [near[0], centre[1], near[2]])) > radius_sq {
                    return None;
                }
                let weight = grid.decayed(c, now);
                (weight >= minimum).then_some((weight, centre))
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.into_iter().take(count).map(|s| s.1).collect()
    }

    /// The sum of the directions to the hotter neighbouring cells, unit; zero with no gradient.
    pub fn flow_at(&self, grid: Grid, at: Point, now: f64) -> Point {
        let here = self.value_at(grid, at, now);
        let mut sum = [0.0f32; 3];
        for dx in -1..=1 {
            for dz in -1..=1 {
                if dx == 0 && dz == 0 {
                    continue;
                }
                let step = grid.cell as f32;
                let offset = [dx as f32 * step, 0.0, dz as f32 * step];
                let gain =
                    self.value_at(grid, [at[0] + offset[0], at[1], at[2] + offset[2]], now) - here;
                let length = offset[0].hypot(offset[2]);
                if gain > 0.0 && length > 0.0 {
                    sum[0] += offset[0] / length * gain as f32;
                    sum[2] += offset[2] / length * gain as f32;
                }
            }
        }
        let squared = sum[0] * sum[0] + sum[2] * sum[2];
        if squared <= 0.0001 {
            return [0.0; 3];
        }
        let length = squared.sqrt();
        [sum[0] / length, 0.0, sum[2] / length]
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// `[x, z, weight]` for each cell still worth a line, decayed to [param now].
    pub fn rows(&self, grid: Grid, now: f64) -> Vec<f64> {
        let mut out = Vec::new();
        for (&(x, z), &c) in &self.cells {
            let weight = grid.decayed(c, now);
            if weight >= 0.01 {
                out.extend([x as f64, z as f64, (weight / 0.001).round() * 0.001]);
            }
        }
        out
    }

    pub fn load(&mut self, rows: &[f64], now: f64) {
        for row in rows.as_chunks::<3>().0 {
            self.cells
                .insert((row[0] as i64, row[1] as i64), (row[2], now));
        }
    }
}
