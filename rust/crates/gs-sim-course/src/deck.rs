//! The pieces of a course a tick asks about, to the bit of the script (mg-wipeout's `transform_of`, `carry`,
//! `supported` and its tile grids' `tile_*`): each piece one row written when the course is built, every answer a
//! pure function of a tick. Script floats stay `f64`; a vector's components are `f32`, as in the engine.

use gs_sim_math::{Vec3, Xform, clampf, lerp_f32, maxf};
use std::f64::consts::{PI, TAU};

use crate::{add, sub};

/// The capsule's radius, the slowest share of a speed a crossing is reckoned at, and the plan's slots.
const PLAYER_RADIUS: f64 = 0.35;
const TILE_SLOW: f64 = 0.9;
const TILE_WARN_SECONDS: f64 = 0.6;
const PLAN_RATE: f64 = 16.0;
const PLAN_SLOTS: usize = 128;

pub(crate) const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);

/// A grid of tiles that drop and come back, each on its own offset of one cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tiles {
    pub cols: i64,
    pub rows: i64,
    pub tile: f64,
    pub gap: f64,
    pub period: f64,
    pub down: f64,
    pub seed: i64,
}

/// What a piece does with a tick. `Other` keeps the course's own numbering and answers nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Other,
    /// A box that never moves.
    Box {
        size: Vec3,
    },
    /// A box whose top carries along -Z of its own yaw and pitch (degrees) at `speed`.
    Conveyor {
        size: Vec3,
        speed: f64,
        yaw: f64,
        pitch: f64,
    },
    Mover {
        size: Vec3,
        to: Vec3,
        period: f64,
        phase: f64,
    },
    Turntable {
        radius: f64,
        speed: f64,
        phase: f64,
    },
    Roller {
        speed: f64,
        phase: f64,
    },
    Seesaw {
        size: Vec3,
        amplitude: f64,
        period: f64,
        phase: f64,
    },
    Cylinder {
        radius: f64,
    },
    Ball {
        radius: f64,
    },
    Tiles(Tiles),
}

/// A piece: `frame` is where it stands (its yaw and its own origin; a mover's start).
#[derive(Clone, Copy, Debug)]
struct Piece {
    kind: Kind,
    frame: Xform,
    inverse: Xform,
}

/// How a runner crosses tiles, as the script takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    pub approach: f64,
    pub tile: f64,
    pub start_delay: f64,
    /// 0..1: how much of the slow speed and the margin is held to.
    pub slack: f64,
    pub margin_seconds: f64,
}

/// A cell of a grid: the piece it belongs to, its row and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub piece: usize,
    pub row: i64,
    pub col: i64,
}

/// A tile whose drawing changes: its index, whether it is down, and how near to dropping (0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub tile: i64,
    pub down: bool,
    pub warning: f64,
}

#[inline]
pub(crate) fn deg_to_rad(d: f64) -> f64 {
    d * (PI / 180.0)
}

/// The engine's `Math::fposmod`.
#[inline]
pub(crate) fn fposmod(x: f64, y: f64) -> f64 {
    let mut value = x % y;
    if (value < 0.0 && y > 0.0) || (value > 0.0 && y < 0.0) {
        value += y;
    }
    value + 0.0
}

/// `Vector2(x, z).length()`.
#[inline]
fn flat(x: f64, z: f64) -> f64 {
    let (x, z) = (x as f32, z as f32);
    f64::from((x * x + z * z).sqrt())
}

/// The script's `_mix`: a small hash, the same on every platform.
fn mix(value: i64) -> i64 {
    const MASK: i64 = 0x7fff_ffff;
    let x = (value ^ 0x5bd1_e995) & MASK;
    let x = ((x >> 15) ^ x).wrapping_mul(0x2c1b_3c6d) & MASK;
    let x = ((x >> 12) ^ x).wrapping_mul(0x297a_2d39) & MASK;
    ((x >> 15) ^ x) & MASK
}

impl Tiles {
    #[inline]
    fn pitch(&self) -> f64 {
        self.tile + self.gap
    }

    /// Where the middle of `index` of `count` is along its axis.
    #[inline]
    fn middle(&self, index: i64, count: i64) -> f64 {
        (index as f64 - (count - 1) as f64 * 0.5) * self.pitch()
    }

    /// The row or column `along` an axis falls in, in range or not.
    #[inline]
    fn nearest(&self, along: f32, count: i64) -> i64 {
        (f64::from(along) / self.pitch() + (count - 1) as f64 * 0.5).round() as i64
    }

