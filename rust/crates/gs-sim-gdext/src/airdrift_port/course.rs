//! Airdrift's surf course (`airdrift_surf_course.gd`): what a body is in and how far along the guide it is, for the bots
//! of a tick and for every state a pilot's forecast steps through. A script is asked only for a zone or a goal of its own.

use godot::prelude::*;
use gs_sim_zones::EVENT_NONE;

use crate::names::{held, names, read, read_array, write};
use crate::stock::Stock;
use crate::zones::{GSSimCourseZones, GSSimGuideLine};

type Obj = Gd<Object>;

static COURSE: Stock = Stock::new(
    "airdrift_surf_course.gd",
    &["event_at", "score", "progress"],
);
const OWN_EVENT: u32 = 1;
static MECHANICS: Stock = Stock::new("airdrift_map_mechanics.gd", &["simulate"]);

/// `GSBotSurfCourse.EVENT_PIT` and `AirdriftMapMechanics.Event.HURT`.
const EVENT_PIT: i64 = 2;
const HURT: i64 = 2;

names!(Keys {
    _build_zones,
    _course,
    _grid_goals,
    _grid_pits,
    _line,
    _line_points,
    _on_event_asked,
    _on_events_asked,
    _on_guide_changed,
    _own_goals,
    _own_pits,
    _zones,
    floor_y,
    goal_fn,
    goal_zones,
    guide,
    height_weight,
    make_course,
    native_asked,
    pit_zones,
    ride,
    simulate,
});

thread_local!(static KEYS: Keys = Keys::default());

/// Whether `course` is Airdrift's, with its scoring as shipped.
pub(crate) fn scores(course: &Obj) -> bool {
    COURSE.extends(course) && COURSE.own(course) & !OWN_EVENT == 0
}

/// The zones, written again by the script when a list changed length, and `count` more bodies asked.
fn zones(k: &Keys, course: &mut Obj, count: usize) -> Option<Gd<GSSimCourseZones>> {
    let stale = |course: &Obj, seen: &StringName, list: &StringName| {
        read::<i64>(course, seen) != read_array(course, list).len() as i64
    };
    if stale(course, &k._grid_goals, &k.goal_zones) || stale(course, &k._grid_pits, &k.pit_zones) {
        course.call(&k._build_zones, &[]);
    }
    let asked: i64 = read(course, &k.native_asked);
    write(course, &k.native_asked, asked + count as i64);
    held(course, &k._zones)
}

/// Whether a goal or a zone of the course is a script's own.
fn asks_script(k: &Keys, course: &Obj) -> bool {
    course
        .get(&k.goal_fn)
        .try_to::<Callable>()
        .is_ok_and(|c| c.is_valid())
        || !read_array(course, &k._own_goals).is_empty()
        || !read_array(course, &k._own_pits).is_empty()
}

/// What `state` is in on Airdrift's course; `None` for another game's.
pub(crate) fn event(course: &mut Obj, state: &Obj) -> Option<i64> {
    if !COURSE.extends(course) {
        return None;
    }
    KEYS.with(|k| {
        let Some(zones) = zones(k, course, 1) else {
            return Some(i64::from(EVENT_NONE));
        };
        let event = zones.bind().event_of(
            crate::fps_state::read(state, "position"),
            crate::fps_state::read(state, "velocity"),
            read(course, &k.floor_y),
        );
        if !asks_script(k, course) {
            return Some(event);
        }
        let asked = course.call(
            &k._on_event_asked,
            &[event.to_variant(), state.to_variant()],
        );
        Some(asked.try_to().unwrap_or(event))
    })
}

