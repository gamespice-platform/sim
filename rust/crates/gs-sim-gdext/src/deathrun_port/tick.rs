//! `GSSimDeathrunTick`: the two ends of everybody's movement tick. Before it, who moves and how fast their aim lets
//! them; after it, what the course does to where they came to rest (the floor and the wind that carry them, the pads
//! that send them on). Also a connected client's own replayed step, one player at a time.

#[path = "tick_rows.rs"]
mod rows;

use super::{CROUCH, CROUCHED, MODE, Names, Obj, RUNNERS, VELOCITY};
use crate::course::GSSimZones;
use crate::deathrun::GSSimCoursePose;
use crate::names::{held, names, read, write};
use crate::roster_tick::{GROUND, add, field, put};
use crate::stock::Stock;
use crate::traps::v3;
use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary};
use godot::classes::{Node, Node3D};
use godot::prelude::*;

/// A player whose class goes through a teleporter its own way is asked for it.
static PLAYER: Stock = Stock::new("dr_player.gd", &["_go_through"]);

/// `GSPlayerHullView`'s row for a mover that names no view.
const NO_VIEW: [i64; 4] = [-1, 0, 0, 0];
/// The slowest an aim may make a walk.
const SLOWEST: f64 = 0.05;

names!(Keys {
    sampler,
    before_tick,
    weapons,
    _ads_move,
    ads_move_scale,
    stage,
    team,
    warps,
    teleported,
    teleport,
    is_replaying,
    position,
    velocity,
    ground_id,
    _go_through,
    last_view_q,
    last_view_tick,
    last_view_back,
    last_view_span,
});

/// What a course answers with on one tick.
struct Course {
    poses: Option<Gd<GSSimCoursePose>>,
    zones: Option<Gd<GSSimZones>>,
    /// The activators' pads, then the runners': each `[position, heading, keep]`.
    pads: [Option<AnyArray>; 2],
    fired: PackedInt32Array,
    tick: i64,
    rate: i64,
}

impl Course {
    fn new(
        poses: Option<Gd<GSSimCoursePose>>,
        zones: Option<Gd<GSSimZones>>,
        sent: &AnyArray,
        fired: PackedInt32Array,
        clock: Vector2i,
    ) -> Self {
        let pads = |side: usize| {
            sent.get(side)
                .and_then(|v| v.try_to::<AnyArray>().ok())
                .filter(|p| !p.is_empty())
        };
        Self {
            poses,
            zones,
            pads: [pads(0), pads(1)],
            fired,
            tick: i64::from(clock.x),
            rate: i64::from(clock.y),
        }
    }