    /// Where tile `index` is in its cycle: it drops at 0 and comes back at `down`.
    pub fn cycle(&self, index: i64, t: f64) -> f64 {
        let hash = mix(self
            .seed
            .wrapping_mul(7919)
            .wrapping_add(index.wrapping_mul(104_729)));
        let offset = (hash % 1000) as f64 / 1000.0;
        fposmod(t / self.period + offset, 1.0)
    }

    pub fn is_down(&self, index: i64, t: f64) -> bool {
        self.cycle(index, t) < self.down
    }

    pub fn warning(&self, index: i64, t: f64) -> f64 {
        let warn = clampf(TILE_WARN_SECONDS / self.period, 0.0, 0.5);
        let cycle = self.cycle(index, t);
        if cycle < self.down || cycle < 1.0 - warn {
            return 0.0;
        }
        (cycle - (1.0 - warn)) / maxf(warn, 0.0001)
    }

    fn up_over(&self, index: i64, from: f64, until: f64) -> bool {
        let cycle = self.cycle(index, from);
        if cycle < self.down {
            return false;
        }
        (1.0 - cycle) * self.period > until - from
    }

    /// Marks every slot from `arrive` seconds after `now` for as long as the tile stays up after it.
    fn stand(&self, index: i64, standing: &mut [u8; PLAN_SLOTS], arrive: f64, now: f64) {
        let dt = 1.0 / PLAN_RATE;
        let from = ((arrive / dt).ceil() as i64).max(0) as usize;
        if from >= PLAN_SLOTS {
            return;
        }
        let cycle = self.cycle(index, now + from as f64 * dt);
        if cycle < self.down {
            return;
        }
        let up_for = ((1.0 - cycle) * self.period / dt) as i64;
        let until = from
            .saturating_add(usize::try_from(up_for).unwrap_or(0))
            .min(PLAN_SLOTS);
        if until > from {
            for slot in &mut standing[from..until] {
                *slot = (*slot).max(1);
            }
            standing[from] = 2;
        }
    }
}

/// The rows a crossing still has to take: the first one, the way they run, how many, and the column.
struct Rows {
    first: i64,
    step: i64,
    count: i64,
    col: i64,
}

impl Rows {
    fn tile(&self, grid: &Tiles, i: i64) -> i64 {
        (self.first + i * self.step) * grid.cols + self.col
    }
}

/// The script's `_tile_cross_rows`: carries the slots a runner can be standing in from row to row.
fn cross_rows(
    grid: &Tiles,
    rows: &Rows,
    mut standing: [u8; PLAN_SLOTS],
    now: f64,
    pace: &Pace,
) -> bool {
    let slow = 1.0 + (TILE_SLOW - 1.0) * pace.slack;
    let margin = pace.margin_seconds * pace.slack;
    let pitch = grid.pitch();
    let half = grid.tile * 0.5;
    let dt = 1.0 / PLAN_RATE;
    let to_next_fast = maxf(pitch - half - PLAYER_RADIUS - 0.6, 0.0) / pace.tile;

    for i in 0..rows.count {
        let here = rows.tile(grid, i);
        let mut next = [0u8; PLAN_SLOTS];
        let mut any = false;
        for (k, stood) in standing.iter().enumerate().filter(|(_, s)| **s != 0) {
            let t = now + k as f64 * dt;
            let delay = if *stood == 2 { 0.0 } else { pace.start_delay };
            let off_slow = delay + (half + PLAYER_RADIUS) / (pace.tile * slow);
            let to_mid_slow = delay + pitch / (pace.tile * slow);
            if !grid.up_over(here, t, t + off_slow + margin) {
                continue;
            }
            if i == rows.count - 1 {
                return true;
            }
            let onto = rows.tile(grid, i + 1);
            if !grid.up_over(onto, t + to_next_fast - margin, t + to_mid_slow + margin) {
                continue;
            }
            any = true;
            grid.stand(onto, &mut next, k as f64 * dt + to_mid_slow, now);
        }
        if !any {
            return false;
        }
        standing = next;
    }
    false
}

/// A course's pieces, numbered as the script numbers them.
#[derive(Clone, Debug)]
pub struct Deck {
    pieces: Vec<Piece>,
    tick_rate: i64,
    /// What each tile was last drawn as: bit 0 down, bit 1 warned, 255 not drawn yet. By piece.
    drawn: Vec<Vec<u8>>,
}

