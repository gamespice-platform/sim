//! How often each drawn figure is posed: gs-player-char's `GSHumanoidFigure._step_count`, `_skip_frame` and
//! `_pick_detail` with `GSHumanoidFrames.step_for_distance`, for every figure in one loop. The counters, the owed time,
//! the last distance and the foregrip's age live here; a skipped figure costs no script. The script is the
//! specification: `f64` where it computes floats, `f32` where the engine's vectors do.

use gs_sim_math::{Vec3, minf};

/// A figure out of every view is posed again only once seen (`GSHumanoidFigure.LAZY_STEP`).
pub const LAZY_STEP: i64 = 1 << 30;
/// The most time such a figure may owe, seconds (`LAZY_OWED_MAX`).
const LAZY_OWED_MAX: f64 = 0.5;
/// Drawn frames a foregrip is held after it was last handed over (`GRIP_FRESH_STEPS`).
const GRIP_FRESH_STEPS: i64 = 3;

/// `GSHumanoidFigure`'s static ranges and steps, pushed when one changes.
#[derive(Clone, Copy, Default)]
pub struct Tune {
    pub shadow_range: f64,
    pub draw_range: f64,
    pub lift_range: f64,
    pub near: f64,
    pub far: f64,
    pub offscreen_step: i64,
    pub unseen_step: i64,
    pub lazy_unseen: bool,
    pub lod_bias: f64,
}

/// A camera as the view test reads it: where it stands, where it looks, and its view cone.
#[derive(Clone, Copy)]
pub struct Eye {
    pub origin: Vec3,
    /// The unit vector it looks along.
    ahead: Vec3,
    /// The cone's cosine and sine; None sees everything (an orthogonal camera).
    cone: Option<(f64, f64)>,
}

impl Eye {
    /// [param back] is the camera's z axis; [param fov] its degrees, None when it is not a perspective one.
    pub fn new(
        origin: Vec3,
        back: Vec3,
        fov: Option<f64>,
        size: (f32, f32),
        keep_height: bool,
    ) -> Self {
        let n = back.normalized();
        Self {
            origin,
            ahead: Vec3::new(-n.x, -n.y, -n.z),
            cone: fov.map(|fov| half_cone(fov, size, keep_height)),
        }
    }

    /// Whether a sphere may be in view (`GSHumanoidFrames._in_cone`).
    pub fn sees(&self, centre: Vec3, radius: f64) -> bool {
        let Some((cos, sin)) = self.cone else {
            return true;
        };
        let to = centre - self.origin;
        let dist = f64::from(to.length());
        if dist <= radius {
            return true;
        }
        let cosine = f64::from(to.dot(self.ahead)) / dist;
        let x = radius / dist;
        cosine >= cos * (1.0 - x * x).sqrt() - sin * x
    }
}

/// Cosine and sine of the view cone round the view's diagonal (`GSHumanoidFrames._half_cone`).
fn half_cone(fov: f64, size: (f32, f32), keep_height: bool) -> (f64, f64) {
    let aspect = f64::from(size.0) / f64::from(size.1).max(1.0);
    let t = (fov.to_radians() * 0.5).tan();
    let diagonal = if keep_height {
        t * (1.0 + aspect * aspect).sqrt()
    } else {
        t * (1.0 + 1.0 / (aspect * aspect)).sqrt()
    };
    let cone = diagonal.atan();
    (cone.cos(), cone.sin())
}

/// Where a figure stands this frame.
#[derive(Clone, Copy)]
pub struct Place {
    pub at: Vec3,
    /// Its up axis, any length.
    pub up: Vec3,
    pub shown: bool,
}

/// What one look at a figure from the cameras found.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub distance: f64,
    pub seen: bool,
    pub shadowed: bool,
    pub step: i64,
}

impl Look {
    /// No camera, or no tree: every frame, in full.
    pub const BLIND: Self = Self {
        distance: 0.0,
        seen: true,
        shadowed: true,
        step: 1,
    };
}

/// `GSHumanoidFrames.step_for_distance` from [param eye] and the other cameras that draw the figures.
pub fn look(tune: &Tune, eye: &Eye, others: &[Eye], place: &Place, tall: f64) -> Look {
    let centre = place.at + place.up.normalized().scale(tall).scale(0.5);
    let mut d = f64::from(eye.origin.distance_to(place.at));
    let mut seen = place.shown && eye.sees(centre, tall);
    for other in others {
        d = minf(d, f64::from(other.origin.distance_to(place.at)));
        seen = seen || (place.shown && other.sees(centre, tall));
    }
    let shadowed = tune.shadow_range <= 0.0 || d <= tune.shadow_range;
    let mut step = if tune.near <= 0.0 || d <= tune.near {
        1
    } else if tune.far <= 0.0 || d <= tune.far {
        2
    } else {
        4
    };
    if !seen {
        if place.shown && shadowed {
            step *= tune.offscreen_step;
        } else if tune.lazy_unseen {
            step = LAZY_STEP;
        } else {
            step = tune.unseen_step;
        }
    }
    Look {
        distance: d,
        seen,
        shadowed,
        step,
    }
}