    /// The pad a body with its feet at `at` stands on, for its side.
    fn pad(&self, at: Vector3, runner: bool) -> Option<AnyArray> {
        let pads = self.pads[usize::from(runner)].as_ref()?;
        // `DrCourseTable`'s zone kinds: 0 a runner's pad, 1 an activator's.
        let kind = i64::from(!runner);
        let place = self.zones.as_ref()?.bind().set.first(kind, v3(at));
        pads.get(usize::try_from(place).ok()?)?.try_to().ok()
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeathrunTick {
    keys: Keys,
    #[init(val = Names::new())]
    names: Names,
}

#[godot_api]
impl GSSimDeathrunTick {
    /// Who of `ids` moves this tick (its input taken), what share of its speed its aim leaves it, and the view each
    /// bumps others in when `behaviours` (a peer to its net behaviour) is set: `[on, scales, views]`, a row an id.
    #[func]
    fn gather(
        &self,
        players: AnyDictionary,
        ids: AnyArray,
        behaviours: Variant,
        delta: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimDeathrunTick.gather");
        let behaviours = behaviours.try_to::<AnyDictionary>().ok();
        let mut on = PackedByteArray::new();
        let mut scales = PackedFloat64Array::new();
        let mut views = PackedInt64Array::new();
        for id in ids.iter_shared() {
            let player = players
                .get(&id)
                .and_then(|v| v.try_to::<Obj>().ok())
                .filter(|p| self.names.plays(p));
            let moves = player.as_ref().is_some_and(|p| self.sampled(p, delta));
            on.push(u8::from(moves));
            scales.push(player.filter(|_| moves).map_or(1.0, |p| self.scale(&p)));
            if let Some(behaviours) = &behaviours {
                for v in if moves {
                    self.view_of(behaviours, &id)
                } else {
                    NO_VIEW
                } {
                    views.push(v);
                }
            }
        }
        varray![&on, &scales, &views]
    }

    /// What the course does to one player that has just moved.
    #[func]
    pub(crate) fn after(
        &self,
        player: Gd<Object>,
        poses: Option<Gd<GSSimCoursePose>>,
        zones: Option<Gd<GSSimZones>>,
        sent: AnyArray,
        fired: PackedInt32Array,
        clock: Vector2i,
    ) {
        crate::calls::hit("GSSimDeathrunTick.after");
        self.settle(
            player,
            Some(&Course::new(poses, zones, &sent, fired, clock)),
        );
    }

    /// [`Self::after`] for every row of `on`, in the order of `ids`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn after_all(
        &self,
        players: AnyDictionary,
        ids: AnyArray,
        on: PackedByteArray,
        poses: Option<Gd<GSSimCoursePose>>,
        zones: Option<Gd<GSSimZones>>,
        sent: AnyArray,
        fired: PackedInt32Array,
        clock: Vector2i,
    ) {
        crate::calls::hit("GSSimDeathrunTick.after_all");
        let course = Course::new(poses, zones, &sent, fired, clock);
        for (id, on) in ids.iter_shared().zip(on.as_slice()) {
            if *on == 0 {
                continue;
            }
            if let Some(player) = players.get(&id).and_then(|v| v.try_to::<Obj>().ok()) {
                self.settle(player, Some(&course));
            }
        }
    }

    /// `player` sent through a pad (`[position, heading, keep]`): what its `_go_through` does when a script asks it.
    #[func]
    fn through(&self, mut player: Gd<Object>, pad: AnyArray) {
        crate::calls::hit("GSSimDeathrunTick.through");
        let (Some(mut state), Some(f)) = (self.names.state(&player), self.names.values(&player))
        else {
            return;
        };
        self.go_through(&mut player, &mut state, &f, &pad);
    }

    /// The body stood where its movement state is, with no course to answer.
    #[func]
    pub(crate) fn stand(&self, player: Gd<Object>) {
        crate::calls::hit("GSSimDeathrunTick.stand");
        self.settle(player, None);
    }

    /// Everybody's feet by id, for the hulls a mover's screen drew.
    #[func]
    pub(crate) fn feet(&self, players: AnyDictionary) -> VarDictionary {
        crate::calls::hit("GSSimDeathrunTick.feet");
        let mut feet = VarDictionary::new();
        for (id, player) in players.iter_shared() {
            let Some(f) = player
                .try_to::<Obj>()
                .ok()
                .and_then(|p| self.names.values(&p))
            else {
                continue;
            };
            feet.set(&id, place(&f));
        }
        feet
    }
}

impl GSSimDeathrunTick {
    /// Its input is taken and it may move: a body the load gate froze does not.
    fn sampled(&self, player: &Obj, delta: f64) -> bool {
        if field::<Variant>(player, &self.keys.sampler).is_some_and(|s| !s.is_nil()) {
            #[cfg(all(
                feature = "course",
                feature = "killview",
                feature = "events",
                feature = "weapon",
                feature = "net_bits",
                feature = "motor",
                feature = "rank",
                feature = "present",
                feature = "players",
                feature = "survivors"
            ))]
            if player.is_class("GSSimDeathrunPlayer") {
                return super::player::before(player, delta);
            }
            return player
                .clone()
                .call(&self.keys.before_tick, &[delta.to_variant()])
                .booleanize();
        }
        player
            .clone()
            .try_cast::<Node>()
            .map_or(true, |n| !n.is_inside_tree() || n.can_process())
    }

    /// The share of its speed the gun it aims leaves a player.
    pub(crate) fn scale(&self, player: &Obj) -> f64 {
        let k = &self.keys;
        let rig = held::<Object>(player, &k.weapons).or_else(|| {
            let node = player.clone().try_cast::<Node>().ok()?;
            Some(node.get_node_or_null("Weapons")?.upcast())
        });
        let Some(mut rig) = rig else {
            return 1.0;
        };
        let scale = field::<f64>(&rig, &k._ads_move)
            .or_else(|| rig.call(&k.ads_move_scale, &[]).try_to_relaxed().ok())
            .unwrap_or(1.0);
        if scale >= 1.0 {
            1.0
        } else {
            scale.max(SLOWEST)
        }
    }

    fn view_of(&self, behaviours: &AnyDictionary, id: &Variant) -> [i64; 4] {
        let k = &self.keys;
        let peer = id.to_string();
        let peer = GString::from(peer.strip_prefix('u').unwrap_or(&peer)).to_int();
        let Some(from) = behaviours.get(peer).and_then(|b| b.try_to::<Obj>().ok()) else {
            return NO_VIEW;
        };
        [
            &k.last_view_q,
            &k.last_view_tick,
            &k.last_view_back,
            &k.last_view_span,
        ]
        .map(|name| read(&from, name))
    }

    fn settle(&self, mut player: Obj, course: Option<&Course>) {
        let k = &self.keys;
        let Some(mut state) = self.names.state(&player) else {
            return;
        };
        let Some(f) = self.names.values(&player) else {
            return;
        };
        let was = place(&f);
        let stands = field::<Variant>(&player, &k.stage).is_some_and(|s| s.try_to::<Obj>().is_ok())
            && !field::<bool>(&player, &self.names.watching).unwrap_or(false);
        let mut at = was;
        if let Some(course) = course.filter(|_| stands) {
            let ground = if f[MODE] as i64 == GROUND {
                crate::fps_state::read(&state, "ground_id")
            } else {
                0
            };
            if let Some(poses) = &course.poses {
                at = poses.bind().moved(
                    ground,
                    at,
                    f[CROUCH] > CROUCHED,
                    course.tick,
                    course.fired.clone(),
                    course.rate,
                );
            }
            if at != was {
                write(&mut state, &k.position, at);
            }
            if !self.names.at_end(&player) {
                let runner = field::<i64>(&player, &k.team) == Some(RUNNERS);
                if let Some(pad) = course.pad(at, runner) {
                    if PLAYER.own(&player) != 0 {
                        player.call(&k._go_through, &[state.to_variant(), pad.to_variant()]);
                    } else {
                        self.go_through(&mut player, &mut state, &f, &pad);
                    }
                    at = crate::fps_state::read(&state, "position");
                }
            }
        }
        if let Ok(mut body) = player.try_cast::<Node3D>() {
            body.set_global_position(at);
        }
    }

    /// The pad's far end: placed, faced its heading, and still moving only where the pad keeps the speed.
    fn go_through(
        &self,
        player: &mut Obj,
        state: &mut Obj,
        before: &PackedFloat64Array,
        pad: &AnyArray,
    ) {
        let k = &self.keys;
        let Some(mut controller) = held::<Object>(player, &self.names.controller) else {
            return;
        };
        let get = |i: usize| pad.get(i).unwrap_or_default();
        let carried = Vector3::new(
            before[VELOCITY] as f32,
            before[VELOCITY + 1] as f32,
            before[VELOCITY + 2] as f32,
        );
        // A replayed tick must not turn the view the player holds now.
        let look = field::<Variant>(&controller, &k.sampler).unwrap_or_default();
        let replaying = controller.call(&k.is_replaying, &[]).booleanize();
        if replaying {
            put(&mut controller, &k.sampler, Variant::nil());
        }
        controller.call(&k.teleport, &[get(0), get(1), 0.0_f64.to_variant()]);
        if replaying {
            put(&mut controller, &k.sampler, look);
        }
        let velocity = if get(2).booleanize() {
            carried
        } else {
            Vector3::ZERO
        };
        write(state, &k.velocity, velocity);
        write(state, &k.ground_id, 0_i64);
        add(player, &k.warps, 1);
        put(player, &k.teleported, true);
    }
}

/// The first three columns of a movement state.
fn place(f: &PackedFloat64Array) -> Vector3 {
    Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32)
}
