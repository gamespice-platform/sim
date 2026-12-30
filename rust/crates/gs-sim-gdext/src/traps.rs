//! `GSSimTraps` (`gs_sim_traps`): a course's pressed traps, kill boxes, moving pieces and route, written once a course
//! and asked for every body of a tick in one call.

use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};
use gs_sim_traps::{Body, Course, Mover, Part, Presses, Timing, Trap, Turn};

pub(crate) fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub(crate) fn out(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

pub(crate) fn frame(at: Transform3D) -> Xform {
    Xform {
        rows: at.basis.rows.map(v3),
        origin: v3(at.origin),
    }
}

fn turned(basis: Basis) -> Xform {
    Xform {
        rows: basis.rows.map(v3),
        origin: Vec3::new(0.0, 0.0, 0.0),
    }
}

pub(crate) fn index(i: i64) -> usize {
    usize::try_from(i).unwrap_or(usize::MAX)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTraps {
    pub(crate) course: Course,
}

#[godot_api]
impl GSSimTraps {
    /// Forgets the course.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimTraps.clear");
        self.course = Course::default();
    }

    /// Adds a trap: [param timing] is delay, out, hold (negative stays out) and back in seconds, [param zone] the box
    /// it reaches. Its index, or -1 when the timing is not four numbers.
    #[func]
    fn add_trap(&mut self, timing: PackedFloat64Array, zone: Aabb) -> i64 {
        crate::calls::hit("GSSimTraps.add_trap");
        let &[delay, out, hold, back] = timing.as_slice() else {
            return -1;
        };
        self.course.traps.push(Trap {
            timing: Timing {
                delay,
                out,
                hold,
                back,
            },
            zone: (v3(zone.position), v3(zone.size)),
            parts: Vec::new(),
        });
        self.course.traps.len() as i64 - 1
    }

    /// Adds a part to the last trap, at rest at [param rest]. [param vectors] is its size, its move at full
    /// extension and its push in metres a second; [param spin] is degrees a second. False without a trap.
    #[func]
    fn add_part(
        &mut self,
        rest: Transform3D,
        vectors: PackedVector3Array,
        spin: f64,
        lethal: bool,
        switched: bool,
    ) -> bool {
        crate::calls::hit("GSSimTraps.add_part");
        let (&[size, shift, push], Some(trap)) = (vectors.as_slice(), self.course.traps.last_mut())
        else {
            return false;
        };
        trap.parts.push(Part {
            rest: frame(rest),
            size: v3(size),
            spin,
            turn: None,
            shift: v3(shift),
            push: v3(push),
            lethal,
            switched,
        });
        true
    }

    /// Turns the last part added by [param degrees] about [param axis] through [param pivot] at full extension.
    #[func]
    fn turn_part(&mut self, axis: Vector3, pivot: Vector3, degrees: f64) -> bool {
        crate::calls::hit("GSSimTraps.turn_part");
        let part = self
            .course
            .traps
            .last_mut()
            .and_then(|trap| trap.parts.last_mut());
        let Some(part) = part else {
            return false;
        };
        part.turn = Some(Turn {
            axis: v3(axis),
            pivot: v3(pivot),
            degrees,
        });
        true
    }

    /// Adds a box that always kills.
    #[func]
    fn add_kill(&mut self, at: Transform3D, size: Vector3) {
        crate::calls::hit("GSSimTraps.add_kill");
        self.course.add_kill(&frame(at), v3(size));
    }

    /// Adds a piece that slides between two points and back every [param period] seconds. Its index.
    #[func]
    fn add_slide(
        &mut self,
        yaw: Basis,
        from: Vector3,
        to: Vector3,
        period: f64,
        phase: f64,
    ) -> i64 {
        crate::calls::hit("GSSimTraps.add_slide");
        self.course.movers.push(Mover::Slide {
            yaw: turned(yaw),
            from: v3(from),
            to: v3(to),
            period,
            phase,
        });
        self.course.movers.len() as i64 - 1
    }

    /// Adds a piece that turns about its up at [param speed] degrees a second. Its index, among the slides.
    #[func]
    fn add_turntable(&mut self, yaw: Basis, at: Vector3, speed: f64, phase: f64) -> i64 {
        crate::calls::hit("GSSimTraps.add_turntable");
        self.course.movers.push(Mover::Turntable {
            yaw: turned(yaw),
            at: v3(at),
            speed,
            phase,
        });
        self.course.movers.len() as i64 - 1
    }

    #[func]
    fn set_route(&mut self, points: PackedVector3Array) {
        crate::calls::hit("GSSimTraps.set_route");
        self.course.route = points.as_slice().iter().map(|p| v3(*p)).collect();
    }

    /// How many traps, kill boxes, moving pieces and route points there are.
    #[func]
    fn counts(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimTraps.counts");
        PackedInt32Array::from([
            self.course.traps.len() as i32,
            self.course.kill_count() as i32,
            self.course.movers.len() as i32,
            self.course.route.len() as i32,
        ])
    }

    /// Two numbers for each of [param feet] on [param tick]: what kills it (a trap, -2 a kill box, -1 nothing), and
    /// the first running trap whose reach holds it, or -1. [param fired] is the tick each trap was pressed on, or -1.
    #[func]
    fn watch(
        &self,
        feet: PackedVector3Array,
        crouched: PackedByteArray,
        tick: i64,
        fired: PackedInt32Array,
        rate: i64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimTraps.watch");
        let low = crouched.as_slice();
        let bodies: Vec<Body> = feet
            .as_slice()
            .iter()
            .enumerate()
            .map(|(i, at)| Body {
                feet: v3(*at),
                crouched: low.get(i).is_some_and(|c| *c != 0),
            })
            .collect();
        let presses = Presses {
            fired: fired.as_slice(),
            rate,
        };
        self.course
            .watch(&bodies, tick, presses)
            .iter()
            .flat_map(|v| [v.lethal, v.reach])
            .collect()
    }

    /// [method watch]'s first number for one body: what kills it on [param tick].
    #[func]
    fn lethal_at(
        &self,
        feet: Vector3,
        crouched: bool,
        tick: i64,
        fired: PackedInt32Array,
        rate: i64,
    ) -> i64 {
        crate::calls::hit("GSSimTraps.lethal_at");
        self.one(feet, crouched, tick, &fired, rate).0
    }

    /// [method watch]'s second number for one standing body: the first running trap whose reach holds it, or -1.
    #[func]
    fn reach_at(&self, feet: Vector3, tick: i64, fired: PackedInt32Array, rate: i64) -> i64 {
        crate::calls::hit("GSSimTraps.reach_at");
        self.one(feet, false, tick, &fired, rate).1
    }

    /// How far the running push zones move a body during [param tick].
    #[func]
    fn push_at(
        &self,
        feet: Vector3,
        crouched: bool,
        tick: i64,
        fired: PackedInt32Array,
        rate: i64,
    ) -> Vector3 {
        crate::calls::hit("GSSimTraps.push_at");
        let body = Body {
            feet: v3(feet),
            crouched,
        };
        let presses = Presses {
            fired: fired.as_slice(),
            rate,
        };
        out(self.course.push(body, tick, presses))
    }

    /// How far a trap's part moves a point standing on it between [param tick] and the next.
    #[func]
    fn carry_part(
        &self,
        trap: i64,
        part: i64,
        at: Vector3,
        tick: i64,
        fired: PackedInt32Array,
        rate: i64,
    ) -> Vector3 {
        crate::calls::hit("GSSimTraps.carry_part");
        let presses = Presses {
            fired: fired.as_slice(),
            rate,
        };
        out(self
            .course
            .carry_part(index(trap), index(part), v3(at), tick, presses))
    }

    /// How far a slide or a turntable moves a point standing on it between [param tick] and the next.
    #[func]
    fn carry_mover(&self, mover: i64, at: Vector3, tick: i64, rate: i64) -> Vector3 {
        crate::calls::hit("GSSimTraps.carry_mover");
        out(self.course.carry_mover(index(mover), v3(at), tick, rate))
    }

    /// Where every slide and turntable is at [param seconds], in the order they were added.
    #[func]
    fn mover_frames(&self, seconds: f64) -> Array<Transform3D> {
        crate::calls::hit("GSSimTraps.mover_frames");
        self.course
            .movers
            .iter()
            .map(|mover| {
                let at = mover.frame(seconds);
                let [x, y, z] = at.rows.map(out);
                Transform3D::new(Basis::from_rows(x, y, z), out(at.origin))
            })
            .collect()
    }

    /// The route point nearest [param point] with height counted double, or -1 without a route.
    #[func]
    fn progress(&self, point: Vector3) -> i64 {
        crate::calls::hit("GSSimTraps.progress");
        i64::from(self.course.progress(v3(point)))
    }
}

impl GSSimTraps {
    fn one(
        &self,
        feet: Vector3,
        crouched: bool,
        tick: i64,
        fired: &PackedInt32Array,
        rate: i64,
    ) -> (i64, i64) {
        let body = Body {
            feet: v3(feet),
            crouched,
        };
        let presses = Presses {
            fired: fired.as_slice(),
            rate,
        };
        self.course
            .watch(&[body], tick, presses)
            .first()
            .map_or((-1, -1), |v| (i64::from(v.lethal), i64::from(v.reach)))
    }
}
