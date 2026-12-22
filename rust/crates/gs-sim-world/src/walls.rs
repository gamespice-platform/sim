//! The world a shot meets: the collision mirror's pieces with what each is made of.

use gs_sim_trace::mirror::Mirror;
use gs_sim_weapon::bullet::{V3, WorldHit, add, distance, scale, sub};
use std::collections::HashMap;
use std::sync::Arc;

/// What a ray meets that is not a body.
pub trait Walls {
    /// The nearest wall a shot along `direction` meets within `max`.
    fn ray(&mut self, from: V3, direction: V3, max: f64) -> Option<WorldHit>;

    /// `GSTrace.line_of_sight`: nothing solid between two points.
    fn clear(&mut self, from: V3, to: V3) -> bool {
        let away = f64::from(distance(from, to));
        away <= 0.0001
            || self
                .ray(from, scale(sub(to, from), 1.0 / away), away)
                .is_none()
    }
}

/// What one collision shape is made of, as the combat manager's tables have it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Surface {
    /// The caller's material index.
    pub material: i64,
    /// Cost per metre (`materials`, or the default resistance).
    pub resistance: f64,
    pub ricochet: bool,
    /// Thickness a sheet of it counts as, 0 = measured.
    pub sheet: f64,
    /// Breaks when shot: only the script knows what happens then.
    pub pane: bool,
}

/// The collision mirror as [`Walls`].
#[derive(Clone, Debug, Default)]
pub struct MirrorWalls {
    pub mirror: Option<Arc<Mirror>>,
    /// Layers a shot meets.
    pub shot_mask: u32,
    /// Layers that block a line of sight (glass does not).
    pub sight_mask: u32,
    /// By the piece's shape id.
    pub surfaces: HashMap<u32, Surface>,
    /// What a shape nothing was said about is made of.
    pub plain: Surface,
}

fn wide(v: V3) -> [f64; 3] {
    v.map(f64::from)
}

impl MirrorWalls {
    fn cast(&self, from: V3, direction: V3, max: f64, mask: u32) -> Option<WorldHit> {
        let mirror = self.mirror.as_ref()?;
        let (start, end) = (wide(from), wide(add(from, scale(direction, max))));
        let hit = mirror.ray(start, end, mask)?;
        let point = Mirror::at(start, end, hit.fraction).map(|v| v as f32);
        let made = mirror
            .shape_of(hit.piece)
            .and_then(|s| self.surfaces.get(&s))
            .unwrap_or(&self.plain);
        Some(WorldHit {
            distance: f64::from(distance(from, point)),
            point,
            normal: hit.normal.map(|v| v as f32),
            material: made.material,
            resistance: made.resistance,
            ricochet: made.ricochet,
            sheet: made.sheet,
            pane: made.pane,
        })
    }
}

impl Walls for MirrorWalls {
    fn ray(&mut self, from: V3, direction: V3, max: f64) -> Option<WorldHit> {
        self.cast(from, direction, max, self.shot_mask)
    }

    fn clear(&mut self, from: V3, to: V3) -> bool {
        let away = f64::from(distance(from, to));
        away <= 0.0001
            || self
                .cast(
                    from,
                    scale(sub(to, from), 1.0 / away),
                    away,
                    self.sight_mask,
                )
                .is_none()
    }
}