/// What every body of a tick is in, a byte each.
pub(crate) fn events(
    course: &mut Obj,
    places: &PackedVector3Array,
    speeds: &PackedVector3Array,
) -> PackedByteArray {
    if !COURSE.extends(course) {
        return PackedByteArray::new();
    }
    KEYS.with(|k| {
        let own = COURSE.own(course) & OWN_EVENT != 0;
        let count = if own { 0 } else { places.len() };
        let Some(zones) = zones(k, course, count) else {
            return PackedByteArray::new();
        };
        if own || asks_script(k, course) {
            return course
                .call(
                    &k._on_events_asked,
                    &[places.to_variant(), speeds.to_variant()],
                )
                .try_to()
                .unwrap_or_default();
        }
        let floor: f64 = read(course, &k.floor_y);
        let events = zones.bind().events(places.clone(), speeds.clone(), floor);
        events
    })
}

/// The guide, written again by the script when its points changed; `None` without one.
fn guide(k: &Keys, course: &mut Obj) -> Option<Gd<GSSimGuideLine>> {
    let points: PackedVector3Array = read(course, &k.guide);
    if points.len() < 2 {
        return None;
    }
    if points != read::<PackedVector3Array>(course, &k._line_points) {
        course.call(&k._on_guide_changed, &[]);
    }
    held(course, &k._line)
}

/// Metres along the guide, on the floor plan only; `None` without a guide.
pub(crate) fn along(course: &Obj, at: Vector3) -> Option<f64> {
    KEYS.with(|k| {
        let line = guide(k, &mut course.clone())?;
        let metres = line.bind().progress(at);
        Some(metres)
    })
}

/// What being under the guide costs a state's score.
pub(crate) fn under_guide(course: &Obj, at: Vector3) -> f64 {
    KEYS.with(|k| {
        let weight: f64 = read(course, &k.height_weight);
        if weight <= 0.0 {
            return 0.0;
        }
        guide(k, &mut course.clone()).map_or(0.0, |line| {
            weight * (line.bind().height(at) - f64::from(at.y)).max(0.0)
        })
    })
}

/// The same answers for a script: the bots' nav mask, a tool's planner, and a simulator's mechanics.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftCourse {}

#[godot_api]
impl GSSimAirdriftCourse {
    /// What every place is in, a byte each; empty when [param course] is not Airdrift's.
    #[func]
    fn events(
        &self,
        mut course: Obj,
        places: PackedVector3Array,
        speeds: PackedVector3Array,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimAirdriftCourse.events");
        events(&mut course, &places, &speeds)
    }

    /// Metres along [param course]'s guide at [param at]; 0 without one.
    #[func]
    fn along(&self, course: Obj, at: Vector3) -> f64 {
        crate::calls::hit("GSSimAirdriftCourse.along");
        along(&course, at).unwrap_or_default()
    }

    /// What being under [param course]'s guide takes from a score.
    #[func]
    fn under_guide(&self, course: Obj, at: Vector3) -> f64 {
        crate::calls::hit("GSSimAirdriftCourse.under_guide");
        under_guide(&course, at)
    }

    /// A simulator's `mechanics`, with the map's and a rider bound: a pit for a lethal hurt, else nothing.
    #[func]
    fn hurt(
        &self,
        state: Obj,
        motor: Obj,
        delta: f64,
        _start: Vector3,
        mut mechanics: Obj,
        rider: Obj,
    ) -> i64 {
        crate::calls::hit("GSSimAirdriftCourse.hurt");
        KEYS.with(|k| {
            let event = if MECHANICS.own(&mechanics) != 0 {
                mechanics.call(&k.simulate, vslice![rider, motor, state, delta])
            } else {
                let made = held::<Object>(&mechanics, &k._course).or_else(|| {
                    let made = mechanics.call(&k.make_course, &[]).try_to::<Obj>().ok()?;
                    write(&mut mechanics, &k._course, made.clone());
                    Some(made)
                });
                let Some(mut course) = made else {
                    return i64::from(EVENT_NONE);
                };
                course.call(&k.ride, vslice![mechanics, rider, motor, state, delta])
            };
            if event.try_to_relaxed::<i64>().unwrap_or_default() == HURT {
                EVENT_PIT
            } else {
                i64::from(EVENT_NONE)
            }
        })
    }
}
