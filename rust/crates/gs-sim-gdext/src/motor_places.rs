//! The part of [`GSSimMotorBatch`] that runs a map's volumes on a player after its own move
//! (`gs_sim_motor::places`): pushes, gravity, conveyors, ladders, water, teleports and the fall
//! out of the map.
//!
//! The volumes are sent once a map. A teleport is only named, by its place in the list: where it
//! leads, and every script that follows it, stay with the game.

use godot::prelude::*;
use gs_sim_motor::Vec3;
use gs_sim_motor::cols;
use gs_sim_motor::crouch;
use gs_sim_motor::ladder::LadderTun;
use gs_sim_motor::places::{Conveyor, Gravity, Places, Push, Rules, Visit, Visited};
use gs_sim_motor::slide::Aabb;
use gs_sim_motor::swim::SwimTun;
use gs_sim_motor::tick::State;

use crate::batch::GSSimMotorBatch;

/// Values in [`GSSimMotorBatch::set_places`]'s `rules`.
const RULES: usize = 7;
/// Values per push: position 3, size 3, push 3, once.
const PUSH: usize = 10;
/// Values per gravity volume: position 3, size 3, scale.
const GRAVITY: usize = 7;
/// Values per conveyor: position 3, size 3, push 3.
const CONVEYOR: usize = 9;
/// Values per teleport: position 3, size 3.
const PIT: usize = 6;
/// Per row in [`GSSimMotorBatch::run_places`]'s `meta`: hulls mode (0 or 3), collision mask,
/// pass-out mask.
const META: usize = 3;
/// Per row in its `extra`: where the command wants to go (3), ticks since the jump off a ladder,
/// delta.
const EXTRA: usize = 5;
/// Per row in its answer: flags, the teleport (or -1), moves that ran out of slides.
const ANSWER: usize = 3;

/// [`ANSWER`]'s flags.
const CHANGED: i64 = 1;
const FELL: i64 = 2;
/// The row was not run, and the script runs it.
const UNRUN: i64 = 4;

pub(crate) fn at(r: &[f64], i: usize) -> Vec3 {
    Vec3::new(r[i] as f32, r[i + 1] as f32, r[i + 2] as f32)
}

fn bounds(r: &[f64]) -> Aabb {
    Aabb {
        pos: at(r, 0),
        size: at(r, 3),
    }
}

fn rows<const N: usize, T>(from: &PackedFloat64Array, one: fn(&[f64; N]) -> T) -> Option<Vec<T>> {
    let (rows, rest) = from.as_slice().as_chunks::<N>();
    rest.is_empty().then(|| rows.iter().map(one).collect())
}

/// A map's volumes from the rows [`GSSimMotorBatch::set_places`] describes; `None`, and said,
/// when any of them is not that.
pub(crate) fn read_places(
    rules: &PackedFloat64Array,
    pushes: &PackedFloat64Array,
    gravities: &PackedFloat64Array,
    conveyors: &PackedFloat64Array,
    pits: &PackedFloat64Array,
    ladder: &PackedFloat64Array,
    swim: &PackedFloat64Array,
) -> Option<Places> {
    let [
        touch_below,
        stand_tolerance,
        gravity,
        pit_body,
        floor,
        grab_speed,
        grab_grace,
    ] = *rules.as_slice()
    else {
        godot_error!("GSSim: the map volume rules are {RULES} values");
        return None;
    };
    let read = Rules {
        touch_below,
        stand_tolerance,
        gravity,
        pit_body,
        floor,
        grab_speed,
        grab_grace: grab_grace as i64,
    };
    let push = |r: &[f64; PUSH]| Push {
        bounds: bounds(r),
        push: at(r, 6),
        once: r[9] != 0.0,
    };
    let gravity = |r: &[f64; GRAVITY]| Gravity {
        bounds: bounds(r),
        scale: r[6],
    };
    let conveyor = |r: &[f64; CONVEYOR]| Conveyor {
        bounds: bounds(r),
        push: at(r, 6),
    };
    let (Some(pushes), Some(gravities), Some(conveyors), Some(pits)) = (
        rows(pushes, push),
        rows(gravities, gravity),
        rows(conveyors, conveyor),
        rows(pits, |r: &[f64; PIT]| bounds(r)),
    ) else {
        godot_error!("GSSim: a map volume list has a part row");
        return None;
    };
    let (ladder, swim) = (ladder.to_vec(), swim.to_vec());
    if !ladder.is_empty() && LadderTun::read(&ladder).is_none()
        || !swim.is_empty() && SwimTun::read(&swim).is_none()
    {
        godot_error!("GSSim: a ladder or swim tail cannot be read");
        return None;
    }
    Some(Places {
        rules: read,
        pushes,
        gravities,
        conveyors,
        pits,
        ladder,
        swim,
    })
}

/// What a player's command adds to a [`GSSimMotorBatch::visit`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ask {
    pub(crate) hulls: i64,
    pub(crate) collision: i64,
    pub(crate) pass_out: i64,
    pub(crate) wish: Vec3,
    /// Where the player's tick started; `None` for where the motor's did.
    pub(crate) start: Option<Vec3>,
    pub(crate) since_ladder: i64,
    pub(crate) delta: f64,
}

impl GSSimMotorBatch {
    /// The map's turn on slot `slot`, whose motor has ticked; `None` when the row cannot be run.
    pub(crate) fn visit(&mut self, slot: i64, ask: &Ask) -> Option<Visited> {
        let (out, s) = self.visit_dry(slot, ask)?;
        if out.changed {
            self.visit_keep(slot, &s);
        }
        Some(out)
    }