impl Default for Deck {
    fn default() -> Self {
        Self {
            pieces: Vec::new(),
            tick_rate: 64,
            drawn: Vec::new(),
        }
    }
}

impl Deck {
    pub fn clear(&mut self) {
        self.pieces.clear();
        self.drawn.clear();
    }

    pub fn set_tick_rate(&mut self, rate: i64) {
        self.tick_rate = rate;
    }

    pub fn count(&self) -> usize {
        self.pieces.len()
    }

    pub fn add(&mut self, kind: Kind, frame: Xform) {
        self.pieces.push(Piece {
            kind,
            frame,
            inverse: frame.affine_inverse(),
        });
        self.drawn.push(Vec::new());
    }

    fn rate(&self) -> f64 {
        self.tick_rate.max(1) as f64
    }

    fn seconds(&self, tick: i64) -> f64 {
        tick as f64 / self.rate()
    }

    fn grid(&self, piece: usize) -> Option<(&Tiles, &Piece)> {
        let p = self.pieces.get(piece)?;
        match &p.kind {
            Kind::Tiles(grid) => Some((grid, p)),
            _ => None,
        }
    }

    /// Whether tile `tile` of a grid started its warning between two times.
    pub fn tile_began_warning(&self, piece: usize, tile: i64, before: f64, now: f64) -> bool {
        self.grid(piece)
            .is_some_and(|(g, _)| g.warning(tile, before) <= 0.0 && g.warning(tile, now) > 0.0)
    }

    /// Where a piece is at `t` seconds: a still one where it was built. None past the last piece.
    pub fn transform_at(&self, piece: usize, t: f64) -> Option<Xform> {
        self.pieces.get(piece).map(|p| p.at(t))
    }

    /// How far a piece moves a point standing at `at` between `tick` and the next.
    pub fn carry(&self, piece: usize, at: Vec3, tick: i64) -> Vec3 {
        let Some(p) = self.pieces.get(piece) else {
            return Vec3::default();
        };
        let dt = 1.0 / self.rate();
        let t = tick as f64 * dt;
        match p.kind {
            Kind::Conveyor {
                speed, yaw, pitch, ..
            } => {
                let turn = Xform::from_axis_angle(UP, deg_to_rad(yaw) as f32);
                let tilt = Xform::from_axis_angle(RIGHT, deg_to_rad(pitch) as f32);
                turn.mul(&tilt)
                    .basis_xform(Vec3::new(0.0, 0.0, (-speed * dt) as f32))
            }
            Kind::Mover { .. }
            | Kind::Turntable { .. }
            | Kind::Roller { .. }
            | Kind::Seesaw { .. } => {
                let step = p.at(t + dt).mul(&p.at(t).affine_inverse());
                sub(step.xform(at), at)
            }
            _ => Vec3::default(),
        }
    }

    /// Whether something solid is under `point` on `tick`.
    pub fn supported(&self, point: Vec3, tick: i64) -> bool {
        let t = self.seconds(tick);
        self.pieces.iter().any(|p| p.supports(point, t))
    }

    /// The first grid with a cell under `point`, and the cell.
    pub fn tile_cell(&self, point: Vec3) -> Option<Cell> {
        self.pieces.iter().enumerate().find_map(|(piece, p)| {
            let Kind::Tiles(grid) = &p.kind else {
                return None;
            };
            let (row, col) = p.cell(grid, point)?;
            Some(Cell { piece, row, col })
        })
    }

    /// The offsets from `point` to the middle of every column of the grid under it, nearest first.
    pub fn tile_columns(&self, point: Vec3) -> Vec<Vec3> {
        for p in &self.pieces {
            let Kind::Tiles(grid) = &p.kind else {
                continue;
            };
            let local = p.inverse.xform(point);
            let row = grid.nearest(local.z, grid.rows);
            if row < 0
                || row >= grid.rows
                || f64::from(local.y).abs() > 3.0
                || f64::from(local.x).abs() > grid.cols as f64 * grid.pitch() * 0.5 + 0.5
            {
                continue;
            }
            let mut out: Vec<Vec3> = (0..grid.cols)
                .map(|col| p.shift(grid, local, col))
                .collect();
            out.sort_by(|a, b| a.length().total_cmp(&b.length()));
            return out;
        }
        Vec::new()
    }

