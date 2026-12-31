//! Snapshot the mesh before it is put away, then build the sight grid in
//! slices. The synchronous and deferred paths share the same face order.
use super::super::rig_hooks::GSSimRigHooks;
use super::{Face, Grid, Model, cell, gather};
use godot::classes::Time;
use godot::prelude::*;

struct Bounds {
    lo: Vector3,
    hi: Vector3,
    start: Vector2,
    end: Vector2,
    axis: Vector3,
    side: Vector3,
}

impl Bounds {
    fn new(forward: Vector3) -> Option<Self> {
        let axis = forward.normalized_or_zero();
        if axis == Vector3::ZERO || axis.y.abs() > 0.5 {
            return None;
        }
        Some(Self {
            lo: Vector3::INF,
            hi: -Vector3::INF,
            start: Vector2::INF,
            end: -Vector2::INF,
            axis,
            side: Vector3::UP.cross(axis).normalized_or_zero(),
        })
    }

    fn take(&mut self, face: &Face) {
        for point in face.vertices {
            self.lo = self.lo.coord_min(point);
            self.hi = self.hi.coord_max(point);
            let along = Vector2::new(point.dot(self.axis), point.dot(self.side));
            self.start = self.start.coord_min(along);
            self.end = self.end.coord_max(along);
        }
    }

    fn grid(&self, faces: Vec<Face>) -> Option<Grid> {
        let length = self.end.x - self.start.x;
        if length <= 0.0 || !length.is_finite() {
            return None;
        }
        let size = ((self.hi.x - self.lo.x).max(self.hi.z - self.lo.z) / 24.0).max(0.000001);
        let width = ((self.hi.x - self.lo.x) / size) as usize + 1;
        let height = ((self.hi.z - self.lo.z) / size) as usize + 1;
        Some(Grid {
            faces,
            cells: vec![Vec::new(); width * height],
            x: self.lo.x,
            z: self.lo.z,
            width,
            height,
            size,
            axis: self.axis,
            side: self.side,
            lo: self.start.x,
            length,
            centre: (self.start.y + self.end.y) * 0.5,
            span: self.end.y - self.start.y,
        })
    }
}

impl Grid {
    fn index_face(&mut self, index: usize) {
        let [a, b, c] = self.faces[index].vertices;
        let min = a.coord_min(b).coord_min(c);
        let max = a.coord_max(b).coord_max(c);
        let left = cell(min.x - 0.0001, self.x, self.size, self.width);
        let right = cell(max.x + 0.0001, self.x, self.size, self.width);
        let front = cell(min.z - 0.0001, self.z, self.size, self.height);
        let back = cell(max.z + 0.0001, self.z, self.size, self.height);
        for z in front..=back {
            for x in left..=right {
                self.cells[z * self.width + x].push(index);
            }
        }
    }
}

pub(super) fn grid(faces: Vec<Face>, forward: Vector3) -> Option<Grid> {
    let mut bounds = Bounds::new(forward)?;
    for face in &faces {
        bounds.take(face);
    }
    let mut grid = bounds.grid(faces)?;
    for i in 0..grid.faces.len() {
        grid.index_face(i);
    }
    Some(grid)
}

enum Pass {
    Bounds(Bounds, Vec<Face>),
    Cells(Grid),
    Done,
}

#[derive(GodotClass)]
#[class(base=RefCounted, no_init)]
pub(crate) struct GSSimSightJob {
    pass: Pass,
    cursor: usize,
    #[var]
    result: VarDictionary,
}

impl GSSimSightJob {
    pub(crate) fn start(weapon: Gd<Node>, holder: &Model, forward: Vector3) -> Gd<Self> {
        let pass = Bounds::new(forward).map_or(Pass::Done, |bounds| {
            Pass::Bounds(bounds, gather(weapon, holder))
        });
        Gd::from_object(Self {
            pass,
            cursor: 0,
            result: VarDictionary::new(),
        })
    }
}

#[godot_api]
impl GSSimSightJob {
    #[func]
    fn run(&mut self) {
        self.step(i64::MAX);
    }

    #[func]
    pub(crate) fn step(&mut self, budget_usec: i64) -> bool {
        let deadline = Time::singleton()
            .get_ticks_usec()
            .saturating_add(budget_usec.max(0) as u64);
        loop {
            match &mut self.pass {
                Pass::Bounds(bounds, faces) => {
                    let stop = (self.cursor + 128).min(faces.len());
                    for face in &faces[self.cursor..stop] {
                        bounds.take(face);
                    }
                    self.cursor = stop;
                    if stop == faces.len() {
                        self.pass = bounds
                            .grid(std::mem::take(faces))
                            .map_or(Pass::Done, Pass::Cells);
                        self.cursor = 0;
                    }
                }
                Pass::Cells(grid) => {
                    let stop = (self.cursor + 128).min(grid.faces.len());
                    for index in self.cursor..stop {
                        grid.index_face(index);
                    }
                    self.cursor = stop;
                    if stop == grid.faces.len() {
                        self.result = grid.sight().unwrap_or_default();
                        self.pass = Pass::Done;
                    }
                }
                Pass::Done => return true,
            }
            if Time::singleton().get_ticks_usec() >= deadline {
                return matches!(self.pass, Pass::Done);
            }
        }
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn sight_job(weapon: Gd<Node>, holder: Model, forward: Vector3) -> Gd<GSSimSightJob> {
        GSSimSightJob::start(weapon, &holder, forward)
    }
}