/// One figure's counters, under the script's names.
#[derive(Clone, Copy)]
pub struct Row {
    pub frame: i64,
    pub step: i64,
    pub owed: f64,
    pub drawn: bool,
    pub distance: f64,
    pub seen: bool,
    pub detail: i64,
    /// Bodies by detail (0: one mesh, never swapped).
    pub details: i64,
    pub grip_age: i64,
    pub grip_stale: bool,
    /// Has an animation player: without one every entry is due.
    pub posed: bool,
    pub at_eye: bool,
    pub height: f64,
    /// Where the floor under it was last looked for.
    pub lift_at: Vec3,
    /// The last entry's speed.
    pub speed: f64,
    /// On this run's list of figures to pose, and to lift.
    due: bool,
    lifting: bool,
}

impl Default for Row {
    fn default() -> Self {
        Self {
            frame: 0,
            step: 1,
            owed: 0.0,
            drawn: false,
            distance: 0.0,
            seen: true,
            detail: 0,
            details: 0,
            grip_age: 0,
            grip_stale: false,
            posed: false,
            at_eye: false,
            height: 1.8,
            lift_at: Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY),
            due: false,
            speed: 0.0,
            lifting: false,
        }
    }
}

/// One entry of a run: the ground speed and the time to step.
#[derive(Clone, Copy)]
pub struct Entry {
    pub speed: f64,
    pub delta: f64,
}

/// What the caller has to do for one entry.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Told {
    /// Newly due: pose it once this run.
    pub due: bool,
    /// Its drawn place moved between drawn frames: find the floor under it.
    pub lift: bool,
    /// Its body for another distance.
    pub detail: Option<i64>,
}

impl Row {
    /// Whether the body follows the floor on a frame its clip does not step (`_lifts_between_steps`).
    pub fn between(&self, lift_range: f64) -> bool {
        lift_range <= 0.0 || (self.seen && self.distance <= lift_range)
    }

    /// Counts one entry (`_step_count`, and `_step_shut` for a skipped one). [param at] is None outside the tree.
    pub fn count(
        &mut self,
        entry: Entry,
        look: Look,
        at: Option<Vec3>,
        lods: &[f32],
        lift_range: f64,
    ) -> Told {
        let mut told = Told::default();
        self.speed = entry.speed;
        if self.posed {
            self.frame += 1;
            let was = self.step;
            self.step = look.step;
            self.distance = look.distance;
            self.seen = look.seen;
            if self.details > 0 {
                told.detail = self.pick(lods);
            }
            if self.drawn && self.frame % self.step != 0 && self.step >= was {
                self.owed += entry.delta;
                if self.step == LAZY_STEP {
                    self.owed = minf(self.owed, LAZY_OWED_MAX);
                }
                let between = self.between(lift_range);
                if !self.lifting && at.is_none_or(|at| at != self.lift_at && between) {
                    self.lifting = true;
                    told.lift = true;
                }
                if !self.due {
                    self.shut();
                }
                return told;
            }
            self.drawn = true;
        }
        self.owed += entry.delta;
        if !self.due {
            self.due = true;
            told.due = true;
        }
        told
    }

    fn pick(&mut self, lods: &[f32]) -> Option<i64> {
        let mut level = 0;
        for far in lods {
            if self.distance > f64::from(*far) && level + 1 < self.details {
                level += 1;
            }
        }
        if level == self.detail {
            return None;
        }
        self.detail = level;
        Some(level)
    }

    /// A due figure's owed time, taken; it may be due again in the next run.
    pub fn take(&mut self) -> f64 {
        self.due = false;
        std::mem::take(&mut self.owed)
    }

    /// The end of a run for a figure on the lift list.
    pub fn lifted(&mut self) {
        self.lifting = false;
    }

    /// One step over for the foregrip (`_step_shut`).
    pub fn shut(&mut self) {
        self.grip_stale = false;
        self.grip_age += 1;
    }