    /// The offset across a grid from `point` to the middle of column `col`; zero for a piece that is no grid.
    pub fn tile_shift(&self, piece: usize, point: Vec3, col: i64) -> Vec3 {
        self.grid(piece).map_or(Vec3::default(), |(grid, p)| {
            p.shift(grid, p.inverse.xform(point), col)
        })
    }

    /// Whether a runner at `from`, setting off on `tick` for the tile at `to`, can cross every row to the far side.
    pub fn crossing_clear(&self, from: Vec3, to: Vec3, tick: i64, line: Vec3, pace: &Pace) -> bool {
        let slow = 1.0 + (TILE_SLOW - 1.0) * pace.slack;
        let margin = pace.margin_seconds * pace.slack;
        let Some(target) = self.tile_cell(to) else {
            return self.supported(to, tick);
        };
        let Some((grid, p)) = self.grid(target.piece) else {
            return false;
        };
        let local_from = p.inverse.xform(from);
        let pitch = grid.pitch();
        let col = target.col;

        let line_z = f64::from(p.inverse.basis_xform(line).z);
        let forward = if line_z.abs() > 0.01 {
            line_z > 0.0
        } else {
            grid.middle(target.row, grid.rows) > f64::from(local_from.z)
        };
        let step: i64 = if forward { 1 } else { -1 };
        let way = step as f64;
        let along = f64::from(local_from.z) * way;
        let here = grid.nearest(local_from.z, grid.rows);
        let on_tile = here >= 0
            && here < grid.rows
            && (along - grid.middle(here, grid.rows) * way).abs() <= pitch * 0.5;

        let rows = Rows {
            first: target.row,
            step,
            count: if forward {
                grid.rows - target.row
            } else {
                target.row + 1
            },
            col,
        };
        let now = self.seconds(tick);
        let half = grid.tile * 0.5;

        // The first leg: setting off now for the middle of the target row.
        let middle = grid.middle(target.row, grid.rows) * way;
        let near = middle - half;
        let across = if on_tile {
            0.0
        } else {
            (f64::from(local_from.x) - grid.middle(col, grid.cols)).abs()
        };
        let walked = if on_tile {
            0.0
        } else {
            flat(maxf(near - along, 0.0), across)
        };
        let speed_on = if on_tile { pace.tile } else { pace.approach };
        let mut fast_on = now + flat(maxf(near - PLAYER_RADIUS - along, 0.0), across) / speed_on;
        let slow_mid = now
            + pace.start_delay
            + walked / (pace.approach * slow)
            + maxf(middle - maxf(near, along), 0.0) / (pace.tile * slow);

        if on_tile && here != target.row {
            let leaves = grid.middle(here, grid.rows) * way + half + PLAYER_RADIUS;
            let off = now + pace.start_delay + maxf(leaves - along, 0.0) / (pace.tile * slow);
            if !grid.up_over(here * grid.cols + col, now, off + margin) {
                return false;
            }
        } else if on_tile {
            fast_on = now;
        }

        let first = rows.tile(grid, 0);
        if !grid.up_over(first, fast_on - margin, slow_mid + margin) {
            return false;
        }
        let mut standing = [0u8; PLAN_SLOTS];
        grid.stand(first, &mut standing, slow_mid - now, now);
        cross_rows(grid, &rows, standing, now, pace)
    }

    /// Whether column `col` of a grid can be crossed at any sixteenth of a second of its period.
    pub fn column_crossable(
        &self,
        piece: usize,
        col: i64,
        from: Vec3,
        to: Vec3,
        line: Vec3,
        pace: &Pace,
    ) -> bool {
        let Some((grid, _)) = self.grid(piece) else {
            return false;
        };
        let lined = add(from, self.tile_shift(piece, from, col));
        let there = add(to, self.tile_shift(piece, to, col));
        let steps = ((grid.period * PLAN_RATE) as i64).max(1);
        (0..steps).any(|step| {
            let tick = (step as f64 / PLAN_RATE * self.tick_rate as f64) as i64;
            self.crossing_clear(lined, there, tick, line, pace)
        })
    }

    /// Whether tile `sub` of a grid is about to drop, or will have in a third of a second.
    pub fn tile_dropping(&self, piece: usize, sub: i64, tick: i64) -> bool {
        let t = self.seconds(tick);
        self.grid(piece)
            .is_some_and(|(grid, _)| grid.warning(sub, t) > 0.0 || grid.is_down(sub, t + 0.3))
    }