    /// What [`Self::visit`] would make of slot `slot`; nothing is written.
    pub(crate) fn visit_dry(&self, slot: i64, ask: &Ask) -> Option<(Visited, State)> {
        self.visit_of(&self.places, slot, ask)
    }

    /// [`Self::visit_dry`] with the volumes `places` instead of the batch's own.
    pub(crate) fn visit_of(
        &self,
        places: &Places,
        slot: i64,
        ask: &Ask,
    ) -> Option<(Visited, State)> {
        let row = self.slots.get(usize::try_from(slot).ok()?)?;
        let (d, c) = (&row.data, &row.cols);
        if c.len() != crouch::COLS_LEN || d.tick.stale {
            return None;
        }
        let height = crouch::Tun::read(d.tun.as_slice())?.height_at(c[crouch::FRACTION]);
        let mut s = State {
            position: at(c, 0),
            velocity: at(c, 3),
            mode: c[cols::MODE] as i64,
            height,
            ..Default::default()
        };
        let started = d.tick.before_at == self.tick && d.tick.before.len() == c.len();
        let v = Visit {
            start: match ask.start {
                Some(start) => start,
                None if started => at(&d.tick.before, 0),
                None => s.position,
            },
            radius: 0.0, // the body's own, filled in with its tunables
            since_jump: c[cols::TIME_SINCE_JUMP],
            since_ladder: ask.since_ladder,
            wish: ask.wish,
            delta: ask.delta,
        };
        let mut body = d.body.clone();
        let out =
            body.bind_mut()
                .visit(places, &mut s, v, d.tun.as_slice(), ask, &VarArray::new())?;
        Some((out, s))
    }

    /// Writes what [`Self::visit_dry`] made of slot `slot`.
    pub(crate) fn visit_keep(&mut self, slot: i64, s: &State) {
        let tick = self.tick;
        let Some(row) = usize::try_from(slot)
            .ok()
            .and_then(|i| self.slots.get_mut(i))
        else {
            return;
        };
        let (d, c) = (&mut row.data, &mut row.cols);
        let now = [
            s.position.x,
            s.position.y,
            s.position.z,
            s.velocity.x,
            s.velocity.y,
            s.velocity.z,
        ];
        let ran = d.tick.after_at == tick && d.tick.new.len() == c.len();
        for (i, v) in now.into_iter().enumerate() {
            c[i] = v as f64;
        }
        c[cols::MODE] = s.mode as f64;
        if ran {
            d.tick.new.copy_from_slice(c);
        }
        if let Some((mut world, at)) = d.body.bind().hull_world() {
            world.bind_mut().set_feet(at, s.position);
        }
    }
}

#[godot_api(secondary)]
impl GSSimMotorBatch {
    /// A map's volumes, in place of the last map's. [param rules] is seven values: how far
    /// below the feet a volume touches, how near a conveyor's top still stands on it, gravity, the body height a
    /// teleport is tested with, the height under which a player has fallen out (-INF for never), the speed into a
    /// ladder that takes hold of it, and the ticks after a jump off one in which none is taken. The rows are ten values a push
    /// (position, size, push, once), seven a gravity volume (position, size, scale), nine a conveyor (position, size,
    /// push) and six a teleport (position, size). [param ladder] and [param swim] are those modes' tails, or empty.
    /// False, and no volumes, when any of them is not that.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_places(
        &mut self,
        rules: PackedFloat64Array,
        pushes: PackedFloat64Array,
        gravities: PackedFloat64Array,
        conveyors: PackedFloat64Array,
        pits: PackedFloat64Array,
        ladder: PackedFloat64Array,
        swim: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimMotorBatch.set_places");
        let read = read_places(
            &rules, &pushes, &gravities, &conveyors, &pits, &ladder, &swim,
        );
        let ok = read.is_some();
        self.places = read.unwrap_or_default();
        ok
    }

    /// Runs the volumes on [param slots]' players in order, each after its own motor tick. [param meta] is three values
    /// a row (hulls mode 0 or 3, collision mask, pass-out mask); [param extra] is five (where the command wants to go,
    /// ticks since its jump off a ladder, delta). Answers three a row: flags (1 the columns changed, 2 fell out of the
    /// map, 4 not run, so the script runs it), the teleport it stands in or -1, and moves that ran out of slides.
    #[func]
    fn run_places(
        &mut self,
        slots: PackedInt64Array,
        meta: PackedInt64Array,
        extra: PackedFloat64Array,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimMotorBatch.run_places");
        let metas = meta.as_slice().as_chunks::<META>().0;
        let extras = extra.as_slice().as_chunks::<EXTRA>().0;
        let mut out = Vec::with_capacity(slots.len() * ANSWER);
        for (i, slot) in slots.as_slice().iter().enumerate() {
            let ran = metas.get(i).zip(extras.get(i)).and_then(|(m, e)| {
                let ask = Ask {
                    start: None,
                    hulls: m[0],
                    collision: m[1],
                    pass_out: m[2],
                    wish: at(e, 0),
                    since_ladder: e[3] as i64,
                    delta: e[4],
                };
                self.visit(*slot, &ask)
            });
            out.extend_from_slice(&match ran {
                Some(v) => [
                    (v.changed as i64 * CHANGED) | (v.fell as i64 * FELL),
                    v.pit.map_or(-1, |p| p as i64),
                    v.ran_out,
                ],
                None => [UNRUN, -1, 0],
            });
        }
        PackedInt64Array::from(&out[..])
    }
}