    /// Whether the foregrip handed over last is still held.
    pub fn grip_fresh(&self) -> bool {
        !self.grip_stale && self.grip_age <= GRIP_FRESH_STEPS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LODS: [f32; 2] = [22.0, 45.0];

    fn tune() -> Tune {
        Tune {
            shadow_range: 28.0,
            draw_range: 140.0,
            lift_range: 0.0,
            near: 22.0,
            far: 45.0,
            offscreen_step: 2,
            unseen_step: 8,
            lazy_unseen: true,
            lod_bias: 0.4,
        }
    }

    fn eye() -> Eye {
        let back = Vec3::new(0.0, 0.0, 1.0);
        Eye::new(Vec3::default(), back, Some(75.0), (1920.0, 1080.0), true)
    }

    fn seen_from(z: f32, shown: bool) -> Look {
        let place = Place {
            at: Vec3::new(0.0, 0.0, z),
            up: Vec3::new(0.0, 1.0, 0.0),
            shown,
        };
        look(&tune(), &eye(), &[], &place, 1.8)
    }

    fn posed() -> Row {
        Row {
            posed: true,
            ..Row::default()
        }
    }

    fn entry(delta: f64) -> Entry {
        Entry { speed: 1.0, delta }
    }

    fn run(row: &mut Row, look: Look, delta: f64) -> Told {
        row.count(entry(delta), look, Some(row.lift_at), &LODS, 0.0)
    }

    #[test]
    fn the_step_follows_distance_and_view() {
        assert_eq!(seen_from(-10.0, true).step, 1);
        assert_eq!(seen_from(-30.0, true).step, 2);
        assert_eq!(seen_from(-50.0, true).step, 4);
        // Behind the camera: in shadow range twice as rare, past it only once seen; hidden the same.
        assert_eq!(seen_from(10.0, true).step, 2);
        assert_eq!(seen_from(50.0, true).step, LAZY_STEP);
        assert_eq!(seen_from(-10.0, false).step, LAZY_STEP);
        let eager = Tune {
            lazy_unseen: false,
            ..tune()
        };
        let place = Place {
            at: Vec3::new(0.0, 0.0, 50.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            shown: true,
        };
        assert_eq!(look(&eager, &eye(), &[], &place, 1.8).step, 8);
        // A watcher beside it draws it in full.
        let back = Vec3::new(0.0, 0.0, 1.0);
        let watcher = Eye::new(Vec3::new(0.0, 0.0, 55.0), back, None, (1.0, 1.0), true);
        let found = look(&eager, &eye(), &[watcher], &place, 1.8);
        assert_eq!((found.step, found.distance), (1, 5.0));
    }

    #[test]
    fn a_first_frame_is_drawn_and_skipped_time_is_owed() {
        let mut row = posed();
        let far = seen_from(-50.0, true);
        assert!(run(&mut row, far, 0.25).due);
        assert_eq!(row.take(), 0.25);
        // Frames 2 and 3 are skipped, 4 is drawn over all three.
        assert_eq!(run(&mut row, far, 0.25), Told::default());
        assert_eq!(run(&mut row, far, 0.25), Told::default());
        assert!(run(&mut row, far, 0.25).due);
        assert_eq!(row.take(), 0.75);
        // Coming nearer is drawn at once.
        assert!(run(&mut row, seen_from(-30.0, true), 0.25).due);
    }

    #[test]
    fn an_unseen_figure_owes_no_more_than_the_cap() {
        let mut row = posed();
        let gone = seen_from(50.0, true);
        run(&mut row, gone, 0.1);
        row.take();
        for _ in 0..9 {
            assert!(!run(&mut row, gone, 0.1).due);
        }
        assert_eq!(row.owed, 0.5);
    }

    #[test]
    fn a_figure_listed_twice_is_due_once() {
        let mut row = posed();
        assert!(run(&mut row, Look::BLIND, 0.1).due);
        assert!(!run(&mut row, Look::BLIND, 0.1).due);
        assert_eq!((row.frame, row.take()), (2, 0.2));
        assert_eq!(row.grip_age, 0);
    }

    #[test]
    fn a_skipped_figure_is_lifted_once_a_run_when_it_moved() {
        let mut row = posed();
        let far = seen_from(-50.0, true);
        run(&mut row, far, 0.1);
        row.take();
        let at = Some(Vec3::new(1.0, 0.0, 0.0));
        assert!(row.count(entry(0.1), far, at, &LODS, 0.0).lift);
        assert!(!row.count(entry(0.1), far, at, &LODS, 0.0).lift);
        row.lifted();
        row.frame = 4;
        // Past the lift range it waits for its drawn frame; outside the tree it is always asked.
        assert!(!row.count(entry(0.1), far, at, &LODS, 20.0).lift);
        assert!(row.count(entry(0.1), far, None, &LODS, 20.0).lift);
    }

    #[test]
    fn a_grip_goes_stale_over_skipped_steps() {
        let mut row = posed();
        let gone = seen_from(50.0, true);
        run(&mut row, gone, 0.1);
        row.take();
        row.grip_stale = true;
        assert!(!row.grip_fresh());
        for _ in 0..3 {
            run(&mut row, gone, 0.1);
            assert!(row.grip_fresh());
        }
        run(&mut row, gone, 0.1);
        assert!(!row.grip_fresh());
    }

    #[test]
    fn a_body_is_swapped_on_a_change_of_level_only() {
        let mut row = Row {
            details: 3,
            ..posed()
        };
        assert_eq!(run(&mut row, seen_from(-10.0, true), 0.1).detail, None);
        assert_eq!(run(&mut row, seen_from(-50.0, true), 0.1).detail, Some(2));
        assert_eq!(run(&mut row, seen_from(-50.0, true), 0.1).detail, None);
        row.details = 2;
        assert_eq!(run(&mut row, seen_from(-50.0, true), 0.1).detail, Some(1));
    }

    #[test]
    fn a_body_with_no_clips_is_always_due() {
        let mut row = Row::default();
        let gone = seen_from(50.0, true);
        assert!(run(&mut row, gone, 0.1).due);
        row.take();
        assert!(run(&mut row, gone, 0.1).due);
        assert_eq!((row.frame, row.seen), (0, true));
    }
}