    /// The tiles of a grid to draw again at `t`: those that dropped, came back, are warning or just stopped.
    /// The first ask after a build answers every one.
    pub fn tiles_changed(&mut self, piece: usize, t: f64) -> Vec<Change> {
        let Some((grid, _)) = self.grid(piece) else {
            return Vec::new();
        };
        let grid = *grid;
        let count = grid.cols.saturating_mul(grid.rows).max(0);
        let drawn = &mut self.drawn[piece];
        drawn.resize(count as usize, 255);
        let mut out = Vec::new();
        for (tile, was) in (0..count).zip(drawn.iter_mut()) {
            let down = grid.is_down(tile, t);
            let warning = grid.warning(tile, t);
            let state = u8::from(down) | (u8::from(warning > 0.0) << 1);
            if state != *was || warning > 0.0 {
                *was = state;
                out.push(Change {
                    tile,
                    down,
                    warning,
                });
            }
        }
        out
    }
}

impl Piece {
    fn turned(&self, axis: Vec3, angle: f64) -> Xform {
        let mut out = self.frame.mul(&Xform::from_axis_angle(axis, angle as f32));
        out.origin = self.frame.origin;
        out
    }

    fn at(&self, t: f64) -> Xform {
        match self.kind {
            Kind::Mover {
                to, period, phase, ..
            } => {
                let part = (0.5 - 0.5 * (TAU * (t / period + phase)).cos()) as f32;
                let from = self.frame.origin;
                Xform {
                    rows: self.frame.rows,
                    origin: Vec3::new(
                        lerp_f32(from.x, to.x, part),
                        lerp_f32(from.y, to.y, part),
                        lerp_f32(from.z, to.z, part),
                    ),
                }
            }
            Kind::Turntable { speed, phase, .. } => self.turned(UP, deg_to_rad(phase + speed * t)),
            Kind::Roller { speed, phase } => self.turned(RIGHT, deg_to_rad(phase + speed * t)),
            Kind::Seesaw {
                amplitude,
                period,
                phase,
                ..
            } => self.turned(
                RIGHT,
                deg_to_rad(amplitude) * (TAU * (t / period + phase)).sin(),
            ),
            _ => self.frame,
        }
    }

    fn supports(&self, point: Vec3, t: f64) -> bool {
        let at = self.frame.origin;
        let away = || {
            flat(
                f64::from(point.x) - f64::from(at.x),
                f64::from(point.z) - f64::from(at.z),
            )
        };
        match &self.kind {
            Kind::Box { size } | Kind::Conveyor { size, .. } => {
                over(self.inverse.xform(point), *size)
            }
            Kind::Mover { size, .. } | Kind::Seesaw { size, .. } => {
                over(self.at(t).affine_inverse().xform(point), *size)
            }
            Kind::Turntable { radius, .. } | Kind::Cylinder { radius } => {
                let (y, floor) = (f64::from(point.y), f64::from(at.y));
                away() <= radius - 0.4 && y > floor - 1.0 && y < floor + 3.0
            }
            Kind::Ball { radius } => away() <= radius * 0.45,
            Kind::Tiles(grid) => self
                .cell(grid, point)
                .is_some_and(|(row, col)| !grid.is_down(row * grid.cols + col, t)),
            Kind::Roller { .. } | Kind::Other => false,
        }
    }

    fn cell(&self, grid: &Tiles, point: Vec3) -> Option<(i64, i64)> {
        let local = self.inverse.xform(point);
        let col = grid.nearest(local.x, grid.cols);
        let row = grid.nearest(local.z, grid.rows);
        let inside = col >= 0
            && col < grid.cols
            && row >= 0
            && row < grid.rows
            && f64::from(local.y).abs() < 3.0;
        inside.then_some((row, col))
    }

    fn shift(&self, grid: &Tiles, local: Vec3, col: i64) -> Vec3 {
        let x = grid.middle(col, grid.cols) - f64::from(local.x);
        self.frame.basis_xform(Vec3::new(x as f32, 0.0, 0.0))
    }
}

/// Whether a point in a box's own frame stands over its top, a little in from the sides.
fn over(local: Vec3, size: Vec3) -> bool {
    let half = size.scale(0.5);
    let y = f64::from(local.y);
    f64::from(local.x).abs() <= f64::from(half.x) - 0.3
        && f64::from(local.z).abs() <= f64::from(half.z) - 0.3
        && y > -1.0
        && y < 3.0
}
