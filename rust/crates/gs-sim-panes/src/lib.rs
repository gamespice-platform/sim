//! Breakable panes struck at speed: gs-props' `GSPropPaneImpacts` sweep. For each pane (its world box
//! and normal) and each fast mover (a thrown body or a running walker), whether the mover's speed
//! into the pane is above [`IMPACT_SPEED`] and it is close enough to the box. Bit for bit with the
//! script (`GSPropPaneImpacts.sweep_script`): f32 math in the engine's order, `AABB.grow(by)` as
//! `position - by` and `size + 2 * by`, and `AABB.has_point` with closed faces.

#[cfg(test)]
mod tests;

/// Speed into a pane above which a mover breaks it, m/s (`GSPropPanes.IMPACT_SPEED`).
pub const IMPACT_SPEED: f32 = 6.0;
/// How far a walker reaches past a pane's box (`AABB.grow(0.7)` in the script).
pub const WALKER_GROW: f32 = 0.7;
/// Feet above the walker's position, then the chest above the feet (`Vector3.UP * 0.1`, `* 0.8`).
pub const FEET_UP: f32 = 0.1;
pub const CHEST_UP: f32 = 0.8;

/// A thrown body: its box test grows the pane by its own reach.
pub const KIND_BODY: u8 = 0;
/// A walker: feet or chest within the pane grown by [`WALKER_GROW`].
pub const KIND_WALKER: u8 = 1;

/// One pane: its world AABB (non-negative size) and its unit normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub position: [f32; 3],
    pub size: [f32; 3],
    pub normal: [f32; 3],
}

impl Pane {
    /// `AABB.grow(by).has_point(point)`: grown by `by` on every side, faces included.
    pub fn grown_has(&self, by: f32, point: [f32; 3]) -> bool {
        let twice = 2.0 * by;
        (0..3).all(|a| {
            let lo = self.position[a] - by;
            let hi = lo + (self.size[a] + twice);
            point[a] >= lo && point[a] <= hi
        })
    }

    /// `absf(speed.dot(normal))` as the engine's f32 `Vector3.dot`.
    pub fn speed_into(&self, speed: [f32; 3]) -> f32 {
        (speed[0] * self.normal[0] + speed[1] * self.normal[1] + speed[2] * self.normal[2]).abs()
    }
}

/// One fast mover this tick: where it is now, its speed at the end of the last tick, and for a
/// body the amount the pane grows by (`0.5 + reach`, already f32 as the engine takes it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mover {
    pub position: [f32; 3],
    pub speed: [f32; 3],
    pub grow: f32,
    pub kind: u8,
}

/// Whether `mover` strikes `pane` this tick, as the script asks it.
pub fn strikes(pane: &Pane, mover: &Mover) -> bool {
    if pane.speed_into(mover.speed) <= IMPACT_SPEED {
        return false;
    }
    if mover.kind == KIND_WALKER {
        let p = mover.position;
        // `+ Vector3.UP * k` adds only on y (a zero's sign never changes a comparison).
        let feet = [p[0], p[1] + FEET_UP, p[2]];
        let chest = [feet[0], feet[1] + CHEST_UP, feet[2]];
        // Chest for a wall, feet for a floor.
        pane.grown_has(WALKER_GROW, chest) || pane.grown_has(WALKER_GROW, feet)
    } else {
        pane.grown_has(mover.grow, mover.position)
    }
}

/// Every strike as `(pane index, mover index)` pairs flattened into `out`, pane-major and movers in
/// their given order within a pane: the script's hit order.
pub fn sweep(panes: &[Pane], movers: &[Mover], out: &mut Vec<i32>) {
    out.clear();
    if movers.is_empty() {
        return;
    }
    for (pi, pane) in panes.iter().enumerate() {
        for (mi, mover) in movers.iter().enumerate() {
            if strikes(pane, mover) {
                out.push(pi as i32);
                out.push(mi as i32);
            }
        }
    }
}
